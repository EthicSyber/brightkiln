//! Small vectors and matrices of `f32`, for geometry: [`Vec2`] to [`Vec4`] and [`Mat2`] to [`Mat4`].

use super::math::sin_cos;
use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

/// A 2D vector or point (on screen, y points down).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    /// Across, to the right.
    pub x: f32,
    /// Down the screen.
    pub y: f32,
}

impl Vec2 {
    /// (0, 0).
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    /// A vector from its parts.
    pub const fn new(x: f32, y: f32) -> Vec2 {
        Vec2 { x, y }
    }

    /// The dot product.
    pub fn dot(self, o: Vec2) -> f32 {
        self.x * o.x + self.y * o.y
    }

    /// The z part of the 3D cross product: positive when `o` is clockwise from `self` on screen.
    pub fn cross(self, o: Vec2) -> f32 {
        self.x * o.y - self.y * o.x
    }

    /// The squared length (no square root).
    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    /// The length.
    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    /// The unit vector in the same direction, or `None` for a zero or non-finite vector.
    ///
    /// A vector so short (or long) that its squared length leaves the normal `f32` range is scaled by its largest
    /// component first, so a very thin shape still has normals for its short edges.
    pub fn normalized(self) -> Option<Vec2> {
        let sq = self.length_squared();
        if sq >= f32::MIN_POSITIVE && sq.is_finite() {
            return Some(self / sq.sqrt());
        }
        let m = self.x.abs().max(self.y.abs());
        if !(m > 0.0 && m.is_finite()) {
            return None;
        }
        let s = self / m;
        Some(s / s.length())
    }

    /// The vector turned a quarter turn clockwise on screen: (x, y) becomes (-y, x).
    pub fn perp(self) -> Vec2 {
        Vec2::new(-self.y, self.x)
    }

    /// `self + (o - self) * t`.
    pub fn lerp(self, o: Vec2, t: f32) -> Vec2 {
        self + (o - self) * t
    }

    /// True when both parts are finite.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl From<(f32, f32)> for Vec2 {
    fn from((x, y): (f32, f32)) -> Vec2 {
        Vec2 { x, y }
    }
}

impl From<Vec2> for (f32, f32) {
    fn from(v: Vec2) -> (f32, f32) {
        (v.x, v.y)
    }
}

macro_rules! vector {
    ($name:ident $n:literal: $($part:ident)*) => {
        impl Add for $name {
            type Output = $name;
            fn add(self, o: $name) -> $name {
                $name::new($(self.$part + o.$part),*)
            }
        }
        impl Sub for $name {
            type Output = $name;
            fn sub(self, o: $name) -> $name {
                $name::new($(self.$part - o.$part),*)
            }
        }
        impl Neg for $name {
            type Output = $name;
            fn neg(self) -> $name {
                $name::new($(-self.$part),*)
            }
        }
        impl Mul<f32> for $name {
            type Output = $name;
            fn mul(self, k: f32) -> $name {
                $name::new($(self.$part * k),*)
            }
        }
        impl Mul<$name> for f32 {
            type Output = $name;
            fn mul(self, v: $name) -> $name {
                v * self
            }
        }
        impl Div<f32> for $name {
            type Output = $name;
            fn div(self, k: f32) -> $name {
                $name::new($(self.$part / k),*)
            }
        }
        impl AddAssign for $name {
            fn add_assign(&mut self, o: $name) {
                *self = *self + o;
            }
        }
        impl SubAssign for $name {
            fn sub_assign(&mut self, o: $name) {
                *self = *self - o;
            }
        }
        impl From<[f32; $n]> for $name {
            fn from([$($part),*]: [f32; $n]) -> $name {
                $name::new($($part),*)
            }
        }
        impl From<$name> for [f32; $n] {
            fn from(v: $name) -> [f32; $n] {
                [$(v.$part),*]
            }
        }
    };
}
vector!(Vec2 2: x y);
vector!(Vec3 3: x y z);
vector!(Vec4 4: x y z w);

/// What [`Vec3`] and [`Vec4`] have as [`Vec2`] does.
macro_rules! longer {
    ($name:ident: $($part:ident)*) => {
        impl $name {
            /// All zeros.
            pub const ZERO: $name = $name { $($part: 0.0),* };

            /// A vector from its parts.
            pub const fn new($($part: f32),*) -> $name {
                $name { $($part),* }
            }

            /// The dot product.
            pub fn dot(self, o: $name) -> f32 {
                0.0 $(+ self.$part * o.$part)*
            }

            /// The squared length (no square root).
            pub fn length_squared(self) -> f32 {
                self.dot(self)
            }

            /// The length.
            pub fn length(self) -> f32 {
                self.length_squared().sqrt()
            }

            /// The unit vector in the same direction, or `None` for a zero or non-finite vector. Very short and very long ones have theirs too.
            pub fn normalized(self) -> Option<$name> {
                let sq = self.length_squared();
                if sq >= f32::MIN_POSITIVE && sq.is_finite() {
                    return Some(self / sq.sqrt());
                }
                let m = 0.0f32$(.max(self.$part.abs()))*;
                if !(m > 0.0 && self.is_finite()) {
                    return None;
                }
                let s = self / m;
                Some(s / s.length())
            }

            /// `self + (o - self) * t`.
            pub fn lerp(self, o: $name, t: f32) -> $name {
                self + (o - self) * t
            }

            /// True when all parts are finite.
            pub fn is_finite(self) -> bool {
                true $(&& self.$part.is_finite())*
            }
        }
    };
}

/// A 3D vector or point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[allow(missing_docs)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}
longer!(Vec3: x y z);

impl Vec3 {
    /// The cross product: at right angles to both, and as long as the area they span. `x` cross `y` is `z`.
    ///
    /// ```
    /// use brightkiln::num::Vec3;
    /// assert_eq!(Vec3::new(1.0, 0.0, 0.0).cross(Vec3::new(0.0, 1.0, 0.0)), Vec3::new(0.0, 0.0, 1.0));
    /// ```
    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }

    /// With a fourth part: 1 for a point, 0 for a direction.
    pub const fn extend(self, w: f32) -> Vec4 {
        Vec4 { x: self.x, y: self.y, z: self.z, w }
    }
}

/// A vector of four parts, such as a 3D point for a [`Mat4`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[allow(missing_docs)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}
longer!(Vec4: x y z w);

impl Vec4 {
    /// The first three parts.
    pub const fn xyz(self) -> Vec3 {
        Vec3 { x: self.x, y: self.y, z: self.z }
    }
}

/// The determinant and, unless the matrix is singular, the inverse: by elimination, in `f64`, where numbers that were `f32` lose nothing that shows.
fn solve<const N: usize>(rows: [[f32; N]; N]) -> (f64, Option<[[f32; N]; N]>) {
    let mut a = rows.map(|r| r.map(f64::from));
    let mut b: [[f64; N]; N] = std::array::from_fn(|i| std::array::from_fn(|j| f64::from(u8::from(i == j))));
    let tops: [f64; N] = std::array::from_fn(|j| a.iter().fold(0.0, |t: f64, r| t.max(r[j].abs())));
    let (mut det, mut singular) = (1.0, false);
    for k in 0..N {
        let from = (k..N).fold(k, |best, i| if a[i][k].abs() > a[best][k].abs() { i } else { best });
        if from != k {
            a.swap(k, from);
            b.swap(k, from);
            det = -det;
        }
        let pivot = a[k][k];
        det *= pivot;
        // (what is left of a column that the others make up is not 0 but its last digits)
        if pivot.is_nan() || pivot.abs() <= tops[k] * 1e-14 {
            singular = true;
            if pivot == 0.0 || pivot.is_nan() {
                return (det, None);
            }
        }
        a[k].iter_mut().chain(&mut b[k]).for_each(|x| *x /= pivot);
        for i in (0..N).filter(|&i| i != k) {
            let f = a[i][k];
            let (ak, bk) = (a[k], b[k]);
            a[i].iter_mut().zip(ak).chain(b[i].iter_mut().zip(bk)).for_each(|(x, y)| *x -= f * y);
        }
    }
    let out = b.map(|r| r.map(|x| x as f32));
    let fine = !singular && out.iter().flatten().all(|x| x.is_finite());
    (det, fine.then_some(out))
}

macro_rules! matrix {
    ($name:ident $vec:ident $n:literal: $($part:ident $at:literal)*) => {
        impl $name {
            /// Ones on the diagonal: changes nothing.
            pub const IDENTITY: $name = {
                let mut m = [[0.0; $n]; $n];
                $(m[$at][$at] = 1.0;)*
                $name::from_rows(m)
            };

            /// A matrix from its columns: where it takes a step along each axis.
            pub const fn new($($part: $vec),*) -> $name {
                $name { $($part),* }
            }

            /// A matrix from its rows, as it is written on paper.
            pub const fn from_rows(m: [[f32; $n]; $n]) -> $name {
                let mut c = [[0.0; $n]; $n];
                let mut i = 0;
                while i < $n * $n {
                    c[i % $n][i / $n] = m[i / $n][i % $n];
                    i += 1;
                }
                $name { $($part: $vec::of(c[$at])),* }
            }

            /// Its rows.
            pub fn rows(self) -> [[f32; $n]; $n] {
                let columns: [[f32; $n]; $n] = [$(self.$part.into()),*];
                std::array::from_fn(|i| columns.map(|c| c[i]))
            }

            /// Rows and columns changed over.
            pub fn transpose(self) -> $name {
                $name::from_rows([$(self.$part.into()),*])
            }

            /// The determinant: how much larger areas (or volumes) become, below 0 if they are mirrored.
            pub fn determinant(self) -> f32 {
                solve(self.rows()).0 as f32
            }

            /// The matrix that undoes this one; `None` if there is none.
            pub fn inverse(self) -> Option<$name> {
                solve(self.rows()).1.map($name::from_rows)
            }

            /// True when all numbers are finite.
            pub fn is_finite(self) -> bool {
                true $(&& self.$part.is_finite())*
            }
        }

        impl $vec {
            const fn of(v: [f32; $n]) -> $vec {
                $vec { $($part: v[$at]),* }
            }
        }

        impl Default for $name {
            /// [`IDENTITY`](Self::IDENTITY).
            fn default() -> $name {
                $name::IDENTITY
            }
        }

        impl Mul<$vec> for $name {
            type Output = $vec;
            fn mul(self, v: $vec) -> $vec {
                $vec::ZERO $(+ self.$part * v.$part)*
            }
        }

        /// The right one first, then the left one.
        impl Mul for $name {
            type Output = $name;
            fn mul(self, o: $name) -> $name {
                $name { $($part: self * o.$part),* }
            }
        }

        impl MulAssign for $name {
            fn mul_assign(&mut self, o: $name) {
                *self = *self * o;
            }
        }
    };
}

/// A matrix of 2 by 2: turning, scaling and slanting in 2D. `m * v` puts a vector through it, and `a * b` does `b` first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat2 {
    /// The first column: what becomes of (1, 0).
    pub x: Vec2,
    /// The second column: what becomes of (0, 1).
    pub y: Vec2,
}
matrix!(Mat2 Vec2 2: x 0 y 1);

/// A matrix of 3 by 3: for 3D directions, or for 2D with moving, as `p` for a point. `a * b` does `b` first.
///
/// ```
/// use brightkiln::num::{Mat3, Vec2};
/// // a quarter turn about the point (10, 0)
/// let centre = Vec2::new(10.0, 0.0);
/// let turn = Mat3::translation(centre) * Mat3::rotation(std::f32::consts::FRAC_PI_2) * Mat3::translation(-centre);
/// let p = turn.transform_point(Vec2::new(11.0, 0.0));
/// assert!((p - Vec2::new(10.0, 1.0)).length() < 1e-6);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3 {
    /// The first column.
    pub x: Vec3,
    /// The second column.
    pub y: Vec3,
    /// The third column; in 2D, where the point (0, 0) goes.
    pub z: Vec3,
}
matrix!(Mat3 Vec3 3: x 0 y 1 z 2);

/// A matrix of 4 by 4: turning, scaling, moving and projecting in 3D. `a * b` does `b` first.
///
/// ```
/// use brightkiln::num::{Mat4, Vec3};
/// let m = Mat4::translation(Vec3::new(0.0, 0.0, 5.0)) * Mat4::scaling(Vec3::new(2.0, 2.0, 2.0));
/// assert_eq!(m.transform_point(Vec3::new(1.0, 0.0, 0.0)), Vec3::new(2.0, 0.0, 5.0));
/// let back = m.inverse().unwrap();
/// assert_eq!(back.transform_point(Vec3::new(2.0, 0.0, 5.0)), Vec3::new(1.0, 0.0, 0.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    /// The first column.
    pub x: Vec4,
    /// The second column.
    pub y: Vec4,
    /// The third column.
    pub z: Vec4,
    /// The fourth column: where the point (0, 0, 0) goes.
    pub w: Vec4,
}
matrix!(Mat4 Vec4 4: x 0 y 1 z 2 w 3);

/// The sine and cosine, the same bits on every system.
fn turn(angle: f32) -> (f32, f32) {
    let (s, c) = sin_cos(angle.into());
    (s as f32, c as f32)
}

impl Mat2 {
    /// A turn by an angle in radians, from the x axis towards the y axis: clockwise on screen, where y points down.
    pub fn rotation(angle: f32) -> Mat2 {
        let (s, c) = turn(angle);
        Mat2::from_rows([[c, -s], [s, c]])
    }

    /// Times one number across and another down.
    pub fn scaling(by: Vec2) -> Mat2 {
        Mat2::from_rows([[by.x, 0.0], [0.0, by.y]])
    }
}

impl Mat3 {
    /// In 2D, a move.
    pub fn translation(by: Vec2) -> Mat3 {
        Mat3::from_rows([[1.0, 0.0, by.x], [0.0, 1.0, by.y], [0.0, 0.0, 1.0]])
    }

    /// In 2D, a turn about (0, 0), as [`Mat2::rotation`]; in 3D, about the z axis.
    pub fn rotation(angle: f32) -> Mat3 {
        Mat2::rotation(angle).into()
    }

    /// In 2D, times one number across and another down.
    pub fn scaling(by: Vec2) -> Mat3 {
        Mat2::scaling(by).into()
    }

    /// Where a 2D point goes.
    pub fn transform_point(self, p: Vec2) -> Vec2 {
        let v = self * Vec3::new(p.x, p.y, 1.0);
        divided(Vec2::new(v.x, v.y), v.z)
    }

    /// What becomes of a 2D direction, which moves do not change.
    pub fn transform_vector(self, v: Vec2) -> Vec2 {
        let v = self * Vec3::new(v.x, v.y, 0.0);
        Vec2::new(v.x, v.y)
    }
}

/// (Without a projection the last part is 1, and nothing is rounded again.)
fn divided<V: Div<f32, Output = V>>(v: V, w: f32) -> V {
    if w == 1.0 {
        v
    } else {
        v / w
    }
}

impl Mat4 {
    /// A move.
    pub fn translation(by: Vec3) -> Mat4 {
        Mat4 { w: by.extend(1.0), ..Mat4::IDENTITY }
    }

    /// Times one number along each axis.
    pub fn scaling(by: Vec3) -> Mat4 {
        Mat4 {
            x: Vec4::new(by.x, 0.0, 0.0, 0.0),
            y: Vec4::new(0.0, by.y, 0.0, 0.0),
            z: Vec4::new(0.0, 0.0, by.z, 0.0),
            w: Mat4::IDENTITY.w,
        }
    }

    /// A turn by an angle in radians about an axis through (0, 0, 0): with the right hand's thumb along the axis, the way the fingers curl. About
    /// the z axis that is from x towards y. An axis without a direction turns nothing.
    pub fn rotation(axis: Vec3, angle: f32) -> Mat4 {
        let Some(a) = axis.normalized() else { return Mat4::IDENTITY };
        let (s, c) = turn(angle);
        let t = a * (1.0 - c);
        Mat4::from_rows([
            [t.x * a.x + c, t.x * a.y - s * a.z, t.x * a.z + s * a.y, 0.0],
            [t.y * a.x + s * a.z, t.y * a.y + c, t.y * a.z - s * a.x, 0.0],
            [t.z * a.x - s * a.y, t.z * a.y + s * a.x, t.z * a.z + c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// Where a point goes, divided by its fourth part if the matrix projects.
    pub fn transform_point(self, p: Vec3) -> Vec3 {
        let v = self * p.extend(1.0);
        divided(v.xyz(), v.w)
    }

    /// What becomes of a direction, which moves do not change.
    pub fn transform_vector(self, v: Vec3) -> Vec3 {
        (self * v.extend(0.0)).xyz()
    }
}

/// The same turn, scale or slant, moving nothing.
impl From<Mat2> for Mat3 {
    fn from(m: Mat2) -> Mat3 {
        let [[a, b], [c, d]] = m.rows();
        Mat3::from_rows([[a, b, 0.0], [c, d, 0.0], [0.0, 0.0, 1.0]])
    }
}

/// The same for 3D directions, moving nothing.
impl From<Mat3> for Mat4 {
    fn from(m: Mat3) -> Mat4 {
        Mat4 { x: m.x.extend(0.0), y: m.y.extend(0.0), z: m.z.extend(0.0), w: Mat4::IDENTITY.w }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn inverses_undo() {
        let mut r = Rng::new(3);
        let mut worst = 0.0f32;
        for _ in 0..2000 {
            let m = Mat4::from_rows(std::array::from_fn(|_| std::array::from_fn(|_| r.range(-3.0, 3.0))));
            let Some(back) = m.inverse() else { panic!("{m:?}") };
            let size = back.rows().iter().flatten().fold(1.0f32, |t, x| t.max(x.abs()));
            let one = (m * back).rows();
            for (i, row) in one.iter().enumerate() {
                for (j, x) in row.iter().enumerate() {
                    worst = worst.max((x - f32::from(u8::from(i == j))).abs() / size);
                }
            }
            assert!((m.determinant() * back.determinant() - 1.0).abs() < 1e-3 * size);
            assert_eq!(m.transpose().transpose(), m);
        }
        assert!(worst < 4e-6, "{worst}");
    }

    #[test]
    fn singular_ones_have_none() {
        assert_eq!(Mat2::from_rows([[0.1, 0.3], [0.2, 0.6]]).inverse(), None);
        // (as `f32`, not quite singular)
        assert!(Mat3::from_rows([[0.1, 0.2, 0.3], [0.4, 0.5, 0.6], [0.7, 0.8, 0.9]]).inverse().is_some());
        assert_eq!(Mat3::from_rows([[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]).inverse(), None);
        assert_eq!(Mat4::from_rows([[0.0; 4]; 4]).inverse(), None);
        assert_eq!(Mat2::from_rows([[f32::NAN, 0.0], [0.0, 1.0]]).inverse(), None);
        assert_eq!(Mat2::from_rows([[f32::INFINITY, 0.0], [0.0, 1.0]]).inverse(), None);
        assert_eq!(Mat2::from_rows([[1.0, 2.0], [3.0, 4.0]]).determinant(), -2.0);
        // quite different sizes are no reason
        let m = Mat2::scaling(Vec2::new(1e-20, 1e18));
        assert_eq!(m.inverse(), Some(Mat2::scaling(Vec2::new(1e20, 1e-18))));
    }

    #[test]
    fn turns() {
        let (x, y, z) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let quarter = std::f32::consts::FRAC_PI_2;
        for (axis, from, to) in [(z, x, y), (x, y, z), (y, z, x)] {
            let m = Mat4::rotation(axis * 1e-30, quarter);
            assert!((m.transform_vector(from) - to).length() < 1e-6);
            assert!((m.determinant() - 1.0).abs() < 1e-6);
        }
        assert_eq!(Mat4::rotation(z, 0.7), Mat4::from(Mat3::rotation(0.7)));
        assert_eq!(Mat4::rotation(Vec3::ZERO, 1.0), Mat4::IDENTITY);
        assert_eq!(x.cross(y).dot(z), 1.0);
        assert_eq!(Vec3::new(0.0, 0.0, 4e30).normalized(), Some(z));
        assert_eq!(Vec4::new(f32::INFINITY, 1.0, 1.0, 1.0).normalized(), None);
        let slant = Mat3::translation(Vec2::new(1.0, 2.0)) * Mat3::scaling(Vec2::new(3.0, 4.0));
        assert_eq!(slant.transform_point(Vec2::new(1.0, 1.0)), Vec2::new(4.0, 6.0));
        assert_eq!(slant.transform_vector(Vec2::new(1.0, 1.0)), Vec2::new(3.0, 4.0));
        assert_eq!(slant.rows()[0], [3.0, 0.0, 1.0]);
    }
}
