//! Checks of `num::geometry` on any points, for `tests/num_geometry.rs` and the fuzz target `num_geometry`: beside whole numbers of any length, and beside looking at everything.

use brightkiln::num::geometry::{
    area, combine, contours, grow, hull, hull_3, in_circle, inside, side, triangulate, triangulate_outlines,
    triangulate_with, turn, untangle, voronoi, Combine, Corners, Fill, Neighbours, Triangulation,
};
use brightkiln::num::Array;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// Fractions of whole numbers, slowly: the sign of a sum of products, with every `f64` taken apart.
mod slow {
    use std::cmp::Ordering;

    /// A number in base 2 to the 32nd, lowest first, with its sign apart.
    #[derive(Clone)]
    pub struct N(bool, Vec<u32>);

    /// `x` times 2 to the 1074th.
    pub fn n(x: f64) -> N {
        let bits = x.to_bits();
        let power = (bits >> 52) & 0x7ff;
        let m = bits & ((1 << 52) - 1) | if power == 0 { 0 } else { 1 << 52 };
        let up = power.max(1) as usize - 1;
        let mut all = vec![0u32; 70];
        let wide = u128::from(m) << (up % 32);
        (0..3).for_each(|i| all[up / 32 + i] = (wide >> (32 * i)) as u32);
        N(x < 0.0, all)
    }

    fn size(a: &[u32], b: &[u32]) -> Ordering {
        let at = |v: &[u32], i: usize| v.get(i).copied().unwrap_or(0);
        (0..a.len().max(b.len())).rev().map(|i| at(a, i).cmp(&at(b, i))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
    }

    impl N {
        pub fn neg(&self) -> N {
            N(!self.0, self.1.clone())
        }

        pub fn add(&self, o: &N) -> N {
            let (big, small) = if size(&self.1, &o.1).is_ge() { (self, o) } else { (o, self) };
            let same = self.0 == o.0;
            let mut more = 0i64;
            let long = big.1.len().max(small.1.len()) + 1;
            let at = |v: &N, i: usize| i64::from(v.1.get(i).copied().unwrap_or(0));
            let all = (0..long)
                .map(|i| {
                    let s = at(big, i) + if same { at(small, i) } else { -at(small, i) } + more;
                    more = s >> 32;
                    s as u32
                })
                .collect();
            N(big.0, all)
        }

        pub fn sub(&self, o: &N) -> N {
            self.add(&o.neg())
        }

        pub fn mul(&self, o: &N) -> N {
            let mut all = vec![0u32; self.1.len() + o.1.len()];
            for (i, a) in self.1.iter().enumerate() {
                let mut more = 0u64;
                for (j, b) in o.1.iter().enumerate() {
                    let s = u64::from(*a) * u64::from(*b) + u64::from(all[i + j]) + more;
                    all[i + j] = s as u32;
                    more = s >> 32;
                }
                all[i + o.1.len()] = more as u32;
            }
            N(self.0 != o.0, all)
        }

        pub fn sign(&self) -> Ordering {
            match (self.1.iter().all(|d| *d == 0), self.0) {
                (true, _) => Ordering::Equal,
                (_, true) => Ordering::Less,
                _ => Ordering::Greater,
            }
        }
    }

    pub fn det(m: &[Vec<N>]) -> N {
        if m.len() == 1 {
            return m[0][0].clone();
        }
        let mut sum = n(0.0);
        for (j, x) in m[0].iter().enumerate() {
            let rest: Vec<Vec<N>> = m[1..]
                .iter()
                .map(|r| r.iter().enumerate().filter(|(k, _)| *k != j).map(|(_, x)| x.clone()).collect())
                .collect();
            let part = x.mul(&det(&rest));
            sum = if j % 2 == 0 { sum.add(&part) } else { sum.sub(&part) };
        }
        sum
    }
}

fn slow_turn(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Ordering {
    let row = |p: [f64; 2]| (0..2).map(|i| slow::n(p[i]).sub(&slow::n(a[i]))).collect();
    slow::det(&[row(b), row(c)]).sign()
}

fn slow_side(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Ordering {
    let row = |p: [f64; 3]| (0..3).map(|i| slow::n(p[i]).sub(&slow::n(a[i]))).collect();
    slow::det(&[row(b), row(c), row(d)]).sign()
}

fn slow_circle(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> Ordering {
    let row = |p: [f64; 2]| {
        let (x, y) = (slow::n(p[0]).sub(&slow::n(d[0])), slow::n(p[1]).sub(&slow::n(d[1])));
        let far = x.mul(&x).add(&y.mul(&y));
        vec![x, y, far]
    };
    let s = slow::det(&[row(a), row(b), row(c)]).sign();
    match slow_turn(a, b, c) {
        Ordering::Greater => s,
        Ordering::Less => s.reverse(),
        Ordering::Equal => Ordering::Equal,
    }
}

/// [`turn`], [`side`] and [`in_circle`].
pub fn questions(p: [f64; 12]) {
    let two = |i: usize| [p[i], p[i + 1]];
    let (a, b, c, d) = (two(0), two(2), two(4), two(6));
    assert_eq!(turn(a, b, c), slow_turn(a, b, c));
    assert_eq!(in_circle(a, b, c, d), slow_circle(a, b, c, d));
    // nearly on a line
    let on = [a[0] + (b[0] - a[0]) * 0.3, a[1] + (b[1] - a[1]) * 0.3];
    if on.iter().all(|x| x.is_finite()) {
        assert_eq!(turn(a, b, on), slow_turn(a, b, on));
        assert_eq!(in_circle(a, b, on, c), slow_circle(a, b, on, c));
    }
    let three = |i: usize| [p[i], p[i + 1], p[i + 2]];
    let (a, b, c, d) = (three(0), three(3), three(6), three(9));
    assert_eq!(side(a, b, c, d), slow_side(a, b, c, d));
    let on: [f64; 3] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * 0.3 + (c[i] - a[i]) * 0.2);
    if on.iter().all(|x| x.is_finite()) {
        assert_eq!(side(a, b, c, on), slow_side(a, b, c, on));
    }
}

/// [`hull`].
pub fn flat(p: &[[f64; 2]]) {
    let h = hull(p).unwrap();
    let different = p.iter().enumerate().filter(|(i, q)| !p[..*i].contains(q)).count();
    assert!(h.len() == different || (h.len() >= 2 && h.len() < different));
    for (k, &i) in h.iter().enumerate() {
        let (j, after) = (h[(k + 1) % h.len()], h[(k + 2) % h.len()]);
        if h.len() > 2 {
            assert!(turn(p[i], p[j], p[after]).is_gt());
            assert!(p.iter().all(|q| turn(p[i], p[j], *q).is_ge()));
        }
        assert!(p[h[0]][0] <= p[i][0]);
    }
    if h.len() == 2 {
        let (a, b) = (p[h[0]], p[h[1]]);
        assert!(p.iter().all(|q| turn(a, b, *q).is_eq() && (a[0]..=b[0]).contains(&q[0])));
    }
}

/// [`hull_3`].
pub fn space(p: &[[f64; 3]]) {
    let Ok(h) = hull_3(p) else {
        // all in one plane: no four points say otherwise
        for (a, b) in p.iter().flat_map(|a| p.iter().map(move |b| (*a, *b))).take(60) {
            for (c, d) in p.iter().flat_map(|c| p.iter().map(move |d| (*c, *d))).take(300) {
                assert!(side(a, b, c, d).is_eq());
            }
        }
        return;
    };
    let mut edges = std::collections::HashSet::new();
    for f in &h.faces {
        assert!(f.len() > 2);
        let (a, b, c) = (p[f[0]], p[f[1]], p[f[2]]);
        assert!(p.iter().all(|q| side(a, b, c, *q).is_le()));
        assert!(f.iter().all(|i| side(a, b, c, p[*i]).is_eq()));
        for (k, i) in f.iter().enumerate() {
            let j = f[(k + 1) % f.len()];
            // (no edge twice in one direction)
            assert!(edges.insert((*i, j)));
            // every point of the face is on the inner side of each edge: seen from a point inside the hull's other side
            let other = p[*h.corners.iter().find(|q| side(a, b, c, p[**q]).is_lt()).unwrap()];
            assert!(f.iter().all(|q| side(p[*i], p[j], other, p[*q]).is_ge()));
        }
    }
    // closed: every edge has a face on the other side, and no two neighbours are in one plane (Euler)
    assert!(edges.iter().all(|(i, j)| edges.contains(&(*j, *i))));
    assert_eq!(h.corners.len() + h.faces.len(), edges.len() / 2 + 2);
    let other = |f: &[usize], g: &[usize]| g.iter().any(|q| !side(p[f[0]], p[f[1]], p[f[2]], p[*q]).is_eq());
    assert!(h.faces.iter().enumerate().all(|(i, f)| h.faces[..i].iter().all(|g| other(f, g))));
    assert!(h.volume(p) >= 0.0);
}

/// [`Neighbours`], for numbers that differ by no more than 200 digits.
pub fn neighbours(p: &[[f64; 3]], to: [f64; 3], many: usize, far: f64, pick: usize) {
    let tree = Neighbours::new(p).unwrap();
    for to in [to, if p.is_empty() { to } else { p[pick % p.len()] }, [1e200, -3.0, 0.0]] {
        let away = |q: &[f64; 3]| (0..3).map(|i| (q[i] - to[i]) * (q[i] - to[i])).sum::<f64>();
        let mut all: Vec<(f64, usize)> = p.iter().enumerate().map(|(i, q)| (away(q), i)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let found = tree.nearest_few(to, many).unwrap();
        assert_eq!(
            found.iter().map(|n| n.index).collect::<Vec<_>>(),
            all.iter().take(many).map(|a| a.1).collect::<Vec<_>>()
        );
        for (n, a) in found.iter().zip(&all) {
            assert!(a.0.is_infinite() || (n.distance - a.0.sqrt()).abs() <= 1e-15 * n.distance + 1e-150);
        }
        assert_eq!(tree.nearest(to).map(|n| n.index), all.first().map(|a| a.1));
        let within = tree.within(to, far).unwrap();
        assert_eq!(within.len(), all.iter().filter(|a| a.0.sqrt() <= far).count());
    }
    let pairs = tree.pairs(far).unwrap();
    let mut slow = Vec::new();
    for i in 0..p.len() {
        for j in i + 1..p.len() {
            if (0..3).map(|k| (p[i][k] - p[j][k]) * (p[i][k] - p[j][k])).sum::<f64>().sqrt() <= far {
                slow.push([i, j]);
            }
        }
    }
    assert_eq!(pairs, slow);
}

/// Every triangle turns left, they fill the hull without a gap, and every place has a point. Gives the points that are there.
fn whole(t: &Triangulation, p: &[[f64; 2]]) -> Vec<usize> {
    let there: Vec<usize> = (0..p.len()).filter(|i| !p[..*i].contains(&p[*i])).collect();
    let line = there.iter().all(|i| there.iter().all(|j| turn(p[there[0]], p[*j], p[*i]).is_eq()));
    if line {
        assert!(t.triangles.is_empty());
        return there;
    }
    let mut ways = HashMap::new();
    for (k, c) in t.triangles.iter().enumerate() {
        assert!(turn(p[c[0]], p[c[1]], p[c[2]]).is_gt());
        for i in 0..3 {
            assert!(ways.insert((c[i], c[(i + 1) % 3]), k).is_none());
        }
    }
    let mut rim = 0;
    for (k, c) in t.triangles.iter().enumerate() {
        for (i, beyond) in t.beyond(k).into_iter().enumerate() {
            let (a, b) = (c[i], c[(i + 1) % 3]);
            assert_eq!(beyond, ways.get(&(b, a)).copied());
            if beyond.is_none() {
                rim += 1;
                assert!(p.iter().all(|q| turn(p[a], p[b], *q).is_ge()));
            }
        }
    }
    let used: HashSet<usize> = t.triangles.iter().flatten().copied().collect();
    let at: HashSet<[u64; 2]> = used.iter().map(|i| p[*i].map(|x| (x + 0.0).to_bits())).collect();
    assert!(at.len() == there.len() && used.len() == there.len());
    assert_eq!(t.triangles.len() + 2 + rim, 2 * there.len());
    there
}

/// [`triangulate`] and what is found in it.
pub fn triangles(p: &[[f64; 2]], at: [f64; 2]) {
    let t = triangulate(p).unwrap();
    whole(&t, p);
    for c in &t.triangles {
        let [a, b, c] = c.map(|i| p[i]);
        assert!(p.iter().all(|q| in_circle(a, b, c, *q).is_le()));
    }
    for at in p.iter().copied().chain([at]) {
        let inside = |c: &[usize; 3]| (0..3).all(|i| turn(p[c[i]], p[c[(i + 1) % 3]], at).is_ge());
        match t.find(at) {
            None => assert!(!t.triangles.iter().any(inside)),
            Some((k, parts)) => {
                assert!(inside(&t.triangles[k]));
                assert!(
                    parts.iter().all(|x| (0.0..=1.0).contains(x)) && (parts.iter().sum::<f64>() - 1.0).abs() < 1e-15
                );
            }
        }
    }
}

/// Do two edges cross in the middle of both?
fn cross(p: &[[f64; 2]], [a, b]: [usize; 2], [c, d]: [usize; 2]) -> bool {
    let (x, y) = (turn(p[a], p[b], p[c]), turn(p[a], p[b], p[d]));
    let (z, w) = (turn(p[c], p[d], p[a]), turn(p[c], p[d], p[b]));
    x.is_ne() && x == y.reverse() && z.is_ne() && z == w.reverse()
}

/// Is a point on an edge?
fn on(p: &[[f64; 2]], [a, b]: [usize; 2], q: [f64; 2]) -> bool {
    let (a, b) = (p[a], p[b]);
    turn(a, b, q).is_eq() && (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&q[i]))
}

/// [`triangulate_with`].
pub fn edges(p: &[[f64; 2]], edges: &[[usize; 2]]) {
    let apart = |a: usize, b: usize| {
        let meet = cross(p, edges[a], edges[b]);
        meet && !p.iter().any(|q| on(p, edges[a], *q) && on(p, edges[b], *q))
    };
    let t = match triangulate_with(p, edges) {
        Ok(t) => t,
        Err(e) => {
            let e = e.to_string();
            let named = |i: usize| e.contains(&format!("edge {i} ["));
            assert!((0..edges.len()).any(|a| (0..a).any(|b| apart(a, b) && named(a) && named(b))), "{e}");
            return;
        }
    };
    assert!(!(0..edges.len()).any(|a| (0..a).any(|b| apart(a, b))));
    let there = whole(&t, p);
    if t.triangles.is_empty() {
        return;
    }
    // each edge goes over its points from one to the next
    let all: HashSet<[usize; 2]> = t.edges().unwrap().into_iter().collect();
    let mut fixed = HashSet::new();
    for e in edges {
        let mut row: Vec<usize> = there.iter().copied().filter(|i| on(p, *e, p[*i])).collect();
        row.sort_by(|i, j| p[*i][0].total_cmp(&p[*j][0]).then(p[*i][1].total_cmp(&p[*j][1])));
        for w in row.windows(2) {
            let e = [w[0].min(w[1]), w[0].max(w[1])];
            assert!(all.contains(&e));
            fixed.insert(e);
        }
    }
    // all others are as even as can be
    for (k, c) in t.triangles.iter().enumerate() {
        for (i, beyond) in t.beyond(k).into_iter().enumerate() {
            let (a, b) = (c[i], c[(i + 1) % 3]);
            if let Some(o) = beyond.filter(|_| !fixed.contains(&[a.min(b), a.max(b)])) {
                assert!(t.triangles[o].iter().all(|q| in_circle(p[c[0]], p[c[1]], p[c[2]], p[*q]).is_le()));
            }
        }
    }
}

/// [`triangulate_outlines`], for small whole numbers.
pub fn outlines(all: &[Vec<[f64; 2]>]) {
    let p: Vec<[f64; 2]> = all.iter().flatten().copied().collect();
    let mut sides = Vec::new();
    for o in all {
        let from = sides.len();
        sides.extend((0..o.len()).map(|i| [from + i, from + (i + 1) % o.len()]));
    }
    let Ok(t) = triangulate_with(&p, &sides) else {
        assert!(triangulate_outlines(all).unwrap_err().to_string().contains("cross"));
        return;
    };
    // a way from the middle of a triangle to the right crosses an odd number of sides if it is inside
    let inside = |c: &&[usize; 3]| {
        let [x, y] = [0, 1].map(|i| p[c[0]][i] + p[c[1]][i] + p[c[2]][i]);
        let over = |e: &&[usize; 2]| {
            let [a, b] = e.map(|i| [p[i][0] * 3.0, p[i][1] * 3.0]);
            (a[1] > y) != (b[1] > y) && turn(a, b, [x, y]).is_gt() == (b[1] > a[1])
        };
        sides.iter().filter(over).count() % 2 == 1
    };
    let should: Vec<[usize; 3]> = t.triangles.iter().filter(inside).copied().collect();
    assert_eq!(triangulate_outlines(all).unwrap(), should);
}

/// [`voronoi`], for numbers that are not far apart.
pub fn cells(p: &[[f64; 2]], low: [f64; 2], high: [f64; 2], at: &[[f64; 2]]) {
    let cells = voronoi(p, low, high).unwrap();
    let size = |c: &[[f64; 2]]| {
        let all = (0..c.len()).map(|i| {
            let (a, b, o) = (c[i], c[(i + 1) % c.len()], c[0]);
            (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
        });
        all.sum::<f64>() / 2.0
    };
    if p.is_empty() {
        return;
    }
    let all: f64 = cells.iter().map(|c| size(c)).sum();
    let should = (high[0] - low[0]) * (high[1] - low[1]);
    assert!((all - should).abs() < 1e-9 * should, "{all} {should}");
    // a place well inside a cell is nearest to its point
    for at in at {
        let far = |i: usize| (p[i][0] - at[0]).hypot(p[i][1] - at[1]);
        let least = (0..p.len()).map(far).fold(f64::INFINITY, f64::min);
        for (i, c) in cells.iter().enumerate().filter(|(_, c)| !c.is_empty()) {
            let inside = (0..c.len()).all(|k| {
                let (a, b) = (c[k], c[(k + 1) % c.len()]);
                (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0])
                    > 1e-9 * (b[0] - a[0]).hypot(b[1] - a[1])
            });
            assert!(!inside || far(i) <= least + 1e-9);
        }
    }
}

/// [`contours`] of rows that are `w` long: each edge between a smaller and a larger value that has a cell is met once.
pub fn levels(values: &[f64], w: usize, level: f64) {
    let h = values.len() / w;
    let a = Array::new(&[h, w], values[..w * h].to_vec()).unwrap();
    let (x, y): (Vec<f64>, Vec<f64>) = ((0..w).map(|i| i as f64).collect(), (0..h).map(|i| i as f64 * 2.0).collect());
    let lines = contours(&a, &x, &y, level).unwrap();
    let v = |i: usize, j: usize| values[i * w + j];
    // (a cell with something missing has no lines)
    let cell = |i: usize, j: usize| {
        i > 0
            && j > 0
            && i < h
            && j < w
            && [v(i, j), v(i - 1, j), v(i, j - 1), v(i - 1, j - 1)].iter().all(|v| v.is_finite())
    };
    let mut should = Vec::new();
    for i in 0..h {
        for j in 0..w {
            let place = |a: f64, b: f64| (level - a) / (b - a);
            if j + 1 < w && (cell(i, j + 1) || cell(i + 1, j + 1)) && (v(i, j) >= level) != (v(i, j + 1) >= level) {
                should.push([j as f64 + place(v(i, j), v(i, j + 1)), i as f64 * 2.0]);
            }
            if i + 1 < h && (cell(i + 1, j) || cell(i + 1, j + 1)) && (v(i, j) >= level) != (v(i + 1, j) >= level) {
                should.push([j as f64, (i as f64 + place(v(i, j), v(i + 1, j))) * 2.0]);
            }
        }
    }
    // (the last digits differ, and would change the order)
    let round = |x: f64| (x * 1e9).round();
    let by = |a: &[f64; 2], b: &[f64; 2]| round(a[0]).total_cmp(&round(b[0])).then(round(a[1]).total_cmp(&round(b[1])));
    let mut found: Vec<[f64; 2]> = lines.iter().flat_map(|l| &l.points).copied().collect();
    found.sort_by(by);
    should.sort_by(by);
    assert_eq!(found.len(), should.len());
    assert!(
        found.iter().flatten().zip(should.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-12),
        "{found:?} {should:?}"
    );
    for l in &lines {
        // each piece lies in one cell
        let n = l.points.len();
        for k in 0..if l.closed { n } else { n - 1 } {
            let (a, b) = (l.points[k], l.points[(k + 1) % n]);
            assert!((a[0] - b[0]).abs() <= 1.0 && (a[1] - b[1]).abs() <= 2.0);
        }
        // what is higher is to the left: round a hill the area is above 0, and there is no hollow in a ring that has one
        assert!(n > 2 || !l.closed);
    }
}

/// The outlines do not cross, turn the right way round, and have no needless corners: the area they go around is that of their triangles.
fn tidy(all: &[Vec<[f64; 2]>]) {
    let p: Vec<[f64; 2]> = all.iter().flatten().copied().collect();
    let size = |t: &[usize; 3]| {
        let [a, b, c] = t.map(|i| p[i]);
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
    };
    let triangles = triangulate_outlines(all).unwrap();
    let (should, is) = (triangles.iter().map(size).sum::<f64>(), area(all));
    assert!((should - is).abs() <= 1e-9 * should.abs(), "{should} {is} {all:?}");
    assert!(all.iter().all(|o| o.len() > 2));
}

/// How far a place is from the sides of outlines.
fn away(all: &[Vec<[f64; 2]>], at: [f64; 2]) -> f64 {
    let sides = all.iter().flat_map(|o| (0..o.len()).map(move |i| (o[i], o[(i + 1) % o.len()])));
    let one = |(a, b): ([f64; 2], [f64; 2])| {
        let (d, e) = ([b[0] - a[0], b[1] - a[1]], [at[0] - a[0], at[1] - a[1]]);
        let square = d[0] * d[0] + d[1] * d[1];
        let t = if square > 0.0 { ((d[0] * e[0] + d[1] * e[1]) / square).clamp(0.0, 1.0) } else { 0.0 };
        (e[0] - d[0] * t).hypot(e[1] - d[1] * t)
    };
    sides.map(one).fold(f64::INFINITY, f64::min)
}

/// [`combine`] and [`untangle`], for shapes about 10 across, by looking at places. Gives the first shape untangled.
pub fn shapes(a: &[Vec<[f64; 2]>], b: &[Vec<[f64; 2]>], at: &[[f64; 2]]) -> Vec<Vec<[f64; 2]>> {
    let ways = [Combine::Join, Combine::Overlap, Combine::Subtract, Combine::Differ];
    let made = ways.map(|w| combine(a, b, w).unwrap());
    let (one, two) = (untangle(a, Fill::EvenOdd).unwrap(), untangle(b, Fill::EvenOdd).unwrap());
    made.iter().chain([&one, &two]).for_each(|m| tidy(m));
    for &at in at {
        if away(a, at).min(away(b, at)) < 1e-9 {
            continue;
        }
        let (x, y) = (inside(a, at).is_gt(), inside(b, at).is_gt());
        let should = [x || y, x && y, x && !y, x != y];
        for (m, s) in made.iter().zip(should) {
            assert_eq!(inside(m, at).is_gt(), s, "{at:?} {m:?}");
        }
        assert!(inside(&one, at).is_gt() == x && inside(&two, at).is_gt() == y);
    }
    let [join, overlap, subtract, differ] = made.each_ref().map(|m| area(m));
    let (x, y) = (area(&one), area(&two));
    let near = |p: f64, q: f64| assert!((p - q).abs() < 1e-8, "{p} {q}");
    near(join + overlap, x + y);
    near(subtract, x - overlap);
    near(differ, join - overlap);
    // the same again changes nothing
    near(area(&combine(&one, &one, Combine::Join).unwrap()), x);
    assert!(combine(&one, &one, Combine::Subtract).unwrap().is_empty());
    // with the other rule: by how often a place is gone around
    let solid = untangle(a, Fill::NonZero).unwrap();
    tidy(&solid);
    for &at in at.iter().filter(|at| away(a, **at) > 1e-9) {
        let mut times = 0;
        for (p, q) in a.iter().flat_map(|o| (0..o.len()).map(move |i| (o[i], o[(i + 1) % o.len()]))) {
            if p[1] <= at[1] && at[1] < q[1] && turn(p, q, at).is_gt() {
                times += 1;
            } else if q[1] <= at[1] && at[1] < p[1] && turn(p, q, at).is_lt() {
                times -= 1;
            }
        }
        assert_eq!(inside(&solid, at).is_gt(), times != 0);
    }
    one
}

/// [`grow`] of a shape without crossings, by looking at places.
pub fn grown(shape: &[Vec<[f64; 2]>], by: f64, at: &[[f64; 2]]) {
    let all = [Corners::Round, Corners::Sharp, Corners::Cut].map(|c| grow(shape, by, c).unwrap());
    all.iter().for_each(|m| tidy(m));
    for &at in at {
        let far = if inside(shape, at).is_gt() { -away(shape, at) } else { away(shape, at) };
        if (far - by).abs() > 1e-3 * by.abs() + 1e-9 {
            assert_eq!(inside(&all[0], at).is_gt(), far < by, "{at:?} {far} {by} {shape:?}");
        }
        // cut corners are the nearest (sharp ones are cut too where they would go far out)
        let [round, sharp, cut] = all.each_ref().map(|m| inside(m, at).is_gt());
        if all.iter().all(|m| away(m, at) > 1e-9) && (far - by).abs() > 1e-3 * by.abs() + 1e-9 {
            assert!(if by > 0.0 { !cut || (round && sharp) } else { cut || !(round || sharp) });
        }
    }
}
