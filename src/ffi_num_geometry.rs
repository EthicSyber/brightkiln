//! The C API of `num::geometry`: points and outlines (`bk_geometry_*`), the nearest ones (`bk_neighbours_*`), triangles (`bk_triangulation_*`), and surfaces through scattered values (`bk_scattered_*`). (0.40)
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, lock, out, put};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_imaging::free_keep;
use crate::ffi_num::{array, give, nrun, BkArray};
use crate::ffi_num_linalg::give_all;
use crate::ffi_num_stats::{reals, with_generator, BkGenerator};
use crate::num::geometry::near::{Near, Tree};
use crate::num::geometry::{self, Combine, Corners, Fill, Triangulation};
use crate::num::interpolate::Surface;
use crate::num::{AnyArray, Array, NumError};
use crate::BK_OK;
use std::sync::Mutex;

/// `how` of `bk_geometry_combine`: what is in one of the shapes or in both.
pub const BK_COMBINE_JOIN: u32 = 0;
/// What is in both.
pub const BK_COMBINE_OVERLAP: u32 = 1;
/// What is in the first but not in the second.
pub const BK_COMBINE_SUBTRACT: u32 = 2;
/// What is in one of them but not in both.
pub const BK_COMBINE_DIFFER: u32 = 3;

/// `fill` of `bk_geometry_untangle`: what an odd number of outlines go around, so an outline within another is a hole.
pub const BK_OUTLINE_EVEN_ODD: u32 = 0;
/// What is gone around more often in one direction than in the other, as in fonts.
pub const BK_OUTLINE_NON_ZERO: u32 = 1;

/// `corners` of `bk_geometry_grow`: arcs.
pub const BK_CORNERS_ROUND: u32 = 0;
/// The sides go on until they meet, or are cut off where that would be farther than four times the distance.
pub const BK_CORNERS_SHARP: u32 = 1;
/// A straight line from one side to the next.
pub const BK_CORNERS_CUT: u32 = 2;

/// Points, sorted so that the nearest to a place are found quickly. Free with `bk_neighbours_free`. It never changes, so threads can share it.
#[allow(dead_code)]
pub struct BkNeighbours {
    _private: [u8; 0],
}

/// Points joined to triangles. Free with `bk_triangulation_free`. It never changes, so threads can share it.
#[allow(dead_code)]
pub struct BkTriangulation {
    _private: [u8; 0],
}

/// A surface through values at scattered points. Free with `bk_scattered_free`. It never changes, so threads can share it.
#[allow(dead_code)]
pub struct BkScattered {
    _private: [u8; 0],
}

struct Points {
    tree: Tree,
    dims: usize,
    many: usize,
}

static TREES: Mutex<Option<Table<Points>>> = Mutex::new(None);
static TRIANGLES: Mutex<Option<Table<Triangulation>>> = Mutex::new(None);
static SURFACES: Mutex<Option<Table<Surface>>> = Mutex::new(None);

/// A table of `N` numbers in each row.
fn points<const N: usize>(a: *const BkArray, what: &str) -> Result<Vec<[f64; N]>, i32> {
    let a = reals(a)?;
    match *a.shape() {
        [_, n] if n == N => {}
        [0] => return Ok(Vec::new()),
        ref s => return Err(invalid(format!("the {what} are a row of {N} numbers each, not an array of shape {s:?}"))),
    }
    let all = a.to_vec();
    Ok(all.chunks_exact(N).map(|p| std::array::from_fn(|i| p[i])).collect())
}

/// Whole numbers that say where something is; what is not one is an error.
fn places(a: *const BkArray, what: &str) -> Result<(Vec<usize>, Vec<usize>), i32> {
    let a = array(a)?;
    if !a.dtype().is_integer() && !a.is_empty() {
        return Err(invalid(format!("the {what} are whole numbers, not {}", a.dtype())));
    }
    let all = a.cast::<i64>().map_err(NumError::fail)?;
    let list = all.iter().map(|i| usize::try_from(i).map_err(|_| invalid(format!("{i} in the {what}"))));
    Ok((a.shape().to_vec(), list.collect::<Result<_, _>>()?))
}

/// Outlines: their corners one after the other, and how many each has.
fn outlines(corners: *const BkArray, counts: *const BkArray) -> Result<Vec<Vec<[f64; 2]>>, i32> {
    let (mut rest, (_, counts)) = (&points::<2>(corners, "corners")?[..], places(counts, "counts")?);
    let mut all = Vec::with_capacity(counts.len());
    for n in counts {
        let (one, after) =
            rest.split_at_checked(n).ok_or_else(|| invalid("the counts are more than there are corners"))?;
        all.push(one.to_vec());
        rest = after;
    }
    if rest.is_empty() {
        Ok(all)
    } else {
        Err(invalid(format!("there are {} corners more than the counts say", rest.len())))
    }
}

fn whole(i: usize) -> i64 {
    // (a place in memory always fits)
    i as i64
}

fn table_of<const N: usize>(rows: impl IntoIterator<Item = [i64; N]>) -> Result<AnyArray, i32> {
    let all: Vec<i64> = rows.into_iter().flatten().collect();
    Ok(Array::new(&[all.len() / N, N], all).map_err(NumError::fail)?.into())
}

fn numbers_of<const N: usize>(rows: impl IntoIterator<Item = [f64; N]>) -> Result<AnyArray, i32> {
    let all: Vec<f64> = rows.into_iter().flatten().collect();
    Ok(Array::new(&[all.len() / N, N], all).map_err(NumError::fail)?.into())
}

fn list(all: impl IntoIterator<Item = usize>) -> AnyArray {
    Array::from(all.into_iter().map(whole).collect::<Vec<i64>>()).into()
}

/// Gives outlines as they come in.
fn give_outlines(all: &[Vec<[f64; 2]>], corners: *mut *mut BkArray, counts: *mut *mut BkArray) -> Result<i32, i32> {
    let made = [numbers_of(all.iter().flatten().copied())?, list(all.iter().map(Vec::len))];
    out(corners, "the corners")?;
    out(counts, "the counts")?;
    give_all([corners, counts], made);
    Ok(BK_OK)
}

/// `N` numbers of the caller's.
fn few<const N: usize>(p: *const f64, what: &str) -> Result<[f64; N], i32> {
    let v = slice(p, N, what)?;
    Ok(std::array::from_fn(|i| v[i]))
}

// ------------------------------------------------------------------ exact questions

/// Which way it turns from `a` over `b` to `c`, each two numbers: 1 to the left (with y going up), -1 to the right, 0 straight on. Without a mistake for any finite numbers.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_turn(a: *const f64, b: *const f64, c: *const f64, out_turn: *mut i32) -> i32 {
    nrun(|| {
        let o = out(out_turn, "the turn")?;
        *o = geometry::turn(few(a, "point")?, few(b, "point")?, few(c, "point")?) as i32;
        Ok(BK_OK)
    })
}

/// On which side of the plane through `a`, `b` and `c` the point `d` is, each three numbers: 1 where they are seen to go counterclockwise, -1 on the other side, 0 on the plane. Without a mistake for any finite numbers.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_side(
    a: *const f64,
    b: *const f64,
    c: *const f64,
    d: *const f64,
    out_side: *mut i32,
) -> i32 {
    nrun(|| {
        let o = out(out_side, "the side")?;
        *o = geometry::side(few(a, "point")?, few(b, "point")?, few(c, "point")?, few(d, "point")?) as i32;
        Ok(BK_OK)
    })
}

/// Whether `d` is in the circle through `a`, `b` and `c`, each two numbers: 1 inside, -1 outside, 0 on it. Without a mistake for any finite numbers.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_in_circle(
    a: *const f64,
    b: *const f64,
    c: *const f64,
    d: *const f64,
    out_inside: *mut i32,
) -> i32 {
    nrun(|| {
        let o = out(out_inside, "the result")?;
        *o = geometry::in_circle(few(a, "point")?, few(b, "point")?, few(c, "point")?, few(d, "point")?) as i32;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ hulls, scattered points

/// The corners of the smallest convex shape around points on a plane (`n` rows of 2), counterclockwise: their places in `points` (`BK_DTYPE_I64`).
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_hull(points_2d: *const BkArray, out_corners: *mut *mut BkArray) -> i32 {
    give(out_corners, || Ok(list(geometry::hull(&points(points_2d, "points")?).map_err(NumError::fail)?)))
}

/// The sheet around points in space (`n` rows of 3): the places of its corners in `points`, in order, and its faces, each seen from outside counterclockwise. Those come one after the other in `out_faces`,
/// with how many corners each has in `out_counts`; `out_triangles` has them cut into triangles, in rows of 3. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_hull_3(
    points_3d: *const BkArray,
    out_corners: *mut *mut BkArray,
    out_faces: *mut *mut BkArray,
    out_counts: *mut *mut BkArray,
    out_triangles: *mut *mut BkArray,
    out_volume: *mut f64,
    out_area: *mut f64,
) -> i32 {
    nrun(|| {
        let p = points(points_3d, "points")?;
        let h = geometry::hull_3(&p).map_err(NumError::fail)?;
        let made = [
            list(h.corners.iter().copied()),
            list(h.faces.iter().flatten().copied()),
            list(h.faces.iter().map(Vec::len)),
            table_of(h.triangles().into_iter().map(|t| t.map(whole)))?,
        ];
        put(out_volume, h.volume(&p));
        put(out_area, h.area(&p));
        give_all([out_corners, out_faces, out_counts, out_triangles], made);
        Ok(BK_OK)
    })
}

/// Random points that are nowhere nearer to each other than `apart`, and fill the box from `low` to `high` evenly: a row of `dims` numbers (1 to 3) for each.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_scatter(
    generator: *mut BkGenerator,
    low: *const f64,
    high: *const f64,
    dims: usize,
    apart: f64,
    out_points: *mut *mut BkArray,
) -> i32 {
    give(out_points, || {
        if !(1..=3).contains(&dims) {
            return Err(invalid(format!("points of {dims} dimensions, where 1 to 3 are possible")));
        }
        let (low, high) = (slice(low, dims, "low corner")?, slice(high, dims, "high corner")?);
        macro_rules! of {
            ($n:literal) => {{
                let (low, high): ([f64; $n], [f64; $n]) = (few(low.as_ptr(), "low")?, few(high.as_ptr(), "high")?);
                numbers_of(with_generator(generator, |g| geometry::scatter(g, low, high, apart))?)
            }};
        }
        match dims {
            1 => of!(1),
            2 => of!(2),
            _ => of!(3),
        }
    })
}

// ------------------------------------------------------------------ neighbours

/// Sorts points of any number of dimensions, a row for each.
#[no_mangle]
pub unsafe extern "C" fn bk_neighbours_new(points: *const BkArray, out_neighbours: *mut *mut BkNeighbours) -> i32 {
    nrun(|| {
        let o = out(out_neighbours, "the new neighbours")?;
        let a = reals(points)?;
        let &[many, dims] = a.shape() else {
            return Err(invalid(format!(
                "points are a table with a row for each, not an array of shape {:?}",
                a.shape()
            )));
        };
        if dims == 0 {
            return Err(invalid("points of no dimensions"));
        }
        let tree = Tree::new(a.to_vec(), dims, many).map_err(NumError::fail)?;
        *o = add(&TREES, Points { tree, dims, many }) as *mut BkNeighbours;
        Ok(BK_OK)
    })
}

/// Frees them. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_neighbours_free(n: *mut BkNeighbours) -> i32 {
    if n.is_null() {
        return BK_OK;
    }
    free_keep(&TREES, n as usize, "neighbours")
}

/// How many `BkNeighbours`, `BkTriangulation` and `BkScattered` are not freed yet.
#[no_mangle]
pub extern "C" fn bk_geometry_live_handles() -> usize {
    table(&TREES, |t| t.len()) + table(&TRIANGLES, |t| t.len()) + table(&SURFACES, |t| t.len())
}

/// Places to ask for, a row for each.
fn asked(at: *const BkArray, dims: usize) -> Result<(usize, Vec<f64>), i32> {
    let a = reals(at)?;
    match *a.shape() {
        [n, d] if d == dims => Ok((n, a.to_vec())),
        ref s => Err(invalid(format!("places are a row of {dims} numbers each, not an array of shape {s:?}"))),
    }
}

/// The `many` points nearest to each place (a row of `at`), the nearest first: where they are in the points (`BK_DTYPE_I64`), and how far away, each with a row for a place. Where there are not so many points, -1 and infinity. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_neighbours_nearest(
    n: *const BkNeighbours,
    at: *const BkArray,
    many: usize,
    out_which: *mut *mut BkArray,
    out_distances: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let h = find(&TREES, n as usize, "neighbours")?;
        let p = lock(&h);
        let (rows, at) = asked(at, p.dims)?;
        let mut which = Array::full(&[rows, many], -1i64).map_err(NumError::fail)?.to_vec();
        let mut far = Array::full(&[rows, many], f64::INFINITY).map_err(NumError::fail)?.to_vec();
        for (i, at) in at.chunks_exact(p.dims).enumerate() {
            for (k, near) in p.tree.nearest(at, many.min(p.many)).map_err(NumError::fail)?.into_iter().enumerate() {
                (which[i * many + k], far[i * many + k]) = (whole(near.index), near.distance);
            }
        }
        let shape = [rows, many];
        let which = Array::new(&shape, which).map_err(NumError::fail)?.into();
        give_all([out_which, out_distances], [which, Array::new(&shape, far).map_err(NumError::fail)?.into()]);
        Ok(BK_OK)
    })
}

/// All points at most `radius` from each place (a row of `at`), the nearest first: how many there are for each place, and then, for one place after the other, where they are in the points and how far away. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_neighbours_within(
    n: *const BkNeighbours,
    at: *const BkArray,
    radius: f64,
    out_counts: *mut *mut BkArray,
    out_which: *mut *mut BkArray,
    out_distances: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let h = find(&TREES, n as usize, "neighbours")?;
        let p = lock(&h);
        let (_, at) = asked(at, p.dims)?;
        let (mut counts, mut all) = (Vec::new(), Vec::<Near>::new());
        for at in at.chunks_exact(p.dims) {
            let some = p.tree.within(at, radius).map_err(NumError::fail)?;
            counts.push(some.len());
            all.extend(some);
        }
        let far = Array::from(all.iter().map(|n| n.distance).collect::<Vec<_>>());
        give_all([out_counts, out_which, out_distances], [list(counts), list(all.iter().map(|n| n.index)), far.into()]);
        Ok(BK_OK)
    })
}

/// All pairs of points that are at most `radius` from each other: their places, in rows of 2, the smaller first, in order.
#[no_mangle]
pub unsafe extern "C" fn bk_neighbours_pairs(n: *const BkNeighbours, radius: f64, out_pairs: *mut *mut BkArray) -> i32 {
    give(out_pairs, || {
        let h = find(&TREES, n as usize, "neighbours")?;
        let p = lock(&h);
        table_of(p.tree.pairs(radius).map_err(NumError::fail)?.into_iter().map(|p| p.map(whole)))
    })
}

// ------------------------------------------------------------------ triangles

/// Joins points on a plane (`n` rows of 2) to triangles that are as even as can be (Delaunay's). `edges`, rows of 2 places in the points, have to be there as sides, and must not cross; null for none.
#[no_mangle]
pub unsafe extern "C" fn bk_triangulation_new(
    points_2d: *const BkArray,
    edges: *const BkArray,
    out_triangulation: *mut *mut BkTriangulation,
) -> i32 {
    nrun(|| {
        let o = out(out_triangulation, "the new triangulation")?;
        let p = points(points_2d, "points")?;
        let t = if edges.is_null() {
            geometry::triangulate(&p)
        } else {
            let (shape, all) = places(edges, "edges")?;
            if !matches!(shape[..], [_, 2] | [0]) {
                return Err(invalid(format!("edges are rows of two places, not an array of shape {shape:?}")));
            }
            geometry::triangulate_with(&p, &all.chunks_exact(2).map(|e| [e[0], e[1]]).collect::<Vec<_>>())
        };
        *o = add(&TRIANGLES, t.map_err(NumError::fail)?) as *mut BkTriangulation;
        Ok(BK_OK)
    })
}

/// Frees a triangulation. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_triangulation_free(t: *mut BkTriangulation) -> i32 {
    if t.is_null() {
        return BK_OK;
    }
    free_keep(&TRIANGLES, t as usize, "triangulation")
}

/// The triangles, as rows of 3 places in the points, counterclockwise; which triangle is beyond each side, the first one that from the first corner to the second, with -1 for none; and all sides, as rows of 2 places. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_triangulation_arrays(
    t: *const BkTriangulation,
    out_triangles: *mut *mut BkArray,
    out_beyond: *mut *mut BkArray,
    out_edges: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let h = find(&TRIANGLES, t as usize, "triangulation")?;
        let t = lock(&h);
        let made = [
            table_of(t.triangles.iter().map(|t| t.map(whole)))?,
            table_of((0..t.triangles.len()).map(|i| t.beyond(i).map(|b| b.map_or(-1, whole))))?,
            table_of(
                if out_edges.is_null() { Vec::new() } else { t.edges().map_err(NumError::fail)? }
                    .into_iter()
                    .map(|e| e.map(whole)),
            )?,
        ];
        give_all([out_triangles, out_beyond, out_edges], made);
        Ok(BK_OK)
    })
}

/// Which triangle each place is in (a row of `at`), -1 for none, and the shares of its corners in the place, which are 1 together: rows of 3, NaN for none. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_triangulation_find(
    t: *const BkTriangulation,
    at: *const BkArray,
    out_triangle: *mut *mut BkArray,
    out_shares: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let h = find(&TRIANGLES, t as usize, "triangulation")?;
        let t = lock(&h);
        let found: Vec<_> = points::<2>(at, "places")?.into_iter().map(|p| t.find(p)).collect();
        let which = Array::from(found.iter().map(|f| f.map_or(-1, |f| whole(f.0))).collect::<Vec<_>>());
        let shares = numbers_of(found.iter().map(|f| f.map_or([f64::NAN; 3], |f| f.1)))?;
        give_all([out_triangle, out_shares], [which.into(), shares]);
        Ok(BK_OK)
    })
}

/// Cuts a shape into triangles, for drawing it: rows of 3 places in `corners`. Outlines are their corners one after the other (`n` rows of 2), and how many corners each has, as in all calls that take them. An outline within another is a hole; they must not cross (`bk_geometry_untangle`).
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_triangulate_outlines(
    corners: *const BkArray,
    counts: *const BkArray,
    out_triangles: *mut *mut BkArray,
) -> i32 {
    give(out_triangles, || {
        let t = geometry::triangulate_outlines(&outlines(corners, counts)?).map_err(NumError::fail)?;
        table_of(t.into_iter().map(|t| t.map(whole)))
    })
}

/// Which part of a box, from `low` to `high` (2 numbers each), is nearest to each point: an outline for each, in the order of the points, counterclockwise. One without corners has no part of the box.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_voronoi(
    points_2d: *const BkArray,
    low: *const f64,
    high: *const f64,
    out_corners: *mut *mut BkArray,
    out_counts: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let p = points(points_2d, "points")?;
        let cells =
            geometry::voronoi(&p, few(low, "low corner")?, few(high, "high corner")?).map_err(NumError::fail)?;
        give_outlines(&cells, out_corners, out_counts)
    })
}

/// The lines on which a table of values has a level, with straight lines between its numbers. Its columns are at the places `x` and its rows at `y`. `out_closed` says for each line whether it is a ring (`BK_DTYPE_BOOL`); null if not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_contours(
    values: *const BkArray,
    x: *const BkArray,
    y: *const BkArray,
    level: f64,
    out_points: *mut *mut BkArray,
    out_counts: *mut *mut BkArray,
    out_closed: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let (x, y) = (reals(x)?.to_vec(), reals(y)?.to_vec());
        let lines = geometry::contours(&reals(values)?, &x, &y, level).map_err(NumError::fail)?;
        let (all, closed): (Vec<_>, Vec<bool>) = lines.into_iter().map(|c| (c.points, c.closed)).unzip();
        give_outlines(&all, out_points, out_counts)?;
        give_all([out_closed], [Array::from(closed).into()]);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ outlines

/// Combines two shapes as a `BK_COMBINE_*` says. What comes out never crosses itself; it goes counterclockwise (with y going up) around what is filled, and clockwise around holes.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_combine(
    a_corners: *const BkArray,
    a_counts: *const BkArray,
    b_corners: *const BkArray,
    b_counts: *const BkArray,
    how: u32,
    out_corners: *mut *mut BkArray,
    out_counts: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let how = match how {
            BK_COMBINE_JOIN => Combine::Join,
            BK_COMBINE_OVERLAP => Combine::Overlap,
            BK_COMBINE_SUBTRACT => Combine::Subtract,
            BK_COMBINE_DIFFER => Combine::Differ,
            n => return Err(invalid(format!("{n} is no BK_COMBINE_*"))),
        };
        let (a, b) = (outlines(a_corners, a_counts)?, outlines(b_corners, b_counts)?);
        give_outlines(&geometry::combine(&a, &b, how).map_err(NumError::fail)?, out_corners, out_counts)
    })
}

/// Takes the crossings out of outlines; `fill`, a `BK_OUTLINE_*`, says what is inside.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_untangle(
    corners: *const BkArray,
    counts: *const BkArray,
    fill: u32,
    out_corners: *mut *mut BkArray,
    out_counts: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let fill = match fill {
            BK_OUTLINE_EVEN_ODD => Fill::EvenOdd,
            BK_OUTLINE_NON_ZERO => Fill::NonZero,
            n => return Err(invalid(format!("{n} is no BK_OUTLINE_*"))),
        };
        let all = geometry::untangle(&outlines(corners, counts)?, fill).map_err(NumError::fail)?;
        give_outlines(&all, out_corners, out_counts)
    })
}

/// Makes a shape larger by a distance all around, or smaller by a negative one; `corners_as` is a `BK_CORNERS_*`.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_grow(
    corners: *const BkArray,
    counts: *const BkArray,
    by: f64,
    corners_as: u32,
    out_corners: *mut *mut BkArray,
    out_counts: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let how = match corners_as {
            BK_CORNERS_ROUND => Corners::Round,
            BK_CORNERS_SHARP => Corners::Sharp,
            BK_CORNERS_CUT => Corners::Cut,
            n => return Err(invalid(format!("{n} is no BK_CORNERS_*"))),
        };
        let all = geometry::grow(&outlines(corners, counts)?, by, how).map_err(NumError::fail)?;
        give_outlines(&all, out_corners, out_counts)
    })
}

/// Whether places (rows of 2) are in a shape: for each 1 inside, 0 on an outline, -1 outside (`BK_DTYPE_I8`). Without a mistake.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_inside(
    corners: *const BkArray,
    counts: *const BkArray,
    at: *const BkArray,
    out_inside: *mut *mut BkArray,
) -> i32 {
    give(out_inside, || {
        let all = outlines(corners, counts)?;
        let at = points::<2>(at, "places")?;
        Ok(Array::from(at.into_iter().map(|p| geometry::inside(&all, p) as i8).collect::<Vec<_>>()).into())
    })
}

/// How large outlines are: what goes counterclockwise (with y going up) counts, and what goes clockwise is taken away, as holes are in what `bk_geometry_combine` and the like give.
#[no_mangle]
pub unsafe extern "C" fn bk_geometry_area(corners: *const BkArray, counts: *const BkArray, out_area: *mut f64) -> i32 {
    nrun(|| {
        let o = out(out_area, "the area")?;
        *o = geometry::area(&outlines(corners, counts)?);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ surfaces

/// Lays a surface through values at scattered points on a plane (`n` rows of 2, and `n` values): of flat triangles, or if `smooth` is not 0 without edges.
#[no_mangle]
pub unsafe extern "C" fn bk_scattered_new(
    points_2d: *const BkArray,
    values: *const BkArray,
    smooth: i32,
    out_surface: *mut *mut BkScattered,
) -> i32 {
    nrun(|| {
        let o = out(out_surface, "the new surface")?;
        let (p, v) = (points(points_2d, "points")?, reals(values)?.to_vec());
        let s = if smooth != 0 { Surface::smooth(&p, &v) } else { Surface::flat(&p, &v) };
        *o = add(&SURFACES, s.map_err(NumError::fail)?) as *mut BkScattered;
        Ok(BK_OK)
    })
}

/// Frees a surface. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_scattered_free(s: *mut BkScattered) -> i32 {
    if s.is_null() {
        return BK_OK;
    }
    free_keep(&SURFACES, s as usize, "surface")
}

/// The values at places (rows of 2); NaN outside the hull of the points.
#[no_mangle]
pub unsafe extern "C" fn bk_scattered_at(
    s: *const BkScattered,
    at: *const BkArray,
    out_values: *mut *mut BkArray,
) -> i32 {
    give(out_values, || {
        let h = find(&SURFACES, s as usize, "surface")?;
        let s = lock(&h);
        let all = points::<2>(at, "places")?.into_iter().map(|p| s.at(p).unwrap_or(f64::NAN));
        Ok(Array::from(all.collect::<Vec<_>>()).into())
    })
}

/// The values on a grid: a row for each place in `y`, with a column for each in `x`, as heat maps and `bk_geometry_contours` take them. NaN outside the hull of the points.
#[no_mangle]
pub unsafe extern "C" fn bk_scattered_grid(
    s: *const BkScattered,
    x: *const BkArray,
    y: *const BkArray,
    out_values: *mut *mut BkArray,
) -> i32 {
    give(out_values, || {
        let h = find(&SURFACES, s as usize, "surface")?;
        let s = lock(&h);
        Ok(s.grid(&reals(x)?.to_vec(), &reals(y)?.to_vec()).map_err(NumError::fail)?.into())
    })
}
