//! The text of a canvas view's settings (0.34 3a3): what [`ViewSettings`] holds, as one JSON object for the C and
//! Python views (guides belong to the document since 5a1; their text is here too). Keys left out take their defaults; `null` turns off what can be off (the
//! edge, the pixel grid, the user grid, the bounds). And a view's overlay (3c4) as a JSON array of shapes.

use super::doc::{read_obj, read_root, write_obj, write_root};
use super::io::{put_one, variant, Ctx, Obj, Text};
use crate::data::{DataError, Kind, Node, Value};
use crate::imaging::doc::{Grid, Guide, HandleKind, LayerId, Outline, Overlay, OverlayLine, ViewSettings};

/// A value that may be `null` (`None`).
#[derive(Clone, Debug, PartialEq)]
struct Maybe<T>(Option<T>);

impl<T: Text> Text for Maybe<T> {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Self> {
        if n.kind() == Kind::Null {
            return Some(Maybe(None));
        }
        T::get(c, n).map(|v| Maybe(Some(v)))
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match &self.0 {
            None => Some(Value::Null),
            Some(v) => v.put(c),
        }
    }
    fn same(&self, o: &Self) -> bool {
        match (&self.0, &o.0) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same(b),
            _ => false,
        }
    }
}

fn grid_fields(o: &mut Obj<'_, '_, '_>, v: &mut Grid) {
    let d = Grid::default();
    o.opt("spacing", &mut v.spacing, &d.spacing);
    o.opt("subdivisions", &mut v.subdivisions, &d.subdivisions);
    o.opt("color", &mut v.color, &d.color);
    o.check("spacing", v.spacing.is_finite() && v.spacing > 0.0, "a grid's spacing is above 0");
    o.check("subdivisions", (1..=1024).contains(&v.subdivisions), "a grid's subdivisions are 1 to 1024");
}

super::io::text_struct!(Grid, grid_fields);

impl Text for Outline {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Self> {
        let (k, v) = variant(c, n, "outline", &["none", "ants"], &["static"])?;
        match k {
            "none" => Some(Outline::None),
            "ants" => Some(Outline::Ants),
            _ => super::io::payload::<[u8; 3]>(c, k, v).map(Outline::Static),
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            Outline::None => Some(Value::String("none".into())),
            Outline::Static(rgb) => put_one(c, "static", rgb),
            _ => Some(Value::String("ants".into())),
        }
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}

impl Text for Guide {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Self> {
        let (k, v) = variant(c, n, "guide", &[], &["vertical", "horizontal"])?;
        let at = super::io::payload::<f64>(c, k, v)?;
        Some(if k == "vertical" { Guide::Vertical(at) } else { Guide::Horizontal(at) })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            Guide::Vertical(x) => put_one(c, "vertical", x),
            Guide::Horizontal(y) => put_one(c, "horizontal", y),
        }
    }
    fn same(&self, o: &Self) -> bool {
        match (self, o) {
            (Guide::Vertical(a), Guide::Vertical(b)) | (Guide::Horizontal(a), Guide::Horizontal(b)) => {
                a.to_bits() == b.to_bits()
            }
            _ => false,
        }
    }
}

/// A view's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ViewText {
    pub(crate) settings: ViewSettings,
}

fn view_fields(o: &mut Obj<'_, '_, '_>, v: &mut ViewText) {
    let d = ViewSettings::default();
    let s = &mut v.settings;
    o.opt("checker_size", &mut s.checker_size, &d.checker_size);
    o.opt("checker_light", &mut s.checker_light, &d.checker_light);
    o.opt("checker_dark", &mut s.checker_dark, &d.checker_dark);
    o.opt("background", &mut s.background, &d.background);
    let mut edge = Maybe(s.edge);
    o.opt("edge", &mut edge, &Maybe(d.edge));
    s.edge = edge.0;
    let mut pixel_grid = Maybe(s.pixel_grid);
    o.opt("pixel_grid", &mut pixel_grid, &Maybe(d.pixel_grid));
    s.pixel_grid = pixel_grid.0;
    o.opt("pixel_grid_color", &mut s.pixel_grid_color, &d.pixel_grid_color);
    let mut grid = Maybe(s.grid.clone());
    o.opt("grid", &mut grid, &Maybe(None));
    s.grid = grid.0;
    o.opt("outline", &mut s.outline, &d.outline);
    let mut bounds = Maybe(s.bounds.map(LayerId::get));
    o.opt("bounds", &mut bounds, &Maybe(None));
    s.bounds = bounds.0.map(LayerId::from_u64);
    o.opt("bounds_color", &mut s.bounds_color, &d.bounds_color);
    o.opt("guide_color", &mut s.guide_color, &d.guide_color);
    let s = &v.settings;
    let c = s.checker_size;
    o.check(
        "checker_size",
        c.is_finite() && (1.0..=256.0).contains(&c),
        "the checker size is from 1 to 256 logical pixels",
    );
    o.check(
        "pixel_grid",
        s.pixel_grid.is_none_or(|z| z.is_finite() && z > 0.0),
        "the pixel grid's zoom must be finite and above 0 (null: never)",
    );
    o.check("bounds", s.bounds.is_none_or(|b| b.get() != 0), "a layer id is above 0 (null: none)");
}

/// Guides from text: a JSON array of `{"vertical": x}` and `{"horizontal": y}` (canvas pixels), checked as
/// [`Document::set_guides`](crate::imaging::doc::Document::set_guides) does.
pub(crate) fn guides_from_text(text: &str) -> Result<Vec<Guide>, DataError> {
    read_root(text.as_bytes(), |c, n| {
        let g = Vec::<Guide>::get(c, n)?;
        if !crate::imaging::doc::guides_ok(&g) {
            c.fail(n, "at most 4096 guides, each a finite number within 1e9 of the origin");
            return None;
        }
        Some(g)
    })
}

/// Guides as text (one line).
pub(crate) fn guides_to_text(g: &[Guide]) -> Result<String, DataError> {
    let val = write_root(|c| g.to_vec().put(c))?;
    Ok(super::inline(&val))
}

/// A view's settings from text (keys left out take their defaults).
pub(crate) fn view_from_text(text: &str) -> Result<ViewText, DataError> {
    read_obj(text, ViewText::default(), view_fields)
}

/// A view's settings as text (those at their defaults left out).
pub(crate) fn view_to_text(v: &ViewText) -> Result<String, DataError> {
    write_obj(v, view_fields)
}

impl Text for OverlayLine {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Self> {
        let (k, v) = variant(c, n, "overlay line", &["ants", "contrast"], &["solid"])?;
        match k {
            "ants" => Some(OverlayLine::Ants),
            "contrast" => Some(OverlayLine::Contrast),
            _ => super::io::payload::<[u8; 4]>(c, k, v).map(OverlayLine::Solid),
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            OverlayLine::Solid(rgba) => put_one(c, "solid", rgba),
            OverlayLine::Contrast => Some(Value::String("contrast".into())),
            _ => Some(Value::String("ants".into())),
        }
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}

impl Text for HandleKind {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Self> {
        let (k, _) = variant(c, n, "handle kind", &["square", "round"], &[])?;
        Some(if k == "round" { HandleKind::Round } else { HandleKind::Square })
    }
    fn put(&self, _c: &mut Ctx<'_>) -> Option<Value> {
        Some(Value::String(if *self == HandleKind::Round { "round" } else { "square" }.into()))
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}

/// An overlay shape's fields, whichever its kind.
#[derive(Clone, Debug, PartialEq)]
struct ShapeT {
    points: Vec<[f64; 2]>,
    closed: bool,
    line: OverlayLine,
    rect: [f64; 4],
    at: [f64; 2],
    kind: HandleKind,
    hot: bool,
}

impl Default for ShapeT {
    fn default() -> ShapeT {
        ShapeT {
            points: Vec::new(),
            closed: false,
            line: OverlayLine::Ants,
            rect: [0.0; 4],
            at: [0.0; 2],
            kind: HandleKind::Square,
            hot: false,
        }
    }
}

fn path_fields(o: &mut Obj<'_, '_, '_>, v: &mut ShapeT) {
    o.req("points", &mut v.points);
    o.opt("closed", &mut v.closed, &false);
    o.req("line", &mut v.line);
}

fn ellipse_fields(o: &mut Obj<'_, '_, '_>, v: &mut ShapeT) {
    o.req("rect", &mut v.rect);
    o.req("line", &mut v.line);
}

fn handle_fields(o: &mut Obj<'_, '_, '_>, v: &mut ShapeT) {
    o.req("at", &mut v.at);
    o.opt("kind", &mut v.kind, &HandleKind::Square);
    o.opt("hot", &mut v.hot, &false);
}

fn shade_fields(o: &mut Obj<'_, '_, '_>, v: &mut ShapeT) {
    o.req("points", &mut v.points);
}

/// Reads or writes one kind of shape's fields.
fn shape(c: &mut Ctx<'_>, n: Option<Node<'_>>, k: &str, v: &mut ShapeT) -> Option<Value> {
    let f: fn(&mut Obj<'_, '_, '_>, &mut ShapeT) = match k {
        "path" => path_fields,
        "ellipse" => ellipse_fields,
        "handle" => handle_fields,
        _ => shade_fields,
    };
    c.key(k, |c| {
        let mut o = Obj::new(c, n)?;
        f(&mut o, v);
        o.finish()
    })
}

impl Text for Overlay {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Self> {
        let (k, node) = variant(c, n, "overlay shape", &[], &["path", "ellipse", "handle", "shade"])?;
        let mut v = ShapeT::default();
        shape(c, node, k, &mut v)?;
        if c.failed() {
            return None;
        }
        let pts = || v.points.iter().map(|p| (p[0], p[1])).collect();
        Some(match k {
            "path" => Overlay::Path { points: pts(), closed: v.closed, line: v.line },
            "ellipse" => {
                let [x, y, w, h] = v.rect;
                Overlay::Ellipse { x, y, w, h, line: v.line }
            }
            "handle" => Overlay::Handle { x: v.at[0], y: v.at[1], kind: v.kind, hot: v.hot },
            _ => Overlay::Shade { points: pts() },
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let mut v = ShapeT::default();
        let pts = |p: &[(f64, f64)]| p.iter().map(|q| [q.0, q.1]).collect();
        let k = match self {
            Overlay::Path { points, closed, line } => {
                (v.points, v.closed, v.line) = (pts(points), *closed, *line);
                "path"
            }
            Overlay::Ellipse { x, y, w, h, line } => {
                (v.rect, v.line) = ([*x, *y, *w, *h], *line);
                "ellipse"
            }
            Overlay::Handle { x, y, kind, hot } => {
                (v.at, v.kind, v.hot) = ([*x, *y], *kind, *hot);
                "handle"
            }
            Overlay::Shade { points } => {
                v.points = pts(points);
                "shade"
            }
        };
        let x = shape(c, None, k, &mut v)?;
        Some(super::io::one(k, x))
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}

/// A view's overlay from text: a JSON array of shapes, each `{"path": {"points": [[x, y], ...], "closed": false,
/// "line": "ants" | "contrast" | {"solid": [r, g, b, a]}}}`, `{"ellipse": {"rect": [x, y, w, h], "line": ...}}`,
/// `{"handle": {"at": [x, y], "kind": "square" | "round", "hot": false}}` or `{"shade": {"points": [...]}}`, in
/// canvas coordinates.
pub(crate) fn overlay_from_text(text: &str) -> Result<Vec<Overlay>, DataError> {
    read_root(text.as_bytes(), Vec::<Overlay>::get)
}

/// A view's overlay as text (defaults written too, but `closed`, `kind` and `hot` when false or square).
pub(crate) fn overlay_to_text(v: &[Overlay]) -> Result<String, DataError> {
    let val = write_root(|c| v.to_vec().put(c))?;
    Ok(super::inline(&val))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_refusals() {
        assert_eq!(view_to_text(&ViewText::default()).unwrap(), "{}");
        let t = r#"{"checker_size": 4, "edge": null, "pixel_grid": null, "grid": {"spacing": 16, "subdivisions": 2}, "outline": {"static": [1, 2, 3]}, "bounds": 7}"#;
        let v = view_from_text(t).unwrap();
        assert_eq!(v.settings.edge, None);
        assert_eq!(v.settings.grid, Some(Grid::new(16.0, 2)));
        assert_eq!(v.settings.outline, Outline::Static([1, 2, 3]));
        assert_eq!(view_from_text(&view_to_text(&v).unwrap()).unwrap(), v);
        assert_eq!(view_from_text(r#"{"outline": "none"}"#).unwrap().settings.outline, Outline::None);
        for bad in [
            r#"{"checker_size": 0.5}"#,
            r#"{"pixel_grid": 0}"#,
            r#"{"grid": {"subdivisions": 0}}"#,
            r#"{"bounds": 0}"#,
            r#"{"outline": "dots"}"#,
            r#"{"guides": [{"vertical": 1}]}"#,
            r#"{"background": [1, 2]}"#,
            r#"{"colour": [1, 2, 3]}"#,
            "[]",
        ] {
            assert!(view_from_text(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn overlays_round_trip_and_refusals() {
        let v = vec![
            Overlay::Path { points: vec![(1.0, 2.5), (3.0, 4.0)], closed: true, line: OverlayLine::Ants },
            Overlay::Ellipse { x: 1.0, y: 2.0, w: 3.0, h: 4.5, line: OverlayLine::Contrast },
            Overlay::Handle { x: 5.0, y: 6.0, kind: HandleKind::Round, hot: true },
            Overlay::Shade { points: vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)] },
            Overlay::Path { points: vec![], closed: false, line: OverlayLine::Solid([1, 2, 3, 4]) },
        ];
        let t = overlay_to_text(&v).unwrap();
        assert!(
            t.starts_with(r#"[{"path": {"points": [[1.0, 2.5], [3.0, 4.0]], "closed": true, "line": "ants"}}"#),
            "{t}"
        );
        assert_eq!(overlay_from_text(&t).unwrap(), v);
        assert_eq!(overlay_from_text("[]").unwrap(), vec![]);
        for bad in [
            "{}",
            r#"[{"path": {"points": [[1, 2]]}}]"#,
            r#"[{"circle": {}}]"#,
            r#"[{"handle": {"at": [1]}}]"#,
            r#"[{"ellipse": {"rect": [1, 2, 3, 4], "line": "dots"}}]"#,
            r#"[{"handle": {"at": [1, 2], "kind": "star"}}]"#,
        ] {
            assert!(overlay_from_text(bad).is_err(), "{bad}");
        }
    }
}
