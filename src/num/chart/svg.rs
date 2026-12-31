//! Writes a chart as SVG.

use super::draw::{corners, outline};
use super::plan::{plan, Anchor, Box4, Mark, Plan, Round, Words, P, RAISED, RAISED_BY};
use super::{Chart, Marker};
use crate::surface::Color;
use std::fmt::Write;

/// A length with at most two digits after the point.
struct N(f64);

impl std::fmt::Display for N {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let v = (self.0 * 100.0).round() / 100.0;
        write!(f, "{}", if v == 0.0 { 0.0 } else { v }) // no "-0"
    }
}

/// A colour as an attribute, with its opacity if it is see-through.
fn paint(name: &str, c: Color) -> String {
    let mut s = format!("{name}=\"#{:02x}{:02x}{:02x}\"", c.r, c.g, c.b);
    if c.a < 255 {
        let _ = write!(s, " {name}-opacity=\"{}\"", N(f64::from(c.a) / 255.0));
    }
    s
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(super) fn write(chart: &Chart) -> String {
    let (w, h) = chart.size;
    let plan = plan(chart, f64::from(w), f64::from(h), chart.fonts());
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" role=\"img\" font-family=\"system-ui, 'Segoe UI', Helvetica, Arial, sans-serif\">\n");
    if !chart.title.is_empty() {
        let _ = writeln!(out, "<title>{}</title>", escape(&chart.title));
    }
    for m in &plan.marks {
        // writing to a string cannot fail
        let _ = mark(&mut out, chart, &plan, m);
    }
    out.push_str("</svg>\n");
    // Names inside the picture that no other has: several may stand in one page. No text of a chart holds this character.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in out.bytes() {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    out.replace(NAME, &format!("bk{hash:016x}"))
}

/// Stands for the picture's own name until that is known.
const NAME: char = '\u{1}';

fn rect(out: &mut String, r: &Box4, fill: &str) -> std::fmt::Result {
    writeln!(
        out,
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {fill}/>",
        N(r[0]),
        N(r[1]),
        N(r[2] - r[0]),
        N(r[3] - r[1])
    )
}

fn mark(out: &mut String, chart: &Chart, plan: &Plan, m: &Mark) -> std::fmt::Result {
    match m {
        Mark::Box { r, color } => rect(out, r, &paint("fill", *color)),
        Mark::Bar { r, round, color } => {
            let (across, along) = match round {
                Round::Left | Round::Right => (r[3] - r[1], r[2] - r[0]),
                _ => (r[2] - r[0], r[3] - r[1]),
            };
            let radius = 4f64.min(across * 0.5).min(along);
            if *round == Round::None || radius < 1.0 {
                return rect(out, r, &paint("fill", *color));
            }
            out.push_str("<path d=\"");
            for (i, [a, b, p]) in outline(*r, *round, radius).into_iter().enumerate() {
                match i {
                    0 => write!(out, "M{} {}", N(p[0]), N(p[1]))?,
                    _ if a == b => write!(out, "L{} {}", N(p[0]), N(p[1]))?,
                    _ => write!(out, "C{} {} {} {} {} {}", N(a[0]), N(a[1]), N(b[0]), N(b[1]), N(p[0]), N(p[1]))?,
                }
            }
            writeln!(out, "Z\" {}/>", paint("fill", *color))
        }
        Mark::Lines { runs, width, color, dashed } => {
            out.push_str("<path d=\"");
            for run in runs {
                for (i, p) in run.iter().enumerate() {
                    write!(out, "{}{} {}", if i == 0 { 'M' } else { 'L' }, N(p[0]), N(p[1]))?;
                }
                if run.len() == 1 {
                    out.push_str("h0"); // a dot
                }
            }
            let ends = if *dashed {
                let w = width.max(1.0);
                format!("stroke-dasharray=\"{} {}\"", N(3.0 * w), N(2.0 * w))
            } else {
                "stroke-linecap=\"round\"".into()
            };
            let stroke = paint("stroke", *color);
            writeln!(out, "\" fill=\"none\" {stroke} stroke-width=\"{}\" stroke-linejoin=\"round\" {ends}/>", N(*width))
        }
        Mark::Dots { shape, size, at, color, ring } => {
            let edge =
                if ring.a > 0 { format!(" {} stroke-width=\"1\"", paint("stroke", *ring)) } else { String::new() };
            writeln!(out, "<g {}{edge}>", paint("fill", *color))?;
            let half = size * 0.5 + if ring.a > 0 { 0.5 } else { 0.0 };
            for p in at {
                dot(out, *shape, *p, half)?;
            }
            out.push_str("</g>\n");
            Ok(())
        }
        Mark::Words(w) => words(out, w),
        Mark::Cells { r, series } => {
            let side = |v: f64| (v * 2.0).round().clamp(1.0, 4096.0) as u32;
            let Some(s) = chart.cells(plan, *series, *r, side(r[2] - r[0]), side(r[3] - r[1])) else { return Ok(()) };
            let Ok(png) = crate::image_io::encode_png(&s) else { return Ok(()) };
            let data = crate::data::base64_encode(&png);
            let (x, y, w, h) = (N(r[0]), N(r[1]), N(r[2] - r[0]), N(r[3] - r[1]));
            writeln!(out, "<image x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" preserveAspectRatio=\"none\" href=\"data:image/png;base64,{data}\"/>")
        }
        Mark::Ramp { r } => {
            write!(out, "<linearGradient id=\"{NAME}r\" x1=\"0\" y1=\"1\" x2=\"0\" y2=\"0\">")?;
            for i in 0..=48 {
                let t = f64::from(i) / 48.0;
                write!(out, "<stop offset=\"{}%\" {}/>", N(t * 100.0), paint("stop-color", plan.colors.at(t)))?;
            }
            out.push_str("</linearGradient>\n");
            rect(out, r, &format!("fill=\"url(#{NAME}r)\""))
        }
        Mark::Within(r) => {
            write!(out, "<clipPath id=\"{NAME}p\">")?;
            rect(out, r, "")?;
            writeln!(out, "</clipPath>\n<g clip-path=\"url(#{NAME}p)\">")
        }
        Mark::Free => {
            out.push_str("</g>\n");
            Ok(())
        }
    }
}

fn dot(out: &mut String, shape: Marker, p: P, half: f64) -> std::fmt::Result {
    if shape == Marker::Circle {
        return writeln!(out, "<circle cx=\"{}\" cy=\"{}\" r=\"{}\"/>", N(p[0]), N(p[1]), N(half));
    }
    out.push_str("<path d=\"");
    for (i, c) in corners(shape, p, half).into_iter().enumerate() {
        write!(out, "{}{} {}", if i == 0 { 'M' } else { 'L' }, N(c[0]), N(c[1]))?;
    }
    out.push_str("Z\"/>\n");
    Ok(())
}

fn words(out: &mut String, w: &Words) -> std::fmt::Result {
    if w.label.text.is_empty() && w.label.raised.is_empty() {
        return Ok(());
    }
    let (x, y) = (N(w.at[0]), N(w.at[1]));
    write!(out, "<text x=\"{x}\" y=\"{y}\" font-size=\"{}\" {}", N(w.px), paint("fill", w.color))?;
    if w.bold {
        out.push_str(" font-weight=\"700\"");
    }
    match w.anchor {
        Anchor::Start => {}
        Anchor::Middle => out.push_str(" text-anchor=\"middle\""),
        Anchor::End => out.push_str(" text-anchor=\"end\""),
    }
    if w.up {
        write!(out, " transform=\"rotate(-90 {x} {y})\"")?;
    }
    write!(out, ">{}", escape(&w.label.text))?;
    if !w.label.raised.is_empty() {
        let (px, up) = (N(w.px * RAISED), N(-w.px * RAISED_BY));
        write!(out, "<tspan font-size=\"{px}\" dy=\"{up}\">{}</tspan>", escape(&w.label.raised))?;
    }
    out.push_str("</text>\n");
    Ok(())
}
