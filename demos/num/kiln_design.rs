//! kiln_design: plans a kiln before it is built: its wall, its first firing and what it costs to run, with no window.
//!
//! ```text
//! cargo run --release --example kiln_design -- OUT_FOLDER
//! ```
//!
//! The wall is made of shapes: a block of brick, less the chamber and the grooves for the heating wire. Points scattered over it are joined
//! to triangles, and how the heat goes through them is a few thousand sparse equations. What the wall loses goes into two differential
//! equations, the chamber and the brick, in which a controller switches the heating at two temperatures. A thermometer with noise and faults
//! writes a log of that. Then only the log is used: a filter and its peaks say how often the controller switched, and a curve is fitted to
//! the cooling. Last comes the cheapest wall of two materials that does not get too hot to touch. The answers are in `summary.txt`, and in
//! four charts. `kiln_design.py` (Python) and `kiln_design.c` (C) do the same work and write the same files, byte for byte
//! (`python/tests/test_kiln_design.py` checks it).

use brightkiln::num::chart::{Axis, Chart, Series};
use brightkiln::num::geometry::{self, Combine, Corners};
use brightkiln::num::interpolate::Surface;
use brightkiln::num::ode::{self, Event, Solving};
use brightkiln::num::optimize::{self, Fitting, Limits, Outliers, Search};
use brightkiln::num::random::Generator;
use brightkiln::num::signal::{Band, Filter, Peaks};
use brightkiln::num::sparse::{self, Sparse};
use brightkiln::num::stats::Distribution;
use brightkiln::num::{math, npy, Array, NumError};
use brightkiln::Color;
use std::path::Path;

const WIDE: f64 = 90.0; // the kiln from above, in centimetres
const DEEP: f64 = 80.0;
const ROOM: f64 = 20.0; // degrees
const HOT: f64 = 1040.0;
const BRICK: f64 = 0.0025; // watts through a centimetre of brick, for each degree
const INSIDE: f64 = 0.02; // watts into a square centimetre of it, for each degree
const OUTSIDE: f64 = 0.0012; // and out of it
const TALL: f64 = 70.0; // how high the chamber is

type Lines = Vec<String>;
type Point = [f64; 2];

fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// A chart with its title and what its axes show.
fn chart(title: &str, x: &str, y: &str, w: u32, h: u32) -> Result<Chart, NumError> {
    let mut c = Chart::new();
    c.set_title(title).set_label(Axis::X, x).set_label(Axis::Y, y).set_size(w, h)?;
    Ok(c)
}

/// The wall from above: a block less the chamber, with four grooves for the wire at each side.
fn wall() -> Result<Vec<Vec<Point>>, NumError> {
    let mut grooves = Vec::new();
    for y in [22.0, 32.0, 42.0, 52.0] {
        grooves.push(square(13.0, y, 17.0, y + 4.0));
        grooves.push(square(WIDE - 17.0, y, WIDE - 13.0, y + 4.0));
    }
    let hollow = geometry::combine(&[square(16.0, 16.0, WIDE - 16.0, DEEP - 16.0)], &grooves, Combine::Join)?;
    geometry::combine(&[square(0.0, 0.0, WIDE, DEEP)], &hollow, Combine::Subtract)
}

/// Points with triangles between them, and the sides that lie on the outlines.
struct Mesh {
    points: Vec<Point>,
    edges: Vec<[usize; 2]>,
    triangles: Vec<[usize; 3]>,
}

/// Points on the outlines, a centimetre apart or less, and within; and the triangles between them that are brick.
fn mesh(shape: &[Vec<Point>]) -> Result<Mesh, NumError> {
    let (mut points, mut edges) = (Vec::new(), Vec::new());
    for outline in shape {
        let first = points.len();
        for (i, &[ax, ay]) in outline.iter().enumerate() {
            let [bx, by] = outline[(i + 1) % outline.len()];
            let parts = (bx - ax).abs().max((by - ay).abs()).ceil(); // (all sides go along an axis)
            for k in (0..parts as usize).map(|k| k as f64) {
                points.push([ax + (bx - ax) * k / parts, ay + (by - ay) * k / parts]);
            }
        }
        edges.extend((first..points.len()).map(|k| [k, if k + 1 < points.len() { k + 1 } else { first }]));
    }
    let deep = geometry::grow(shape, -0.6, Corners::Sharp)?; // not too near to the outlines
    let some = geometry::scatter(&mut Generator::new(1040), [0.0, 0.0], [WIDE, DEEP], 1.2)?;
    points.extend(some.into_iter().filter(|&p| geometry::inside(&deep, p).is_gt()));
    let found = geometry::triangulate_with(&points, &edges)?.triangles;
    let centre = |t: &[usize; 3]| [0, 1].map(|k| (points[t[0]][k] + points[t[1]][k] + points[t[2]][k]) / 3.0);
    let triangles = found.into_iter().filter(|t| geometry::inside(shape, centre(t)).is_gt()).collect();
    Ok(Mesh { points, edges, triangles })
}

/// The temperature at each point, and the watts that go out through each centimetre of height.
fn heat(mesh: &Mesh) -> Result<(Vec<f64>, f64), NumError> {
    let points = &mesh.points;
    let (mut a, mut b) = (Vec::new(), vec![0.0; points.len()]);
    for t in &mesh.triangles {
        // the heat that goes through a triangle
        let [[ax, ay], [bx, by], [cx, cy]] = t.map(|i| points[i]);
        let side = [[by - cy, cx - bx], [cy - ay, ax - cx], [ay - by, bx - ax]];
        let twice = side[2][1] * side[1][0] - side[1][1] * side[2][0];
        for i in 0..3 {
            for k in 0..3 {
                let both = side[i][0] * side[k][0] + side[i][1] * side[k][1];
                a.push((t[i], t[k], BRICK * both / (2.0 * twice.abs())));
            }
        }
    }
    let outer = |p: Point| p[0] == 0.0 || p[0] == WIDE || p[1] == 0.0 || p[1] == DEEP;
    let long = |[p, q]: [usize; 2]| (points[q][0] - points[p][0]).abs() + (points[q][1] - points[p][1]).abs();
    for &edge in &mesh.edges {
        // into the brick from the chamber, and out to the room
        let (each, air) = if outer(points[edge[0]]) { (OUTSIDE, ROOM) } else { (INSIDE, HOT) };
        let each = each * long(edge) / 2.0;
        for i in edge {
            a.push((i, i, each));
            b[i] += each * air;
        }
    }
    let a = Sparse::from_triplets([points.len(), points.len()], a)?;
    let t = sparse::cholesky(&a)?.solve(&Array::from(b))?.to_vec();
    let mut lost = 0.0;
    for &[p, q] in mesh.edges.iter().filter(|e| outer(points[e[0]])) {
        lost += OUTSIDE * long([p, q]) * ((t[p] + t[q]) / 2.0 - ROOM);
    }
    Ok((t, lost))
}

/// The temperatures as colours, with lines of equal heat and the outlines of the wall.
fn draw_wall(shape: &[Vec<Point>], points: &[Point], t: &[f64]) -> Result<Chart, NumError> {
    let (x, y) = (Array::linspace(0.0, WIDE, 181)?.to_vec(), Array::linspace(0.0, DEEP, 161)?.to_vec());
    let table = Surface::flat(points, t)?.grid(&x, &y)?;
    let mut c = chart("The wall from above", "centimetres", "", 720, 600)?;
    c.set_label(Axis::Color, "degrees");
    let over = |s: Series| s.extent(-0.25, WIDE + 0.25, -0.25, DEEP + 0.25);
    c.add(over(Series::heat_map(&table)))?;
    let levels = [200.0, 400.0, 600.0, 800.0, 1000.0];
    c.add(over(Series::contours(&table, &levels).color(Color::new(255, 255, 255, 255))))?;
    for outline in shape {
        let (x, y): (Vec<f64>, Vec<f64>) = outline.iter().chain(&outline[..1]).map(|p| (p[0], p[1])).unzip();
        c.add(Series::line(&x, &y).color(Color::new(0, 0, 0, 255)).width(1.5))?;
    }
    Ok(c)
}

/// Ten hours: five with the heating on or held between two temperatures, and five of cooling. Gives the temperature each minute, and how
/// often the heating was switched off.
fn fire(loss: f64) -> Result<(Vec<f64>, usize), NumError> {
    // watts, and the joules for a degree: of the chamber with its pots, and of the brick
    let (power, chamber, body) = (14000.0, 50000.0, 150000.0);
    let through = 2.0 * loss; // watts for a degree: into the middle of the brick, and out of it
    let (mut log, mut state, mut minute, mut on, mut switched) = (Vec::new(), vec![ROOM, ROOM], 0.0, true, 0);
    for end in [300.0, 600.0] {
        // the heating is on for the first five hours
        while minute < end {
            let watts = if on { power } else { 0.0 };
            let change = |_: f64, y: &[f64], by: &mut [f64]| {
                let flow = through * (y[0] - y[1]);
                by[0] = 60.0 * (watts - flow) / chamber;
                by[1] = 60.0 * (flow - through * (y[1] - ROOM)) / body;
            };
            let events = match (end == 300.0, on) {
                (false, _) => vec![],
                (true, true) => vec![Event::new(|_, y| y[0] - (HOT + 20.0)).rising().stops()],
                (true, false) => vec![Event::new(|_, y| y[0] - (HOT - 20.0)).falling().stops()],
            };
            let part = ode::solve(change, minute, end, &state, &Solving { events, ..Default::default() })?;
            let until = part.times[part.times.len() - 1];
            while (log.len() as f64) < until {
                log.push(part.at(log.len() as f64)?[0]);
            }
            (minute, state) = (until, part.end());
            if part.stopped {
                switched += usize::from(on);
                on = !on;
            }
        }
        on = false;
    }
    Ok((log, switched))
}

/// What the thermometer says: with noise, and three times nothing, as its plug is loose.
fn measure(log: Vec<f64>) -> Result<Array<f64>, NumError> {
    let noise = Generator::new(7).array(&[log.len()], &Distribution::normal(0.0, 4.0)?)?;
    let mut said = Array::from(log).add(noise)?;
    for minute in [322, 395, 481] {
        said.set(&[minute], 0.0)?;
    }
    Ok(said)
}

/// How often did the controller switch the heating off? Each time is a peak, once the noise is out.
fn holding(said: &Array<f64>, switched: usize, lines: &mut Lines) -> Result<Chart, NumError> {
    let hot = said.slice(&[(..300).into()])?;
    let clean = Filter::butterworth(3, Band::Low(0.15), 1.0)?.apply_both(&hot)?;
    let peaks = Peaks::new().height(HOT).prominence(15.0).find(&clean)?;
    let (first, last) = (peaks[0].index as f64, peaks[peaks.len() - 1].index as f64);
    lines.push(format!(
        "it is hot after {:.1} hours, and then heats every {:.1} minutes: {} peaks in the log, switched off {switched} times",
        first / 60.0,
        (last - first) / (peaks.len() - 1) as f64,
        peaks.len()
    ));
    let mut c = chart("Holding the temperature", "minutes", "degrees", 720, 400)?;
    let t = Array::arange(200.0, 300.0, 1.0)?.to_vec();
    c.add(Series::scatter(&t, &hot.to_vec()[200..]).label("thermometer"))?;
    c.add(Series::line(&t, &clean.to_vec()[200..]).label("filtered"))?;
    Ok(c)
}

/// Two parts cool down, the chamber quickly and the brick slowly: two curves in one, whatever the thermometer says now and then.
fn cooling(said: &Array<f64>, lines: &mut Lines) -> Result<Chart, NumError> {
    let model = |t: f64, p: &[f64]| math::exp(-p[1] * t) * p[0] + math::exp(-p[3] * t) * p[2] + ROOM;
    let hours: Vec<f64> = (0..300).map(|i| f64::from(i) / 60.0).collect();
    let said = &said.to_vec()[300..];
    let how = Fitting {
        low: vec![0.0; 4],
        high: vec![2000.0, 50.0, 2000.0, 50.0],
        outliers: Outliers::Ignore(0.0),
        ..Default::default()
    };
    let fit = optimize::fit(model, &hours, said, &[500.0, 3.0, 500.0, 0.3], &how)?;
    let left_out = fit.weights.iter().filter(|w| **w == 0.0).count();
    let half = math::ln(2.0);
    lines.push(format!(
        "it cools by half in {:.0} minutes at first and in {:.2} hours later; {left_out} readings are wrong",
        half / fit.x[1] * 60.0,
        half / fit.x[3]
    ));
    let opened = optimize::root(|t| model(t, &fit.x) - 60.0, 0.0, 100.0)?.x;
    lines.push(format!("it can be opened {opened:.1} hours after the firing, at 60 degrees"));
    let mut c = chart("Cooling", "hours", "degrees", 720, 400)?;
    let fifth = |v: &[f64]| v.iter().copied().step_by(5).collect::<Vec<_>>();
    c.add(Series::scatter(&fifth(&hours), &fifth(said)).label("thermometer"))?;
    c.add(Series::line(&hours, &hours.iter().map(|&t| model(t, &fit.x)).collect::<Vec<_>>()).label("fit"))?;
    Ok(c)
}

/// How many centimetres of brick, and of fibre behind it, for the least money in five years? The fibre stands 850 degrees, and a hand 60.
fn cheapest(lines: &mut Lines) -> Result<Chart, NumError> {
    // watts through a square metre
    let flow = |w: &[f64]| (HOT - ROOM) / (0.005 + w[0] / 25.0 + w[1] / 12.0 + 1.0 / 12.0);
    let cost = |w: &[f64]| 9.0 * w[0] + 6.0 * w[1] + 0.3 * flow(w);
    let skin = |w: &[f64]| ROOM + flow(w) / 12.0;
    let behind = |w: &[f64]| HOT - flow(w) * (0.005 + w[0] / 25.0);

    let limits =
        Limits::new().between(&[2.0, 0.0], &[40.0, 40.0]).condition(skin, 0.0, 60.0).condition(behind, 0.0, 850.0);
    let best = optimize::minimize_within(cost, &[10.0, 10.0], &limits, &Search::default())?;
    let (b, f) = (best.x[0], best.x[1]);
    let money = best.value;
    lines.push(format!(
        "cheapest wall: {b:.1} cm of brick and {f:.1} cm of fibre, {money:.0} a square metre in five years"
    ));
    lines.push(format!("its skin gets to {:.0} degrees, and the fibre to {:.0}", skin(&best.x), behind(&best.x)));
    let mut c = chart("What a wall costs", "centimetres of brick", "centimetres of fibre", 640, 560)?;
    c.set_label(Axis::Color, "a square metre in five years");
    let table = |of: &dyn Fn(&[f64]) -> f64| {
        Array::from_fn(&[81, 81], |at| of(&[5.0 + 0.25 * at[1] as f64, 5.0 + 0.25 * at[0] as f64]))
    };
    let over = |s: Series| s.extent(4.875, 25.125, 4.875, 25.125);
    c.add(over(Series::heat_map(&table(&cost)?)))?;
    let orange = Color::new(255, 160, 40, 255);
    c.add(over(Series::contours(&table(&skin)?, &[60.0]).label("skin at 60").color(orange)))?;
    let black = Color::new(0, 0, 0, 255);
    c.add(over(Series::contours(&table(&behind)?, &[850.0]).label("fibre at 850").color(black)))?;
    c.add(Series::scatter(&[b], &[f]).label("cheapest").color(Color::new(214, 39, 40, 255)).width(10.0))?;
    Ok(c)
}

/// Does the work into `out`, and gives the summary's lines.
pub fn run(out: &Path) -> Result<Lines, String> {
    let text = |e: &dyn std::fmt::Display| format!("{}: {e}", out.display());
    std::fs::create_dir_all(out).map_err(|e| text(&e))?;
    let mut lines = Vec::new();
    let mut work = || {
        let shape = wall()?;
        let mesh = mesh(&shape)?;
        lines.push(format!(
            "{:.0} square centimetres of brick, in {} triangles between {} points",
            geometry::area(&shape),
            mesh.triangles.len(),
            mesh.points.len()
        ));
        let (t, lost) = heat(&mesh)?;
        draw_wall(&shape, &mesh.points, &t)?.save(out.join("wall.svg"))?;
        let watts = lost * TALL * 1.8; // the floor and the lid lose about as much again, less the corners
        let kilowatts = watts / 1000.0;
        lines.push(format!(
            "the wall loses {lost:.1} watts for a centimetre of height, the kiln {kilowatts:.1} kilowatts"
        ));

        let (log, switched) = fire(watts / (HOT - ROOM))?;
        let said = measure(log)?;
        npy::save(out.join("log.npy"), &said)?;
        holding(&said, switched, &mut lines)?.save(out.join("holding.svg"))?;
        cooling(&said, &mut lines)?.save(out.join("cooling.svg"))?;
        let chart = cheapest(&mut lines)?;
        chart.save(out.join("cost.svg"))?;
        chart.save(out.join("cost.png"))
    };
    work().map_err(|e: NumError| text(&e))?;
    std::fs::write(out.join("summary.txt"), lines.join("\n") + "\n").map_err(|e| text(&e))?;
    Ok(lines)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out] = &args[..] else {
        eprintln!("usage: kiln_design OUT_FOLDER");
        std::process::exit(2);
    };
    match run(Path::new(out)) {
        Ok(lines) => {
            lines.iter().for_each(|l| println!("{l}"));
            println!("wrote {out}");
        }
        Err(e) => {
            eprintln!("kiln_design: {e}");
            std::process::exit(1);
        }
    }
}
