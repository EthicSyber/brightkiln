#![no_main]
//! Profiles built from fuzzed chromaticities and curves: building never panics, a built profile reads back equal
//! from its own bytes, and transforms with it run.
use brightkiln::imaging::color::{Curve, Primaries, Profile, ProfileInfo, Transform};
use brightkiln::imaging::{PixelFormat, Raster, Runner};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut it = data.iter().copied();
    let mut f = || {
        let a = it.next().unwrap_or(0) as u16;
        let b = it.next().unwrap_or(0) as u16;
        ((a << 8) | b) as f64 / 65535.0
    };
    let pts = [[f(), f()], [f(), f()], [f(), f()], [f(), f()]];
    let prim = Primaries { white: pts[0], red: pts[1], green: pts[2], blue: pts[3] };
    let kind = (f() * 7.0) as u8;
    let curve = match kind {
        0 => Curve::Identity,
        1 => Curve::Gamma(f() * 8.0),
        2 => Curve::Sampled((0..2 + (f() * 40.0) as usize).map(|_| (f() * 65535.0) as u16).collect()),
        k => {
            let mut params = [0.0; 7];
            for v in params.iter_mut() {
                *v = (f() - 0.5) * 8.0;
            }
            Curve::Parametric { kind: k - 2, params }
        }
    };
    let grey = f() < 0.2;
    let built = if grey { Profile::grey(curve, "fuzz") } else { Profile::rgb(&prim, curve, "fuzz") };
    if let Ok(p) = built {
        assert_eq!(Profile::parse(p.icc()).unwrap(), p);
        assert!(ProfileInfo::read(p.icc()).unwrap().supported);
        let mut px = [7u8; 16];
        for (d, s) in px.iter_mut().zip(data) {
            *d = *s;
        }
        let img = Raster::from_bytes(4, 1, PixelFormat::RGBA8, &px).unwrap();
        let s = Profile::srgb();
        let there = Transform::new(&s, &p).unwrap().apply(&img, &Runner::new(1)).unwrap();
        Transform::new(&p, &s).unwrap().apply(&there, &Runner::new(1)).unwrap();
    }
});
