//! Signals (`num::signal`, 0.40): beside SciPy's numbers, beside the definitions, and with the same bits everywhere.

use brightkiln::num::random::Generator;
use brightkiln::num::signal::{
    istft, power_spectrum, smooth, smooth_derivative, spectrogram, stft, Band, Filter, Kalman, Peaks, Pieces, Window,
};
use brightkiln::num::Array;
use proptest::prelude::*;

#[path = "support/signal_checks.rs"]
mod checks;

const X: [f64; 16] = [0.5, 2.0, -1.0, 3.25, 0.0, -2.5, 4.0, 1.0, 1.5, -0.75, 2.25, 3.0, -4.0, 0.125, 1.0, 2.0];

#[track_caller]
fn near(a: &[f64], b: &[f64]) {
    let most = b.iter().fold(0.0f64, |m, b| m.max(b.abs()));
    let good = a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-12 * most);
    assert!(good, "{a:?} is not {b:?}");
}

// The numbers in the next four tests are SciPy 1.18's.

#[test]
fn filters_beside_scipy() {
    let x = Array::from(X.to_vec());
    let f = Filter::butterworth(3, Band::Low(20.0), 100.0).unwrap();
    near(
        &f.apply(&x).unwrap().to_vec(),
        &[
            0.049265580461963526,
            0.37329715275449565,
            0.8351552065851997,
            0.9924923776701041,
            1.1038124273439665,
            0.8813815199704556,
            0.0744371329771128,
            0.2752757939733436,
            1.5565593219526108,
            1.8458019399915784,
            0.966353769568009,
            0.7536936409363628,
            1.2152233268771613,
            0.3763990056594943,
            -1.0041619338775227,
            -0.5345091261347696,
        ],
    );
    near(
        &f.apply_both(&x).unwrap().to_vec(),
        &[
            0.49862733194592324,
            0.9880743391375747,
            1.1233896320260952,
            0.7581989352664071,
            0.3023517259011751,
            0.42909451484953226,
            1.0638196985699637,
            1.4231276658454783,
            1.3196111718205994,
            1.262316542979388,
            1.1727928693421128,
            0.45896799106301833,
            -0.561079309779623,
            -0.7633989968843367,
            0.27135666423062943,
            1.999717396941008,
        ],
    );
    let f = Filter::butterworth(2, Band::Pass(10.0, 30.0), 100.0).unwrap();
    near(
        &f.apply(&x).unwrap().to_vec(),
        &[
            0.10328604191307394,
            0.5066261870084078,
            -0.01636302093666442,
            -0.4426256131734311,
            0.2526725183525993,
            -1.056629385079527,
            -0.6131750300633438,
            2.147721238681118,
            0.6110825571849936,
            -1.786932805463076,
            -0.5668361165463383,
            1.4486428207345803,
            -0.43513941594151206,
            -2.44342108510937,
            0.9047894837376876,
            2.8508858867443156,
        ],
    );
    near(
        &f.apply_both(&x).unwrap().to_vec(),
        &[
            0.006898370111605476,
            -0.11402503416983989,
            0.6560246976691739,
            0.9190177010847617,
            -1.0744776709912134,
            -1.7811948990009914,
            0.7807583956155337,
            1.5330367449250895,
            -0.7376890095043716,
            -0.6287743900965372,
            1.9905944393492323,
            1.1768033361979175,
            -2.1644087471834705,
            -1.9324248721414365,
            0.2890173870572401,
            0.0011823123460736884,
        ],
    );
    let f = Filter::chebyshev(4, 1.0, Band::High(20.0), 100.0).unwrap();
    near(
        &f.apply(&x).unwrap().to_vec(),
        &[
            0.05516072140505701,
            0.008328499450605265,
            -0.7050299993555216,
            1.7809720431170906,
            -2.099321613435308,
            0.9007355246753396,
            1.6680016168273013,
            -3.417260117172329,
            1.8649915973393338,
            0.46747844594399396,
            0.38362831362035243,
            -1.690149082816337,
            -0.7677697848040435,
            3.7827623205830796,
            -2.277944049297331,
            -0.9871479014749144,
        ],
    );
    near(
        &f.apply_both(&x).unwrap().to_vec(),
        &[
            -0.047915344083189274,
            1.2759179040177617,
            -1.9571346224886392,
            2.1663191149185423,
            -0.4489545683281102,
            -2.624589809592295,
            2.8596805194195865,
            -0.27742137158854774,
            0.027336352176377532,
            -1.961678060182488,
            0.9086441389380678,
            2.43531404145507,
            -2.9610508088893024,
            0.7302793648391983,
            0.5159750785866606,
            0.04771641038571808,
        ],
    );
    let f = Filter::chebyshev_stop(3, 40.0, Band::Stop(10.0, 30.0), 100.0).unwrap();
    near(
        &f.apply(&x).unwrap().to_vec(),
        &[
            0.02955665887960036,
            0.08256462301643101,
            -0.09977867227175306,
            0.5936006130716577,
            -0.6010969949065206,
            1.2006770252194534,
            -0.48580631062312063,
            0.776029742808684,
            0.8103364973943199,
            -0.3660473918026682,
            2.1188370102457275,
            -0.6716625553484448,
            1.8477670546567329,
            0.5208105781304148,
            0.44452751162371995,
            1.9491345294160638,
        ],
    );
    near(
        &f.apply_both(&x).unwrap().to_vec(),
        &[
            0.4250083180002119,
            0.6628394839261058,
            0.19686133614824655,
            0.6154707624195437,
            0.7639042279541248,
            -0.06023004405284249,
            1.5927559067481267,
            -0.309956071860524,
            1.6251895213921388,
            0.5709475625255719,
            0.8725340231137209,
            1.9034656743990515,
            0.47959210336075864,
            2.4749021607072286,
            1.2760568028674302,
            2.0397566247028602,
        ],
    );
    let f = Filter::weights(5, Band::Low(20.0), 100.0, Window::Hamming).unwrap();
    near(
        f.coefficients().unwrap().0,
        &[0.010087266526214677, 0.22034079125542463, 0.5391438844367215, 0.22034079125542463, 0.010087266526214677],
    );
    near(
        &f.apply_both(&x).unwrap().to_vec(),
        &[
            0.5,
            0.7970595583896964,
            0.8974750983097849,
            1.0091883820661611,
            0.3733474844207874,
            0.25310955378639616,
            1.2892459044763565,
            1.5366779907213135,
            1.0157132841439602,
            0.8541168743239839,
            1.274477679941643,
            0.7146527354733061,
            -0.5964040251885278,
            -0.3568198269685453,
            0.8744835509855414,
            2.0000000000000004,
        ],
    );
}

#[test]
fn windows_beside_scipy() {
    near(
        &Window::Blackman.values(7).unwrap(),
        &[
            -1.3877787807814457e-17,
            0.1299999999999999,
            0.6299999999999999,
            0.9999999999999999,
            0.6300000000000002,
            0.1300000000000002,
            -1.3877787807814457e-17,
        ],
    );
    near(
        &Window::BlackmanHarris.values(7).unwrap(),
        &[
            6.0000000000001025e-05,
            0.05564499999999996,
            0.5205749999999999,
            1.0,
            0.5205750000000002,
            0.05564500000000015,
            6.0000000000001025e-05,
        ],
    );
    near(
        &Window::FlatTop.values(7).unwrap(),
        &[
            -0.0004210510000000013,
            -0.05126315599999999,
            0.19821052999999986,
            1.000000003,
            0.1982105300000003,
            -0.05126315600000008,
            -0.0004210510000000013,
        ],
    );
    near(
        &Window::Kaiser(8.6).values(7).unwrap(),
        &[
            0.0013325139979024198,
            0.13040194654166437,
            0.6304119273359405,
            1.0,
            0.6304119273359405,
            0.13040194654166437,
            0.0013325139979024198,
        ],
    );
    near(
        &Window::Gauss(1.5).values(7).unwrap(),
        &[
            0.1353352832366127,
            0.41111229050718745,
            0.8007374029168081,
            1.0,
            0.8007374029168081,
            0.41111229050718745,
            0.1353352832366127,
        ],
    );
    near(&Window::Tukey(0.5).values(7).unwrap(), &[0.0, 0.75, 1.0, 1.0, 1.0, 0.7499999999999999, 0.0]);
    near(
        &Window::Hamming.values(7).unwrap(),
        &[
            0.08000000000000007,
            0.30999999999999994,
            0.77,
            1.0,
            0.7700000000000002,
            0.31000000000000033,
            0.08000000000000007,
        ],
    );
}

#[test]
fn spectra_beside_scipy() {
    let s = spectrogram(&Array::from(X.to_vec()), 100.0, &Pieces::new(8).step(3)).unwrap();
    near(&s.times.to_vec(), &[0.04, 0.07, 0.1]);
    near(
        &s.power.to_vec(),
        &[
            0.0036435335480581085,
            1.9277709556186345e-06,
            0.0007592329575649748,
            0.026293323905909632,
            0.02511397830948273,
            0.021721357004080587,
            0.16614495390597894,
            0.08639271434219675,
            0.15554676410363294,
            0.24608975905937353,
            0.05986670271984718,
            0.1683347330606972,
            0.0005893871779128344,
            0.10637249724951085,
            0.0039258742535799,
        ],
    );
}

#[test]
fn peaks_and_smoothing_beside_scipy() {
    let x = Array::from(X.to_vec());
    near(
        &smooth(&x, 5, 2).unwrap().to_vec(),
        &[
            0.5785714285714273,
            1.085714285714285,
            1.2714285714285707,
            1.2785714285714285,
            -4.996003610813204e-16,
            -0.20714285714285796,
            1.2999999999999996,
            2.6499999999999995,
            0.27857142857142764,
            0.5785714285714276,
            2.0785714285714283,
            0.9107142857142857,
            -1.1500000000000006,
            -1.3964285714285716,
            -0.18571428571428328,
            2.846428571428575,
        ],
    );
    near(
        &smooth_derivative(&x, 7, 3, 1, 0.5).unwrap().to_vec(),
        &[
            6.1706349206348925,
            0.9325396825396695,
            -1.9722222222222232,
            -2.5436507936507935,
            0.1865079365079354,
            0.2083333333333337,
            3.107142857142858,
            -0.6130952380952385,
            -2.696428571428572,
            2.805555555555556,
            -1.0456349206349196,
            -2.3244047619047628,
            -2.4682539682539693,
            -0.7093253968253928,
            3.3412698412698516,
            9.683531746031758,
        ],
    );
    let p = Peaks::new().find(&x).unwrap();
    near(
        &p.iter().flat_map(|p| [p.index as f64, p.prominence, p.width, p.left, p.right]).collect::<Vec<_>>(),
        &[
            1.0,
            1.5,
            0.75,
            0.5,
            1.25,
            3.0,
            4.25,
            1.1538461538461537,
            2.5,
            3.6538461538461537,
            6.0,
            6.5,
            2.833333333333334,
            5.5,
            8.333333333333334,
            8.0,
            0.5,
            0.6111111111111107,
            7.5,
            8.11111111111111,
            11.0,
            3.75,
            1.6428571428571423,
            9.625,
            11.267857142857142,
        ],
    );
}

#[test]
fn the_edges_of_filters_are_where_they_are_asked_for() {
    for band in [Band::Low(7.0), Band::High(7.0), Band::Pass(7.0, 21.0), Band::Stop(7.0, 21.0)] {
        for order in 1..=12 {
            let ask = |f: Filter, least: f64| {
                for r in f
                    .response(&[7.0, 21.0], 50.0)
                    .unwrap()
                    .iter()
                    .take(if matches!(band, Band::Low(_) | Band::High(_)) { 1 } else { 2 })
                {
                    assert!((r.abs() - least).abs() < 1e-9, "{band:?} {order}: {} is not {least}", r.abs());
                }
            };
            ask(Filter::butterworth(order, band, 50.0).unwrap(), 0.5f64.sqrt());
            ask(Filter::chebyshev(order, 1.0, band, 50.0).unwrap(), 10f64.powf(-0.05));
            ask(Filter::chebyshev_stop(order, 40.0, band, 50.0).unwrap(), 0.01);
        }
    }
    let f = Filter::notch(10.0, 5.0, 100.0).unwrap();
    let r = f.response(&[0.0, 10.0, 50.0], 100.0).unwrap();
    near(&[r[0].abs(), 1.0 + r[1].abs(), r[2].abs()], &[1.0; 3]);
}

#[test]
fn a_filter_on_a_stream_is_that_on_the_whole() {
    let x = Array::from(X.to_vec());
    for f in [
        Filter::butterworth(5, Band::High(20.0), 100.0).unwrap(),
        Filter::ratio(&[1.0, 0.5], &[2.0, 0.1, 0.7]).unwrap(),
        Filter::ratio(&[3.0], &[1.5]).unwrap(),
        Filter::from_sections(&[[1.0, 2.0, 1.0, 2.0, 0.1, 0.3]]).unwrap(),
    ] {
        checks::used(&f, &X);
        let mut run = f.run();
        let first: Vec<f64> = X[..7].iter().map(|x| run.push(*x)).collect();
        let mut on = run.clone();
        let all = f.apply(&x).unwrap().to_vec();
        assert_eq!(first, all[..7]);
        assert_eq!(X[7..].iter().map(|x| on.push(*x)).collect::<Vec<_>>(), all[7..]);
        run.clear();
        assert_eq!(run.push(X[0]), all[0]);
    }
    // what never comes to rest begins at rest
    let sum = Filter::ratio(&[1.0], &[1.0, -1.0]).unwrap();
    let mut run = sum.run();
    run.settle(1.0);
    assert_eq!((run.push(2.0), run.push(3.0), sum.is_stable()), (2.0, 5.0, false));
    assert!(sum.apply_both(&x).is_err());
}

#[test]
fn many_weights_are_as_few() {
    let mut g = Generator::new(3);
    let x: Vec<f64> = (0..500).map(|_| g.normal()).collect();
    let f = Filter::weights(201, Band::Pass(5.0, 9.0), 50.0, Window::hiding(60.0)).unwrap();
    checks::used(&f, &x);
    assert!(f.is_stable());
    let r = f.response(&[7.0, 2.0, 15.0], 50.0).unwrap();
    assert!((r[0].abs() - 1.0).abs() < 1e-12 && r[1].abs() < 1e-3 && r[2].abs() < 1e-3);
}

#[test]
fn each_last_line_is_a_signal() {
    let x = Array::from_fn(&[3, 40], |at| (at[1] as f64 * (at[0] + 1) as f64 * 0.3).sin()).unwrap();
    let f = Filter::butterworth(2, Band::Low(3.0), 20.0).unwrap();
    let (a, b, c) = (f.apply(&x).unwrap(), f.apply_both(&x).unwrap(), smooth(&x, 7, 2).unwrap());
    for i in 0..3 {
        let line = Array::from((0..40).map(|k| x.get(&[i, k]).unwrap()).collect::<Vec<_>>());
        let of = |a: &Array<f64>| (0..40).map(|k| a.get(&[i, k]).unwrap()).collect::<Vec<_>>();
        assert_eq!(of(&a), f.apply(&line).unwrap().to_vec());
        assert_eq!(of(&b), f.apply_both(&line).unwrap().to_vec());
        assert_eq!(of(&c), smooth(&line, 7, 2).unwrap().to_vec());
    }
    let none = Array::<f64>::new(&[0], Vec::new()).unwrap();
    assert!(f.apply(&none).unwrap().is_empty() && f.apply_both(&none).unwrap().is_empty());
    assert!(smooth(&none, 5, 2).unwrap().is_empty() && Peaks::new().find(&none).unwrap().is_empty());
    // whole numbers too
    assert_eq!(f.apply(&Array::from(vec![1i32, 2])).unwrap(), f.apply(&Array::from(vec![1.0, 2.0])).unwrap());
}

#[test]
fn what_is_wrong_is_an_error() {
    let x = Array::from(X.to_vec());
    let bad = [Band::Low(0.0), Band::Low(50.0), Band::High(f64::NAN), Band::Pass(3.0, 3.0), Band::Stop(4.0, 3.0)];
    for band in bad {
        assert!(
            Filter::butterworth(2, band, 100.0).is_err() && Filter::weights(11, band, 100.0, Window::Hann).is_err()
        );
    }
    let low = Band::Low(5.0);
    for rate in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(Filter::butterworth(2, low, rate).is_err() && spectrogram(&x, rate, &Pieces::new(4)).is_err());
    }
    assert!(Filter::butterworth(0, low, 100.0).is_err() && Filter::butterworth(51, low, 100.0).is_err());
    assert!(Filter::chebyshev(2, 0.0, low, 100.0).is_err() && Filter::chebyshev_stop(2, -3.0, low, 100.0).is_err());
    assert!(Filter::weights(10, Band::High(5.0), 100.0, Window::Hann).is_err());
    assert!(
        Filter::weights(0, low, 100.0, Window::Hann).is_err()
            && Filter::weights(1 << 40, low, 100.0, Window::Hann).is_err()
    );
    assert!(
        Filter::ratio(&[], &[1.0]).is_err()
            && Filter::ratio(&[1.0], &[0.0]).is_err()
            && Filter::ratio(&[1.0], &[]).is_err()
    );
    assert!(Filter::from_sections(&[]).is_err() && Filter::from_sections(&[[1.0, 0.0, 0.0, 0.0, 0.0, 0.0]]).is_err());
    assert!(Filter::notch(5.0, 0.0, 100.0).is_err() && Filter::notch(50.0, 3.0, 100.0).is_err());
    for w in [Window::Kaiser(-1.0), Window::Gauss(0.0), Window::Tukey(1.1), Window::Kaiser(f64::NAN)] {
        assert!(w.values(5).is_err(), "{w:?}");
    }
    assert!(Window::Hann.values(usize::MAX).is_err() && Window::Hann.periodic(usize::MAX).is_err());
    for p in [Pieces::new(0), Pieces::new(4).step(0)] {
        assert!(stft(&x, &p).is_err() && spectrogram(&x, 1.0, &p).is_err());
    }
    assert!(stft(&x, &Pieces::new(usize::MAX)).is_err());
    let far = Pieces::new(4).step(usize::MAX);
    assert!(istft(&stft(&x, &far).unwrap(), &far, 16).is_err());
    assert!(istft(&stft(&x, &far).unwrap(), &far, usize::MAX).is_err());
    assert!(istft(&stft(&x, &Pieces::new(4)).unwrap(), &Pieces::new(4), 90).is_err());
    assert!(istft(&stft(&x, &Pieces::new(1)).unwrap(), &Pieces::new(1), usize::MAX).is_err());
    assert!(smooth(&x, 4, 2).is_err() && smooth(&x, 5, 5).is_err() && smooth(&x, 17, 2).is_err());
    assert!(smooth(&x, usize::MAX, 2).is_err() && smooth_derivative(&x, 5, 2, 1, 0.0).is_err());
    assert!(
        Peaks::new().find(&Array::from(vec![1.0, f64::NAN])).is_err()
            && Peaks::new().height(f64::NAN).find(&x).is_err()
    );
    assert!(Kalman::motion(0, 1.0, 1.0, 1.0).is_err() && Kalman::motion(1, 1.0, 1.0, 0.0).is_err());
    let one = Array::new(&[1, 1], vec![1.0]).unwrap();
    let thin = Array::<f64>::new(&[1 << 40, 0], Vec::new()).unwrap();
    assert!(Kalman::new(&thin, &one, &one, &one).is_err() && Kalman::new(&one, &thin, &one, &one).is_err());
    assert!(Kalman::new(&one, &one, &one, &Array::new(&[1, 1], vec![-1.0]).unwrap()).is_err());
    let mut k = Kalman::new(&one, &one, &one, &one).unwrap();
    let before = k.clone();
    assert!(
        k.update(&[1.0, 2.0]).is_err() && k.update(&[f64::INFINITY]).is_err() && k.start(&[1.0, 2.0], &one).is_err()
    );
    assert!(k.update(&[f64::NAN]).is_ok() && k == before);
}

#[test]
fn a_level_is_followed_as_a_mean() {
    // something that does not change: the best guess is the mean, and its variance that of one measurement through their number
    let m = |x: f64| Array::new(&[1, 1], vec![x]).unwrap();
    let mut k = Kalman::new(&m(1.0), &m(1.0), &m(0.0), &m(4.0)).unwrap();
    k.start(&[0.0], &m(1e12)).unwrap();
    for (i, x) in X.iter().enumerate() {
        if i > 0 {
            k.predict();
        }
        k.update(&[*x]).unwrap();
    }
    assert!((k.state()[0] - X.iter().sum::<f64>() / 16.0).abs() < 1e-9 && (k.spread()[0] - 0.25).abs() < 1e-9);
    // and from all measurements it is the same at each
    k.start(&[0.0], &m(1e12)).unwrap();
    let t = k.smooth(&Array::from(X.to_vec())).unwrap();
    assert!(t.states.iter().all(|s| (s - X.iter().sum::<f64>() / 16.0).abs() < 1e-9));
}

#[test]
fn smoothing_back_is_better_than_following() {
    let mut g = Generator::new(5);
    let (mut at, mut speed) = (0.0, 1.0);
    let (mut truth, mut seen) = (Vec::new(), Vec::new());
    for _ in 0..2000 {
        speed += 0.1 * g.normal();
        at += speed;
        truth.push(at);
        seen.push(at + 2.0 * g.normal());
    }
    let k = Kalman::motion(1, 1.0, 0.1, 2.0).unwrap();
    let seen = Array::from(seen);
    let off = |x: Vec<f64>| (x.iter().zip(&truth).map(|(a, b)| (a - b) * (a - b)).sum::<f64>() / 2000.0).sqrt();
    let places = |t: &Array<f64>| t.iter().step_by(2).collect::<Vec<_>>();
    let (a, b) = (k.follow(&seen).unwrap(), k.smooth(&seen).unwrap());
    let (raw, live, back) = (off(seen.to_vec()), off(places(&a.states)), off(places(&b.states)));
    assert!(back < 0.75 * live && live < 0.65 * raw, "{raw} {live} {back}");
    // the right noise is the likeliest
    let other = |noise: f64| Kalman::motion(1, 1.0, 0.1, noise).unwrap().follow(&seen).unwrap().likelihood;
    assert!(a.likelihood > other(1.5) && a.likelihood > other(2.7));
}

fn signal() -> impl Strategy<Value = Vec<f64>> {
    let of = |x: BoxedStrategy<f64>| prop::collection::vec(x, 0..60);
    prop_oneof![of((-3i32..4).prop_map(f64::from).boxed()), of((-10.0..10.0).boxed()), of((-1e3..1e3).boxed())]
}

fn band() -> impl Strategy<Value = Band> {
    (0..4, 0.0..0.5, 0.0..0.5).prop_map(|(k, a, b): (i32, f64, f64)| match k {
        0 => Band::Low(a),
        1 => Band::High(a),
        2 => Band::Pass(a.min(b), a.max(b)),
        _ => Band::Stop(a.min(b), a.max(b)),
    })
}

proptest! {
    #[test]
    fn any_window(which in 0usize..10, x in prop_oneof![0.0..1.0, 0.0..120.0], n in 0usize..80) {
        checks::windows(checks::window(which, x), n);
    }

    #[test]
    fn any_filter(kind in 0usize..3, order in 1usize..14, db in 0.1..80.0, band in band(), x in signal()) {
        checks::designed(kind, order, db, band, 1.0, &x);
    }

    #[test]
    fn any_coefficients(b in prop::collection::vec(-2.0..2.0, 1..50), a in prop::collection::vec(-0.4..0.4, 0..4), x in signal()) {
        let a: Vec<f64> = std::iter::once(1.0).chain(a).collect();
        checks::used(&Filter::ratio(&b, &a).unwrap(), &x);
    }

    #[test]
    fn any_pieces(x in signal(), length in 1usize..40, step in 1usize..40, which in 0usize..6) {
        checks::pieces(&x, &Pieces::new(length).step(step).window(checks::window(which, 0.0)));
    }

    #[test]
    fn any_peaks(x in signal(), height in -3.0..3.0, prominence in 0.0..4.0, width in 0.0..3.0, distance in 0usize..9) {
        checks::peaks(&x, height, prominence, width, distance);
    }

    #[test]
    fn any_smoothing(x in signal(), window in 1usize..60, degree in 0usize..12, derivative in 0usize..5, spacing in 0.1..3.0) {
        checks::smoothed(&x, window, degree, derivative, spacing);
    }

    #[test]
    fn any_motion(x in signal(), time in 0.01..10.0, drift in 0.0..10.0, noise in 0.01..10.0) {
        checks::followed(&x, time, drift, noise);
    }
}

#[test]
fn the_same_bits_on_every_system() {
    let mut g = Generator::new(11);
    let x = Array::from((0..400).map(|i| f64::from(i % 50) * 0.1 + g.normal()).collect::<Vec<_>>());
    let mut sum = 0u64;
    let mut add =
        |a: &[f64]| a.iter().for_each(|x| sum = (sum ^ x.to_bits()).wrapping_mul(0x0100_0000_01b3).rotate_left(23));
    for band in [Band::Low(7.0), Band::High(7.0), Band::Pass(7.0, 21.0), Band::Stop(7.0, 21.0)] {
        add(&Filter::butterworth(5, band, 100.0).unwrap().apply(&x).unwrap().to_vec());
        add(&Filter::chebyshev(4, 0.5, band, 100.0).unwrap().apply_both(&x).unwrap().to_vec());
        add(&Filter::chebyshev_stop(6, 50.0, band, 100.0).unwrap().apply(&x).unwrap().to_vec());
        add(&Filter::weights(51, band, 100.0, Window::hiding(70.0)).unwrap().apply(&x).unwrap().to_vec());
    }
    for w in 0..9 {
        add(&checks::window(w, 0.7).values(33).unwrap());
    }
    add(&power_spectrum(&x, 100.0, &Pieces::new(60)).unwrap().power.to_vec());
    let p = Pieces::new(64).step(20);
    let s = stft(&x, &p).unwrap();
    add(&s.iter().flat_map(|c| [c.re, c.im]).collect::<Vec<_>>());
    add(&istft(&s, &p, 400).unwrap().to_vec());
    add(&smooth_derivative(&x, 21, 4, 1, 0.1).unwrap().to_vec());
    add(&smooth(&x, 101, 3).unwrap().to_vec());
    Peaks::new().prominence(1.0).find(&x).unwrap().iter().for_each(|p| add(&[p.index as f64, p.prominence, p.width]));
    let t = Kalman::motion(2, 0.1, 0.5, 1.0).unwrap().smooth(&x.reshape(&[200, 2]).unwrap()).unwrap();
    add(&t.states.to_vec());
    add(&t.spreads.to_vec());
    add(&[t.likelihood]);
    assert_eq!(sum, 0x2293_8284_88f7_12b5, "{sum:#x}");
}
