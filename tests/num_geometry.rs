//! Points (`num::geometry`, 0.40): the exact questions beside whole numbers of any length, hulls and neighbours beside looking at everything, and scattered points.

use brightkiln::num::geometry::{hull, hull_3, scatter, turn, Neighbours};
use brightkiln::num::random::Generator;
use proptest::prelude::*;

#[path = "support/geometry_checks.rs"]
mod checks;

/// Numbers that make it hard: small whole ones, neighbours of them, tiny, huge, and any at all.
fn hard() -> impl Strategy<Value = f64> {
    prop_oneof![
        4 => (-4i32..5).prop_map(f64::from),
        3 => (-4i32..5, -2i64..3).prop_map(|(x, by)| if x == 0 { 0.0 } else { f64::from_bits((f64::from(x).to_bits() as i64 + by) as u64) }),
        2 => (-9i32..9).prop_map(|x| f64::from(x) * 0.1),
        1 => (-3i32..4, -1000i32..1000).prop_map(|(x, e)| f64::from(x) * 2f64.powi(e)),
        1 => (-3i32..4).prop_map(|x| f64::from(x) * 5e-324),
        1 => prop::num::f64::NORMAL | prop::num::f64::SUBNORMAL,
    ]
}

fn points<const N: usize>(most: usize) -> impl Strategy<Value = Vec<[f64; N]>> {
    let of = |x: BoxedStrategy<f64>| prop::collection::vec(prop::array::uniform::<_, N>(x), 0..most);
    prop_oneof![
        of((-3i32..4).prop_map(f64::from).boxed()),
        of((-1000i32..1000).prop_map(|x| f64::from(x) / 7.0).boxed()),
        of(hard().prop_map(|x| if x != 0.0 && !(1e-100..1e100).contains(&x.abs()) { 1.0 } else { x }).boxed()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]

    #[test]
    fn questions_are_answered_exactly(p in prop::array::uniform12(hard())) {
        checks::questions(p);
    }

    #[test]
    fn hulls_have_everything_inside(p in points::<2>(40)) {
        checks::flat(&p);
    }

    #[test]
    fn hulls_in_space_have_everything_inside(p in points::<3>(30)) {
        checks::space(&p);
    }

    #[test]
    fn neighbours_are_those_of_looking_at_all(
        p in points::<3>(80),
        to in prop::array::uniform3(-5.0..5.0f64),
        many in 0usize..12,
        far in 0.0..9.0f64,
        pick in 0usize..80,
    ) {
        checks::neighbours(&p, to, many, far, pick);
    }
}

#[test]
fn a_ball_of_points() {
    let mut g = Generator::new(3);
    let ball: Vec<[f64; 3]> = (0..20_000)
        .map(|_| {
            let p = [g.normal(), g.normal(), g.normal()];
            let far = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            p.map(|x| x / far)
        })
        .collect();
    let h = hull_3(&ball).unwrap();
    assert_eq!(h.corners.len(), 20_000);
    assert_eq!(h.triangles().len(), 39_996);
    let whole = std::f64::consts::PI * 4.0 / 3.0;
    assert!((h.volume(&ball) - whole).abs() < 3e-3 && (h.area(&ball) - 3.0 * whole).abs() < 5e-3);
    // points of a grid, nearly all on faces and edges or inside
    let grid: Vec<[f64; 3]> = (0..8000).map(|i| [i % 20, i / 20 % 20, i / 400].map(|x| f64::from(x) * 0.1)).collect();
    let h = hull_3(&grid).unwrap();
    assert!(h.corners.len() == 8 && h.faces.len() == 6 && h.faces.iter().all(|f| f.len() == 4), "{h:?}");
}

#[test]
fn what_has_no_hull() {
    assert_eq!(hull(&[]).unwrap(), [0usize; 0]);
    assert_eq!(hull(&[[1.0, 2.0]; 5]).unwrap(), [0]);
    assert_eq!(hull(&[[1.0, 1.0], [3.0, 3.0], [0.0, 0.0], [2.0, 2.0]]).unwrap(), [2, 1]);
    assert!(hull(&[[1.0, f64::NAN]]).unwrap_err().to_string().contains("point 0"));
    let say = |p: &[[f64; 3]]| hull_3(p).unwrap_err().to_string();
    assert!(say(&[[0.0; 3]; 3]).contains("fewer than four"));
    assert!(say(&[[1.0; 3]; 9]).contains("all the same"));
    let line: Vec<[f64; 3]> = (0..9).map(|i| [f64::from(i) * 0.1; 3]).collect();
    assert!(say(&line).contains("on a line"));
    let flat: Vec<[f64; 3]> = (0..9).map(|i| [f64::from(i % 3), f64::from(i / 3), 7.5]).collect();
    assert!(say(&flat).contains("in a plane"));
    assert!(turn([f64::NAN, 0.0], [1.0, 0.0], [0.0, 1.0]).is_eq());
}

#[test]
fn neighbours_at_the_edges() {
    let none = Neighbours::<2>::new(&[]).unwrap();
    assert!(none.is_empty() && none.nearest([0.0; 2]).is_none() && none.pairs(1.0).unwrap().is_empty());
    let two = Neighbours::new(&[[1e300, 0.0], [-1e300, 0.0]]).unwrap();
    assert_eq!(two.nearest([-1e290, 0.0]).unwrap().index, 1);
    assert_eq!(two.nearest([1e300, 3.0]).unwrap().distance, 3.0);
    assert!(two.nearest([f64::NAN, 0.0]).is_none() && two.within([0.0; 2], -1.0).is_err());
    assert!(Neighbours::new(&[[0.0, f64::INFINITY]]).is_err());
    let same = Neighbours::new(&[[2.0]; 100]).unwrap();
    assert_eq!(same.nearest_few([2.0], 3).unwrap().iter().map(|n| n.index).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(same.within([1.0], 1.0).unwrap().len(), 100);
    // a place so far away that all are as near, but not within less than that
    let few = Neighbours::new(&[[1.0, 0.0], [0.0, 0.0]]).unwrap();
    assert!(few.within([1e300, 0.0], 1e299).unwrap().is_empty() && few.within([1e300, 0.0], 1e300).unwrap().len() == 2);
    let tiny = Neighbours::new(&[[1e-200, 0.0], [3e-200, 0.0]]).unwrap();
    assert_eq!(tiny.nearest([0.0; 2]).unwrap().distance, 1e-200);
}

fn scattered<const N: usize>(high: [f64; N], apart: f64, least: f64, most: f64) {
    let p = scatter(&mut Generator::new(5), [0.0; N], high, apart).unwrap();
    assert!(p.iter().flatten().zip(high.iter().cycle()).all(|(x, h)| (0.0..=*h).contains(x)));
    let tree = Neighbours::new(&p).unwrap();
    assert!(tree.pairs(apart * (1.0 - 1e-15)).unwrap().is_empty());
    // how full it is, and that there are no holes
    let size: f64 = high.iter().map(|h| h / apart).product();
    let full = p.len() as f64 / size;
    assert!((least..most).contains(&full), "{full}");
    let mut g = Generator::new(6);
    for _ in 0..20_000 {
        let at = high.map(|h| g.fraction() * h);
        assert!(tree.nearest(at).unwrap().distance < 1.5 * apart);
    }
}

#[test]
fn scattered_points_keep_their_distance() {
    scattered([1000.0], 1.0, 0.65, 0.85);
    scattered([100.0, 60.0], 1.0, 0.6, 0.85);
    scattered([30.0, 20.0, 10.0], 1.0, 0.55, 1.0);
    let mut g = Generator::new(1);
    assert_eq!(scatter(&mut g, [1.0, 2.0], [1.0, 2.0], 0.5).unwrap(), [[1.0, 2.0]]);
    assert!(scatter(&mut g, [0.0; 2], [1.0; 2], 0.0).is_err() && scatter(&mut g, [0.0; 2], [-1.0; 2], 0.1).is_err());
    assert!(scatter(&mut g, [0.0; 3], [1.0; 3], 1e-9).unwrap_err().to_string().contains("too many"));
    assert!(scatter(&mut g, [0.0; 2], [1e300; 2], 1e-300).is_err());
}

#[test]
fn the_same_bits_on_every_system() {
    let mut g = Generator::new(11);
    let p = scatter(&mut g, [0.0, 0.0], [50.0, 50.0], 1.0).unwrap();
    let q = scatter(&mut g, [0.0; 3], [9.0; 3], 1.0).unwrap();
    let h = hull_3(&q).unwrap();
    let mut sum = 0u64;
    let mut add = |x: u64| sum = (sum ^ x).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
    p.iter().flatten().chain(q.iter().flatten()).for_each(|x| add(x.to_bits()));
    hull(&p).unwrap().iter().chain(h.faces.iter().flatten()).for_each(|i| add(*i as u64));
    add(h.volume(&q).to_bits());
    add(h.area(&q).to_bits());
    let tree = Neighbours::new(&p).unwrap();
    tree.within([20.0, 30.0], 7.0).unwrap().iter().for_each(|n| add(n.distance.to_bits() ^ n.index as u64));
    assert_eq!(sum, 0xb543_9845_e348_aa9d, "{sum:#x}");
}
