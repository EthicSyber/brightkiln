//! The least value of a bowl (½ p·B p + g·p) where conditions hold that are lines: Goldfarb and Idnani's method. It begins at the bottom of the bowl, which breaks some conditions, and takes them
//! in one by one; so it never needs a place to begin where all hold, and it finds out if there is none.

use super::super::math::hypot;

/// A condition: a slope along `p` is at least, or is exactly, a number.
pub(super) struct Row {
    /// The slopes by each unknown, of length 1.
    pub along: Vec<f64>,
    pub least: f64,
    /// It is to be exactly that.
    pub same: bool,
    /// By how much it may be broken, as rounding does.
    pub play: f64,
}

pub(super) enum Solved {
    /// The place, and how hard each row pushes: 0 for the ones that have no part in it.
    Yes(Vec<f64>, Vec<f64>),
    /// No place keeps all of these rows.
    Against(Vec<usize>),
    /// Rounding kept it from an end, or the matrix is no bowl.
    Lost,
}

fn long(a: &[f64]) -> f64 {
    a.iter().fold(0.0, |s, a| hypot(s, *a))
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// The lower triangle L with B = L Lᵀ.
pub(super) fn cholesky(b: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut l = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let (above, from) = l.split_at(i * n);
            let left = b[i * n + j]
                - if i == j { dot(&from[..j], &from[..j]) } else { dot(&from[..j], &above[j * n..j * n + j]) };
            l[i * n + j] = if i == j {
                if !(left > 1e-14 * b[i * n + i].abs() && left.is_finite()) {
                    return None;
                }
                left.sqrt()
            } else {
                left / above[j * n + j]
            };
        }
    }
    Some(l)
}

struct Active {
    n: usize,
    /// A column for each direction (kept as rows, one after the other), where the first ones are those of the rows in force and the others keep them all. Jᵀ B J = 1.
    j: Vec<f64>,
    /// The triangle of the rows in force, by columns of `n`.
    r: Vec<f64>,
    rows: Vec<usize>,
}

impl Active {
    /// How a row lies to the directions.
    fn parts(&self, along: &[f64]) -> Vec<f64> {
        self.j.chunks_exact(self.n).map(|d| dot(d, along)).collect()
    }

    /// How the pushes of the rows in force change as a new one comes in.
    fn pushes(&self, d: &[f64]) -> Vec<f64> {
        let q = self.rows.len();
        let mut u = d[..q].to_vec();
        for k in (0..q).rev() {
            u[k] /= self.r[k * self.n + k];
            let by = u[k];
            (0..k).for_each(|i| u[i] -= by * self.r[k * self.n + i]);
        }
        u
    }

    /// Where a step goes that keeps the rows in force.
    fn way(&self, d: &[f64]) -> Vec<f64> {
        let mut z = vec![0.0; self.n];
        for (k, j) in self.j.chunks_exact(self.n).enumerate().skip(self.rows.len()) {
            z.iter_mut().zip(j).for_each(|(z, j)| *z += d[k] * j);
        }
        z
    }

    /// Turns two directions.
    fn turn(&mut self, a: usize, b: usize, (c, s): (f64, f64)) {
        let (x, y) = self.j.split_at_mut(b * self.n);
        for (x, y) in x[a * self.n..(a + 1) * self.n].iter_mut().zip(&mut y[..self.n]) {
            (*x, *y) = (c * *x + s * *y, c * *y - s * *x);
        }
    }

    fn add(&mut self, row: usize, mut d: Vec<f64>) {
        let q = self.rows.len();
        for k in (q + 1..self.n).rev() {
            if d[k] != 0.0 {
                let long = hypot(d[k - 1], d[k]);
                self.turn(k - 1, k, (d[k - 1] / long, d[k] / long));
                (d[k - 1], d[k]) = (long, 0.0);
            }
        }
        self.r[q * self.n..(q + 1) * self.n].copy_from_slice(&d);
        self.rows.push(row);
    }

    fn remove(&mut self, at: usize) {
        let n = self.n;
        self.rows.remove(at);
        let q = self.rows.len();
        self.r.copy_within((at + 1) * n..(q + 1) * n, at * n);
        for k in at..q {
            let (a, b) = (self.r[k * n + k], self.r[k * n + k + 1]);
            if b != 0.0 {
                let long = hypot(a, b);
                let (c, s) = (a / long, b / long);
                for col in k..q {
                    let (x, y) = (self.r[col * n + k], self.r[col * n + k + 1]);
                    (self.r[col * n + k], self.r[col * n + k + 1]) = (c * x + s * y, c * y - s * x);
                }
                self.turn(k, k + 1, (c, s));
            }
        }
    }
}

/// `b` is symmetric, by rows.
pub(super) fn solve(b: &[f64], g: &[f64], rows: &[Row]) -> Solved {
    let n = g.len();
    let Some(l) = cholesky(b, n) else { return Solved::Lost };
    // the directions: the columns of L⁻ᵀ, which are the rows of L⁻¹
    let mut j = vec![0.0; n * n];
    for i in 0..n {
        let (above, row) = j.split_at_mut(i * n);
        row[i] = 1.0;
        for k in 0..i {
            let by = l[i * n + k];
            if by != 0.0 {
                row[..=k].iter_mut().zip(&above[k * n..]).for_each(|(x, a)| *x -= by * a);
            }
        }
        row[..=i].iter_mut().for_each(|x| *x /= l[i * n + i]);
    }
    let mut now = Active { n, j, r: vec![0.0; n * n], rows: Vec::new() };
    let mut p = vec![0.0; n];
    for d in now.j.chunks_exact(n) {
        let by = dot(d, g);
        p.iter_mut().zip(d).for_each(|(p, d)| *p -= by * d);
    }
    let mut push: Vec<f64> = Vec::new();
    // (those that must be exact are first, and stay)
    let exact = rows.iter().filter(|r| r.same).count();
    let mut waiting: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].same).collect();
    waiting.reverse();
    // those that cannot come in, but are broken by no more than rounding may do
    let mut near = vec![false; rows.len()];
    let close = |i: usize, s: f64, far: f64| s.abs() <= 1e3 * rows[i].play + 1e-11 * far;
    // the longest that the step has been, which says how much is rounding in it
    let mut far = 0.0f64;
    let mut firm = 0;
    let mut steps = 0;
    loop {
        far = far.max(long(&p));
        let off = |i: usize, p: &[f64]| dot(&rows[i].along, p) - rows[i].least;
        // the next to come in: the one that is broken most
        let next = if let Some(i) = waiting.pop() {
            i
        } else {
            let play = 1e-14 * far;
            let broken = (0..rows.len())
                .filter(|i| !rows[*i].same && !near[*i] && !now.rows.contains(i))
                .map(|i| (i, off(i, &p)))
                .filter(|(i, s)| *s < -rows[*i].play - play)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            match broken {
                Some((i, _)) => i,
                None => break,
            }
        };
        let same = rows[next].same;
        let mut u = 0.0;
        loop {
            steps += 1;
            far = far.max(long(&p));
            if steps > 50 * (n + rows.len()) + 100 {
                return Solved::Lost;
            }
            let d = now.parts(&rows[next].along);
            let q = now.rows.len();
            let change = now.pushes(&d);
            let rest: f64 = d[q..].iter().map(|d| d * d).sum();
            let whole: f64 = d.iter().map(|d| d * d).sum();
            let s = off(next, &p);
            let stuck = rest <= 1e-22 * whole || rest == 0.0;
            if same {
                if stuck {
                    if close(next, s, far) {
                        break;
                    }
                    return against(&now, &change, next, firm);
                }
                let t = -s / rest;
                let way = now.way(&d);
                p.iter_mut().zip(&way).for_each(|(p, z)| *p += t * z);
                push.iter_mut().zip(&change).for_each(|(u, c)| *u -= t * c);
                push.push(t);
                now.add(next, d);
                firm += 1;
                break;
            }
            // how far until one in force would begin to pull
            let (mut t, mut out) = (f64::INFINITY, None);
            for k in firm..q {
                if change[k] > 1e-14 && push[k].max(0.0) / change[k] < t {
                    (t, out) = (push[k].max(0.0) / change[k], Some(k));
                }
            }
            let full = if stuck { f64::INFINITY } else { -s / rest };
            if t == f64::INFINITY && full == f64::INFINITY {
                if close(next, s, far) {
                    near[next] = true;
                    break;
                }
                return against(&now, &change, next, firm);
            }
            let by = t.min(full);
            if !stuck {
                let way = now.way(&d);
                p.iter_mut().zip(&way).for_each(|(p, z)| *p += by * z);
            }
            push.iter_mut().zip(&change).for_each(|(u, c)| *u -= by * c);
            u += by;
            if !p.iter().all(|p| p.is_finite()) || !u.is_finite() {
                return Solved::Lost;
            }
            if full <= t {
                push.push(u);
                now.add(next, d);
                break;
            }
            let Some(out) = out else { return Solved::Lost };
            push.remove(out);
            now.remove(out);
        }
    }
    debug_assert!(firm <= exact);
    if !p.iter().chain(&push).all(|x| x.is_finite()) {
        return Solved::Lost;
    }
    let mut all = vec![0.0; rows.len()];
    now.rows.iter().zip(&push).for_each(|(&i, &u)| all[i] = u);
    Solved::Yes(p, all)
}

/// The rows that leave no place together with one that cannot come in.
fn against(now: &Active, change: &[f64], next: usize, firm: usize) -> Solved {
    let most = change.iter().fold(0.0f64, |m, c| m.max(c.abs()));
    let mut all: Vec<usize> = now
        .rows
        .iter()
        .zip(change)
        .enumerate()
        .filter(|(k, (_, c))| c.abs() > 1e-9 * most.max(1e-9) && (*k < firm || **c < 0.0))
        .map(|(_, (&i, _))| i)
        .collect();
    all.push(next);
    all.sort_unstable();
    Solved::Against(all)
}
