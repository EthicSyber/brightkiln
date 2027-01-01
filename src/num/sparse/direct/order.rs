//! In which order the unknowns are eliminated. Eliminating one joins all its neighbours with each other, and those joins are what has to be stored: so next
//! comes always the one with the fewest, as far as can be told cheaply.
//!
//! This is the approximate minimum degree ordering of Amestoy, Davis and Duff (1996). What an eliminated unknown joined is kept as one list (an "element"), not as the
//! pairs; unknowns with the same neighbours become one; and the number of neighbours is bounded from above instead of counted.

use super::super::super::array::room;
use super::super::super::NumError;
use super::super::{add_up, filled, push, Sparse};
use crate::num::Number;

const NONE: u32 = u32::MAX;

/// Which unknowns appear together, without each with itself: the neighbours of `i` lie from `starts[i]` to `starts[i + 1]`.
pub struct Graph {
    pub starts: Vec<usize>,
    pub to: Vec<u32>,
}

/// The places of `A + Aᵀ`; those of only the lower triangle and its mirror image, if `lower`.
pub fn both_ways<T: Number>(a: &Sparse<T>, lower: bool) -> Result<Graph, NumError> {
    let n = a.shape[0];
    let pairs = || {
        (0..n).flat_map(move |i| {
            a.row(i).0.iter().map(move |&j| (i, j as usize)).filter(move |&(i, j)| j < i || j > i && !lower)
        })
    };
    let mut starts = filled(n + 1, 0)?;
    pairs().for_each(|(i, j)| {
        starts[i + 1] += 1;
        starts[j + 1] += 1;
    });
    add_up(&mut starts);
    let mut at: Vec<usize> = room(n)?;
    at.extend_from_slice(&starts[..n]);
    let mut to = filled(starts[n], 0)?;
    for (i, j) in pairs() {
        for (i, j) in [(i, j), (j, i)] {
            to[at[i]] = j as u32;
            at[i] += 1;
        }
    }
    // what is in both triangles is there twice
    let (mut last, mut out, mut from) = (filled(n, NONE)?, 0, 0);
    for i in 0..n {
        let end = starts[i + 1];
        for k in from..end {
            let j = to[k];
            if last[j as usize] != i as u32 {
                last[j as usize] = i as u32;
                to[out] = j;
                out += 1;
            }
        }
        from = end;
        starts[i + 1] = out;
    }
    to.truncate(out);
    Ok(Graph { starts, to })
}

/// So many neighbours are too many: such a row makes everything full wherever it comes, and looking at it takes long.
fn many(n: usize) -> usize {
    ((n as f64).sqrt() * 10.0).max(16.0) as usize
}

/// The places of `Aᵀ A`, which hold whatever rows are exchanged on the way. Rows with very many numbers are left out. `t` is `Aᵀ`.
pub fn columns_together<T: Number>(a: &Sparse<T>, t: &Sparse<T>) -> Result<Graph, NumError> {
    let n = a.shape[1];
    let many = many(n);
    let mut starts = room(n + 1)?;
    starts.push(0);
    let (mut to, mut last) = (Vec::new(), filled(n, NONE)?);
    for i in 0..n {
        last[i] = i as u32;
        for &r in t.row(i).0 {
            let row = a.row(r as usize).0;
            if row.len() > many {
                continue;
            }
            for &j in row {
                if last[j as usize] != i as u32 {
                    last[j as usize] = i as u32;
                    push(&mut to, j)?;
                }
            }
        }
        starts.push(to.len());
    }
    Ok(Graph { starts, to })
}

/// Lists of the unknowns with each number of neighbours.
struct Lists {
    first: Vec<u32>,
    next: Vec<u32>,
    before: Vec<u32>,
    /// No list before this one has anything in it.
    least: usize,
}

impl Lists {
    fn put(&mut self, i: u32, many: usize) {
        let old = self.first[many];
        (self.next[i as usize], self.before[i as usize]) = (old, NONE);
        if old != NONE {
            self.before[old as usize] = i;
        }
        self.first[many] = i;
        self.least = self.least.min(many);
    }

    fn take(&mut self, i: u32, many: usize) {
        let (next, before) = (self.next[i as usize], self.before[i as usize]);
        if next != NONE {
            self.before[next as usize] = before;
        }
        match before {
            NONE => self.first[many] = next,
            b => self.next[b as usize] = next,
        }
    }
}

/// The unknowns in the order to eliminate them in: few joins, and those that end up with the same neighbours next to each other.
pub fn find(graph: Graph) -> Result<Vec<usize>, NumError> {
    let n = graph.starts.len() - 1;
    let (mut starts, mut to) = (room(n + 1)?, room(graph.to.len())?);
    starts.extend_from_slice(&graph.starts);
    to.extend_from_slice(&graph.to);
    let order = least_neighbours(Graph { starts, to })?;
    let mut place = filled(n, 0u32)?;
    order.iter().enumerate().for_each(|(k, &i)| place[i] = k as u32);
    let parent = parents(n, |k| {
        let i = order[k];
        graph.to[graph.starts[i]..graph.starts[i + 1]].iter().map(|&j| place[j as usize])
    })?;
    let mut out = families(&parent)?;
    out.iter_mut().for_each(|k| *k = order[*k]);
    Ok(out)
}

/// The unknown that each one hands on to: the first row below the diagonal of its column. `row` gives the numbers of a row; those on or above the diagonal are passed over.
pub fn parents<I: Iterator<Item = u32>>(n: usize, row: impl Fn(usize) -> I) -> Result<Vec<u32>, NumError> {
    // (and a short cut to the last of them so far)
    let (mut parent, mut far) = (filled(n, NONE)?, filled(n, NONE)?);
    for k in 0..n {
        for j in row(k) {
            let mut j = j as usize;
            while j < k {
                let next = far[j];
                far[j] = k as u32;
                if next == NONE {
                    parent[j] = k as u32;
                    break;
                }
                j = next as usize;
            }
        }
    }
    Ok(parent)
}

/// An order in which each comes after all that hand on to it, and those next to each other.
fn families(parent: &[u32]) -> Result<Vec<usize>, NumError> {
    let n = parent.len();
    let (mut first, mut next) = (filled(n, NONE)?, filled(n, NONE)?);
    for (i, &p) in parent.iter().enumerate().rev().filter(|(_, &p)| p != NONE) {
        next[i] = first[p as usize];
        first[p as usize] = i as u32;
    }
    let (mut out, mut stack): (Vec<usize>, Vec<usize>) = (room(n)?, room(n)?);
    for root in (0..n).filter(|&i| parent[i] == NONE) {
        stack.push(root);
        while let Some(&i) = stack.last() {
            match first[i] {
                NONE => {
                    out.push(i);
                    stack.pop();
                }
                child => {
                    first[i] = next[child as usize];
                    stack.push(child as usize);
                }
            }
        }
    }
    Ok(out)
}

fn least_neighbours(graph: Graph) -> Result<Vec<usize>, NumError> {
    let Graph { starts, mut to } = graph;
    let n = starts.len() - 1;
    // Each unknown's list: the elements it is in, up to `middle`, then the unknowns that no element joins it with yet. It never gets longer.
    let (mut middle, mut end): (Vec<usize>, Vec<usize>) = (room(n)?, room(n)?);
    middle.extend_from_slice(&starts[..n]);
    end.extend_from_slice(&starts[1..]);
    // How many unknowns each stands for: 0 once it is eliminated or part of another, below 0 while it is in the element at hand.
    let mut stands = filled(n, 1i64)?;
    // For those that are part of another, or went along with one: which.
    let mut with = filled(n, NONE)?;
    // The unknowns of each element, where they are in `members`, and how many they stand for (0: the element is part of a later one).
    let (mut members, mut part, mut size) = (Vec::new(), filled(n, (0, 0))?, filled(n, 0i64)?);
    let mut lists =
        Lists { first: filled(n.max(1), NONE)?, next: filled(n, NONE)?, before: filled(n, NONE)?, least: 0 };
    let mut degree = filled(n, 0i64)?;
    let (mut pivots, mut last) = (room(n)?, Vec::new());
    for i in (0..n).rev() {
        let d = end[i] - starts[i];
        if d > many(n) {
            stands[i] = 0;
            push(&mut last, i as u32)?;
        } else {
            degree[i] = d as i64;
            lists.put(i as u32, d);
        }
    }
    let all = (n - last.len()) as i64;
    let mut gone = 0;
    // `seen[e] - stamp` is how many an element has outside the one at hand; less than 0: not looked at yet
    let (mut seen, mut stamp) = (filled(n, 0i64)?, 1i64);
    let mut alike: Vec<(u64, u32)> = Vec::new();
    while gone < all {
        while lists.first[lists.least] == NONE {
            lists.least += 1;
        }
        let p = lists.first[lists.least] as usize;
        lists.take(p as u32, lists.least);
        gone += stands[p];
        stands[p] = 0;
        pivots.push(p);
        // its element: all it is joined with
        let from = members.len();
        let mut weight = 0;
        let mut join = |i: u32, members: &mut Vec<u32>| {
            let s = stands[i as usize];
            if s > 0 {
                weight += s;
                stands[i as usize] = -s;
                lists.take(i, degree[i as usize] as usize);
                push(members, i)?;
            }
            Ok::<(), NumError>(())
        };
        for &e in &to[starts[p]..middle[p]] {
            let (a, b) = if size[e as usize] > 0 { part[e as usize] } else { (0, 0) };
            size[e as usize] = 0;
            for k in a..b {
                let i = members[k];
                join(i, &mut members)?;
            }
        }
        for &i in &to[middle[p]..end[p]] {
            join(i, &mut members)?;
        }
        for &i in &members[from..] {
            let s = -stands[i as usize];
            for &e in &to[starts[i as usize]..middle[i as usize]] {
                let e = e as usize;
                if size[e] > 0 {
                    seen[e] = if seen[e] >= stamp { seen[e] } else { stamp + size[e] } - s;
                }
            }
        }
        alike.clear();
        alike.try_reserve(members.len() - from).map_err(|_| super::super::no_memory(members.len()))?;
        for &i in &members[from..] {
            let (at, i) = (i, i as usize);
            let (mut out, mut d, mut hash) = (starts[i], 0, 0u64);
            for k in starts[i]..middle[i] {
                let e = to[k];
                let outside = seen[e as usize] - stamp;
                if size[e as usize] == 0 {
                    continue;
                }
                if outside == 0 {
                    // all of it is in the new one
                    size[e as usize] = 0;
                    continue;
                }
                d += outside;
                hash += u64::from(e);
                to[out] = e;
                out += 1;
            }
            let elements = out;
            for k in middle[i]..end[i] {
                let j = to[k];
                let s = stands[j as usize];
                if s > 0 {
                    d += s;
                    hash += u64::from(j);
                    to[out] = j;
                    out += 1;
                }
            }
            if d == 0 {
                // nothing but this element: it can go along with `p`
                with[i] = p as u32;
                gone -= stands[i];
                weight += stands[i];
                stands[i] = 0;
                continue;
            }
            degree[i] = degree[i].min(d);
            // (at least one place is free: that of `p`, or of an element that `p` was in)
            to[out] = to[elements];
            to[elements] = p as u32;
            (middle[i], end[i]) = (elements + 1, out + 1);
            alike.push((hash, at));
        }
        stamp += n as i64 + 1;
        // those with the same neighbours become one
        alike.sort_unstable();
        for (k, &(hash, i)) in alike.iter().enumerate() {
            let i = i as usize;
            if stands[i] == 0 || alike.get(k + 1).is_none_or(|o| o.0 != hash) {
                continue;
            }
            to[starts[i]..end[i]].iter().for_each(|&x| seen[x as usize] = stamp);
            for &(_, j) in alike[k + 1..].iter().take_while(|o| o.0 == hash) {
                let j = j as usize;
                let same = stands[j] != 0
                    && end[j] - starts[j] == end[i] - starts[i]
                    && middle[j] - starts[j] == middle[i] - starts[i]
                    && to[starts[j]..end[j]].iter().all(|&x| seen[x as usize] == stamp);
                if same {
                    stands[i] += stands[j];
                    stands[j] = 0;
                    with[j] = i as u32;
                }
            }
            stamp += 1;
        }
        let mut out = from;
        for k in from..members.len() {
            let i = members[k] as usize;
            let s = -stands[i];
            if s > 0 {
                stands[i] = s;
                degree[i] = (degree[i] + weight - s).min(all - gone - s);
                lists.put(i as u32, degree[i] as usize);
                members[out] = i as u32;
                out += 1;
            }
        }
        members.truncate(out);
        (part[p], size[p]) = ((from, out), weight);
    }
    // each one after the one it went along with
    let mut rank = filled(n, NONE)?;
    pivots.iter().enumerate().for_each(|(k, &p)| rank[p] = k as u32);
    let mut way = Vec::new();
    for i in 0..n {
        let mut at = i;
        while rank[at] == NONE && with[at] != NONE {
            push(&mut way, at)?;
            at = with[at] as usize;
        }
        let r = rank[at];
        way.drain(..).for_each(|i| rank[i] = r);
    }
    let mut at = filled(pivots.len() + 1, 0)?;
    rank.iter().filter(|&&r| r != NONE).for_each(|&r| at[r as usize + 1] += 1);
    add_up(&mut at);
    let mut order = filled(n, 0)?;
    for (i, &r) in rank.iter().enumerate().filter(|(_, &r)| r != NONE) {
        order[at[r as usize]] = i;
        at[r as usize] += 1;
    }
    last.iter().rev().enumerate().for_each(|(k, &i)| order[all as usize + k] = i as usize);
    Ok(order)
}
