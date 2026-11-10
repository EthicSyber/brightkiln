//! Particle presets: an [`EmitterConfig`] written out as text, to keep effects in files and load them back.
//!
//! The format is brightkiln's own, one setting per line:
//!
//! ```text
//! brightkiln particles 1
//! # A puff of smoke that drifts up and fades.
//! shape circle 6
//! rate 30
//! life 1 2            # (min, max): each particle draws its own value
//! speed 10 30
//! spread 40
//! gravity 0 -20       # x y
//! drag 0.5
//! size_start 4 6
//! size_end 12 16
//! colors 5a5a5ac8 3c3c3c00
//! ```
//!
//! - The first line that is not blank or a comment is `brightkiln particles 1`. `#` starts a comment, which runs to
//!   the end of the line. Blank lines are skipped. Words are separated by spaces or tabs.
//! - Then each line is a setting's name and its value(s); settings may come in any order, each at most once, and a
//!   setting left out keeps its default (see [`EmitterConfig::default`]).
//! - Numbers are decimal (`2`, `0.5`, `-20`, `1e3`); `burst` and `max_particles` take whole numbers.
//! - `shape point`, `shape rect W H`, `shape circle R`, `shape ring R` or `shape line LEN`.
//! - `rate`, `burst`, `duration`, `max_particles`, `direction`, `spread` and `drag` take one number.
//! - `life`, `speed`, `size_start`, `size_end`, `spin` and `rotation` take `MIN MAX`, or one number for both.
//! - `gravity X Y`.
//! - `colors` takes 1 to 4 colour stops, each 8 hex digits `RRGGBBAA` (any case).
//! - `space world` or `space local`.
//! - `collision off`, `collision die` or `collision bounce`; `restitution` and `friction` take one number, 0 to 1;
//!   `collision_mask` takes 8 hex digits (`ffffffff` is every layer).
//!
//! Each value must be within the limits [`EmitterConfig`] lists; a wrong line is reported with its number (from 1).
//! Colour stops past the last one given copy the last one (as [`EmitterConfig::default`] and the Python
//! `EmitterConfig.colors` setter do).

use crate::collide::Vec2;
use crate::particles::{
    Collision, EmitterConfig, Space, SpawnShape, BK_MAX_COLOR_STOPS, BK_MAX_PARTICLES, BK_MAX_PARTICLE_LIFE,
    BK_MAX_PARTICLE_VALUE,
};
use crate::Color;
use std::fmt;
use std::path::Path;

const HEADER: &str = "brightkiln particles 1";

/// The settings' names, in the order [`EmitterConfig::to_text`] writes them.
const NAMES: [&str; 21] = [
    "shape",
    "rate",
    "burst",
    "duration",
    "max_particles",
    "life",
    "speed",
    "direction",
    "spread",
    "gravity",
    "drag",
    "size_start",
    "size_end",
    "spin",
    "rotation",
    "colors",
    "space",
    "collision",
    "restitution",
    "friction",
    "collision_mask",
];

/// Why particle preset text could not be read or written.
///
/// ```
/// use brightkiln::particles::{EmitterConfig, PresetError};
/// let text = "brightkiln particles 1\nrate 30\nlife 2 1\n";
/// match EmitterConfig::from_text(text) {
///     Err(PresetError::Parse { line, message }) => {
///         assert_eq!(line, 3);
///         assert!(message.contains("min above max"));
///     }
///     other => panic!("{other:?}"),
/// }
/// assert!(matches!(EmitterConfig::load("/no/such/dir/sparks.txt"), Err(PresetError::Io(_))));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetError {
    /// Text that is not a valid preset: the line (from 1) and what is wrong.
    Parse {
        /// The line, from 1.
        line: usize,
        /// What is wrong.
        message: String,
    },
    /// A file could not be read or written.
    Io(String),
}

impl fmt::Display for PresetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PresetError::Parse { line, message } => write!(f, "particle preset line {line}: {message}"),
            PresetError::Io(e) => write!(f, "particle preset file: {e}"),
        }
    }
}

impl std::error::Error for PresetError {}

/// A number as the text writes it: the shortest decimal that reads back to the same `f32` (`-0` keeps its sign).
fn num(v: f32) -> String {
    format!("{v}")
}

fn pair_text(p: (f32, f32)) -> String {
    if p.0.to_bits() == p.1.to_bits() {
        num(p.0)
    } else {
        format!("{} {}", num(p.0), num(p.1))
    }
}

fn hex(c: Color) -> String {
    format!("{:08x}", c.to_u32())
}

fn parse_num(w: &str) -> Result<f32, String> {
    let ok = !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b));
    match w.parse::<f32>() {
        Ok(v) if ok && v.is_finite() => Ok(v),
        _ => Err(format!("\"{w}\" is not a finite number")),
    }
}

fn parse_whole(w: &str) -> Result<u32, String> {
    if w.is_empty() || !w.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("\"{w}\" is not a whole number"));
    }
    w.parse::<u32>().map_err(|_| format!("{w} is too big"))
}

fn count(name: &str, args: &[&str], want: &str, ok: impl Fn(usize) -> bool) -> Result<(), String> {
    if ok(args.len()) {
        Ok(())
    } else {
        Err(format!("{name} takes {want}, not {} value(s)", args.len()))
    }
}

fn one(name: &str, args: &[&str]) -> Result<f32, String> {
    count(name, args, "one number", |n| n == 1)?;
    parse_num(args[0])
}

fn pair(name: &str, args: &[&str]) -> Result<(f32, f32), String> {
    count(name, args, "MIN MAX or one number", |n| n == 1 || n == 2)?;
    let lo = parse_num(args[0])?;
    let hi = if args.len() == 2 { parse_num(args[1])? } else { lo };
    if lo > hi {
        return Err(format!("{name} has min above max ({lo} > {hi})"));
    }
    Ok((lo, hi))
}

fn within(name: &str, v: f32, lo: f32, hi: f32) -> Result<(), String> {
    if v >= lo && v <= hi {
        Ok(())
    } else {
        Err(format!("{name} must be {lo} to {hi}, not {v}"))
    }
}

fn pair_within(name: &str, p: (f32, f32), lo: f32, hi: f32) -> Result<(), String> {
    within(name, p.0, lo, hi)?;
    within(name, p.1, lo, hi)
}

fn shape_of(args: &[&str]) -> Result<SpawnShape, String> {
    let m = BK_MAX_PARTICLE_VALUE;
    let (kind, sizes) = args.split_first().ok_or("shape takes point, rect W H, circle R, ring R or line LEN")?;
    let need = match *kind {
        "point" => 0,
        "rect" => 2,
        "circle" | "ring" | "line" => 1,
        k => return Err(format!("\"{k}\" is not a shape (point, rect, circle, ring, line)")),
    };
    if sizes.len() != need {
        return Err(format!("shape {kind} takes {need} size(s), not {}", sizes.len()));
    }
    let mut v = [0.0f32; 2];
    for (i, w) in sizes.iter().enumerate() {
        v[i] = parse_num(w)?;
        within("a shape size", v[i], 0.0, m)?;
    }
    Ok(match *kind {
        "point" => SpawnShape::Point,
        "rect" => SpawnShape::Rect { w: v[0], h: v[1] },
        "circle" => SpawnShape::Circle { r: v[0] },
        "ring" => SpawnShape::Ring { r: v[0] },
        _ => SpawnShape::Line { len: v[0] },
    })
}

fn color_of(w: &str) -> Result<Color, String> {
    if w.len() != 8 || !w.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("\"{w}\" is not a colour (8 hex digits RRGGBBAA, such as ff8000ff)"));
    }
    u32::from_str_radix(w, 16).map(Color::from_u32).map_err(|e| e.to_string())
}

/// Applies one setting line to `cfg`, checking its limits.
fn apply(cfg: &mut EmitterConfig, name: &str, args: &[&str]) -> Result<(), String> {
    let m = BK_MAX_PARTICLE_VALUE;
    let life = BK_MAX_PARTICLE_LIFE;
    match name {
        "shape" => cfg.shape = shape_of(args)?,
        "rate" => {
            cfg.rate = one(name, args)?;
            within(name, cfg.rate, 0.0, m)?;
        }
        "burst" | "max_particles" => {
            count(name, args, "one whole number", |n| n == 1)?;
            let v = parse_whole(args[0])?;
            let lo = if name == "burst" { 0 } else { 1 };
            if !(lo..=BK_MAX_PARTICLES).contains(&v) {
                return Err(format!("{name} must be {lo} to {BK_MAX_PARTICLES}, not {v}"));
            }
            *(if name == "burst" { &mut cfg.burst } else { &mut cfg.max_particles }) = v;
        }
        "duration" => {
            cfg.duration = one(name, args)?;
            within(name, cfg.duration, 0.0, life)?;
        }
        "life" => {
            let p = pair(name, args)?;
            if p.0 <= 0.0 || p.1 > life {
                return Err(format!("life must be above 0 and at most {life} seconds"));
            }
            cfg.life = p;
        }
        "speed" | "size_start" | "size_end" => {
            let p = pair(name, args)?;
            pair_within(name, p, 0.0, m)?;
            match name {
                "speed" => cfg.speed = p,
                "size_start" => cfg.size_start = p,
                _ => cfg.size_end = p,
            }
        }
        "spin" | "rotation" => {
            let p = pair(name, args)?;
            pair_within(name, p, -m, m)?;
            *(if name == "spin" { &mut cfg.spin } else { &mut cfg.rotation }) = p;
        }
        "direction" => cfg.direction = one(name, args)?,
        "spread" => {
            cfg.spread = one(name, args)?;
            within(name, cfg.spread, 0.0, 360.0)?;
        }
        "drag" => {
            cfg.drag = one(name, args)?;
            within(name, cfg.drag, 0.0, m)?;
        }
        "gravity" => {
            count(name, args, "X Y", |n| n == 2)?;
            let (x, y) = (parse_num(args[0])?, parse_num(args[1])?);
            within(name, x, -m, m)?;
            within(name, y, -m, m)?;
            cfg.gravity = Vec2::new(x, y);
        }
        "colors" => {
            count(name, args, "1 to 4 colours", |n| (1..=BK_MAX_COLOR_STOPS).contains(&n))?;
            let mut cs = [Color::new(0, 0, 0, 0); BK_MAX_COLOR_STOPS];
            for (i, c) in cs.iter_mut().enumerate() {
                *c = color_of(args[i.min(args.len() - 1)])?;
            }
            cfg.colors = cs;
            cfg.color_count = args.len() as u8;
        }
        "space" => {
            count(name, args, "world or local", |n| n == 1)?;
            cfg.space = match args[0] {
                "world" => Space::World,
                "local" => Space::Local,
                w => return Err(format!("\"{w}\" is not a space (world, local)")),
            };
        }
        "collision" => {
            count(name, args, "off, die or bounce", |n| n == 1)?;
            cfg.collision = match args[0] {
                "off" => Collision::Off,
                "die" => Collision::Die,
                "bounce" => Collision::Bounce,
                w => return Err(format!("\"{w}\" is not a collision (off, die, bounce)")),
            };
        }
        "restitution" | "friction" => {
            let v = one(name, args)?;
            within(name, v, 0.0, 1.0)?;
            *(if name == "restitution" { &mut cfg.restitution } else { &mut cfg.friction }) = v;
        }
        "collision_mask" => {
            count(name, args, "8 hex digits", |n| n == 1)?;
            let w = args[0];
            if w.len() != 8 || !w.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("\"{w}\" is not a mask (8 hex digits, such as ffffffff)"));
            }
            cfg.collision_mask = u32::from_str_radix(w, 16).map_err(|e| e.to_string())?;
        }
        _ => return Err(format!("\"{name}\" is not a setting ({})", NAMES.join(", "))),
    }
    Ok(())
}

impl EmitterConfig {
    /// The config as particle preset text (see the format in [`EmitterConfig::from_text`]): every setting, one per
    /// line, in a fixed order, with numbers written so they read back exactly. Pairs whose min and max are the same
    /// are written as one number, and only the `color_count` colour stops in use are written.
    ///
    /// A config that [`validate`](Self::validate) refuses is still written, but does not read back.
    ///
    /// ```
    /// use brightkiln::particles::{EmitterConfig, SpawnShape};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.shape = SpawnShape::Ring { r: 12.5 };
    /// cfg.speed = (40.0, 80.0);
    /// let text = cfg.to_text();
    /// assert!(text.starts_with("brightkiln particles 1\nshape ring 12.5\n"));
    /// assert!(text.contains("\nspeed 40 80\n"));
    /// assert!(text.contains("\nlife 1\n")); // min = max
    /// assert!(text.contains("\ncolors ffffffff\nspace world\n"));
    /// assert!(text.ends_with("\ncollision off\nrestitution 0.5\nfriction 0\ncollision_mask ffffffff\n"));
    /// assert_eq!(EmitterConfig::from_text(&text).unwrap(), cfg);
    /// ```
    pub fn to_text(&self) -> String {
        let shape = match self.shape {
            SpawnShape::Point => "point".to_string(),
            SpawnShape::Rect { w, h } => format!("rect {} {}", num(w), num(h)),
            SpawnShape::Circle { r } => format!("circle {}", num(r)),
            SpawnShape::Ring { r } => format!("ring {}", num(r)),
            SpawnShape::Line { len } => format!("line {}", num(len)),
        };
        let n = (self.color_count as usize).clamp(1, BK_MAX_COLOR_STOPS);
        let colors: Vec<String> = self.colors[..n].iter().map(|&c| hex(c)).collect();
        let space = match self.space {
            Space::World => "world",
            Space::Local => "local",
        };
        let collision = match self.collision {
            Collision::Off => "off",
            Collision::Die => "die",
            Collision::Bounce => "bounce",
        };
        let values = [
            shape,
            num(self.rate),
            self.burst.to_string(),
            num(self.duration),
            self.max_particles.to_string(),
            pair_text(self.life),
            pair_text(self.speed),
            num(self.direction),
            num(self.spread),
            format!("{} {}", num(self.gravity.x), num(self.gravity.y)),
            num(self.drag),
            pair_text(self.size_start),
            pair_text(self.size_end),
            pair_text(self.spin),
            pair_text(self.rotation),
            colors.join(" "),
            space.to_string(),
            collision.to_string(),
            num(self.restitution),
            num(self.friction),
            format!("{:08x}", self.collision_mask),
        ];
        let mut s = format!("{HEADER}\n");
        for (name, value) in NAMES.iter().zip(values) {
            s += &format!("{name} {value}\n");
        }
        s
    }

    /// A config read from particle preset text. The first line that is not blank or a comment is
    /// `brightkiln particles 1`; then one setting per line, in any order, each at most once. Settings left out keep
    /// their defaults, and `#` starts a comment:
    ///
    /// ```text
    /// brightkiln particles 1
    /// shape rect 40 4          # point, rect W H, circle R, ring R, line LEN
    /// rate 120                 # one number: rate, burst, duration, max_particles, direction, spread, drag
    /// life 0.5 1.5             # MIN MAX, or one number for both: life, speed, size_start, size_end, spin, rotation
    /// gravity 0 300            # X Y
    /// colors ffd040ff ff400000 # 1 to 4 stops, RRGGBBAA
    /// space local              # world or local
    /// collision bounce         # off, die or bounce
    /// restitution 0.4          # 0 to 1, as is friction
    /// collision_mask 00000003  # 8 hex digits
    /// ```
    ///
    /// Every value is checked against the limits [`EmitterConfig`] lists, so a config read back always passes
    /// [`validate`](Self::validate). Colour stops past the last one given copy it. Any error is
    /// [`PresetError::Parse`] with the line (from 1) and what is wrong.
    ///
    /// ```
    /// use brightkiln::particles::{EmitterConfig, PresetError, SpawnShape};
    /// use brightkiln::Color;
    ///
    /// let text = "brightkiln particles 1\n\nshape circle 6   # a puff\nlife 1 2\ncolors 5a5a5ac8 3c3c3c00\n";
    /// let cfg = EmitterConfig::from_text(text).unwrap();
    /// assert_eq!(cfg.shape, SpawnShape::Circle { r: 6.0 });
    /// assert_eq!(cfg.life, (1.0, 2.0));
    /// assert_eq!(cfg.color_count, 2);
    /// assert_eq!(cfg.colors[3], Color::new(0x3c, 0x3c, 0x3c, 0)); // the last stop, copied
    /// assert_eq!(cfg.rate, EmitterConfig::default().rate); // left out: the default
    ///
    /// let bad = EmitterConfig::from_text("brightkiln particles 1\nspread 400\n");
    /// assert_eq!(bad, Err(PresetError::Parse { line: 2, message: "spread must be 0 to 360, not 400".into() }));
    /// ```
    pub fn from_text(text: &str) -> Result<EmitterConfig, PresetError> {
        let err = |line: usize, message: String| PresetError::Parse { line, message };
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i + 1, l.split('#').next().unwrap_or("").split_whitespace().collect::<Vec<_>>()))
            .filter(|(_, words)| !words.is_empty());
        match lines.next() {
            Some((_, w)) if w == ["brightkiln", "particles", "1"] => {}
            Some((n, w)) if w.len() == 3 && w[..2] == ["brightkiln", "particles"] => {
                return Err(err(n, format!("version {} is not supported (expected \"{HEADER}\")", w[2])));
            }
            Some((n, _)) => return Err(err(n, format!("expected \"{HEADER}\""))),
            None => return Err(err(1, format!("empty text (expected \"{HEADER}\")"))),
        }
        let mut cfg = EmitterConfig::default();
        let mut seen = [0usize; NAMES.len()];
        for (n, words) in lines {
            let (name, args) = (words[0], &words[1..]);
            if let Some(i) = NAMES.iter().position(|&x| x == name) {
                if seen[i] > 0 {
                    return Err(err(n, format!("{name} is set twice (first on line {})", seen[i])));
                }
                seen[i] = n;
            }
            apply(&mut cfg, name, args).map_err(|m| err(n, m))?;
        }
        debug_assert!(cfg.validate().is_ok());
        Ok(cfg)
    }

    /// Read a config from a particle preset text file (see [`from_text`](Self::from_text)).
    ///
    /// ```
    /// # use brightkiln::particles::{EmitterConfig, PresetError};
    /// let path = std::env::temp_dir().join(format!("brightkiln_doc_preset_load_{}.txt", std::process::id()));
    /// std::fs::write(&path, "brightkiln particles 1\nrate 5\n").unwrap();
    /// assert_eq!(EmitterConfig::load(&path).unwrap().rate, 5.0);
    /// std::fs::remove_file(&path).unwrap();
    /// assert!(matches!(EmitterConfig::load(&path), Err(PresetError::Io(_))));
    /// ```
    pub fn load(path: impl AsRef<Path>) -> Result<EmitterConfig, PresetError> {
        let text = std::fs::read_to_string(path).map_err(|e| PresetError::Io(e.to_string()))?;
        Self::from_text(&text)
    }

    /// Save the config to a particle preset text file (see [`to_text`](Self::to_text)).
    ///
    /// ```
    /// # use brightkiln::particles::EmitterConfig;
    /// let path = std::env::temp_dir().join(format!("brightkiln_doc_preset_save_{}.txt", std::process::id()));
    /// let mut cfg = EmitterConfig::default();
    /// cfg.drag = 0.25;
    /// cfg.save(&path).unwrap();
    /// assert_eq!(EmitterConfig::load(&path).unwrap(), cfg);
    /// std::fs::remove_file(&path).unwrap();
    /// ```
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), PresetError> {
        std::fs::write(path, self.to_text()).map_err(|e| PresetError::Io(e.to_string()))
    }
}
