//! Checks of `num::geometry` on any points, for `tests/num_geometry.rs` and the fuzz target `num_geometry`: beside whole numbers of any length, and beside looking at everything.

use brightkiln::num::geometry::{hull, hull_3, in_circle, side, turn, Neighbours};
use std::cmp::Ordering;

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
