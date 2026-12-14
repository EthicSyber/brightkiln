//! The game layer's option structs as text (0.36): [`BlitOptions`], [`TileBodyOptions`] and [`WindowOptions`] read
//! from and written as one JSON object, defaults left out, as the imaging options and the browser's are. They stay
//! structs in calls (a blit's options are passed per draw); the text is for settings files, and C (`bk_*_from_text`,
//! `bk_*_to_text`) and Python (`.from_text`, `.to_text`) read and write the same text.

use crate::data::DataError;
use crate::imaging::batch::text::doc::{read_obj, write_obj};
use crate::imaging::batch::text::io::{text_names, Obj};
use crate::sprite::{BlendMode, BlitOptions};
use crate::surface::{Color, Rect};
use crate::tile_collide::TileBodyOptions;
use crate::window_size::{SurfaceMode, VsyncMode, WindowMode, WindowOptions};
use std::str::FromStr;

text_names!(BlendMode, "blend mode", { BlendMode::Alpha => "alpha", BlendMode::Add => "add" });
text_names!(SurfaceMode, "surface mode", { SurfaceMode::Fixed => "fixed", SurfaceMode::Follow => "follow" });
text_names!(WindowMode, "window mode", {
    WindowMode::Windowed => "windowed",
    WindowMode::Borderless => "borderless",
    WindowMode::Maximized => "maximized",
    WindowMode::Exclusive => "exclusive",
});
text_names!(VsyncMode, "vsync mode", {
    VsyncMode::Fifo => "fifo",
    VsyncMode::Mailbox => "mailbox",
    VsyncMode::Immediate => "immediate",
});

// ------------------------------------------------------------------ blit options

/// [`BlitOptions`] with the tint as `[r, g, b, a]`.
#[derive(Clone)]
struct BlitRec {
    area: Option<Rect>,
    pivot: (f32, f32),
    scale: (f32, f32),
    angle: f32,
    flip_x: bool,
    flip_y: bool,
    alpha: u8,
    tint: [u8; 4],
    blend: BlendMode,
}

impl BlitRec {
    fn of(o: &BlitOptions) -> BlitRec {
        let t = o.tint;
        BlitRec {
            area: o.area,
            pivot: o.pivot,
            scale: o.scale,
            angle: o.angle,
            flip_x: o.flip_x,
            flip_y: o.flip_y,
            alpha: o.alpha,
            tint: [t.r, t.g, t.b, t.a],
            blend: o.blend,
        }
    }

    fn options(&self) -> BlitOptions {
        let [r, g, b, a] = self.tint;
        BlitOptions {
            area: self.area,
            pivot: self.pivot,
            scale: self.scale,
            angle: self.angle,
            flip_x: self.flip_x,
            flip_y: self.flip_y,
            alpha: self.alpha,
            tint: Color::new(r, g, b, a),
            blend: self.blend,
        }
    }
}

fn blit_fields(o: &mut Obj<'_, '_, '_>, v: &mut BlitRec) {
    let d = BlitRec::of(&BlitOptions::default());
    o.some("area", &mut v.area);
    o.opt("pivot", &mut v.pivot, &d.pivot);
    o.opt("scale", &mut v.scale, &d.scale);
    o.opt("angle", &mut v.angle, &d.angle);
    o.opt("flip_x", &mut v.flip_x, &d.flip_x);
    o.opt("flip_y", &mut v.flip_y, &d.flip_y);
    o.opt("alpha", &mut v.alpha, &d.alpha);
    o.opt("tint", &mut v.tint, &d.tint);
    o.opt("blend", &mut v.blend, &d.blend);
}

impl BlitOptions {
    /// Reads blit options from JSON text (for settings files; C and Python read the same): `area` (`[x, y, w, h]`,
    /// left out: the whole image), `pivot` and `scale` (`[x, y]`), `angle` (degrees), `flip_x`, `flip_y`, `alpha`
    /// (0 to 255), `tint` (`[r, g, b, a]`) and `blend` (`"alpha"` or `"add"`). Keys left out keep their defaults
    /// ([`BlitOptions::default`]); numbers must be finite. Also `"...".parse::<BlitOptions>()`.
    ///
    /// ```
    /// use brightkiln::{BlendMode, BlitOptions};
    /// let o = BlitOptions::from_text(r#"{"scale": [2, 2], "angle": 90, "blend": "add"}"#).unwrap();
    /// assert_eq!((o.scale, o.angle, o.blend), ((2.0, 2.0), 90.0, BlendMode::Add));
    /// assert_eq!(o.to_text().unwrap(), r#"{"scale": [2.0, 2.0], "angle": 90.0, "blend": "add"}"#);
    /// assert_eq!(BlitOptions::default().to_text().unwrap(), "{}");
    /// assert!(BlitOptions::from_text(r#"{"alpha": 300}"#).is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<BlitOptions, DataError> {
        Ok(read_obj(text, BlitRec::of(&BlitOptions::default()), blit_fields)?.options())
    }

    /// The options as one line of JSON, defaults left out (what [`from_text`](Self::from_text) reads). Fails only
    /// for a number that is not finite.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(&BlitRec::of(self), blit_fields)
    }
}

impl FromStr for BlitOptions {
    type Err = DataError;
    fn from_str(s: &str) -> Result<Self, DataError> {
        BlitOptions::from_text(s)
    }
}

// ------------------------------------------------------------------ tile body options

fn tile_body_fields(o: &mut Obj<'_, '_, '_>, v: &mut TileBodyOptions) {
    let d = TileBodyOptions::default();
    o.opt("layer", &mut v.layer, &d.layer);
    o.opt("mask", &mut v.mask, &d.mask);
    o.opt("friction", &mut v.friction, &d.friction);
    o.opt("restitution", &mut v.restitution, &d.restitution);
    o.opt("user_data", &mut v.user_data, &d.user_data);
    o.check("friction", v.friction >= 0.0, "friction must be 0 or more");
    o.check("restitution", v.restitution >= 0.0, "restitution must be 0 or more");
}

impl TileBodyOptions {
    /// Reads tile body options from JSON text: `layer` and `mask` (layer bits, 0 to 2^32 - 1), `friction` and
    /// `restitution` (0 or more) and `user_data` (0 to 2^64 - 1). Keys left out keep their defaults
    /// ([`TileBodyOptions::default`]). Also `"...".parse::<TileBodyOptions>()`.
    ///
    /// ```
    /// use brightkiln::TileBodyOptions;
    /// let o: TileBodyOptions = r#"{"layer": 2, "friction": 0}"#.parse().unwrap();
    /// assert_eq!((o.layer, o.friction, o.mask), (2, 0.0, TileBodyOptions::default().mask));
    /// assert_eq!(o.to_text().unwrap(), r#"{"layer": 2, "friction": 0.0}"#);
    /// assert!(TileBodyOptions::from_text(r#"{"restitution": -1}"#).is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<TileBodyOptions, DataError> {
        read_obj(text, TileBodyOptions::default(), tile_body_fields)
    }

    /// The options as one line of JSON, defaults left out. Fails for a number that is not finite or is negative.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, tile_body_fields)
    }
}

impl FromStr for TileBodyOptions {
    type Err = DataError;
    fn from_str(s: &str) -> Result<Self, DataError> {
        TileBodyOptions::from_text(s)
    }
}

// ------------------------------------------------------------------ window options

/// [`WindowOptions`] with its modes typed and its yes/no fields as `bool`.
#[derive(Clone)]
struct WindowRec {
    width: u32,
    height: u32,
    surface: SurfaceMode,
    high_dpi: bool,
    resizable: bool,
    min_width: u32,
    min_height: u32,
    max_width: u32,
    max_height: u32,
    window_mode: WindowMode,
    vsync: VsyncMode,
}

/// A window error as a data error with no place.
fn werr(e: crate::window_size::WindowError) -> DataError {
    DataError::new(crate::data::Pos::default(), e.message)
}

impl WindowRec {
    fn of(o: &WindowOptions) -> Result<WindowRec, DataError> {
        o.validate().map_err(werr)?;
        Ok(WindowRec {
            width: o.width,
            height: o.height,
            surface: SurfaceMode::try_from(o.surface).map_err(werr)?,
            high_dpi: o.high_dpi == 1,
            resizable: o.resizable == 1,
            min_width: o.min_width,
            min_height: o.min_height,
            max_width: o.max_width,
            max_height: o.max_height,
            window_mode: WindowMode::try_from(o.window_mode).map_err(werr)?,
            vsync: VsyncMode::try_from(o.vsync).map_err(werr)?,
        })
    }

    fn options(&self) -> WindowOptions {
        WindowOptions {
            width: self.width,
            height: self.height,
            surface: self.surface.into(),
            high_dpi: self.high_dpi.into(),
            resizable: self.resizable.into(),
            min_width: self.min_width,
            min_height: self.min_height,
            max_width: self.max_width,
            max_height: self.max_height,
            window_mode: self.window_mode.into(),
            vsync: self.vsync.into(),
        }
    }
}

fn window_fields(o: &mut Obj<'_, '_, '_>, v: &mut WindowRec) {
    let d = WindowOptions::new(1, 1);
    let (surface, mode, vsync) = (SurfaceMode::Fixed, WindowMode::Windowed, VsyncMode::Fifo);
    o.req("width", &mut v.width);
    o.req("height", &mut v.height);
    o.opt("surface", &mut v.surface, &surface);
    o.opt("high_dpi", &mut v.high_dpi, &(d.high_dpi == 1));
    o.opt("resizable", &mut v.resizable, &(d.resizable == 1));
    o.opt("min_width", &mut v.min_width, &d.min_width);
    o.opt("min_height", &mut v.min_height, &d.min_height);
    o.opt("max_width", &mut v.max_width, &d.max_width);
    o.opt("max_height", &mut v.max_height, &d.max_height);
    o.opt("window_mode", &mut v.window_mode, &mode);
    o.opt("vsync", &mut v.vsync, &vsync);
    if o.reading() {
        if let Err(e) = v.options().validate() {
            o.check_all(false, &e.message);
        }
    }
}

impl WindowOptions {
    /// Reads window options from JSON text: `width` and `height` (logical pixels; both needed), `surface`
    /// (`"fixed"` or `"follow"`), `high_dpi`, `resizable` (`true` or `false`), `min_width`, `min_height`,
    /// `max_width`, `max_height` (0: no limit), `window_mode` (`"windowed"`, `"borderless"` or `"maximized"`) and
    /// `vsync` (`"fifo"`, `"mailbox"` or `"immediate"`). Keys left out keep the defaults of
    /// [`WindowOptions::new`]; the options read are checked as [`validate`](Self::validate) checks them. Also
    /// `"...".parse::<WindowOptions>()`.
    ///
    /// ```
    /// use brightkiln::{SurfaceMode, WindowOptions};
    /// let o = WindowOptions::from_text(r#"{"width": 800, "height": 450, "surface": "follow"}"#).unwrap();
    /// assert_eq!((o.width, o.surface), (800, SurfaceMode::Follow.into()));
    /// assert_eq!(o.to_text().unwrap(), r#"{"width": 800, "height": 450, "surface": "follow"}"#);
    /// assert!(WindowOptions::from_text(r#"{"width": 800}"#).is_err()); // no height
    /// assert!(WindowOptions::from_text(r#"{"width": 8, "height": 8, "min_width": 9, "max_width": 5}"#).is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<WindowOptions, DataError> {
        let start = WindowRec::of(&WindowOptions::new(1, 1))?;
        Ok(read_obj(text, start, window_fields)?.options())
    }

    /// The options as one line of JSON, defaults left out (the size always written). Fails for options that
    /// [`validate`](Self::validate) refuses.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(&WindowRec::of(self)?, window_fields)
    }
}

impl FromStr for WindowOptions {
    type Err = DataError;
    fn from_str(s: &str) -> Result<Self, DataError> {
        WindowOptions::from_text(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_goes_round_and_unknown_keys_are_refused() {
        let b = BlitOptions {
            area: Some(Rect { x: 1, y: -2, w: 3, h: 4 }),
            pivot: (0.5, 1.5),
            scale: (-1.0, 3.25),
            angle: -45.5,
            flip_x: true,
            flip_y: true,
            alpha: 7,
            tint: Color::new(1, 2, 3, 4),
            blend: BlendMode::Add,
        };
        let t = b.to_text().unwrap();
        assert_eq!(BlitOptions::from_text(&t).unwrap(), b, "{t}");
        let e = BlitOptions::from_text(r#"{"flip": true}"#).unwrap_err();
        assert!(e.to_string().contains("unknown key \"flip\""), "{e}");
        assert!(BlitOptions::from_text(r#"{"blend": "multiply"}"#).is_err());
        assert!(BlitOptions::from_text(r#"{"tint": [1, 2, 3]}"#).is_err());
        assert!(BlitOptions::from_text("[]").is_err());
        let bad = BlitOptions { angle: f32::NAN, ..BlitOptions::default() };
        assert!(bad.to_text().is_err());

        let tb = TileBodyOptions { layer: 9, mask: 3, friction: 0.25, restitution: 1.0, user_data: u64::MAX };
        assert_eq!(TileBodyOptions::from_text(&tb.to_text().unwrap()).unwrap(), tb);
        assert!(TileBodyOptions::from_text(r#"{"user_data": -1}"#).is_err());
        assert!(TileBodyOptions { friction: -1.0, ..tb }.to_text().is_err());

        let w = WindowOptions {
            surface: 1,
            high_dpi: 0,
            resizable: 0,
            min_width: 10,
            min_height: 20,
            max_width: 30,
            max_height: 40,
            window_mode: 2,
            vsync: 1,
            ..WindowOptions::new(25, 35)
        };
        let t = w.to_text().unwrap();
        assert_eq!(WindowOptions::from_text(&t).unwrap(), w, "{t}");
        let e = WindowOptions::from_text(r#"{"width": 9, "height": 9, "window_mode": "exclusive"}"#).unwrap_err();
        assert!(e.to_string().contains("exclusive"), "{e}");
        assert!(WindowOptions::from_text(r#"{"width": 0, "height": 9}"#).is_err());
        assert!(WindowOptions { vsync: 3, ..w }.to_text().is_err());
        assert_eq!("{\"width\": 2, \"height\": 3}".parse::<WindowOptions>(), Ok(WindowOptions::new(2, 3)));
    }
}
