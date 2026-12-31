//! firing_lab: the log of a kiln, twelve hours of three thermometers, worked through from numbers to charts, with no window.
//!
//! ```text
//! cargo run --release --example firing_lab -- OUT_FOLDER
//! ```
//!
//! The log is made up here, with the noise and faults that a real one has, and saved as `readings.npy`, which NumPy reads too. Then only
//! the readings are used: does one thermometer read too high (a paired t test)? Does the temperature swing, and how often (a Fourier
//! transform)? How fast did the kiln cool, and when may it be opened (a regression and a root)? How much heat did the pots get (an
//! integral)? And how even is the temperature on a shelf (140 linear equations)? The answers are in `summary.txt`, and in five charts.
//! `firing_lab.py` (Python) and `firing_lab.c` (C) do the same work and write the same files, byte for byte
//! (`python/tests/test_firing_lab.py` checks it).

use brightkiln::num::chart::{Axis, Chart, Scale, Series};
use brightkiln::num::interpolate::Spline;
use brightkiln::num::random::Generator;
use brightkiln::num::stats::{self, Bins, Distribution, Side};
use brightkiln::num::{fft, integrate, linalg, math, npy, optimize, Array, NumError, Slice};
use std::path::Path;

const MINUTES: usize = 720; // one reading a minute
const FIRED: usize = 480; // the heating ends here
const ROOM: f64 = 20.0;

type Lines = Vec<String>;

/// The numbers from `from` up to but not including `to`.
fn count(from: usize, to: usize) -> Result<Array<f64>, NumError> {
    Array::arange(from as f64, to as f64, 1.0)
}

/// A chart with its title and what its axes show.
fn chart(title: &str, x: &str, y: &str, w: u32, h: u32) -> Result<Chart, NumError> {
    let mut c = Chart::new();
    c.set_title(title).set_label(Axis::X, x).set_label(Axis::Y, y).set_size(w, h)?;
    Ok(c)
}

/// The temperature that the kiln was set to, as a curve: up slowly while the pots dry, then faster, then held.
fn program() -> Result<Spline, NumError> {
    let minutes = Array::from(vec![0.0, 120.0, 240.0, 380.0, 420.0, FIRED as f64]);
    Spline::monotone(&minutes, &Array::from(vec![ROOM, 120.0, 600.0, 1000.0, 1040.0, 1040.0]))
}

/// What the three thermometers said: rows of readings, one a minute.
fn measure(plan: &Spline) -> Result<Array<f64>, NumError> {
    let (hot, late) = (count(0, FIRED)?, count(FIRED, MINUTES)?);
    // the controller switches on and off every 16 minutes
    let heating = plan.array(&hot)?.add(hot.div(8.0)?.map(math::sin_pi)?.mul(6.0)?)?;
    let cooling = late.sub(FIRED as f64)?.div(-130.0)?.exp()?.mul(1020.0)?.add(ROOM)?;
    let truth = Array::concat(&[&heating, &cooling], 0)?;
    let noise = Generator::new(1040).array(&[3, MINUTES], &Distribution::normal(0.0, 2.0)?)?;
    truth.add(noise)?.add(Array::new(&[3, 1], vec![0.0, 0.0, 3.5])?) // and the third reads too high
}

/// Is one of them off? Takes its fault out.
fn thermometers(readings: &Array<f64>, lines: &mut Lines) -> Result<Array<f64>, NumError> {
    let others = readings.slice(&[(..2).into()])?.mean_axis(0)?;
    let third = readings.slice(&[Slice::At(2)])?;
    let more = third.sub(&others)?;
    let test = stats::t_test_pairs(&third, &others, Side::Both)?;
    let (low, high) = stats::mean_interval(&more, 0.95)?;
    let p = if test.p < 0.001 { "< 0.001" } else { "not small" };
    lines.push(format!("thermometer 3 reads {low:.2} to {high:.2} degrees above the others (p {p})"));
    let mut fixed = readings.clone();
    fixed.assign(&[Slice::At(2)], third.sub(more.mean()?)?)?;
    Ok(fixed)
}

/// How the temperature swings about the program, by the strength of each period.
fn swing(mean: &Array<f64>, plan: &Spline, lines: &mut Lines) -> Result<Chart, NumError> {
    let n = FIRED as f64;
    let off = mean.slice(&[(..FIRED as isize).into()])?.sub(plan.array(&count(0, FIRED)?)?)?;
    let strength = fft::rfft(&off, None, 0)?.magnitude()?.mul(2.0 / n)?.to_vec();
    let best = 1 + Array::from(&strength[1..]).argmax()?;
    lines.push(format!("it swings every {:.1} minutes, {:.1} degrees up and down", n / best as f64, strength[best]));
    let mut c = chart("What swings", "swings an hour", "degrees", 640, 400)?;
    c.set_scale(Axis::Y, Scale::Log);
    c.add(Series::line(&fft::rfftfreq(FIRED, 1.0 / 60.0)?.to_vec()[1..121], &strength[1..121]))?;
    Ok(c)
}

/// Cooling is a straight line in the logarithm. Where does it reach 60 degrees?
fn cooling(mean: &Array<f64>, lines: &mut Lines) -> Result<Chart, NumError> {
    let t = count(FIRED, MINUTES)?;
    let above = mean.slice(&[(FIRED as isize..).into()])?.sub(ROOM)?;
    let fit = stats::linear_fit(&t, &above.ln()?)?;
    let open = optimize::root(|x| math::exp(fit.intercept + fit.slope * x) - 40.0, FIRED as f64, 5000.0)?.x;
    let half = -math::ln(2.0) / fit.slope;
    lines.push(format!("it cools by half every {half:.1} minutes (r squared {:.5})", fit.r * fit.r));
    lines.push(format!("it can be opened after {:.1} hours, at 60 degrees", open / 60.0));
    let mut c = chart("Cooling", "minutes", "degrees above the room", 640, 400)?;
    c.set_scale(Axis::Y, Scale::Log);
    let tenth = [Slice::Range { from: None, to: None, step: 10 }];
    c.add(Series::scatter(&t.slice(&tenth)?.to_vec(), &above.slice(&tenth)?.to_vec()).label("measured"))?;
    let ends = Array::from(vec![FIRED as f64, open]);
    let line = ends.mul(fit.slope)?.add(fit.intercept)?.exp()?;
    c.add(Series::line(&ends.to_vec(), &line.to_vec()).label("fit").dashed())?;
    Ok(c)
}

/// How much a minute at a temperature does to clay, against one at 1040 degrees.
fn work(celsius: f64) -> f64 {
    math::exp(30000.0 * (1.0 / 1313.15 - 1.0 / (celsius + 273.15)))
}

/// The heat work of the firing: planned, and as it was.
fn heat(mean: &Array<f64>, plan: &Spline, lines: &mut Lines) -> Result<(), NumError> {
    let planned = integrate::quad_within(|t| work(plan.at(t)), 0.0, FIRED as f64, 1e-9)?.value;
    let had = integrate::trapezoid(&mean.map(work)?, &count(0, MINUTES)?, 0)?.item().unwrap_or(f64::NAN);
    lines.push(format!("heat work: {had:.1} minutes at 1040 degrees, {planned:.1} planned"));
    Ok(())
}

/// The temperature on a shelf between its edges, where each place has the mean of its four neighbours.
fn shelf(lines: &mut Lines) -> Result<Chart, NumError> {
    let (rows, cols) = (10, 14);
    let (mut a, mut b) = (Array::eye(rows * cols)?, vec![0.0; rows * cols]);
    for r in 0..rows {
        for c in 0..cols {
            let here = r * cols + c;
            let mut near = |inside: bool, there: usize, edge: f64| {
                if inside {
                    return a.set(&[here, there], -0.25);
                }
                b[here] += 0.25 * edge;
                Ok(())
            };
            // the back, the door, and the heating at both sides
            near(r > 0, here.wrapping_sub(cols), 1042.0)?;
            near(r + 1 < rows, here + cols, 1030.0)?;
            near(c > 0, here.wrapping_sub(1), 1048.0)?;
            near(c + 1 < cols, here + 1, 1048.0)?;
        }
    }
    let t = linalg::solve(&a, &Array::from(b))?.reshape(&[rows as isize, cols as isize])?;
    lines.push(format!("on the shelf it is {:.1} to {:.1} degrees", t.min()?, t.max()?));
    let mut c = chart("The shelf from above", "heating at both sides, the door in front", "", 640, 420)?;
    c.set_label(Axis::Color, "degrees").add(Series::heat_map(&t))?;
    Ok(c)
}

/// What is left is noise. Is it a normal distribution?
fn noise(fixed: &Array<f64>, mean: &Array<f64>, lines: &mut Lines) -> Result<Chart, NumError> {
    let left = fixed.sub(mean)?.flatten()?;
    let std = left.std(1)?;
    let bell = Distribution::normal(0.0, std)?;
    let normal = stats::ks_test(&left, &bell)?.p > 0.05;
    lines.push(format!("the noise: {std:.2} degrees{}", if normal { ", as a normal distribution has it" } else { "" }));
    let h = stats::histogram(&left, &Bins::Range(24, -6.0, 6.0))?;
    let x = Array::linspace(-6.0, 6.0, 121)?.to_vec();
    let mut c = chart("Noise", "degrees off the mean", "density", 640, 400)?;
    c.add(Series::histogram(&h.edges.to_vec(), &h.density()?.to_vec()).label("readings"))?;
    c.add(Series::line(&x, &x.iter().map(|&x| bell.pdf(x)).collect::<Vec<_>>()).label("normal"))?;
    Ok(c)
}

/// The whole firing: what was measured, the program, and how far apart the three are, ten times as large.
fn firing(fixed: &Array<f64>, mean: &Array<f64>, plan: &Spline) -> Result<Chart, NumError> {
    let hours = count(0, MINUTES)?.div(60.0)?;
    let mut c = chart("A firing", "hours", "degrees", 800, 450)?;
    c.add(Series::line(&hours.to_vec(), &mean.to_vec()).label("measured"))?;
    let some = hours.slice(&[Slice::Range { from: None, to: Some(FIRED as isize), step: 20 }])?;
    let set = plan.array(&some.mul(60.0)?)?;
    c.add(Series::line(&some.to_vec(), &set.to_vec()).label("program").dashed())?;
    let marks: Vec<i64> = (30..MINUTES as i64).step_by(60).collect();
    let at = |a: &Array<f64>| Ok::<_, NumError>(a.take(&marks, 0)?.to_vec());
    let spread = at(&fixed.std_axis(0, 1)?.mul(10.0)?)?;
    c.add(Series::scatter(&at(&hours)?, &at(mean)?).label("spread x 10").y_error(&spread))?;
    Ok(c)
}

/// Does the work into `out`, and gives the summary's lines.
pub fn run(out: &Path) -> Result<Lines, String> {
    let text = |e: &dyn std::fmt::Display| format!("{}: {e}", out.display());
    std::fs::create_dir_all(out).map_err(|e| text(&e))?;
    let mut lines = Vec::new();
    let mut work = || {
        let plan = program()?;
        let readings = measure(&plan)?;
        npy::save(out.join("readings.npy"), &readings)?;

        let fixed = thermometers(&readings, &mut lines)?;
        let mean = fixed.mean_axis(0)?;
        swing(&mean, &plan, &mut lines)?.save(out.join("swing.svg"))?;
        cooling(&mean, &mut lines)?.save(out.join("cooling.svg"))?;
        heat(&mean, &plan, &mut lines)?;
        shelf(&mut lines)?.save(out.join("shelf.svg"))?;
        noise(&fixed, &mean, &mut lines)?.save(out.join("noise.svg"))?;
        let all = firing(&fixed, &mean, &plan)?;
        all.save(out.join("firing.svg"))?;
        all.save(out.join("firing.png"))
    };
    work().map_err(|e: NumError| text(&e))?;
    std::fs::write(out.join("summary.txt"), lines.join("\n") + "\n").map_err(|e| text(&e))?;
    Ok(lines)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out] = &args[..] else {
        eprintln!("usage: firing_lab OUT_FOLDER");
        std::process::exit(2);
    };
    match run(Path::new(out)) {
        Ok(lines) => {
            lines.iter().for_each(|l| println!("{l}"));
            println!("wrote {out}");
        }
        Err(e) => {
            eprintln!("firing_lab: {e}");
            std::process::exit(1);
        }
    }
}
