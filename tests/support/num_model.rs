//! Random programs on arrays, each step also done the slow and plain way: on a shape and a list, one index at a time.
//! `tests/num_array.rs` and the fuzz target `num_array` share it.

use brightkiln::num::{Array, Slice};

/// Bytes taken one at a time (zeros once they run out).
struct Bytes<'a>(&'a [u8], usize);

impl Bytes<'_> {
    fn byte(&mut self) -> usize {
        let v = self.0.get(self.1).copied().unwrap_or(0);
        self.1 += 1;
        v.into()
    }
    /// A small number, or now and then a hostile one.
    fn place(&mut self) -> isize {
        match self.byte() {
            255 => isize::MAX,
            254 => isize::MIN,
            v => v as isize % 15 - 7,
        }
    }
    fn value(&mut self) -> i32 {
        match self.byte() {
            255 => i32::MAX,
            254 => i32::MIN,
            v => v as i32 - 100,
        }
    }
}

/// An array as a shape and its elements in order.
#[derive(Clone, Debug, PartialEq)]
struct Plain {
    shape: Vec<usize>,
    data: Vec<i32>,
}

/// Every place of a shape, in order.
fn places(shape: &[usize]) -> Vec<Vec<usize>> {
    shape.iter().fold(vec![Vec::new()], |all, &d| {
        all.iter().flat_map(|p| (0..d).map(move |i| [p.as_slice(), &[i]].concat())).collect()
    })
}

impl Plain {
    fn make(shape: Vec<usize>, f: impl Fn(&[usize]) -> i32) -> Plain {
        let data = places(&shape).iter().map(|p| f(p)).collect();
        Plain { shape, data }
    }
    fn index(&self, p: &[usize]) -> usize {
        p.iter().zip(&self.shape).fold(0, |n, (i, d)| n * d + i)
    }
    fn at(&self, p: &[usize]) -> i32 {
        self.data[self.index(p)]
    }
    /// The element that stands at `p` of a larger shape.
    fn spread(&self, p: &[usize]) -> i32 {
        let p = &p[p.len() - self.shape.len()..];
        self.at(&p.iter().zip(&self.shape).map(|(&i, &d)| if d == 1 { 0 } else { i }).collect::<Vec<_>>())
    }
    fn goes_into(&self, shape: &[usize]) -> bool {
        self.shape.len() <= shape.len()
            && self.shape.iter().rev().zip(shape.iter().rev()).all(|(&d, &to)| d == to || d == 1)
    }
    fn lines(&self, axis: usize) -> (Vec<usize>, Vec<Vec<i32>>) {
        let mut rest = self.shape.clone();
        let n = rest.remove(axis);
        let line = |p: &Vec<usize>| (0..n).map(|i| self.at(&[&p[..axis], &[i], &p[axis..]].concat())).collect();
        (rest.clone(), places(&rest).iter().map(line).collect())
    }
    /// Its lines along an axis changed by `f`.
    fn by_line(&self, axis: usize, f: impl Fn(&[i32]) -> Vec<i64>) -> Vec<i64> {
        let (rest, lines) = self.lines(axis);
        let lines: Vec<_> = lines.iter().map(|l| f(l)).collect();
        let of = |p: &[usize]| [&p[..axis], &p[axis + 1..]].concat().iter().zip(&rest).fold(0, |n, (i, d)| n * d + i);
        places(&self.shape).iter().map(|p| lines[of(p)][p[axis]]).collect()
    }
}

fn axis_of(axis: isize, n: usize) -> Option<usize> {
    (0..n).find(|&a| a as isize == axis || a as isize - n as isize == axis)
}

/// The places that Python's `range(n)[from:to:step]` has.
fn python(n: usize, from: Option<isize>, to: Option<isize>, step: isize) -> Vec<usize> {
    let n = n as i128;
    let fix = |v: Option<isize>, none: i128| {
        v.map_or(none, |v| {
            let v = v as i128 + if v < 0 { n } else { 0 };
            if step > 0 {
                v.clamp(0, n)
            } else {
                v.clamp(-1, n - 1)
            }
        })
    };
    let (mut i, end) = if step > 0 { (fix(from, 0), fix(to, n)) } else { (fix(from, n - 1), fix(to, -1)) };
    let mut out = Vec::new();
    while if step > 0 { i < end } else { i > end } {
        out.push(i as usize);
        i += step as i128;
    }
    out
}

fn slices(b: &mut Bytes) -> Vec<Slice> {
    let n = b.byte() % 5;
    (0..n)
        .map(|_| match b.byte() % 8 {
            0 | 1 => Slice::At(b.place()),
            2 => Slice::All,
            3 => Slice::New,
            4 => Slice::Rest,
            k => {
                let from = (k & 1 == 1).then(|| b.place());
                let to = (k & 2 == 2).then(|| b.place());
                Slice::Range { from, to, step: b.place() }
            }
        })
        .collect()
}

/// For each place of the part, the place in the whole; and the part's shape.
fn part(shape: &[usize], at: &[Slice]) -> Option<(Vec<usize>, Vec<Vec<usize>>)> {
    let named = at.iter().filter(|s| !matches!(s, Slice::New | Slice::Rest)).count();
    let rests = at.iter().filter(|s| **s == Slice::Rest).count();
    if named > shape.len() || rests > 1 {
        return None;
    }
    let mut all = Vec::new();
    for s in at {
        match s {
            Slice::Rest => all.extend(vec![Slice::All; shape.len() - named]),
            s => all.push(*s),
        }
    }
    if rests == 0 {
        all.extend(vec![Slice::All; shape.len() - named]);
    }
    let (mut out, mut from, mut axis) = (Vec::new(), vec![Vec::new()], 0);
    for s in all {
        let list = match s {
            Slice::New => {
                out.push(1);
                continue;
            }
            Slice::All => (0..shape[axis]).collect(),
            Slice::At(i) => vec![axis_of(i, shape[axis])?],
            Slice::Range { step: 0, .. } => return None,
            Slice::Range { from, to, step } => python(shape[axis], from, to, step),
            Slice::Rest => unreachable!(),
        };
        if !matches!(s, Slice::At(_)) {
            out.push(list.len());
        }
        from =
            from.iter().flat_map(|p: &Vec<usize>| list.iter().map(move |&i| [p.as_slice(), &[i]].concat())).collect();
        axis += 1;
    }
    Some((out, from))
}

fn same(a: &Array<i32>, p: &Plain) {
    assert_eq!((a.shape(), a.to_vec()), (&p.shape[..], p.data.clone()));
    assert_eq!((a.len(), a.is_empty(), a.ndim()), (p.data.len(), p.data.is_empty(), p.shape.len()));
    assert!(a.iter().eq(p.data.iter().copied()));
    if let Some(s) = a.as_slice() {
        assert_eq!(s, p.data);
    }
    assert!(places(&p.shape).iter().all(|q| a.get(q) == Some(p.at(q))));
    assert_eq!(a, &Array::new(&p.shape, p.data.clone()).unwrap());
}

/// Two shapes as one, if they match.
fn both(a: &Plain, b: &Plain) -> Option<Vec<usize>> {
    let n = a.shape.len().max(b.shape.len());
    let of = |p: &Plain, i: usize| (i + p.shape.len()).checked_sub(n).map_or(1, |i| p.shape[i]);
    let shape: Vec<usize> = (0..n).map(|i| if of(a, i) == 1 { of(b, i) } else { of(a, i) }).collect();
    (a.goes_into(&shape) && b.goes_into(&shape)).then_some(shape)
}

fn check(got: Result<Array<i32>, brightkiln::num::NumError>, want: Option<Plain>) -> Option<(Array<i32>, Plain)> {
    assert_eq!(got.is_ok(), want.is_some(), "{got:?} {want:?}");
    let (a, p) = (got.ok()?, want?);
    same(&a, &p);
    Some((a, p))
}

/// Runs the program that `bytes` describe. Panics where the arrays and the plain way differ.
pub fn run(bytes: &[u8]) {
    let mut b = Bytes(bytes, 0);
    let mut pool: Vec<(Array<i32>, Plain)> = Vec::new();
    for _ in 0..3 {
        let ndim = b.byte() % 5;
        let shape: Vec<usize> = (0..ndim).map(|_| [1, 2, 3, 4, 5, 1, 2, 0][b.byte() % 8]).collect();
        let data: Vec<i32> = (0..shape.iter().product()).map(|_| b.value()).collect();
        pool.push((Array::new(&shape, data.clone()).unwrap(), Plain { shape, data }));
    }
    while b.1 < b.0.len() {
        let op = b.byte() % 24;
        let (i, j) = (b.byte() % pool.len(), b.byte() % pool.len());
        let ((a, p), (c, q)) = (pool[i].clone(), pool[j].clone());
        let n = p.shape.len();
        let new = match op {
            0..=2 => {
                let at = slices(&mut b);
                let want = part(&p.shape, &at);
                check(
                    a.slice(&at),
                    want.map(|(shape, from)| Plain { shape, data: from.iter().map(|f| p.at(f)).collect() }),
                )
            }
            3 | 4 => {
                // in place, in the pool: its other arrays must not change
                let at = slices(&mut b);
                let one = b.byte() % 3 == 0;
                let v = if one { Plain { shape: vec![], data: vec![b.value()] } } else { q };
                let want = part(&p.shape, &at).filter(|(shape, _)| v.goes_into(shape));
                drop(a);
                let got = if one { pool[i].0.assign(&at, v.data[0]) } else { pool[i].0.assign(&at, &c) };
                assert_eq!(got.is_ok(), want.is_some());
                if let Some((shape, from)) = want {
                    for (to, f) in places(&shape).iter().zip(&from) {
                        let k = p.index(f);
                        pool[i].1.data[k] = v.spread(to);
                    }
                }
                None
            }
            5 => {
                let mut order: Vec<usize> = (0..n).collect();
                for k in (1..n).rev() {
                    order.swap(k, b.byte() % (k + 1));
                }
                let axes: Vec<isize> =
                    order.iter().map(|&k| k as isize - if b.byte() & 1 == 1 { n as isize } else { 0 }).collect();
                let shape: Vec<usize> = order.iter().map(|&k| p.shape[k]).collect();
                let want = Plain::make(shape, |to| {
                    let mut f = vec![0; n];
                    order.iter().zip(to).for_each(|(&k, &i)| f[k] = i);
                    p.at(&f)
                });
                if order.iter().rev().copied().eq(0..n) {
                    same(&a.transpose(), &want);
                }
                check(a.permute(&axes), Some(want))
            }
            6 => {
                let axis = b.place();
                check(
                    a.flip(axis),
                    axis_of(axis, n).map(|k| {
                        Plain::make(p.shape.clone(), |f| {
                            let mut f = f.to_vec();
                            f[k] = p.shape[k] - 1 - f[k];
                            p.at(&f)
                        })
                    }),
                )
            }
            7 => {
                let k = p.data.len();
                let first = [1, 2, 3, 4, 6][b.byte() % 5];
                if k > 0 && k.is_multiple_of(first) {
                    let want = Plain { shape: vec![first, k / first], data: p.data.clone() };
                    check(a.reshape(&[first as isize, -1]), Some(want))
                } else {
                    check(a.flatten(), Some(Plain { shape: vec![k], data: p.data.clone() }))
                }
            }
            8 => {
                let want = p.goes_into(&q.shape).then(|| Plain::make(q.shape.clone(), |f| p.spread(f)));
                check(a.broadcast_to(&q.shape), want)
            }
            9 => {
                let axis = b.place();
                let want = axis_of(axis, n)
                    .filter(|&k| q.shape.len() == n && (0..n).all(|i| i == k || p.shape[i] == q.shape[i]));
                let want = want.filter(|&k| p.shape[k] + q.shape[k] < 40).map(|k| {
                    let mut shape = p.shape.clone();
                    shape[k] += q.shape[k];
                    Plain::make(shape, |f| {
                        let mut f = f.to_vec();
                        if f[k] < p.shape[k] {
                            return p.at(&f);
                        }
                        f[k] -= p.shape[k];
                        q.at(&f)
                    })
                });
                let got = Array::concat(&[&a, &c], axis);
                if want.is_none() && got.is_ok() {
                    None
                } else {
                    check(got, want)
                }
            }
            10 => {
                let (by, axis) = (b.place(), b.place());
                check(
                    a.roll(by, axis),
                    axis_of(axis, n).map(|k| {
                        Plain::make(p.shape.clone(), |f| {
                            let mut f = f.to_vec();
                            f[k] = (f[k] as i128 - by as i128).rem_euclid(p.shape[k] as i128) as usize;
                            p.at(&f)
                        })
                    }),
                )
            }
            11 => {
                let axis = b.place();
                let places: Vec<i64> = (0..b.byte() % 5).map(|_| b.place() as i64).collect();
                let want = axis_of(axis, n).and_then(|k| {
                    let from: Option<Vec<usize>> = places.iter().map(|&i| axis_of(i as isize, p.shape[k])).collect();
                    let from = from?;
                    let mut shape = p.shape.clone();
                    shape[k] = from.len();
                    Some(Plain::make(shape, |f| {
                        let mut f = f.to_vec();
                        f[k] = from[f[k]];
                        p.at(&f)
                    }))
                });
                check(a.take(&places, axis), want)
            }
            12..=16 => {
                let f: fn(i128, i128) -> Option<i128> = match op {
                    12 => |x, y| Some(x + y),
                    13 => |x, y| Some(x - y),
                    14 => |x, y| Some(x * y),
                    15 => |x, y| {
                        if y == 0 {
                            None
                        } else {
                            Some((x - x.rem_euclid(y.abs())) / y - i128::from(y < 0 && x.rem_euclid(-y) != 0))
                        }
                    },
                    _ => |x, y| if y == 0 { None } else { Some((x % y + y) % y) },
                };
                let want = both(&p, &q).and_then(|shape| {
                    let data = places(&shape)
                        .into_iter()
                        .map(|to| f(p.spread(&to).into(), q.spread(&to).into()).and_then(|v| v.try_into().ok()));
                    let data = data.collect::<Option<Vec<i32>>>()?;
                    Some(Plain { shape, data })
                });
                let got = match op {
                    12 => a.add(&c),
                    13 => a.sub(&c),
                    14 => a.mul(&c),
                    15 => a.floor_div(&c),
                    _ => a.rem(&c),
                };
                check(got, want)
            }
            17 => {
                let v = b.value();
                let mask = a.greater(v).unwrap();
                let over = |x: &i32| *x > v;
                assert_eq!(mask.to_vec(), p.data.iter().map(over).collect::<Vec<_>>());
                assert_eq!(mask.count_true(), p.data.iter().filter(|x| over(x)).count());
                let found = mask.places().unwrap();
                assert_eq!(found.shape(), [mask.count_true(), n]);
                let want = places(&p.shape).into_iter().filter(|q| over(&p.at(q))).flatten().map(|i| i as i64);
                assert!(found.iter().eq(want));
                let data: Vec<i32> = p.data.iter().copied().filter(over).collect();
                drop(a);
                pool[i].0.assign_where(&mask, 1).unwrap();
                pool[i].1.data.iter_mut().filter(|x| over(x)).for_each(|x| *x = 1);
                let want = Plain { shape: vec![data.len()], data };
                let copy = Array::new(&p.shape, p.data.clone()).unwrap();
                check(copy.select(&mask), Some(want))
            }
            18 => {
                let want = both(&p, &q).map(|s| Plain::make(s, |f| if p.spread(f) < 0 { 7 } else { q.spread(f) }));
                check(a.less(0).unwrap().choose(7, &c), want)
            }
            19 => {
                let axis = b.place();
                let want = axis_of(axis, n);
                let (got, order) = (a.sort(axis), a.argsort(axis));
                assert_eq!(order.is_ok(), want.is_some());
                if let (Ok(order), Some(k)) = (order, want) {
                    let want = p.by_line(k, |l| {
                        let mut o: Vec<i64> = (0..l.len() as i64).collect();
                        o.sort_by_key(|&i| (l[i as usize], i));
                        o
                    });
                    assert_eq!((order.shape(), order.to_vec()), (&p.shape[..], want));
                }
                let sorted = |l: &[i32]| {
                    let mut l: Vec<i64> = l.iter().map(|&v| v.into()).collect();
                    l.sort_unstable();
                    l
                };
                let data = |k| p.by_line(k, sorted).iter().map(|&v| v as i32).collect();
                check(got, want.map(|k| Plain { shape: p.shape.clone(), data: data(k) }))
            }
            20 => {
                let axis = b.place();
                let got = a.running_sum(axis);
                let want = axis_of(axis, n);
                assert_eq!(got.is_ok(), want.is_some());
                if let (Ok(got), Some(k)) = (got, want) {
                    let so_far = |l: &[i32]| {
                        l.iter()
                            .scan(0, |s, &v| {
                                *s += i64::from(v);
                                Some(*s)
                            })
                            .collect()
                    };
                    assert_eq!((got.shape(), got.to_vec()), (&p.shape[..], p.by_line(k, so_far)));
                }
                None
            }
            21 | 22 => {
                let axis = b.place();
                let whole: i64 = p.data.iter().map(|&v| i64::from(v)).sum();
                assert_eq!(a.sum().unwrap(), whole);
                assert_eq!(a.min().ok(), p.data.iter().min().copied());
                assert_eq!(a.max().ok(), p.data.iter().max().copied());
                if let Ok(m) = a.mean() {
                    assert_eq!(m, whole as f64 / p.data.len() as f64);
                }
                let Some(k) = axis_of(axis, n) else {
                    assert!(a.sum_axis(axis).is_err() && a.min_axis(axis).is_err());
                    continue;
                };
                let (rest, lines) = p.lines(k);
                let sums = a.sum_axis(axis).unwrap();
                let want: Vec<i64> = lines.iter().map(|l| l.iter().map(|&v| i64::from(v)).sum()).collect();
                assert_eq!((sums.shape(), sums.to_vec()), (&rest[..], want));
                let first = |best: fn(&i32, &i32) -> bool| -> Vec<i64> {
                    let of = |l: &Vec<i32>| (0..l.len()).find(|&i| l.iter().all(|v| best(&l[i], v)));
                    lines.iter().map(|l| of(l).unwrap() as i64).collect()
                };
                if p.shape[k] == 0 {
                    assert!(a.argmin_axis(axis).is_err() && a.max_axis(axis).is_err() && a.mean_axis(axis).is_err());
                    continue;
                }
                assert_eq!(a.argmin_axis(axis).unwrap().to_vec(), first(|x, y| x <= y));
                assert_eq!(a.argmax_axis(axis).unwrap().to_vec(), first(|x, y| x >= y));
                let want = lines.iter().map(|l| l.iter().max().copied().unwrap()).collect();
                check(a.max_axis(axis), Some(Plain { shape: rest, data: want }))
            }
            _ => {
                let _ = (a.to_string(), format!("{a:?}"));
                let v = b.value();
                let f: Vec<usize> = (0..n).map(|_| b.byte() % 5).collect();
                drop(a);
                let there = f.iter().zip(&p.shape).all(|(i, d)| i < d);
                assert_eq!(pool[i].0.set(&f, v).is_ok(), there);
                if there {
                    pool[i].1.data[p.index(&f)] = v;
                }
                pool[i].0.map_in_place(|v| v.wrapping_add(1)).unwrap();
                pool[i].1.data.iter_mut().for_each(|v| *v = v.wrapping_add(1));
                check(pool[i].0.compact(), Some(pool[i].1.clone()))
            }
        };
        if let Some((a, p)) = new.filter(|(_, p)| p.data.len() < 400 && p.shape.len() < 7) {
            if pool.len() < 6 {
                pool.push((a, p));
            } else {
                pool[j] = (a, p);
            }
        }
        // nothing else may have changed
        pool.iter().for_each(|(a, p)| same(a, p));
    }
}
