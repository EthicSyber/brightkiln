//! Points (`num::geometry`, 0.40): the exact questions beside whole numbers of any length, hulls and neighbours beside looking at everything, and scattered points.

use brightkiln::num::geometry::{
    area, combine, contours, grow, hull, hull_3, inside, scatter, triangulate, triangulate_outlines, triangulate_with,
    turn, untangle, voronoi, Combine, Corners, Fill, Neighbours,
};
use brightkiln::num::interpolate::Surface;
use brightkiln::num::random::Generator;
use brightkiln::num::Array;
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

/// A few outlines, on a coarse grid, so that they share sides and corners, or anywhere.
fn shape() -> impl Strategy<Value = Vec<Vec<[f64; 2]>>> {
    let of = |x: BoxedStrategy<f64>| prop::collection::vec(prop::collection::vec(prop::array::uniform2(x), 0..7), 0..4);
    prop_oneof![
        of((-4i32..5).prop_map(f64::from).boxed()),
        of((-5.0..5.0f64).boxed()),
        of((-40i32..50).prop_map(|x| f64::from(x) * 0.1).boxed())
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

    #[test]
    fn triangles_are_even_and_fill_the_hull(p in points::<2>(40), at in prop::array::uniform2(-4.0..4.0f64)) {
        checks::triangles(&p, at);
    }

    #[test]
    fn edges_are_there(p in points::<2>(25), pick in prop::collection::vec((0usize..25, 0usize..25), 0..8)) {
        let edges: Vec<[usize; 2]> = pick.into_iter().filter(|e| e.0.max(e.1) < p.len()).map(|e| [e.0, e.1]).collect();
        checks::edges(&p, &edges);
    }

    #[test]
    fn outlines_are_filled(all in prop::collection::vec(prop::collection::vec(prop::array::uniform2((0i32..6).prop_map(f64::from)), 0..6), 0..4)) {
        checks::outlines(&all);
    }

    #[test]
    fn contours_meet_every_edge(w in 1usize..7, values in prop::collection::vec(prop_oneof![9 => (0i32..5).prop_map(f64::from), 1 => Just(f64::NAN)], 0..40), level in 0i32..4) {
        checks::levels(&values, w, f64::from(level) + 0.4);
    }

    #[test]
    fn shapes_are_combined(a in shape(), b in shape(), at in prop::collection::vec(prop::array::uniform2(-6.0..6.0f64), 20), by in -1.5..1.5f64) {
        let one = checks::shapes(&a, &b, &at);
        checks::grown(&one, by, &at);
    }

    #[test]
    fn any_outlines_become_ones_that_do_not_cross(a in prop::collection::vec(points::<2>(8), 0..3), b in prop::collection::vec(points::<2>(8), 0..3), by in hard()) {
        for how in [Combine::Join, Combine::Overlap, Combine::Subtract, Combine::Differ] {
            let c = combine(&a, &b, how).unwrap();
            triangulate_outlines(&c).unwrap();
        }
        if let Ok(g) = grow(&a, by, Corners::Sharp) {
            triangulate_outlines(&g).unwrap();
        }
    }

    #[test]
    fn cells_are_what_is_nearest(
        p in prop::collection::vec(prop::array::uniform2(prop_oneof![-3.0..4.0f64, (-3i32..4).prop_map(f64::from)]), 0..30),
        at in prop::collection::vec(prop::array::uniform2(-2.0..3.0f64), 20),
    ) {
        checks::cells(&p, [-2.0, -2.0], [3.0, 2.5], &at);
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
fn many_triangles() {
    let mut g = Generator::new(8);
    let p: Vec<[f64; 2]> = (0..50_000).map(|_| [g.fraction(), g.fraction()]).collect();
    let t = triangulate(&p).unwrap();
    assert_eq!(
        t.triangles.len()
            + 2
            + t.triangles
                .iter()
                .enumerate()
                .map(|(k, _)| t.beyond(k).iter().filter(|b| b.is_none()).count())
                .sum::<usize>(),
        100_000
    );
    // a circle, where any corner could go with any other, and a grid
    let ring: Vec<[f64; 2]> = (0..3000)
        .map(|i| {
            let a = f64::from(i) * 0.002;
            [a.cos(), a.sin()]
        })
        .collect();
    assert_eq!(triangulate(&ring).unwrap().triangles.len(), 2998);
    let grid: Vec<[f64; 2]> = (0..40_000).map(|i| [f64::from(i % 200), f64::from(i / 200)]).collect();
    assert_eq!(triangulate(&grid).unwrap().triangles.len(), 2 * 199 * 199);
    // a long wall across all of them
    let wall = triangulate_with(&grid, &[[0, 39_998]]).unwrap();
    assert!(wall.triangles.len() == 2 * 199 * 199 && wall.edges().unwrap().contains(&[0, 39_998]));
}

#[test]
fn what_has_no_triangles() {
    assert!(
        triangulate(&[]).unwrap().triangles.is_empty() && triangulate(&[[1.0, 1.0]; 4]).unwrap().triangles.is_empty()
    );
    let line: Vec<[f64; 2]> = (0..9).map(|i| [f64::from(i) * 0.1; 2]).collect();
    let t = triangulate(&line).unwrap();
    assert!(t.triangles.is_empty() && t.find([0.1, 0.1]).is_none() && t.edges().unwrap().is_empty());
    assert!(triangulate(&[[f64::NAN, 0.0]]).is_err() && triangulate_with(&line, &[[0, 9]]).is_err());
    assert!(triangulate_outlines::<Vec<[f64; 2]>>(&[]).unwrap().is_empty());
    let bow = [vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]];
    let say = triangulate_outlines(&bow).unwrap_err().to_string();
    assert!(say.contains("corner 0 of outline 0 and corner 2 of outline 0"), "{say}");
    // cells of points on a line, and of one alone
    let c = voronoi(&[[1.0, 5.0], [1.0, 5.0], [3.0, 5.0]], [0.0, 0.0], [4.0, 1.0]).unwrap();
    assert!(c[0] == [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]] && c[1].is_empty() && c[2].len() == 4);
    assert_eq!(voronoi(&[[9.0, 9.0]], [0.0, 0.0], [1.0, 1.0]).unwrap()[0].len(), 4);
    assert!(voronoi(&[], [0.0, 0.0], [1.0, 1.0]).unwrap().is_empty() && voronoi(&[], [0.0, 0.0], [0.0, 1.0]).is_err());
}

#[test]
fn outlines_by_hand() {
    let square = |x: f64, y: f64, r: f64| vec![[x - r, y - r], [x + r, y - r], [x + r, y + r], [x - r, y + r]];
    // side by side: the shared side goes, and so do the corners on what is then one side
    let two = combine(&[square(0.0, 0.0, 1.0)], &[square(2.0, 0.0, 1.0)], Combine::Join).unwrap();
    assert_eq!(two, [[[-1.0, -1.0], [3.0, -1.0], [3.0, 1.0], [-1.0, 1.0]]]);
    // touching at a corner: two that each go round once
    let two = combine(&[square(0.0, 0.0, 1.0)], &[square(2.0, 2.0, 1.0)], Combine::Join).unwrap();
    assert!(two.len() == 2 && area(&two) == 8.0);
    // a ring, its hole going the other way, and a place in each
    let ring = combine(&[square(0.0, 0.0, 3.0)], &[square(0.0, 0.0, 1.0)], Combine::Subtract).unwrap();
    assert!(ring.len() == 2 && area(&ring) == 32.0 && area(&ring[1..]).min(area(&ring[..1])) == -4.0);
    assert!(
        inside(&ring, [0.0, 0.0]).is_lt() && inside(&ring, [2.0, 0.0]).is_gt() && inside(&ring, [1.0, 0.5]).is_eq()
    );
    // it grows into its hole, until that is gone
    assert_eq!(area(&grow(&ring, 0.5, Corners::Sharp).unwrap()), 48.0);
    assert_eq!(grow(&ring, 1.0, Corners::Sharp).unwrap(), [square(0.0, 0.0, 4.0)]);
    assert_eq!(area(&grow(&ring, 1.0, Corners::Cut).unwrap()), 62.0);
    // two rooms with a narrow door come apart when they shrink
    let rooms = [vec![
        [0.0, 0.0],
        [4.0, 0.0],
        [4.0, 1.5],
        [6.0, 1.5],
        [6.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [6.0, 4.0],
        [6.0, 2.5],
        [4.0, 2.5],
        [4.0, 4.0],
        [0.0, 4.0],
    ]];
    assert_eq!(grow(&rooms, -1.0, Corners::Round).unwrap().len(), 2);
    // a corner too sharp to go on
    let needle = [vec![[0.0, 0.0], [10.0, 0.0], [10.0, 0.5]]];
    assert!(grow(&needle, 1.0, Corners::Sharp).unwrap().iter().flatten().all(|p| p[0] > -4.0));
    // numbers stay as they were to the last digit, also far from 0
    for (size, far) in [(0.1, 0.0), (0.1, 1e9), (1e300, 0.0), (1e-300, 0.0), (1.7e308, 0.0), (5e-324, 0.0)] {
        let at =
            |v: Vec<[f64; 2]>| vec![v.into_iter().map(|p| [p[0] * size + far, p[1] * size + far]).collect::<Vec<_>>()];
        let (a, b) = (at(square(0.0, 0.0, 1.0)), at(vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]));
        let c = combine(&a, &b, Combine::Subtract).unwrap();
        assert!(
            c.len() == 1 && c[0].len() == 6 && c[0].iter().all(|p| a[0].contains(p) || b[0].contains(p)),
            "{size:e} {far:e} {c:?}"
        );
    }
    let none: [Vec<[f64; 2]>; 0] = [];
    assert!(combine(&none, &none, Combine::Join).unwrap().is_empty() && area(&none) == 0.0);
    assert!(untangle(&[vec![[1.0, 1.0]; 5], vec![], vec![[0.0, 0.0], [3.0, 1.0]]], Fill::NonZero).unwrap().is_empty());
    assert!(untangle(&[vec![[0.0, f64::NAN]]], Fill::EvenOdd)
        .unwrap_err()
        .to_string()
        .contains("corner 0 of outline 0"));
    assert!(
        grow(&ring, f64::NAN, Corners::Cut).is_err()
            && grow(&ring, 1.7e308, Corners::Round).is_ok() == grow(&ring, 1.7e308, Corners::Round).is_ok()
    );
    assert!(inside(&ring, [f64::NAN, 0.0]).is_lt());
}

#[test]
fn surfaces_are_scipys() {
    let part = |x: f64| x - x.floor();
    let p: Vec<[f64; 2]> = (1..41)
        .map(|i| [part(f64::from(i) * 0.7548776662466927), part(f64::from(i * i) * 0.5698402909980532)])
        .collect();
    let v: Vec<f64> = p.iter().map(|p| p[0] * (1.0 - p[1]) + 3.0 * p[0] * p[0] * p[1]).collect();
    let (flat, smooth) = (Surface::flat(&p, &v).unwrap(), Surface::smooth(&p, &v).unwrap());
    // SciPy 1.18.1, CloughTocher2DInterpolator(p, v, tol=1e-15) and LinearNDInterpolator
    let should = [
        ([0.5, 0.5], 0.6260261874097127, 0.6339587129171232),
        ([0.31, 0.62], 0.2968222300242992, 0.31560472229645586),
        ([0.8, 0.25], 1.0808489142921136, 1.0820692200558604),
        ([0.13, 0.4], 0.09815886810302826, 0.1013706183063338),
    ];
    for (at, s, f) in should {
        assert!(
            (smooth.at(at).unwrap() - s).abs() < 1e-13 && (flat.at(at).unwrap() - f).abs() < 1e-14,
            "{at:?} {:?}",
            smooth.at(at)
        );
    }
    for (p, v) in p.iter().zip(&v) {
        assert!(smooth.at(*p) == Some(*v) && flat.at(*p) == Some(*v));
    }
    let ticks: Vec<f64> = (0..50).map(|i| f64::from(i) * 0.02).collect();
    let grid = smooth.grid(&ticks, &ticks).unwrap();
    for (i, g) in grid.iter().enumerate() {
        match smooth.at([ticks[i % 50], ticks[i / 50]]) {
            Some(v) => assert!((v - g).abs() < 1e-14),
            None => assert!(g.is_nan()),
        }
    }
    // a plane stays one, however large its numbers are and however far away, and a smooth surface has no edges
    for (size, far) in [(1.0, 0.0), (1e150, 0.0), (1e-150, 0.0), (1.0, 1e6)] {
        let q: Vec<[f64; 2]> = p.iter().map(|p| p.map(|x| x * size + far)).collect();
        let plane = |p: [f64; 2]| (p[0] - far) / size * 2.0 - (p[1] - far) / size + 1.0;
        let s = Surface::smooth(&q, &q.iter().map(|p| plane(*p)).collect::<Vec<_>>()).unwrap();
        let at = [0.41 * size + far, 0.52 * size + far];
        assert!((s.at(at).unwrap() - plane(at)).abs() < 1e-9, "{size} {far}");
    }
    let mut g = Generator::new(2);
    for _ in 0..2000 {
        let at = [0.35 + g.fraction() * 0.3, 0.35 + g.fraction() * 0.3];
        let h = 1e-5;
        let v = |d: f64| smooth.at([at[0] + d * h, at[1] + d * h * 0.7]).unwrap();
        // (an edge would show as a jump of the slope, about 1, over h; a bend is about 10 h)
        assert!((v(1.0) - 2.0 * v(0.0) + v(-1.0)).abs() < 1e-2 * h);
    }
    assert!(Surface::flat(&p[..2], &v[..2]).is_err() && Surface::flat(&p, &v[1..]).is_err());
    assert!(Surface::smooth(&p[..3], &[1.0, f64::INFINITY, 0.0]).is_err());
}

#[test]
fn contours_by_hand() {
    // a saddle: what is in the middle says how the two hills are joined
    let saddle =
        |a: f64| contours(&Array::new(&[2, 2], vec![a, 0.0, 0.0, a]).unwrap(), &[0.0, 1.0], &[0.0, 1.0], 1.0).unwrap();
    assert_eq!(
        saddle(4.0).iter().map(|c| c.points.clone()).collect::<Vec<_>>(),
        [[[0.75, 0.0], [1.0, 0.25]], [[0.25, 1.0], [0.0, 0.75]]]
    );
    assert_eq!(saddle(1.5)[0].points[0][1], 0.0);
    assert_eq!(saddle(1.5)[0].points[1][0], 0.0);
    // a peak that is just as high as the line is no line; a hollow goes round clockwise
    let round = |v: f64, l: f64| {
        let mut all = vec![0.0; 9];
        all[4] = v;
        contours(&Array::new(&[3, 3], all).unwrap(), &[0.0, 1.0, 2.0], &[0.0, 1.0, 2.0], l).unwrap()
    };
    assert!(round(1.0, 1.0).is_empty());
    assert_eq!(round(-2.0, -1.0)[0].points, [[0.5, 1.0], [1.0, 1.5], [1.5, 1.0], [1.0, 0.5]]);
    let a = Array::new(&[1, 2], vec![0.0, 1.0]).unwrap();
    assert!(contours(&a, &[0.0, 1.0], &[0.0], 0.5).unwrap().is_empty());
    assert!(contours(&a, &[1.0, 0.0], &[0.0], 0.5).is_err() && contours(&a, &[0.0], &[0.0], 0.5).is_err());
    assert!(contours(&a, &[0.0, 1.0], &[0.0], f64::NAN).is_err());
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
    let t = triangulate(&p).unwrap();
    t.triangles.iter().flatten().for_each(|i| add(*i as u64));
    voronoi(&p, [0.0, 0.0], [50.0, 50.0]).unwrap().iter().flatten().flatten().for_each(|x| add(x.to_bits()));
    let v: Vec<f64> = p.iter().map(|p| p[0] * p[0] - 3.0 * p[1]).collect();
    let ticks: Vec<f64> = (0..40).map(|i| f64::from(i) * 1.25).collect();
    let grid = Surface::smooth(&p, &v).unwrap().grid(&ticks, &ticks).unwrap();
    contours(&grid, &ticks, &ticks, 500.0)
        .unwrap()
        .iter()
        .flat_map(|c| &c.points)
        .flatten()
        .for_each(|x| add(x.to_bits()));
    let blob = |x: f64| -> Vec<[f64; 2]> { p.iter().skip(x as usize).step_by(40).map(|p| [p[0] + x, p[1]]).collect() };
    let c = combine(&[blob(0.0)], &[blob(9.0)], Combine::Differ).unwrap();
    grow(&c, -0.2, Corners::Round).unwrap().iter().chain(&c).flatten().flatten().for_each(|x| add(x.to_bits()));
    assert_eq!(sum, 0x70d2_97f8_22ba_da47, "{sum:#x}");
}
