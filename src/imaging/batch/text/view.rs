//! The text of a canvas view's settings (0.34 3a3): what [`ViewSettings`] holds and the view's guides, as one JSON
//! object for the C and Python views. Keys left out take their defaults; `null` turns off what can be off (the
//! edge, the pixel grid, the user grid, the bounds).

use super::doc::{read_obj, write_obj};
use super::io::{put_one, variant, Ctx, Obj, Text};
use crate::data::{DataError, Kind, Node, Value};
use crate::imaging::doc::{Grid, Guide, LayerId, Outline, ViewSettings};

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

/// A view's settings and guides together.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ViewText {
    pub(crate) settings: ViewSettings,
    pub(crate) guides: Vec<Guide>,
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
    o.opt("guides", &mut v.guides, &Vec::new());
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
    let finite = v.guides.iter().all(|g| match g {
        Guide::Vertical(x) | Guide::Horizontal(x) => x.is_finite(),
    });
    o.check("guides", finite, "a guide's position must be finite");
}

/// A view's settings and guides from text (keys left out take their defaults).
pub(crate) fn view_from_text(text: &str) -> Result<ViewText, DataError> {
    read_obj(text, ViewText::default(), view_fields)
}

/// A view's settings and guides as text (those at their defaults left out).
pub(crate) fn view_to_text(v: &ViewText) -> Result<String, DataError> {
    write_obj(v, view_fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_refusals() {
        assert_eq!(view_to_text(&ViewText::default()).unwrap(), "{}");
        let t = r#"{"checker_size": 4, "edge": null, "pixel_grid": null, "grid": {"spacing": 16, "subdivisions": 2}, "outline": {"static": [1, 2, 3]}, "bounds": 7, "guides": [{"vertical": 1.5}, {"horizontal": -2}]}"#;
        let v = view_from_text(t).unwrap();
        assert_eq!(v.settings.edge, None);
        assert_eq!(v.settings.grid, Some(Grid::new(16.0, 2)));
        assert_eq!(v.settings.outline, Outline::Static([1, 2, 3]));
        assert_eq!(v.guides, vec![Guide::Vertical(1.5), Guide::Horizontal(-2.0)]);
        assert_eq!(view_from_text(&view_to_text(&v).unwrap()).unwrap(), v);
        assert_eq!(view_from_text(r#"{"outline": "none"}"#).unwrap().settings.outline, Outline::None);
        for bad in [
            r#"{"checker_size": 0.5}"#,
            r#"{"pixel_grid": 0}"#,
            r#"{"grid": {"subdivisions": 0}}"#,
            r#"{"bounds": 0}"#,
            r#"{"outline": "dots"}"#,
            r#"{"guides": [{"diagonal": 1}]}"#,
            r#"{"background": [1, 2]}"#,
            r#"{"colour": [1, 2, 3]}"#,
            "[]",
        ] {
            assert!(view_from_text(bad).is_err(), "{bad}");
        }
    }
}
