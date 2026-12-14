use super::*;
use crate::audio::mixer::{BusId, EffectTarget, Loop, Mixer, MixerEvent, PlayOptions};
use crate::audio::AudioBuffer;

// ---------------------------------------------------------------- helpers

/// A small random number generator (xorshift), so the tests need nothing outside the crate.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn noise(&mut self) -> f32 {
        (self.next() * 2.0 - 1.0) as f32
    }
}

/// Runs mono samples through one effect, alone (not in a mixer), at full mix.
fn run(e: &Effect, rate: u32, input: &[f32]) -> Vec<f32> {
    let mut c = Chain::default();
    c.insert(0, EffectId(0), checked(e, rate).unwrap(), rate, false);
    input
        .iter()
        .map(|&x| {
            let mut f = [x];
            c.process(&mut f);
            f[0]
        })
        .collect()
}

fn run_stereo(c: &mut Chain, input: &[(f32, f32)]) -> Vec<(f32, f32)> {
    input
        .iter()
        .map(|&(l, r)| {
            let mut f = [l, r];
            c.process(&mut f);
            (f[0], f[1])
        })
        .collect()
}

fn impulse(n: usize) -> Vec<f32> {
    let mut v = vec![0.0; n];
    v[0] = 1.0;
    v
}

fn sine(freq: f64, rate: u32, n: usize, amp: f32) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / rate as f64).sin() as f32).collect()
}

/// The largest second difference: a click shows up as a spike in it.
fn max_curvature(y: &[f32]) -> f32 {
    y.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max)
}

#[derive(Clone, Copy, Debug)]
struct C(f64, f64);
impl C {
    fn add(self, o: C) -> C {
        C(self.0 + o.0, self.1 + o.1)
    }
    fn mul(self, o: C) -> C {
        C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
    fn div(self, o: C) -> C {
        let d = o.0 * o.0 + o.1 * o.1;
        C((self.0 * o.0 + self.1 * o.1) / d, (self.1 * o.0 - self.0 * o.1) / d)
    }
    fn scale(self, k: f64) -> C {
        C(self.0 * k, self.1 * k)
    }
    fn abs(self) -> f64 {
        self.0.hypot(self.1)
    }
}

/// A polynomial in s (highest power first) at s.
fn poly(p: &[f64], s: C) -> C {
    p.iter().fold(C(0.0, 0.0), |acc, &c| acc.mul(s).add(C(c, 0.0)))
}

/// The cookbook's analog prototypes, written out here from its formulas (not from the filter code), as (numerator,
/// denominator) in powers of s for a frequency of 1.
fn prototype(f: &Filter) -> (Vec<f64>, Vec<f64>) {
    let q = f.q as f64;
    let a = 10f64.powf(f.gain_db as f64 / 40.0);
    let d = vec![1.0, 1.0 / q, 1.0];
    match f.kind {
        FilterKind::LowPass => (vec![1.0], d),
        FilterKind::HighPass => (vec![1.0, 0.0, 0.0], d),
        FilterKind::BandPass => (vec![1.0 / q, 0.0], d),
        FilterKind::Notch => (vec![1.0, 0.0, 1.0], d),
        FilterKind::Peak => (vec![1.0, a / q, 1.0], vec![1.0, 1.0 / (a * q), 1.0]),
        FilterKind::LowShelf => (vec![a, a * a.sqrt() / q, a * a], vec![a, a.sqrt() / q, 1.0]),
        FilterKind::HighShelf => (vec![a * a, a * a.sqrt() / q, a], vec![1.0, a.sqrt() / q, a]),
    }
}

/// The digital filter's response at `hz`, from the prototype through the bilinear transform: s = j tan(w/2) / tan(w0/2).
fn expected_response(f: &Filter, rate: f64, hz: f64) -> C {
    let s = C(0.0, (PI * hz / rate).tan() / (PI * f.freq_hz as f64 / rate).tan());
    let (b, a) = prototype(f);
    poly(&b, s).div(poly(&a, s))
}

/// The response at `hz` measured from an impulse response (its discrete-time Fourier transform at that frequency).
fn measured_response(h: &[f32], rate: f64, hz: f64) -> C {
    let w = 2.0 * PI * hz / rate;
    h.iter().enumerate().fold(C(0.0, 0.0), |acc, (n, &v)| {
        let p = w * n as f64;
        acc.add(C(p.cos(), -p.sin()).scale(v as f64))
    })
}

const ALL_KINDS: [FilterKind; 7] = [
    FilterKind::LowPass,
    FilterKind::HighPass,
    FilterKind::BandPass,
    FilterKind::Notch,
    FilterKind::Peak,
    FilterKind::LowShelf,
    FilterKind::HighShelf,
];

// ---------------------------------------------------------------- filters

#[test]
fn every_filter_matches_its_transfer_function_computed_independently() {
    let rate = 48000.0;
    let mut worst = 0.0f64;
    for kind in ALL_KINDS {
        for (freq, q, gain) in [
            (100.0, std::f32::consts::FRAC_1_SQRT_2, 9.0),
            (1000.0, 2.0, -12.0),
            (5000.0, 0.5, 6.0),
            (15000.0, 4.0, 15.0),
        ] {
            let f = Filter { kind, freq_hz: freq, q, gain_db: gain, mix: 1.0 };
            let h = run(&Effect::Filter(f), rate as u32, &impulse(1 << 16));
            for hz in [20.0, 60.0, 100.0, 333.0, 1000.0, 2500.0, 5000.0, 9000.0, 15000.0, 21000.0, 23900.0] {
                let want = expected_response(&f, rate, hz);
                let got = measured_response(&h, rate, hz);
                let err = C(got.0 - want.0, got.1 - want.1).abs() / want.abs().max(1.0);
                worst = worst.max(err);
                assert!(err < 2e-6, "{kind:?} {freq} Hz Q {q} {gain} dB at {hz} Hz: {got:?} vs {want:?}");
            }
        }
    }
    assert!(worst > 0.0);
}

#[test]
fn filters_match_scipy() {
    use super::effects_reference::CASES;
    for case in CASES {
        let f = Filter { kind: case.kind, freq_hz: case.freq, q: case.q, gain_db: case.gain_db, mix: 1.0 };
        let what = format!("{:?} {} Hz Q {} {} dB at {} Hz", f.kind, f.freq_hz, f.q, f.gain_db, case.rate);
        let e = Effect::Filter(f);
        let imp = run(&e, case.rate, &impulse(64));
        let step = run(&e, case.rate, &[1.0; 64]);
        let scale = case.impulse.iter().fold(1.0f64, |m, v| m.max(v.abs()));
        for i in 0..64 {
            assert!(
                (imp[i] as f64 - case.impulse[i]).abs() < 1e-6 * scale,
                "{what}: impulse[{i}] {} vs {}",
                imp[i],
                case.impulse[i]
            );
            assert!(
                (step[i] as f64 - case.step[i]).abs() < 1e-6 * scale,
                "{what}: step[{i}] {} vs {}",
                step[i],
                case.step[i]
            );
        }
        let long = run(&e, case.rate, &impulse(1 << 17));
        for &(hz, want_db) in case.mags {
            let got_db = 20.0 * measured_response(&long, case.rate as f64, hz).abs().log10();
            if want_db < -120.0 {
                // the bottom of a notch: both are numerically zero
                assert!(got_db < -100.0, "{what}: {got_db} dB at {hz} Hz, not silent");
                continue;
            }
            assert!((got_db - want_db).abs() < 1e-3, "{what}: {got_db} dB vs {want_db} dB at {hz} Hz");
        }
    }
}

#[test]
fn step_responses_settle_where_the_prototype_says() {
    for kind in ALL_KINDS {
        let f = Filter { kind, freq_hz: 500.0, q: std::f32::consts::FRAC_1_SQRT_2, gain_db: 10.0, mix: 1.0 };
        let y = run(&Effect::Filter(f), 48000, &[1.0; 48000]);
        let want = poly(&prototype(&f).0, C(0.0, 0.0)).div(poly(&prototype(&f).1, C(0.0, 0.0))).0;
        assert!((y[47999] as f64 - want).abs() < 1e-5, "{kind:?}: settles at {} not {want}", y[47999]);
        // and a sine at half the sample rate (+1, -1, ...) comes out at the prototype's gain at infinity
        let alt: Vec<f32> = (0..48000).map(|i| if i % 2 == 0 { 1.0 } else { -1.0 }).collect();
        let y = run(&Effect::Filter(f), 48000, &alt);
        let (b, a) = prototype(&f);
        let at_inf = if b.len() < a.len() { 0.0 } else { b[0] / a[0] };
        assert!(
            ((y[47999] as f64).abs() - at_inf.abs()).abs() < 1e-4,
            "{kind:?}: {} at Nyquist, not {at_inf}",
            y[47999]
        );
    }
}

#[test]
fn filters_stay_stable_at_extreme_settings_and_while_changing_wildly() {
    let mut rng = Rng(0x1234_5678_9abc);
    for rate in [1000u32, 8000, 48000, 768000] {
        for kind in ALL_KINDS {
            for freq in [10.0, 0.49 * rate as f32, 1e9] {
                for q in [0.1, 100.0] {
                    for gain in [-48.0, 48.0] {
                        let f = Filter { kind, freq_hz: freq, q, gain_db: gain, mix: 1.0 };
                        let input: Vec<f32> = (0..20000).map(|_| rng.noise()).collect();
                        let y = run(&Effect::Filter(f), rate, &input);
                        let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                        assert!(
                            peak.is_finite() && peak < 2e4,
                            "{kind:?} {freq} Q {q} {gain} dB at {rate}: peak {peak}"
                        );
                    }
                }
            }
        }
    }
    // every setting, including the kind, jumping somewhere new every 1 to 64 frames, for a long time
    let rate = 48000;
    let mut c = Chain::default();
    c.insert(0, EffectId(0), checked(&Filter::default().into(), rate).unwrap(), rate, false);
    let mut peak = 0.0f32;
    for i in 0..400_000 {
        if rng.next() < 1.0 / 32.0 {
            let f = Filter {
                kind: ALL_KINDS[(rng.next() * 7.0) as usize % 7],
                freq_hz: (10.0 * 2400f64.powf(rng.next())) as f32,
                q: (0.1 * 1000f64.powf(rng.next())) as f32,
                gain_db: (rng.next() * 96.0 - 48.0) as f32,
                mix: 1.0,
            };
            Chain::set(&mut c.slots[0], checked(&f.into(), rate).unwrap(), rate);
        }
        let mut fr = [if i % 3000 < 1500 { rng.noise() } else { 0.0 }];
        c.process(&mut fr);
        peak = peak.max(fr[0].abs());
    }
    assert!(peak.is_finite() && peak < 1e5, "peak {peak}");
}

#[test]
fn a_filter_change_glides_without_a_click() {
    let rate = 48000;
    for (a, b) in [
        (Filter::low_pass(200.0), Filter::low_pass(8000.0)),
        (Filter::low_pass(1000.0), Filter::high_pass(1000.0)),
        (Filter::peak(150.0, 2.0, -24.0), Filter::peak(150.0, 2.0, 24.0)),
        (Filter::low_shelf(300.0, 0.0), Filter::high_shelf(3000.0, -20.0)),
    ] {
        let mut c = Chain::default();
        c.insert(0, EffectId(0), a.into(), rate, false);
        let x = sine(150.0, rate, 24000, 0.5);
        let mut y = Vec::new();
        for (i, &s) in x.iter().enumerate() {
            if i == 12000 {
                Chain::set(&mut c.slots[0], b.into(), rate);
            }
            let mut f = [s];
            c.process(&mut f);
            y.push(f[0]);
        }
        let steady = max_curvature(&y[2000..11990]).max(max_curvature(&y[14000..]));
        let change = max_curvature(&y[11990..14000]);
        assert!(change < 3.0 * steady + 1e-3, "{a:?} -> {b:?}: {change} vs {steady}");
    }
}

// ---------------------------------------------------------------- delay

#[test]
fn a_delay_echoes_exactly() {
    let rate = 48000;
    let d = Delay { time_secs: 100.0 / 48000.0, feedback: 0.5, damping_hz: 0.0, ping_pong: false, mix: 1.0 };
    let y = run(&d.into(), rate, &impulse(1000));
    for (i, &v) in y.iter().enumerate() {
        let want = if i > 0 && i % 100 == 0 { 0.5f32.powi(i as i32 / 100 - 1) } else { 0.0 };
        assert_eq!(v, want, "frame {i}");
    }
    // negative feedback alternates the sign
    let y = run(&Delay { feedback: -0.5, ..d }.into(), rate, &impulse(400));
    assert_eq!((y[100], y[200], y[300]), (1.0, -0.5, 0.25));
    // a mix of 0.25 keeps three quarters of the dry sound
    let y = run(&Delay { mix: 0.25, ..d }.into(), rate, &impulse(201));
    assert_eq!((y[0], y[100], y[200]), (0.75, 0.25, 0.125));
}

#[test]
fn ping_pong_alternates_sides() {
    let rate = 48000;
    let d = Delay { time_secs: 50.0 / 48000.0, feedback: 0.8, damping_hz: 0.0, ping_pong: true, mix: 1.0 };
    let mut c = Chain::default();
    c.insert(0, EffectId(0), d.into(), rate, false);
    let mut input = vec![(0.0, 0.0); 400];
    input[0] = (1.0, 1.0);
    let y = run_stereo(&mut c, &input);
    assert_eq!(y[50], (1.0, 0.0));
    assert_eq!(y[100], (0.0, 0.8));
    assert!((y[150].0 - 0.64).abs() < 1e-6 && y[150].1 == 0.0);
    assert!(y.iter().enumerate().all(|(i, v)| i % 50 == 0 || *v == (0.0, 0.0)));
}

#[test]
fn delay_damping_takes_the_highs_off_each_echo() {
    let rate = 48000;
    let d = Delay { time_secs: 0.05, feedback: 0.9, damping_hz: 2000.0, ping_pong: false, mix: 1.0 };
    let y = run(&d.into(), rate, &impulse(48000));
    let echo = |k: usize| &y[k * 2400 - 200..k * 2400 + 2200];
    let level = |h: &[f32], hz: f64| measured_response(h, 48000.0, hz).abs();
    // each echo: the low end loses only the feedback, the high end much more
    let (lo1, lo2) = (level(echo(2), 100.0), level(echo(3), 100.0));
    let (hi1, hi2) = (level(echo(2), 10000.0), level(echo(3), 10000.0));
    assert!((lo2 / lo1 - 0.9).abs() < 0.01, "{}", lo2 / lo1);
    // the one-pole low-pass at 2 kHz, at 10 kHz: |a / (1 - (1 - a) e^-jw)|
    let a = 1.0 - (-2.0 * PI * 2000.0 / 48000.0).exp();
    let w = 2.0 * PI * 10000.0 / 48000.0;
    let lp = a / C(1.0 - (1.0 - a) * w.cos(), (1.0 - a) * w.sin()).abs();
    assert!((hi2 / hi1 - 0.9 * lp).abs() < 0.01, "{} vs {}", hi2 / hi1, 0.9 * lp);
}

#[test]
fn changing_the_delay_time_crossfades_without_a_click() {
    let rate = 48000;
    let d = Delay { time_secs: 0.1, feedback: 0.3, damping_hz: 0.0, ping_pong: false, mix: 0.5 };
    let mut c = Chain::default();
    c.insert(0, EffectId(0), d.into(), rate, false);
    let x = sine(220.0, rate, 48000, 0.5);
    let mut y = Vec::new();
    for (i, &s) in x.iter().enumerate() {
        if i == 20000 {
            Chain::set(&mut c.slots[0], Delay { time_secs: 0.37, ..d }.into(), rate);
        }
        if i == 20500 {
            // during the crossfade: waits for it, then crossfades again
            Chain::set(&mut c.slots[0], Delay { time_secs: 0.011, ..d }.into(), rate);
        }
        let mut f = [s];
        c.process(&mut f);
        y.push(f[0]);
    }
    let steady = max_curvature(&y[10000..19990]);
    let change = max_curvature(&y[19990..24000]);
    assert!(change < 2.0 * steady, "{change} vs {steady}");
    // and the time really did change: an impulse comes back after 0.011 s
    let mut z = Vec::new();
    for i in 0..48000 {
        let mut f = [if i == 30000 { 1.0 } else { 0.0 }];
        c.process(&mut f);
        z.push(f[0]);
    }
    let first = (30001..48000).find(|&i| z[i].abs() > 0.1).unwrap();
    assert_eq!(first - 30000, (0.011f64 * 48000.0).round() as usize);
}

#[test]
fn the_delay_line_grows_without_losing_what_it_holds() {
    let mut l = Line::new(8);
    for i in 1..=8 {
        l.push(i as f32);
    }
    assert_eq!((l.at(1), l.at(8)), (8.0, 1.0));
    l.ensure(100);
    assert!(l.buf.len() >= 104);
    assert_eq!((l.at(1), l.at(8), l.at(9)), (8.0, 1.0, 0.0));
    l.push(9.0);
    assert_eq!((l.at(1), l.at(2), l.at(9)), (9.0, 8.0, 1.0));
}

// ---------------------------------------------------------------- reverb

/// The reverb time measured from an impulse response by Schroeder's backward integration: the slope of the energy
/// decay curve between -5 and -35 dB, extended to 60 dB.
fn measured_rt60(h: &[f32], rate: f64) -> f64 {
    let mut edc: Vec<f64> = h.iter().map(|&v| (v as f64) * (v as f64)).collect();
    for i in (0..edc.len() - 1).rev() {
        edc[i] += edc[i + 1];
    }
    let total = edc[0];
    let db: Vec<f64> = edc.iter().map(|&e| 10.0 * (e / total).log10()).collect();
    let t5 = db.iter().position(|&d| d < -5.0).unwrap() as f64;
    let t35 = db.iter().position(|&d| d < -35.0).unwrap() as f64;
    (t35 - t5) / rate * 2.0
}

#[test]
fn the_reverb_decays_in_the_time_asked_for() {
    for (rate, decay) in [(16000u32, 0.5f32), (48000, 2.0), (8000, 8.0)] {
        let r = Reverb { decay_secs: decay, pre_delay_secs: 0.0, damping: 0.0, width: 1.0, mix: 1.0 };
        let h = run(&r.into(), rate, &impulse((decay * 1.4 * rate as f32) as usize));
        let t = measured_rt60(&h, rate as f64);
        assert!((t / decay as f64 - 1.0).abs() < 0.05, "asked for {decay} s at {rate} Hz, measured {t}");
    }
}

#[test]
fn reverb_damping_shortens_the_highs_and_leaves_the_lows() {
    let rate = 16000;
    let tail = |damping: f32| {
        let r = Reverb { decay_secs: 2.0, pre_delay_secs: 0.0, damping, width: 1.0, mix: 1.0 };
        let h = run(&r.into(), rate, &impulse(24000));
        // energy from 0.5 s to 1.5 s, low (below 300 Hz) and high (above 3 kHz), by a crude split
        let seg = &h[8000..24000];
        let lo = run(&Filter::low_pass(300.0).into(), rate, seg);
        let hi = run(&Filter::high_pass(3000.0).into(), rate, seg);
        let e = |v: &[f32]| v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
        (e(&lo), e(&hi))
    };
    let (lo0, hi0) = tail(0.0);
    let (lo1, hi1) = tail(0.9);
    assert!(hi1 < hi0 * 0.01, "highs {hi1} vs {hi0}");
    assert!(lo1 > lo0 * 0.3, "lows {lo1} vs {lo0}");
}

#[test]
fn the_reverb_is_wide_and_its_width_and_pre_delay_work() {
    let rate = 48000;
    let mut c = Chain::default();
    let r = Reverb { decay_secs: 1.0, pre_delay_secs: 0.1, damping: 0.2, width: 1.0, mix: 1.0 };
    c.insert(0, EffectId(0), r.into(), rate, false);
    let mut input = vec![(0.0, 0.0); 48000];
    input[0] = (1.0, 1.0);
    let y = run_stereo(&mut c, &input);
    let first = y.iter().position(|v| v.0 != 0.0 || v.1 != 0.0).unwrap();
    let shortest = reverb_lengths(48000.0)[0];
    // the input reaches the lines after the pre-delay, and comes out first through the shortest line
    assert_eq!(first, 4800 + shortest, "first sound");
    let (left, right): (Vec<f64>, Vec<f64>) = y[6000..].iter().map(|v| (v.0 as f64, v.1 as f64)).unzip();
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let corr = dot(&left, &right) / (dot(&left, &left) * dot(&right, &right)).sqrt();
    assert!(corr.abs() < 0.2, "left and right correlate by {corr}");
    let mut c = Chain::default();
    c.insert(0, EffectId(0), Reverb { width: 0.0, ..r }.into(), rate, false);
    assert!(run_stereo(&mut c, &input).iter().all(|v| v.0 == v.1));
}

#[test]
fn the_longest_reverb_stays_stable_on_loud_noise() {
    let rate = 8000;
    let r = Reverb { decay_secs: 30.0, pre_delay_secs: 0.5, damping: 0.0, width: 1.0, mix: 1.0 };
    let mut rng = Rng(77);
    let x: Vec<f32> = (0..rate as usize * 40).map(|i| if i < 80000 { rng.noise() } else { 0.0 }).collect();
    let y = run(&r.into(), rate, &x);
    let rms = |v: &[f32]| (v.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
    let (a, b) = (rms(&y[80000..120000]), rms(&y[280000..320000]));
    // 25 s later it has decayed by 50 dB (60 dB per 30 s), give or take
    let fall = 20.0 * (b / a).log10();
    assert!(y.iter().all(|s| s.is_finite() && s.abs() < 100.0));
    assert!((-56.0..-44.0).contains(&fall), "fell {fall} dB");
}

#[test]
fn reverb_line_lengths_are_distinct_primes() {
    for rate in [1000.0, 8000.0, 44100.0, 48000.0, 768000.0] {
        let l = reverb_lengths(rate);
        for i in 0..l.len() {
            assert!(is_prime(l[i]), "{l:?}");
            assert!(l[..i].iter().all(|&x| x != l[i]), "{l:?}");
        }
    }
}

// ---------------------------------------------------------------- compressor

#[test]
fn the_compressor_curve_is_the_textbook_one() {
    let c = Compressor { threshold_db: -20.0, ratio: 4.0, knee_db: 10.0, ..Compressor::default() };
    // below the knee: nothing; above it: 1/ratio
    assert_eq!(compressor_curve(&c, -40.0), 0.0);
    assert_eq!(compressor_curve(&c, -25.0), 0.0);
    assert!((compressor_curve(&c, 0.0) - (-20.0 + 20.0 / 4.0 - 0.0)).abs() < 1e-12);
    assert!((compressor_curve(&c, -15.0) - (-20.0 + 5.0 / 4.0 + 15.0)).abs() < 1e-12);
    // the knee joins the two lines with matching value and slope at both ends
    let out = |x: f64| x + compressor_curve(&c, x);
    for edge in [-25.0, -15.0] {
        let e = 1e-6;
        assert!((out(edge - e) - out(edge + e)).abs() < 1e-5);
        let slope_in = (out(edge) - out(edge - e)) / e;
        let slope_out = (out(edge + e) - out(edge)) / e;
        assert!((slope_in - slope_out).abs() < 1e-4, "slope at {edge}: {slope_in} vs {slope_out}");
    }
    // in the middle of the knee: half way between the slopes, and 1/8 of the way down at the threshold
    assert!((out(-20.0) - (-20.0 + (0.25 - 1.0) * 25.0 / 20.0)).abs() < 1e-12);
    // a hard knee
    let hard = Compressor { knee_db: 0.0, ..c };
    assert_eq!(compressor_curve(&hard, -20.0), 0.0);
    assert!((compressor_curve(&hard, -10.0) + 7.5).abs() < 1e-12);
}

#[test]
fn the_compressor_settles_on_its_curve_with_makeup() {
    let rate = 48000;
    for level_db in [-60.0f64, -30.0, -18.0, -12.0, -3.0, 0.0] {
        let c = Compressor {
            threshold_db: -18.0,
            ratio: 3.0,
            knee_db: 6.0,
            attack_secs: 0.002,
            release_secs: 0.01,
            makeup_db: 4.0,
            mix: 1.0,
        };
        let x = vec![db(level_db) as f32; 4800];
        let y = run(&c.into(), rate, &x);
        let got = 20.0 * (y[4799] as f64).log10();
        let want = level_db + compressor_curve(&c, level_db) + 4.0;
        assert!((got - want).abs() < 1e-3, "at {level_db} dB: {got} vs {want}");
    }
}

#[test]
fn compressor_attack_and_release_are_time_constants() {
    let rate = 48000;
    let c = Compressor {
        threshold_db: -20.0,
        ratio: 10.0,
        knee_db: 0.0,
        attack_secs: 0.005,
        release_secs: 0.05,
        makeup_db: 0.0,
        mix: 1.0,
    };
    let mut x = vec![0.001f32; 4800];
    x.extend(vec![1.0f32; 9600]);
    x.extend(vec![0.001f32; 14400]);
    let y = run(&c.into(), rate, &x);
    let full = compressor_curve(&c, 0.0); // -18 dB
    let reduction = |i: usize| 20.0 * (y[i] as f64 / x[i] as f64).log10();
    // after one attack time, 1 - 1/e of the way; after the release time, back to 1/e of it
    let a = reduction(4800 + 240 - 1) / full;
    assert!((a - (1.0 - (-1.0f64).exp())).abs() < 0.005, "{a}");
    let start = reduction(14400 - 1);
    let r = reduction(14400 + 2400 - 1) / start;
    assert!((r - (-1.0f64).exp()).abs() < 0.005, "{r}");
}

#[test]
fn the_compressor_links_the_channels() {
    let mut c = Chain::default();
    c.insert(0, EffectId(0), Compressor { attack_secs: 0.0001, ..Compressor::default() }.into(), 48000, false);
    let y = run_stereo(&mut c, &vec![(1.0, 0.1); 4800]);
    let (l, r) = y[4799];
    assert!((l / r - 10.0).abs() < 1e-4 && l < 0.5);
    // the same with the loud side on the right: the right side sets the level for both
    let mut c = Chain::default();
    c.insert(0, EffectId(0), Compressor { attack_secs: 0.0001, ..Compressor::default() }.into(), 48000, false);
    let y = run_stereo(&mut c, &vec![(0.1, 1.0); 4800]);
    let (l2, r2) = y[4799];
    assert!((r2 - l).abs() < 1e-6 && (l2 - r).abs() < 1e-6, "{l2} {r2} vs {l} {r}");
}

// ---------------------------------------------------------------- distortion

#[test]
fn distortion_shapes() {
    let at = |s: Shape, drive_db: f32, x: f32| {
        run(&Distortion { shape: s, drive_db, output_db: 0.0, mix: 1.0 }.into(), 48000, &[x])[0]
    };
    assert_eq!(at(Shape::SoftClip, 0.0, 0.5), 0.5f32.tanh());
    assert_eq!(at(Shape::HardClip, 0.0, 0.5), 0.5);
    assert_eq!(at(Shape::HardClip, 0.0, 3.0), 1.0);
    assert_eq!(at(Shape::HardClip, 0.0, -3.0), -1.0);
    for (x, want) in
        [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0), (1.5, 0.5), (2.5, -0.5), (3.0, -1.0), (5.0, 1.0), (-1.5, -0.5)]
    {
        assert!((at(Shape::Foldback, 0.0, x) - want).abs() < 1e-6, "fold {x}");
    }
    let curve = Shape::Curve(vec![-1.0, 0.0, 0.25, 1.0]);
    for (x, want) in [(-1.0, -1.0), (-2.0, -1.0), (0.0, 0.125), (1.0 / 3.0, 0.25), (1.0, 1.0), (7.0, 1.0)] {
        assert!((at(curve.clone(), 0.0, x) - want).abs() < 1e-6, "curve {x}");
    }
    // drive and output gain
    let y =
        run(&Distortion { shape: Shape::HardClip, drive_db: 20.0, output_db: -20.0, mix: 1.0 }.into(), 48000, &[0.05]);
    assert!((y[0] - 0.05).abs() < 1e-6);
    // a symmetric shape makes only odd harmonics
    let x = sine(1000.0, 48000, 48000, 0.9);
    let y = run(&Distortion { drive_db: 12.0, ..Distortion::default() }.into(), 48000, &x);
    let h = |k: f64| measured_response(&y, 48000.0, 1000.0 * k).abs();
    assert!(h(3.0) > 1000.0 && h(2.0) < 1e-2 && h(4.0) < 1e-2, "{} {} {}", h(2.0), h(3.0), h(4.0));
}

#[test]
fn changing_the_shape_crossfades() {
    let rate = 48000;
    let mut c = Chain::default();
    c.insert(
        0,
        EffectId(0),
        Distortion { shape: Shape::HardClip, drive_db: 6.0, ..Distortion::default() }.into(),
        rate,
        false,
    );
    let x = sine(100.0, rate, 9600, 0.8);
    let mut y = Vec::new();
    for (i, &s) in x.iter().enumerate() {
        if i == 4000 || i == 4300 {
            let shape = if i == 4000 { Shape::Foldback } else { Shape::Curve(vec![1.0, -1.0]) };
            Chain::set(&mut c.slots[0], Distortion { shape, drive_db: 6.0, ..Distortion::default() }.into(), rate);
        }
        let mut f = [s];
        c.process(&mut f);
        y.push(f[0]);
    }
    let biggest_step = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(biggest_step < 0.05, "{biggest_step}");
}

// ---------------------------------------------------------------- chorus and flanger

#[test]
fn a_chorus_without_movement_is_a_plain_delay() {
    // 2^-7 s is exactly 375 frames at 48 kHz
    let c = Chorus {
        rate_hz: 1.0,
        depth_secs: 0.0,
        delay_secs: 0.0078125,
        feedback: 0.0,
        voices: 1,
        spread: 0.0,
        mix: 1.0,
    };
    let y = run(&c.into(), 48000, &impulse(1000));
    assert!(y.iter().enumerate().all(|(i, &v)| v == if i == 375 { 1.0 } else { 0.0 }));
    // with feedback, each pass comes back through the line again
    let y = run(&Chorus { feedback: 0.5, ..c }.into(), 48000, &impulse(1200));
    assert_eq!((y[375], y[750], y[1125]), (1.0, 0.5, 0.25));
    assert!(y.iter().enumerate().all(|(i, &v)| i % 375 == 0 && i > 0 || v == 0.0));
}

#[test]
fn the_chorus_delay_moves_by_the_depth() {
    let rate = 48000;
    let c =
        Chorus { rate_hz: 2.0, depth_secs: 0.004, delay_secs: 0.01, feedback: 0.0, voices: 1, spread: 0.0, mix: 1.0 };
    let mut ch = Chain::default();
    ch.insert(0, EffectId(0), c.into(), rate, false);
    // clicks every 1/8 of a cycle; each comes back after 10 ms + 4 ms * sin(phase), within interpolation
    let mut y = Vec::new();
    for i in 0..48000 {
        let mut f = [if i % 3000 == 0 && i > 0 { 1.0 } else { 0.0 }];
        ch.process(&mut f);
        y.push(f[0]);
    }
    for k in 1..15usize {
        let t = k * 3000;
        let seg = &y[t..t + 800];
        let (peak, _) = seg.iter().enumerate().fold((0, 0.0f32), |m, (i, &v)| if v > m.1 { (i, v) } else { m });
        // the delay seen by this click d solves d = 480 + 192 sin(2 pi 2 (t + d) / rate)
        let mut d = 480.0;
        for _ in 0..50 {
            d = 480.0 + 192.0 * (2.0 * PI * 2.0 * (t as f64 + d) / rate as f64).sin();
        }
        assert!((peak as f64 - d).abs() <= 1.0, "click {k}: {peak} vs {d}");
    }
}

#[test]
fn flanger_and_chorus_stay_stable_at_extremes() {
    let mut rng = Rng(5);
    for c in [
        Chorus {
            rate_hz: 20.0,
            depth_secs: 0.02,
            delay_secs: 0.0005,
            feedback: 0.95,
            voices: 4,
            spread: 1.0,
            mix: 1.0,
        },
        Chorus {
            rate_hz: 0.01,
            depth_secs: 0.0,
            delay_secs: 0.0005,
            feedback: -0.95,
            voices: 1,
            spread: 0.0,
            mix: 1.0,
        },
        Chorus { feedback: 0.95, ..Chorus::flanger() },
    ] {
        for rate in [1000u32, 48000, 192000] {
            let x: Vec<f32> = (0..96000).map(|_| rng.noise()).collect();
            let y = run(&c.into(), rate, &x);
            let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak.is_finite() && peak < 100.0, "{c:?} at {rate}: {peak}");
        }
    }
}

// ---------------------------------------------------------------- every effect

fn every_effect() -> Vec<Effect> {
    vec![
        Filter::peak(1000.0, 2.0, 6.0).into(),
        Delay::default().into(),
        Reverb::default().into(),
        Compressor::default().into(),
        Distortion::default().into(),
        Chorus::default().into(),
        Chorus::flanger().into(),
    ]
}

#[test]
fn settings_are_checked_and_clamped() {
    let rate = 48000;
    assert!(checked(&Filter { freq_hz: f32::NAN, ..Filter::default() }.into(), rate).is_err());
    assert!(checked(&Delay { feedback: f32::INFINITY, ..Delay::default() }.into(), rate).is_err());
    assert!(checked(&Distortion { shape: Shape::Curve(vec![0.0]), ..Distortion::default() }.into(), rate).is_err());
    assert!(
        checked(&Distortion { shape: Shape::Curve(vec![0.0; 4097]), ..Distortion::default() }.into(), rate).is_err()
    );
    assert!(checked(&Distortion { shape: Shape::Curve(vec![0.0, f32::NAN]), ..Distortion::default() }.into(), rate)
        .is_err());
    let Effect::Filter(f) =
        checked(&Filter { freq_hz: 1e9, q: 0.0, gain_db: 99.0, mix: 2.0, ..Filter::default() }.into(), rate).unwrap()
    else {
        panic!()
    };
    assert_eq!((f.freq_hz, f.q, f.gain_db, f.mix), (0.49 * 48000.0, 0.1, 48.0, 1.0));
    let Effect::Delay(d) =
        checked(&Delay { time_secs: 99.0, feedback: 1.0, damping_hz: -3.0, ..Delay::default() }.into(), rate).unwrap()
    else {
        panic!()
    };
    assert_eq!((d.time_secs, d.feedback, d.damping_hz), (10.0, 0.98, 0.0));
    let Effect::Delay(d) =
        checked(&Delay { time_secs: 0.0, damping_hz: 1.0, ..Delay::default() }.into(), 1000).unwrap()
    else {
        panic!()
    };
    assert_eq!((d.time_secs, d.damping_hz), (0.002, 20.0));
    let Effect::Chorus(c) = checked(&Chorus { voices: 0, ..Chorus::default() }.into(), rate).unwrap() else { panic!() };
    assert_eq!(c.voices, 1);
    for e in every_effect() {
        assert_eq!(checked(&e, rate).unwrap(), e, "defaults are inside their ranges");
    }
}

#[test]
fn every_effect_survives_extreme_input_and_wild_changes() {
    let mut rng = Rng(99);
    for rate in [1000u32, 48000] {
        for e in every_effect() {
            let mut c = Chain::default();
            c.insert(0, EffectId(0), e.clone(), rate, false);
            let mut peak = 0.0f32;
            for i in 0..60000 {
                if i % 997 == 0 {
                    // a new random version of the same effect, with every setting anywhere (checked clamps it)
                    let r = |lo: f64, hi: f64, rng: &mut Rng| (lo + (hi - lo) * rng.next()) as f32;
                    let n = match &e {
                        Effect::Filter(_) => Filter {
                            kind: ALL_KINDS[(rng.next() * 7.0) as usize % 7],
                            freq_hz: r(0.0, 30000.0, &mut rng),
                            q: r(0.0, 120.0, &mut rng),
                            gain_db: r(-60.0, 60.0, &mut rng),
                            mix: r(0.0, 1.0, &mut rng),
                        }
                        .into(),
                        Effect::Delay(_) => Delay {
                            time_secs: r(0.0, 11.0, &mut rng),
                            feedback: r(-1.0, 1.0, &mut rng),
                            damping_hz: r(-100.0, 30000.0, &mut rng),
                            ping_pong: rng.next() < 0.5,
                            mix: r(0.0, 1.0, &mut rng),
                        }
                        .into(),
                        Effect::Reverb(_) => Reverb {
                            decay_secs: r(0.0, 40.0, &mut rng),
                            pre_delay_secs: r(0.0, 1.0, &mut rng),
                            damping: r(0.0, 1.0, &mut rng),
                            width: r(0.0, 1.0, &mut rng),
                            mix: r(0.0, 1.0, &mut rng),
                        }
                        .into(),
                        Effect::Compressor(_) => Compressor {
                            threshold_db: r(-90.0, 0.0, &mut rng),
                            ratio: r(0.0, 200.0, &mut rng),
                            knee_db: r(0.0, 30.0, &mut rng),
                            attack_secs: r(0.0, 1.0, &mut rng),
                            release_secs: r(0.0, 5.0, &mut rng),
                            makeup_db: r(-30.0, 50.0, &mut rng),
                            mix: r(0.0, 1.0, &mut rng),
                        }
                        .into(),
                        Effect::Distortion(_) => Distortion {
                            shape: match (rng.next() * 4.0) as usize {
                                0 => Shape::SoftClip,
                                1 => Shape::HardClip,
                                2 => Shape::Foldback,
                                _ => Shape::Curve((0..17).map(|_| r(-20.0, 20.0, &mut rng)).collect()),
                            },
                            drive_db: r(-30.0, 70.0, &mut rng),
                            output_db: r(-70.0, 30.0, &mut rng),
                            mix: r(0.0, 1.0, &mut rng),
                        }
                        .into(),
                        Effect::Chorus(_) => Chorus {
                            rate_hz: r(0.0, 30.0, &mut rng),
                            depth_secs: r(0.0, 0.03, &mut rng),
                            delay_secs: r(0.0, 0.06, &mut rng),
                            feedback: r(-1.0, 1.0, &mut rng),
                            voices: (rng.next() * 6.0) as u8,
                            spread: r(0.0, 1.0, &mut rng),
                            mix: r(0.0, 1.0, &mut rng),
                        }
                        .into(),
                    };
                    Chain::set(&mut c.slots[0], checked(&n, rate).unwrap(), rate);
                }
                // loud noise, full-scale square bursts, and silence
                let x = match (i / 5000) % 3 {
                    0 => rng.noise() * 4.0,
                    1 => {
                        if (i / 7) % 2 == 0 {
                            4.0
                        } else {
                            -4.0
                        }
                    }
                    _ => 0.0,
                };
                let mut f = [x, -x];
                c.process(&mut f);
                peak = peak.max(f[0].abs()).max(f[1].abs());
            }
            assert!(peak.is_finite() && peak < 1e6, "{} at {rate}: peak {peak}", e.name());
        }
    }
}

#[test]
fn mix_zero_and_bypass_give_the_dry_sound_exactly() {
    let rate = 48000;
    let mut rng = Rng(3);
    let x: Vec<f32> = (0..9000).map(|_| rng.noise()).collect();
    for e in every_effect() {
        let mut dry = e.clone();
        match &mut dry {
            Effect::Filter(f) => f.mix = 0.0,
            Effect::Delay(f) => f.mix = 0.0,
            Effect::Reverb(f) => f.mix = 0.0,
            Effect::Compressor(f) => f.mix = 0.0,
            Effect::Distortion(f) => f.mix = 0.0,
            Effect::Chorus(f) => f.mix = 0.0,
        }
        assert_eq!(run(&dry, rate, &x), x, "{}", e.name());
        // bypassed: after the crossfade, exactly dry; brought back: the effect again, from scratch
        let mut c = Chain::default();
        c.insert(0, EffectId(0), e.clone(), rate, false);
        let mut y = Vec::new();
        for (i, &s) in x.iter().enumerate() {
            if i == 1000 {
                Chain::set_bypassed(&mut c.slots[0], true, rate);
            }
            let mut f = [s];
            c.process(&mut f);
            y.push(f[0]);
        }
        let ramp = smooth_frames(rate as f64) as usize;
        assert_eq!(&y[1000 + ramp..], &x[1000 + ramp..], "{}", e.name());
        Chain::set_bypassed(&mut c.slots[0], false, rate);
        let again: Vec<f32> = x
            .iter()
            .map(|&s| {
                let mut f = [s];
                c.process(&mut f);
                f[0]
            })
            .collect();
        let mut fresh = Chain::default();
        fresh.insert(0, EffectId(0), e.clone(), rate, true);
        let want: Vec<f32> = x
            .iter()
            .map(|&s| {
                let mut f = [s];
                fresh.process(&mut f);
                f[0]
            })
            .collect();
        assert_eq!(again, want, "{}", e.name());
    }
}

#[test]
fn removing_fades_out_then_leaves_the_chain() {
    let rate = 48000;
    let mut c = Chain::default();
    c.insert(0, EffectId(1), Filter::low_pass(200.0).into(), rate, false);
    c.insert(1, EffectId(2), Distortion::default().into(), rate, false);
    c.remove(0, false, rate);
    assert_eq!(c.slots.len(), 2);
    let x = sine(1000.0, rate, 4800, 0.5);
    let mut y = Vec::new();
    for &s in &x {
        let mut f = [s];
        c.process(&mut f);
        y.push(f[0]);
    }
    c.tidy();
    assert_eq!(c.slots.len(), 1);
    assert_eq!(c.slots[0].id, EffectId(2));
    let biggest_step = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(biggest_step < 0.2, "{biggest_step}");
}

// ---------------------------------------------------------------- in the mixer

fn tone_buffer(rate: u32, frames: usize) -> AudioBuffer {
    AudioBuffer::from_samples(rate, 1, sine(330.0, rate, frames, 0.5)).unwrap()
}

#[test]
fn a_mixer_with_effects_sounds_the_same_in_any_block_size_even_while_they_change() {
    let build = || {
        let mut m = Mixer::new(44100, 2).unwrap();
        let fx = m.add_bus("fx", BusId::MASTER).unwrap();
        m.add_effect(EffectTarget::Bus(fx), Reverb::default()).unwrap();
        m.add_effect(EffectTarget::Bus(fx), Chorus::default()).unwrap();
        m.add_effect(EffectTarget::Bus(BusId::MASTER), Compressor::default()).unwrap();
        let a = m.load(&tone_buffer(44100, 3000)).unwrap();
        let v = m
            .play(a, &PlayOptions { pitch: 1.37, pan: 0.3, looping: Loop::Times(2), bus: fx, ..PlayOptions::default() })
            .unwrap();
        let d = m.add_effect(EffectTarget::Voice(v), Delay { time_secs: 0.03, ..Delay::default() }).unwrap();
        m.add_effect(EffectTarget::Voice(v), Filter::band_pass(800.0, 2.0)).unwrap();
        let w = m.play(a, &PlayOptions { delay_frames: 777, ..PlayOptions::default() }).unwrap();
        m.add_effect(EffectTarget::Voice(w), Distortion::default()).unwrap();
        (m, d, v)
    };
    let changes = |m: &mut Mixer, at: usize, d: EffectId, v: VoiceIdOf| match at {
        3000 => {
            m.set_effect(d, Delay { time_secs: 0.07, feedback: 0.6, ..Delay::default() }).unwrap();
        }
        5000 => {
            m.add_effect(EffectTarget::Voice(v), Filter::high_shelf(2000.0, -6.0)).unwrap();
            m.set_effect_bypassed(d, true);
        }
        7000 => {
            m.remove_effect(d);
        }
        _ => {}
    };
    let total = 12000;
    let marks = [3000usize, 5000, 7000, total];
    let render_in = |chunk: usize| {
        let (mut m, d, v) = build();
        let mut got = Vec::new();
        let mut done = 0;
        for &mark in &marks {
            while done < mark {
                let n = chunk.min(mark - done);
                got.extend(m.render(n).unwrap().into_samples());
                done += n;
            }
            changes(&mut m, mark, d, v);
        }
        got
    };
    let whole = render_in(total);
    assert!(whole.iter().any(|&s| s.abs() > 0.05));
    for chunk in [1usize, 7, 64, 333, 1000, 4999] {
        assert_eq!(render_in(chunk), whole, "blocks of {chunk}");
    }
}
type VoiceIdOf = crate::audio::mixer::VoiceId;

#[test]
fn a_voice_rings_on_through_its_effects_then_ends() {
    let rate = 8000;
    let mut m = Mixer::new(rate, 1).unwrap();
    let click = m.load(&AudioBuffer::from_samples(rate, 1, vec![1.0, 0.0, 0.0, 0.0]).unwrap()).unwrap();
    let v = m.play(click, &PlayOptions::default()).unwrap();
    m.add_effect(
        EffectTarget::Voice(v),
        Delay { time_secs: 0.1, feedback: 0.5, damping_hz: 0.0, ping_pong: false, mix: 1.0 },
    )
    .unwrap();
    let y = m.render(8000).unwrap().into_samples();
    // echoes at 0.1 s, 0.2 s, ... halving each time, until below -120 dB (2^-20), then 10 ms + one delay of quiet
    assert_eq!((y[800], y[1600], y[2400]), (1.0, 0.5, 0.25));
    assert!(m.is_playing(v));
    let mut frames = 8000;
    while m.is_playing(v) {
        m.render(100).unwrap();
        frames += 100;
        assert!(frames < 30 * 8000);
    }
    // the last echo above 1e-6 is 0.5^19 at 20 * 800 frames; it ends after 80 + 800 more frames of quiet
    assert!((16000 + 800..16000 + 800 + 80 + 900).contains(&frames), "ended after {frames}");
    assert!(m.take_events().contains(&MixerEvent::Finished(v)));
    assert!(!m.set_effect_bypassed(EffectId(0), true));
}

#[test]
fn a_tail_that_never_dies_is_faded_out_after_thirty_seconds() {
    let rate = 1000;
    let mut m = Mixer::new(rate, 1).unwrap();
    let s = m.load(&AudioBuffer::from_samples(rate, 1, vec![1.0; 10]).unwrap()).unwrap();
    let v = m.play(s, &PlayOptions::default()).unwrap();
    m.add_effect(
        EffectTarget::Voice(v),
        Delay { time_secs: 0.05, feedback: 0.98, damping_hz: 0.0, ping_pong: false, mix: 1.0 },
    )
    .unwrap();
    let y = m.render(31 * rate as usize).unwrap().into_samples();
    assert!(!m.is_playing(v));
    let end = y.iter().rposition(|&s| s != 0.0).unwrap();
    assert!((30_000..30_000 + 20).contains(&end), "{end}");
    // faded, not cut: the last few samples get smaller
    assert!(y[end - 6..=end].windows(2).all(|w| w[1].abs() <= w[0].abs() + 1e-6) || y[end].abs() < 0.05);
}

#[test]
fn stopping_a_voice_with_a_fade_fades_its_effects_too() {
    let rate = 48000;
    let mut m = Mixer::new(rate, 2).unwrap();
    let s = m.load(&tone_buffer(rate, 48000)).unwrap();
    let v = m.play(s, &PlayOptions::default()).unwrap();
    m.add_effect(EffectTarget::Voice(v), Reverb { mix: 0.5, ..Reverb::default() }).unwrap();
    m.render(10000).unwrap();
    m.stop(v, 480);
    let y = m.render(2000).unwrap().into_samples();
    assert!(y[2 * 600..].iter().all(|&s| s == 0.0));
    // and it fades: the last few milliseconds before the end are much quieter than the first
    let peak = |r: std::ops::Range<usize>| y[2 * r.start..2 * r.end].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak(400..480) < 0.3 * peak(0..80), "{} vs {}", peak(400..480), peak(0..80));
    assert!(!m.is_playing(v));
}

#[test]
fn bus_effects_ring_out_and_inserting_one_fades_it_in() {
    let rate = 48000;
    let mut m = Mixer::new(rate, 2).unwrap();
    let s = m.load(&tone_buffer(rate, 24000)).unwrap();
    m.play(s, &PlayOptions::default()).unwrap();
    let a = m.render(12000).unwrap().into_samples();
    let id =
        m.add_effect(EffectTarget::Bus(BusId::MASTER), Delay { time_secs: 0.2, mix: 0.5, ..Delay::default() }).unwrap();
    let b = m.render(36000).unwrap().into_samples();
    // the delay faded in: no step at the join
    let join = (b[0] - a[a.len() - 2]).abs();
    assert!(join < 0.05, "{join}");
    // the sound ended at 24000 frames; echoes are still coming at the end
    assert!(b[2 * 20000..].iter().any(|&s| s.abs() > 0.01));
    assert_eq!(m.effects(EffectTarget::Bus(BusId::MASTER)), vec![id]);
    assert_eq!(m.effect(id).map(|e| e.name()), Some("delay"));
}

#[test]
fn effect_calls_report_mistakes() {
    let mut m = Mixer::new(48000, 2).unwrap();
    let gone_bus = crate::audio::mixer::BusId::MASTER;
    let fx = m.add_bus("fx", gone_bus).unwrap();
    assert!(m.add_effect(EffectTarget::Bus(m.bus_id(0).unwrap()), Filter::default()).is_ok());
    let id = m.add_effect(EffectTarget::Bus(fx), Filter::default()).unwrap();
    assert!(m.set_effect(id, Delay::default()).unwrap_err().message.contains("filter"));
    assert!(m.set_effect(id, Filter { q: f32::NAN, ..Filter::default() }).is_err());
    assert!(m.set_effect(id, Filter::high_pass(300.0)).unwrap());
    assert_eq!(m.effect(id), Some(Filter::high_pass(300.0).into()));
    for _ in 1..BK_EFFECT_MAX_PER_TARGET {
        m.add_effect(EffectTarget::Bus(fx), Filter::default()).unwrap();
    }
    assert!(m.add_effect(EffectTarget::Bus(fx), Filter::default()).is_err());
    let s = m.load(&tone_buffer(48000, 100)).unwrap();
    let v = m.play(s, &PlayOptions::default()).unwrap();
    m.render(200).unwrap();
    assert!(!m.is_playing(v));
    assert!(m.add_effect(EffectTarget::Voice(v), Filter::default()).is_err());
    assert!(m.effects(EffectTarget::Voice(v)).is_empty());
    // an effect never rendered goes at once
    assert!(m.remove_effect(id));
    assert!(!m.remove_effect(id));
    assert_eq!(m.effect(id), None);
    assert_eq!(m.set_effect(id, Filter::default()), Ok(false));
    // on a playing bus it fades out, and its id is already gone
    let first = m.effects(EffectTarget::Bus(fx))[0];
    m.render(10).unwrap();
    assert!(m.remove_effect(first));
    assert_eq!(m.effect_bypassed(first), None);
    assert_eq!(m.effects(EffectTarget::Bus(fx)).len(), BK_EFFECT_MAX_PER_TARGET - 2);
}

#[test]
fn effects_work_on_a_mono_mixer() {
    let rate = 22050;
    let mut m = Mixer::new(rate, 1).unwrap();
    for e in every_effect() {
        m.add_effect(EffectTarget::Bus(BusId::MASTER), e).unwrap();
    }
    let s = m.load(&tone_buffer(rate, 4000).to_channels(2).unwrap()).unwrap();
    let v = m.play(s, &PlayOptions { pan: -0.5, ..PlayOptions::default() }).unwrap();
    m.add_effect(EffectTarget::Voice(v), Chorus::default()).unwrap();
    let y = m.render(20000).unwrap().into_samples();
    assert!(y.iter().all(|s| s.is_finite()) && y.iter().any(|s| s.abs() > 0.01));
}

/// Clicks through a moving chorus: where each comes back, for a delay of `base` +- `depth` frames moving at `hz`.
fn chorus_peak(c: Chorus, rate: u32, click_at: usize, window: std::ops::Range<usize>) -> (usize, f32) {
    let mut ch = Chain::default();
    ch.insert(0, EffectId(0), c.into(), rate, false);
    let mut y = Vec::new();
    for i in 0..click_at + window.end {
        let mut f = [if i == click_at { 1.0 } else { 0.0 }];
        ch.process(&mut f);
        y.push(f[0]);
    }
    let seg = &y[click_at + window.start..click_at + window.end];
    seg.iter().enumerate().fold((0, 0.0f32), |m, (i, &v)| if v > m.1 { (i + window.start, v) } else { m })
}

#[test]
fn the_longest_chorus_delay_is_reached() {
    // 50 ms + 20 ms at the top of the sine: a click a quarter cycle in comes back after about 70 ms. 81 760 Hz is a rate
    // where 50 ms (plus the line's margin) is exactly a power of two, so a line sized only for the middle delay is too short
    for rate in [48000u32, 81760] {
        let c = Chorus {
            rate_hz: 2.0,
            depth_secs: 0.02,
            delay_secs: 0.05,
            feedback: 0.0,
            voices: 1,
            spread: 0.0,
            mix: 1.0,
        };
        let r = rate as f64;
        let click = (r / 8.0) as usize;
        let (at, _) = chorus_peak(c, rate, click, 1..(0.1 * r) as usize);
        let mut d = 0.07 * r;
        for _ in 0..50 {
            d = 0.05 * r + 0.02 * r * (2.0 * PI * 2.0 * (click as f64 + d) / r).sin();
        }
        assert!((at as f64 - d).abs() <= 1.0, "at {rate} Hz: {at} vs {d}");
    }
}

#[test]
fn chorus_copies_sit_at_different_points_of_the_movement() {
    // two copies, opposite: a quarter cycle in, one is at the longest delay and the other at the shortest
    let c =
        Chorus { rate_hz: 1.0, depth_secs: 0.004, delay_secs: 0.01, feedback: 0.0, voices: 2, spread: 0.0, mix: 1.0 };
    let (_, short) = chorus_peak(c, 48000, 12000, 250..330);
    let (_, long) = chorus_peak(c, 48000, 12000, 630..720);
    assert!(short > 0.3 && long > 0.3, "{short} {long}");
}

#[test]
fn a_bus_runs_its_effects() {
    let rate = 48000;
    let level = |with_filter: bool| {
        let mut m = Mixer::new(rate, 2).unwrap();
        let bus = m.add_bus("b", BusId::MASTER).unwrap();
        if with_filter {
            m.add_effect(EffectTarget::Bus(bus), Filter::low_pass(200.0)).unwrap();
        }
        let s = m.load(&AudioBuffer::from_samples(rate, 1, sine(5000.0, rate, 9600, 0.5)).unwrap()).unwrap();
        m.play(s, &PlayOptions { bus, ..PlayOptions::default() }).unwrap();
        m.render(9600).unwrap().into_samples()[4800..].iter().fold(0.0f32, |a, v| a.max(v.abs()))
    };
    assert!(level(true) < level(false) * 0.01, "{} vs {}", level(true), level(false));
}

#[test]
fn inserting_and_removing_on_a_playing_bus_does_not_click() {
    let rate = 48000;
    let mut m = Mixer::new(rate, 1).unwrap();
    let s = m.load(&AudioBuffer::from_samples(rate, 1, sine(110.0, rate, 48000, 0.5)).unwrap()).unwrap();
    m.play(s, &PlayOptions::default()).unwrap();
    let mut y = m.render(4000).unwrap().into_samples();
    let id = m.add_effect(EffectTarget::Bus(BusId::MASTER), Filter::high_pass(8000.0)).unwrap();
    y.extend(m.render(4000).unwrap().into_samples());
    assert!(m.remove_effect(id));
    y.extend(m.render(4000).unwrap().into_samples());
    let biggest_step = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    // a 110 Hz sine at 0.35 (0.5, panned centre) moves at most 0.005 a frame; a cut to silence would be ~0.35
    assert!(biggest_step < 0.02, "{biggest_step}");
}

#[test]
fn a_voice_tail_is_silence_even_when_the_sound_ends_between_frames() {
    // pitch 1.37 ends between two frames of a sound that ends loud: the tail must not hold that last value
    let rate = 8000;
    let mut m = Mixer::new(rate, 1).unwrap();
    let s = m.load(&AudioBuffer::from_samples(rate, 1, vec![0.5; 100]).unwrap()).unwrap();
    let v = m.play(s, &PlayOptions { pitch: 1.37, ..PlayOptions::default() }).unwrap();
    m.add_effect(EffectTarget::Voice(v), Filter::low_pass(1000.0)).unwrap();
    m.render(400).unwrap();
    assert!(!m.is_playing(v));
}
