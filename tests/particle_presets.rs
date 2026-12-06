//! Particle preset text: exact round trips, every error with its line number, and fuzz-style properties (random
//! configs round-trip bit for bit; random and mangled text never panics, and whatever loads is valid and stable).
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::collide::Vec2;
use brightkiln::particles::{Collision, EmitterConfig, PresetError, Space, SpawnShape, BK_MAX_COLOR_STOPS};
use brightkiln::Color;
use proptest::prelude::*;

const HEAD: &str = "brightkiln particles 1\n";

/// Stops past `color_count` copy the last used one, as text reads them back.
fn normalised(mut cfg: EmitterConfig) -> EmitterConfig {
    let n = cfg.color_count as usize;
    let last = cfg.colors[n - 1];
    for c in cfg.colors.iter_mut().take(BK_MAX_COLOR_STOPS).skip(n) {
        *c = last;
    }
    cfg
}

fn same_bits(a: &EmitterConfig, b: &EmitterConfig) -> bool {
    // PartialEq treats -0 and 0 as equal; the text keeps the sign, so compare the written text too.
    a == b && a.to_text() == b.to_text()
}

fn parse_err(text: &str) -> (usize, String) {
    match EmitterConfig::from_text(text) {
        Err(PresetError::Parse { line, message }) => (line, message),
        other => panic!("expected a parse error for {text:?}, got {other:?}"),
    }
}

#[test]
fn default_text_is_exact() {
    let text = EmitterConfig::default().to_text();
    let want = "brightkiln particles 1\nshape point\nrate 10\nburst 0\nduration 0\nmax_particles 256\nlife 1\n\
                speed 50\ndirection 270\nspread 0\ngravity 0 0\ndrag 0\nsize_start 4\nsize_end 4\nspin 0\nrotation 0\n\
                colors ffffffff\nspace world\ncollision off\nrestitution 0.5\nfriction 0\ncollision_mask ffffffff\n";
    assert_eq!(text, want);
    assert_eq!(EmitterConfig::from_text(HEAD).unwrap(), EmitterConfig::default());
}

#[test]
fn every_setting_reads() {
    let text = "  # leading comment\n\nbrightkiln   particles 1   # header\n\
                shape rect 40 4\nrate 120.5\nburst 7\nduration 2\nmax_particles 1000\nlife 0.5 1.5\nspeed 0 1e3\n\
                direction -90\nspread 360\ngravity -3 300\ndrag 0.25\nsize_start 2 3\nsize_end 0\n\
                spin -45 45\nrotation 10\n\tcolors FFD040ff ff400000 00000000\nspace local\n\
                collision bounce\nrestitution 0.25\nfriction 1\ncollision_mask 0000000A\n";
    let cfg = EmitterConfig::from_text(text).unwrap();
    let want = EmitterConfig {
        shape: SpawnShape::Rect { w: 40.0, h: 4.0 },
        rate: 120.5,
        burst: 7,
        duration: 2.0,
        max_particles: 1000,
        life: (0.5, 1.5),
        speed: (0.0, 1000.0),
        direction: -90.0,
        spread: 360.0,
        gravity: Vec2::new(-3.0, 300.0),
        drag: 0.25,
        size_start: (2.0, 3.0),
        size_end: (0.0, 0.0),
        spin: (-45.0, 45.0),
        rotation: (10.0, 10.0),
        colors: [
            Color::new(255, 208, 64, 255),
            Color::new(255, 64, 0, 0),
            Color::new(0, 0, 0, 0),
            Color::new(0, 0, 0, 0),
        ],
        color_count: 3,
        space: Space::Local,
        collision: Collision::Bounce,
        restitution: 0.25,
        friction: 1.0,
        collision_mask: 10,
    };
    assert_eq!(cfg, want);
    for (shape, line) in [
        (SpawnShape::Point, "shape point"),
        (SpawnShape::Circle { r: 6.0 }, "shape circle 6"),
        (SpawnShape::Ring { r: 0.5 }, "shape ring 0.5"),
        (SpawnShape::Line { len: 100.0 }, "shape line 100"),
    ] {
        let c = EmitterConfig { shape, ..EmitterConfig::default() };
        assert!(c.to_text().contains(&format!("\n{line}\n")));
        assert_eq!(EmitterConfig::from_text(&format!("{HEAD}{line}\n")).unwrap(), c);
    }
}

#[test]
fn errors_name_the_line() {
    let cases: &[(&str, usize, &str)] = &[
        ("", 1, "empty text"),
        ("# only a comment\n", 1, "empty text"),
        ("\nrate 3\n", 2, "expected \"brightkiln particles 1\""),
        ("brightkiln particles 2\n", 1, "version 2 is not supported"),
        ("brightkiln tiles 1\n", 1, "expected"),
        ("brightkiln particles 1\nrate 1\n\nwind 3\n", 4, "\"wind\" is not a setting"),
        ("brightkiln particles 1\nrate 1\nrate 2\n", 3, "rate is set twice (first on line 2)"),
        ("brightkiln particles 1\nrate\n", 2, "rate takes one number, not 0 value(s)"),
        ("brightkiln particles 1\nrate 1 2\n", 2, "rate takes one number"),
        ("brightkiln particles 1\nrate fast\n", 2, "\"fast\" is not a finite number"),
        ("brightkiln particles 1\nrate inf\n", 2, "not a finite number"),
        ("brightkiln particles 1\nrate nan\n", 2, "not a finite number"),
        ("brightkiln particles 1\nrate 1e40\n", 2, "not a finite number"),
        ("brightkiln particles 1\nrate -1\n", 2, "rate must be 0 to 1000000, not -1"),
        ("brightkiln particles 1\nburst 2.5\n", 2, "\"2.5\" is not a whole number"),
        ("brightkiln particles 1\nburst -1\n", 2, "not a whole number"),
        ("brightkiln particles 1\nburst 99999999999\n", 2, "is too big"),
        ("brightkiln particles 1\nburst 300000\n", 2, "burst must be 0 to 262144"),
        ("brightkiln particles 1\nmax_particles 0\n", 2, "max_particles must be 1 to 262144, not 0"),
        ("brightkiln particles 1\nduration 4000\n", 2, "duration must be 0 to 3600"),
        ("brightkiln particles 1\nlife 0\n", 2, "life must be above 0"),
        ("brightkiln particles 1\nlife 2 1\n", 2, "life has min above max (2 > 1)"),
        ("brightkiln particles 1\nlife 1 2 3\n", 2, "life takes MIN MAX or one number, not 3"),
        ("brightkiln particles 1\nspeed -1 2\n", 2, "speed must be 0 to 1000000"),
        ("brightkiln particles 1\nspin -2000000 0\n", 2, "spin must be -1000000 to 1000000"),
        ("brightkiln particles 1\nspread 361\n", 2, "spread must be 0 to 360, not 361"),
        ("brightkiln particles 1\ndrag -0.5\n", 2, "drag must be 0 to 1000000"),
        ("brightkiln particles 1\ngravity 1\n", 2, "gravity takes X Y, not 1"),
        ("brightkiln particles 1\ngravity 0 2e6\n", 2, "gravity must be"),
        ("brightkiln particles 1\nshape\n", 2, "shape takes point"),
        ("brightkiln particles 1\nshape blob 3\n", 2, "\"blob\" is not a shape"),
        ("brightkiln particles 1\nshape rect 3\n", 2, "shape rect takes 2 size(s), not 1"),
        ("brightkiln particles 1\nshape point 3\n", 2, "shape point takes 0 size(s)"),
        ("brightkiln particles 1\nshape circle -3\n", 2, "a shape size must be 0 to 1000000"),
        ("brightkiln particles 1\ncolors\n", 2, "colors takes 1 to 4 colours, not 0"),
        ("brightkiln particles 1\ncolors 1 2 3 4 5\n", 2, "colors takes 1 to 4 colours, not 5"),
        ("brightkiln particles 1\ncolors ff0000\n", 2, "\"ff0000\" is not a colour"),
        ("brightkiln particles 1\ncolors +f0000ff\n", 2, "is not a colour"),
        ("brightkiln particles 1\nspace up\n", 2, "\"up\" is not a space (world, local)"),
        ("brightkiln particles 1\nspace\n", 2, "space takes world or local"),
        ("brightkiln particles 1\ncollision stick\n", 2, "\"stick\" is not a collision (off, die, bounce)"),
        ("brightkiln particles 1\ncollision\n", 2, "collision takes off, die or bounce"),
        ("brightkiln particles 1\nrestitution 1.5\n", 2, "restitution must be 0 to 1, not 1.5"),
        ("brightkiln particles 1\nfriction -1\n", 2, "friction must be 0 to 1, not -1"),
        ("brightkiln particles 1\nfriction 0 1\n", 2, "friction takes one number"),
        ("brightkiln particles 1\ncollision_mask 3\n", 2, "\"3\" is not a mask (8 hex digits"),
        ("brightkiln particles 1\ncollision_mask fffffff\n", 2, "is not a mask"),
        ("brightkiln particles 1\ncollision_mask\n", 2, "collision_mask takes 8 hex digits"),
        ("brightkiln particles 1\ncollision die\ncollision die\n", 3, "collision is set twice"),
    ];
    for &(text, line, msg) in cases {
        let (l, m) = parse_err(text);
        assert_eq!(l, line, "{text:?}: {m}");
        assert!(m.contains(msg), "{text:?}: {m:?} lacks {msg:?}");
    }
    let e = EmitterConfig::from_text("brightkiln particles 1\nspread 400\n").unwrap_err();
    assert_eq!(e.to_string(), "particle preset line 2: spread must be 0 to 360, not 400");
}

#[test]
fn files_round_trip_and_report_io() {
    let dir = std::env::temp_dir().join(format!("bk_presets_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sparks.txt");
    let cfg = EmitterConfig { rate: 0.1, drag: 1.0 / 3.0, ..EmitterConfig::default() };
    cfg.save(&path).unwrap();
    assert_eq!(EmitterConfig::load(&path).unwrap(), cfg);
    std::fs::write(&path, "brightkiln particles 1\nrate x\n").unwrap();
    assert!(matches!(EmitterConfig::load(&path), Err(PresetError::Parse { line: 2, .. })));
    let e = EmitterConfig::load(dir.join("missing.txt")).unwrap_err();
    assert!(matches!(e, PresetError::Io(_)) && e.to_string().starts_with("particle preset file: "));
    assert!(matches!(cfg.save(dir.join("no/such/dir.txt")), Err(PresetError::Io(_))));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn awkward_numbers_read_back_exactly() {
    let tiny = f32::from_bits(1); // the smallest subnormal
    let cfg = EmitterConfig {
        rate: 0.1,
        duration: tiny,
        direction: -f32::MAX,
        drag: -0.0,
        speed: (1.0 / 3.0, 1_000_000.0),
        gravity: Vec2::new(-0.0, 1e-30),
        ..EmitterConfig::default()
    };
    assert!(cfg.validate().is_ok());
    let back = EmitterConfig::from_text(&cfg.to_text()).unwrap();
    assert!(same_bits(&back, &cfg));
    assert_eq!(back.drag.to_bits(), (-0.0f32).to_bits());
    assert_eq!(back.duration.to_bits(), 1);
}

fn pair(lo: f32, hi: f32) -> impl Strategy<Value = (f32, f32)> {
    (lo..hi, lo..hi, any::<bool>()).prop_map(|(a, b, same)| {
        if same {
            (a, a)
        } else if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    })
}

fn shape() -> impl Strategy<Value = SpawnShape> {
    let m = 1_000_000f32;
    prop_oneof![
        Just(SpawnShape::Point),
        (0f32..m, 0f32..m).prop_map(|(w, h)| SpawnShape::Rect { w, h }),
        (0f32..m).prop_map(|r| SpawnShape::Circle { r }),
        (0f32..m).prop_map(|r| SpawnShape::Ring { r }),
        (0f32..m).prop_map(|len| SpawnShape::Line { len }),
    ]
}

/// Valid configs over the whole of every range (not just the comfortable middle).
fn config() -> impl Strategy<Value = EmitterConfig> {
    let m = 1_000_000f32;
    (
        (shape(), 0f32..m, 0u32..=262_144, prop_oneof![Just(0.0f32), 0f32..3600.0], 1u32..=262_144),
        (pair(1e-6, 3600.0), pair(0.0, m), any::<f32>().prop_filter("finite", |v| v.is_finite()), 0f32..=360.0),
        (-m..m, -m..m, 0f32..m, pair(0.0, m), pair(0.0, m)),
        (pair(-m, m), pair(-m, m), any::<[u8; 16]>(), 1u8..=4, any::<bool>()),
        (
            prop_oneof![Just(Collision::Off), Just(Collision::Die), Just(Collision::Bounce)],
            prop_oneof![Just(0.0f32), Just(1.0f32), 0f32..=1.0],
            prop_oneof![Just(0.0f32), Just(1.0f32), 0f32..=1.0],
            any::<u32>(),
        ),
    )
        .prop_map(|(a, b, c, d, e)| {
            let mut cfg = EmitterConfig::default();
            (cfg.shape, cfg.rate, cfg.burst, cfg.duration, cfg.max_particles) = a;
            (cfg.life, cfg.speed, cfg.direction, cfg.spread) = b;
            cfg.gravity = Vec2::new(c.0, c.1);
            (cfg.drag, cfg.size_start, cfg.size_end) = (c.2, c.3, c.4);
            (cfg.spin, cfg.rotation) = (d.0, d.1);
            for (i, col) in cfg.colors.iter_mut().enumerate() {
                let q = &d.2[i * 4..i * 4 + 4];
                *col = Color { r: q[0], g: q[1], b: q[2], a: q[3] };
            }
            cfg.color_count = d.3;
            cfg.space = if d.4 { Space::Local } else { Space::World };
            (cfg.collision, cfg.restitution, cfg.friction, cfg.collision_mask) = e;
            cfg
        })
}

/// Words that look like preset text, for building nearly-right lines.
fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::sample::select(vec![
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
            "off",
            "die",
            "bounce",
            "point",
            "rect",
            "circle",
            "ring",
            "line",
            "world",
            "local",
            "#",
            "brightkiln",
            "particles",
            "1",
            "0",
            "-0",
            "1e9",
            "nan",
            "inf",
            "ff8000ff",
            "-",
            ".",
            "e",
        ])
        .prop_map(String::from),
        any::<f32>().prop_map(|v| v.to_string()),
        any::<u32>().prop_map(|v| v.to_string()),
        "[ -~]{0,10}",
    ]
}

fn line() -> impl Strategy<Value = String> {
    prop::collection::vec(word(), 0..5).prop_map(|w| w.join(" "))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn valid_configs_round_trip_bit_for_bit(cfg in config()) {
        prop_assert!(cfg.validate().is_ok());
        let text = cfg.to_text();
        let back = EmitterConfig::from_text(&text).unwrap();
        prop_assert!(same_bits(&back, &normalised(cfg)));
        prop_assert_eq!(back.to_text(), text);
    }

    #[test]
    fn settings_in_any_order_with_comments_read_the_same(cfg in config(), order in Just((0..21).collect::<Vec<usize>>()).prop_shuffle(), keep in prop::collection::vec(any::<bool>(), 21)) {
        let text = cfg.to_text();
        let lines: Vec<&str> = text.lines().skip(1).collect();
        let mut out = String::from("# a preset\n\n brightkiln particles 1 # header\n");
        let mut want = EmitterConfig::default();
        for &i in &order {
            if keep[i] {
                out += &format!("  {}\t# setting {i}\n\n", lines[i]);
                let one = EmitterConfig::from_text(&format!("{HEAD}{}\n", lines[i])).unwrap();
                apply_one(&mut want, &one, i);
            }
        }
        let back = EmitterConfig::from_text(&out).unwrap();
        prop_assert!(same_bits(&back, &want));
    }

    #[test]
    fn random_text_never_panics(text in "\\PC{0,200}") {
        if let Ok(cfg) = EmitterConfig::from_text(&text) {
            prop_assert!(cfg.validate().is_ok());
        }
    }

    #[test]
    fn nearly_right_text_loads_valid_and_stable(lines in prop::collection::vec(line(), 0..12)) {
        let text = format!("{HEAD}{}", lines.join("\n"));
        match EmitterConfig::from_text(&text) {
            Ok(cfg) => {
                prop_assert!(cfg.validate().is_ok());
                let again = EmitterConfig::from_text(&cfg.to_text()).unwrap();
                prop_assert!(same_bits(&again, &cfg));
            }
            Err(PresetError::Parse { line, message }) => {
                prop_assert!((2..=lines.len() + 1).contains(&line), "line {} of {}", line, lines.len() + 1);
                prop_assert!(!message.is_empty());
            }
            Err(e) => prop_assert!(false, "{:?}", e),
        }
    }

    #[test]
    fn a_mangled_line_is_reported_where_it_is(cfg in config(), at in 0usize..21, junk in "[g-z]{1,8}") {
        let text = cfg.to_text();
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        lines[at + 1] = format!("{} {junk}", lines[at + 1]);
        let r = EmitterConfig::from_text(&lines.join("\n"));
        // Extra words are always an error, except an extra colour stop or a pair's second number (never letters).
        match r {
            Err(PresetError::Parse { line, .. }) => prop_assert_eq!(line, at + 2),
            other => prop_assert!(false, "{:?}", other),
        }
    }
}

/// Copies setting `i` (in `to_text` order) from `src` into `dst`.
fn apply_one(dst: &mut EmitterConfig, src: &EmitterConfig, i: usize) {
    match i {
        0 => dst.shape = src.shape,
        1 => dst.rate = src.rate,
        2 => dst.burst = src.burst,
        3 => dst.duration = src.duration,
        4 => dst.max_particles = src.max_particles,
        5 => dst.life = src.life,
        6 => dst.speed = src.speed,
        7 => dst.direction = src.direction,
        8 => dst.spread = src.spread,
        9 => dst.gravity = src.gravity,
        10 => dst.drag = src.drag,
        11 => dst.size_start = src.size_start,
        12 => dst.size_end = src.size_end,
        13 => dst.spin = src.spin,
        14 => dst.rotation = src.rotation,
        15 => (dst.colors, dst.color_count) = (src.colors, src.color_count),
        16 => dst.space = src.space,
        17 => dst.collision = src.collision,
        18 => dst.restitution = src.restitution,
        19 => dst.friction = src.friction,
        _ => dst.collision_mask = src.collision_mask,
    }
}
