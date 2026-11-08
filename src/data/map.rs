//! Mapping between documents and Rust types: [`ToData`], [`FromData`], [`bk_data_struct!`](crate::bk_data_struct)
//! and [`bk_data_enum!`](crate::bk_data_enum).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::base64::base64_decode;
use super::error::{DataError, Pos};
use super::json::quote_json;
use super::tree::{clip, Document, Kind, Node, NodeId, Value, NO_NODE};
use super::{CsvOptions, ReadOptions, WriteOptions};
use crate::collide::Vec2;
use crate::Color;

/// What [`FromData`] does with object entries a struct has no field for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Unknown {
    /// Skip them (the default), so newer data still reads into older types.
    #[default]
    Ignore,
    /// An error naming the entry.
    Error,
}

/// How [`FromData`] reads values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MapOptions {
    /// Object entries without a matching struct field: ignored (the default) or an error.
    pub unknown_fields: Unknown,
    /// Read numbers and bools from strings too (`"42"`, `" 2.5 "`, `"true"`), strings from numbers and bools,
    /// and an empty string as `None` for an `Option`. Off by default; turn it on for text-only sources such as
    /// CSV read without `infer`, or XML.
    pub from_text: bool,
}

impl MapOptions {
    /// Unknown fields ignored, values read from text too.
    pub fn lenient() -> MapOptions {
        MapOptions { unknown_fields: Unknown::Ignore, from_text: true }
    }

    /// Unknown fields are errors, no reading from text.
    pub fn strict() -> MapOptions {
        MapOptions { unknown_fields: Unknown::Error, from_text: false }
    }
}

/// A Rust value that can be written as data.
///
/// Implemented for the primitives, `String`, `Vec`, `VecDeque`, `BTreeSet`, `BTreeMap` (string or integer
/// keys), arrays, tuples (up to 8), `Option`, `Box`, [`Bytes`], [`Value`], [`Vec2`] (`[x, y]`) and [`Color`]
/// (`"#rrggbbaa"`); [`bk_data_struct!`](crate::bk_data_struct) and [`bk_data_enum!`](crate::bk_data_enum) make
/// it for your own types.
pub trait ToData {
    /// The value as an owned tree.
    fn to_data(&self) -> Value;
}

/// A Rust value that can be read from a [`Node`] of a document.
///
/// Errors carry the position of the node that failed and a path to it (`players[2].hp`); see
/// [`DataError::in_key`] and [`DataError::in_index`] for hand-written impls of container types, and [`expected`]
/// for the usual "expected X, found Y" error.
pub trait FromData: Sized {
    /// Reads the value from a node.
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError>;

    /// What a missing struct field without a default becomes: `None` makes it an error (the default); `Option`
    /// gives `Some(None)`, so missing optional fields read as `None`.
    fn missing() -> Option<Self> {
        None
    }

    /// Reads the value from the XML items an element holds for one field `key` (in order: the attribute
    /// `key`, or each child element named `key`; text-only children come as strings). No items means the field
    /// is absent (`Ok(None)`). By default exactly one item is read with [`FromData::from_data`] and more are an
    /// error (`expected one <hp> element, found 3`); `Vec`, `VecDeque` and `BTreeSet` read every item (none is
    /// an empty collection), so repeated child elements fill a list.
    fn from_items(items: &[Node<'_>], key: &str, opts: &MapOptions) -> Result<Option<Self>, DataError> {
        match items {
            [] => Ok(None),
            [one] => Self::from_data(*one, opts).map(Some),
            [_, second, ..] => {
                Err(DataError::new(second.pos(), format!("expected one <{key}> element, found {}", items.len())))
            }
        }
    }
}

fn found(node: Node<'_>) -> String {
    match node.kind() {
        Kind::Null => "null".to_string(),
        k => {
            let n = k.name();
            let a = if n.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
            format!("{a} {n}")
        }
    }
}

/// The usual mapping error at `node`: `expected <what>, found a string`.
pub fn expected(node: Node<'_>, what: &str) -> DataError {
    DataError::new(node.pos(), format!("expected {what}, found {}", found(node)))
}

fn text<'a>(node: Node<'a>, opts: &MapOptions) -> Option<&'a str> {
    if opts.from_text {
        node.as_str()
    } else {
        None
    }
}

fn range_err(node: Node<'_>, ty: &str, shown: &str) -> DataError {
    DataError::new(node.pos(), format!("out of range for {ty}: {}", clip(shown)))
}

/// Whole-number text: an optional `-` and ASCII digits.
fn int_text(t: &str) -> bool {
    let d = t.strip_prefix('-').unwrap_or(t);
    !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
}

/// An integer node as an i128, or an error naming `ty`.
fn int_of(node: Node<'_>, opts: &MapOptions, ty: &str) -> Result<i128, DataError> {
    let big = |t: &str| t.parse::<i128>().map_err(|_| range_err(node, ty, t));
    match node.kind() {
        Kind::Int => Ok(node.as_i64().unwrap_or(0) as i128),
        Kind::BigNum => {
            let t = node.as_bignum().unwrap_or("");
            if int_text(t) {
                big(t)
            } else {
                Err(expected(node, "an integer"))
            }
        }
        _ => match text(node, opts) {
            Some(t) => {
                let t = t.trim();
                if int_text(t) {
                    big(t)
                } else {
                    Err(DataError::new(node.pos(), format!("expected an integer, found {}", quote_json(clip(t)))))
                }
            }
            None => Err(expected(node, "an integer")),
        },
    }
}

/// An unsigned integer node as a u128 (u128 needs more than i128 holds).
fn uint_of(node: Node<'_>, opts: &MapOptions, ty: &str) -> Result<u128, DataError> {
    let digits = match node.kind() {
        Kind::BigNum => node.as_bignum(),
        Kind::String => text(node, opts).map(str::trim),
        _ => None,
    };
    match digits {
        Some(t) if int_text(t) && !t.starts_with('-') => t.parse::<u128>().map_err(|_| range_err(node, ty, t)),
        _ => {
            let v = int_of(node, opts, ty)?;
            u128::try_from(v).map_err(|_| range_err(node, ty, &v.to_string()))
        }
    }
}

fn wide(v: i128) -> Value {
    match i64::try_from(v) {
        Ok(i) => Value::Int(i),
        Err(_) => Value::BigNum(v.to_string()),
    }
}

macro_rules! signed {
    ($($t:ty),*) => {$(
        impl ToData for $t {
            fn to_data(&self) -> Value {
                wide(*self as i128)
            }
        }
        impl FromData for $t {
            fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
                let v = int_of(node, opts, stringify!($t))?;
                <$t>::try_from(v).map_err(|_| range_err(node, stringify!($t), &v.to_string()))
            }
        }
    )*};
}

macro_rules! unsigned {
    ($($t:ty),*) => {$(
        impl ToData for $t {
            fn to_data(&self) -> Value {
                match i64::try_from(*self) {
                    Ok(i) => Value::Int(i),
                    Err(_) => Value::BigNum(self.to_string()),
                }
            }
        }
        impl FromData for $t {
            fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
                let v = uint_of(node, opts, stringify!($t))?;
                <$t>::try_from(v).map_err(|_| range_err(node, stringify!($t), &v.to_string()))
            }
        }
    )*};
}

signed!(i8, i16, i32, i64, isize);
unsigned!(u8, u16, u32, u64, usize, u128);

impl ToData for i128 {
    fn to_data(&self) -> Value {
        wide(*self)
    }
}

impl FromData for i128 {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        int_of(node, opts, "i128")
    }
}

/// A number node as an f64 (ints and bignums rounded to the nearest f64; a bignum beyond the f64 range is an
/// error).
fn float_of(node: Node<'_>, opts: &MapOptions, ty: &str) -> Result<f64, DataError> {
    match node.kind() {
        Kind::Float | Kind::Int => Ok(node.as_f64().unwrap_or(0.0)),
        Kind::BigNum => {
            let t = node.as_bignum().unwrap_or("");
            match node.as_f64() {
                Some(v) if v.is_finite() => Ok(v),
                _ => Err(range_err(node, ty, t)),
            }
        }
        _ => match text(node, opts) {
            Some(t) => t
                .trim()
                .parse::<f64>()
                .map_err(|_| DataError::new(node.pos(), format!("expected a number, found {}", quote_json(clip(t))))),
            None => Err(expected(node, "a number")),
        },
    }
}

/// The f64 an f32 is written as: the f64 nearest to the f32's shortest decimal form, so text formats show
/// `0.1` rather than `0.10000000149011612`. Reading it back with `as f32` gives the same f32 bits.
pub(crate) fn f32_to_f64(x: f32) -> f64 {
    if x.is_finite() {
        format!("{x:?}").parse::<f64>().unwrap_or(x as f64)
    } else {
        x as f64
    }
}

/// An f64 read for an f32 field: a finite value too large for an f32 is an error.
pub(crate) fn f64_to_f32(node: Node<'_>, v: f64) -> Result<f32, DataError> {
    let y = v as f32;
    if v.is_finite() && y.is_infinite() {
        return Err(range_err(node, "f32", &format!("{v:?}")));
    }
    Ok(y)
}

impl ToData for f64 {
    fn to_data(&self) -> Value {
        Value::Float(*self)
    }
}

impl FromData for f64 {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        float_of(node, opts, "f64")
    }
}

impl ToData for f32 {
    fn to_data(&self) -> Value {
        Value::Float(f32_to_f64(*self))
    }
}

impl FromData for f32 {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        f64_to_f32(node, float_of(node, opts, "f32")?)
    }
}

impl ToData for bool {
    fn to_data(&self) -> Value {
        Value::Bool(*self)
    }
}

impl FromData for bool {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        if let Some(b) = node.as_bool() {
            return Ok(b);
        }
        match text(node, opts).map(str::trim) {
            Some("true") => Ok(true),
            Some("false") => Ok(false),
            Some(t) => Err(DataError::new(node.pos(), format!("expected a bool, found {}", quote_json(clip(t))))),
            None => Err(expected(node, "a bool")),
        }
    }
}

impl ToData for char {
    fn to_data(&self) -> Value {
        Value::String(self.to_string())
    }
}

impl FromData for char {
    fn from_data(node: Node<'_>, _opts: &MapOptions) -> Result<Self, DataError> {
        let s = node.as_str().ok_or_else(|| expected(node, "a single character"))?;
        let mut cs = s.chars();
        match (cs.next(), cs.next()) {
            (Some(c), None) => Ok(c),
            _ => Err(DataError::new(node.pos(), format!("expected a single character, found {}", quote_json(clip(s))))),
        }
    }
}

impl ToData for str {
    fn to_data(&self) -> Value {
        Value::String(self.to_string())
    }
}

impl ToData for String {
    fn to_data(&self) -> Value {
        Value::String(self.clone())
    }
}

impl FromData for String {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        if let Some(s) = node.as_str() {
            return Ok(s.to_string());
        }
        if opts.from_text {
            match node.kind() {
                Kind::Int => return Ok(node.as_i64().unwrap_or(0).to_string()),
                Kind::Float => return Ok(format!("{:?}", node.as_f64().unwrap_or(0.0))),
                Kind::BigNum => return Ok(node.as_bignum().unwrap_or("").to_string()),
                Kind::Bool => return Ok(node.as_bool().unwrap_or(false).to_string()),
                _ => {}
            }
        }
        Err(expected(node, "a string"))
    }
}

impl ToData for () {
    fn to_data(&self) -> Value {
        Value::Null
    }
}

impl FromData for () {
    fn from_data(node: Node<'_>, _opts: &MapOptions) -> Result<Self, DataError> {
        if node.is_null() {
            Ok(())
        } else {
            Err(expected(node, "null"))
        }
    }
}

impl<T: ToData + ?Sized> ToData for &T {
    fn to_data(&self) -> Value {
        (**self).to_data()
    }
}

impl<T: ToData + ?Sized> ToData for Box<T> {
    fn to_data(&self) -> Value {
        (**self).to_data()
    }
}

impl<T: FromData> FromData for Box<T> {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        T::from_data(node, opts).map(Box::new)
    }

    fn from_items(items: &[Node<'_>], key: &str, opts: &MapOptions) -> Result<Option<Self>, DataError> {
        Ok(T::from_items(items, key, opts)?.map(Box::new))
    }

    fn missing() -> Option<Self> {
        T::missing().map(Box::new)
    }
}

impl<T: ToData> ToData for Option<T> {
    fn to_data(&self) -> Value {
        match self {
            Some(v) => v.to_data(),
            None => Value::Null,
        }
    }
}

impl<T: FromData> FromData for Option<T> {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        if node.is_null() || text(node, opts) == Some("") {
            return Ok(None);
        }
        T::from_data(node, opts).map(Some)
    }

    fn missing() -> Option<Self> {
        Some(None)
    }

    fn from_items(items: &[Node<'_>], key: &str, opts: &MapOptions) -> Result<Option<Self>, DataError> {
        match items {
            [] => Ok(None),
            [one] => Self::from_data(*one, opts).map(Some),
            _ => Ok(T::from_items(items, key, opts)?.map(Some)),
        }
    }
}

fn items<'a>(node: Node<'a>, what: &str) -> Result<impl Iterator<Item = Node<'a>> + 'a, DataError> {
    if node.kind() == Kind::Array {
        Ok(node.items())
    } else {
        Err(expected(node, what))
    }
}

fn read_items<T: FromData, C: FromIterator<T>>(node: Node<'_>, opts: &MapOptions) -> Result<C, DataError> {
    items(node, "an array")?.enumerate().map(|(i, n)| T::from_data(n, opts).map_err(|e| e.in_index(i))).collect()
}

/// Every XML item of a field as one collection item.
fn list_items<T: FromData, C: FromIterator<T>>(items: &[Node<'_>], opts: &MapOptions) -> Result<C, DataError> {
    items.iter().enumerate().map(|(i, n)| T::from_data(*n, opts).map_err(|e| e.in_index(i))).collect()
}

impl<T: ToData> ToData for [T] {
    fn to_data(&self) -> Value {
        Value::Array(self.iter().map(ToData::to_data).collect())
    }
}

impl<T: ToData> ToData for Vec<T> {
    fn to_data(&self) -> Value {
        self.as_slice().to_data()
    }
}

impl<T: FromData> FromData for Vec<T> {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        read_items(node, opts)
    }

    fn from_items(items: &[Node<'_>], _key: &str, opts: &MapOptions) -> Result<Option<Self>, DataError> {
        list_items(items, opts).map(Some)
    }
}

impl<T: ToData> ToData for VecDeque<T> {
    fn to_data(&self) -> Value {
        Value::Array(self.iter().map(ToData::to_data).collect())
    }
}

impl<T: FromData> FromData for VecDeque<T> {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        read_items(node, opts)
    }

    fn from_items(items: &[Node<'_>], _key: &str, opts: &MapOptions) -> Result<Option<Self>, DataError> {
        list_items(items, opts).map(Some)
    }
}

impl<T: ToData> ToData for BTreeSet<T> {
    fn to_data(&self) -> Value {
        Value::Array(self.iter().map(ToData::to_data).collect())
    }
}

impl<T: FromData + Ord> FromData for BTreeSet<T> {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        let mut set = BTreeSet::new();
        for (i, n) in items(node, "an array")?.enumerate() {
            if !set.insert(T::from_data(n, opts).map_err(|e| e.in_index(i))?) {
                return Err(DataError::new(n.pos(), "repeated item").in_index(i));
            }
        }
        Ok(set)
    }

    fn from_items(items: &[Node<'_>], _key: &str, opts: &MapOptions) -> Result<Option<Self>, DataError> {
        let mut set = BTreeSet::new();
        for (i, n) in items.iter().enumerate() {
            if !set.insert(T::from_data(*n, opts).map_err(|e| e.in_index(i))?) {
                return Err(DataError::new(n.pos(), "repeated item").in_index(i));
            }
        }
        Ok(Some(set))
    }
}

fn count_err(node: Node<'_>, want: usize) -> DataError {
    let s = if want == 1 { "" } else { "s" };
    DataError::new(node.pos(), format!("expected {want} item{s}, found {}", node.len()))
}

impl<T: ToData, const N: usize> ToData for [T; N] {
    fn to_data(&self) -> Value {
        self.as_slice().to_data()
    }
}

impl<T: FromData, const N: usize> FromData for [T; N] {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        if node.kind() == Kind::Array && node.len() != N {
            return Err(count_err(node, N));
        }
        let v: Vec<T> = read_items(node, opts)?;
        v.try_into().map_err(|_| count_err(node, N))
    }

    fn from_items(items: &[Node<'_>], _key: &str, opts: &MapOptions) -> Result<Option<Self>, DataError> {
        match items {
            [] => Ok(None),
            _ if items.len() == N => {
                let v: Vec<T> = list_items(items, opts)?;
                Ok(v.try_into().ok())
            }
            [one] => Self::from_data(*one, opts).map(Some),
            [.., last] => Err(item_count_err(last.pos(), N, items.len())),
        }
    }
}

fn item_count_err(pos: Pos, want: usize, got: usize) -> DataError {
    let s = if want == 1 { "" } else { "s" };
    DataError::new(pos, format!("expected {want} item{s}, found {got}"))
}

macro_rules! tuples {
    ($($n:literal: ($($t:ident $i:tt),+);)*) => {$(
        impl<$($t: ToData),+> ToData for ($($t,)+) {
            fn to_data(&self) -> Value {
                Value::Array(vec![$(self.$i.to_data()),+])
            }
        }
        impl<$($t: FromData),+> FromData for ($($t,)+) {
            fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
                if node.kind() != Kind::Array {
                    return Err(expected(node, "an array"));
                }
                if node.len() != $n {
                    return Err(count_err(node, $n));
                }
                let at = |i: usize| node.at(i).ok_or_else(|| count_err(node, $n));
                Ok(($($t::from_data(at($i)?, opts).map_err(|e| e.in_index($i))?,)+))
            }
        }
    )*};
}

tuples! {
    1: (A 0);
    2: (A 0, B 1);
    3: (A 0, B 1, C 2);
    4: (A 0, B 1, C 2, D 3);
    5: (A 0, B 1, C 2, D 3, E 4);
    6: (A 0, B 1, C 2, D 3, E 4, F 5);
    7: (A 0, B 1, C 2, D 3, E 4, F 5, G 6);
    8: (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
}

/// A map key: written as an object key. `String` keys are kept as they are; integer keys are written in
/// decimal and read back from it.
pub trait DataKey: Ord + Sized {
    /// The key as object-key text.
    fn to_key(&self) -> String;
    /// The key from object-key text, or `None` when it is not one.
    fn from_key(key: &str) -> Option<Self>;
}

impl DataKey for String {
    fn to_key(&self) -> String {
        self.clone()
    }

    fn from_key(key: &str) -> Option<Self> {
        Some(key.to_string())
    }
}

macro_rules! int_keys {
    ($($t:ty),*) => {$(
        impl DataKey for $t {
            fn to_key(&self) -> String {
                self.to_string()
            }

            fn from_key(key: &str) -> Option<Self> {
                if int_text(key) {
                    key.parse().ok()
                } else {
                    None
                }
            }
        }
    )*};
}

int_keys!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);

impl<K: DataKey, V: ToData> ToData for BTreeMap<K, V> {
    fn to_data(&self) -> Value {
        Value::Object(self.iter().map(|(k, v)| (k.to_key(), v.to_data())).collect())
    }
}

impl<K: DataKey, V: FromData> FromData for BTreeMap<K, V> {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        if node.kind() == Kind::Element {
            return element_map(node, opts);
        }
        if blank_text(node, opts) {
            return Ok(BTreeMap::new());
        }
        if node.kind() != Kind::Object {
            return Err(expected(node, "an object"));
        }
        let mut map = BTreeMap::new();
        for (k, n) in node.entries() {
            let key = K::from_key(k).ok_or_else(|| {
                DataError::new(n.pos(), format!("expected an integer key, found {}", quote_json(clip(k))))
            })?;
            let v = V::from_data(n, opts).map_err(|e| e.in_key(k))?;
            if map.insert(key, v).is_some() {
                return Err(DataError::new(n.pos(), format!("repeated key {}", quote_json(clip(k)))));
            }
        }
        Ok(map)
    }
}

/// A byte string. Written as a bytes node (kept exactly by the binary form; the text formats write base64); read
/// from a bytes node or a strict base64 string. (A `Vec<u8>` maps to an array of numbers instead.)
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bytes(pub Vec<u8>);

impl From<Vec<u8>> for Bytes {
    fn from(v: Vec<u8>) -> Bytes {
        Bytes(v)
    }
}

impl From<&[u8]> for Bytes {
    fn from(v: &[u8]) -> Bytes {
        Bytes(v.to_vec())
    }
}

impl std::ops::Deref for Bytes {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        &self.0
    }
}

impl std::ops::DerefMut for Bytes {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }
}

impl ToData for Bytes {
    fn to_data(&self) -> Value {
        Value::Bytes(self.0.clone())
    }
}

impl FromData for Bytes {
    fn from_data(node: Node<'_>, _opts: &MapOptions) -> Result<Self, DataError> {
        if let Some(b) = node.as_bytes() {
            return Ok(Bytes(b.to_vec()));
        }
        match node.as_str() {
            Some(s) => base64_decode(s).map(Bytes).map_err(|e| DataError::new(node.pos(), e.message)),
            None => Err(expected(node, "bytes or a base64 string")),
        }
    }
}

impl ToData for Value {
    fn to_data(&self) -> Value {
        self.clone()
    }
}

impl FromData for Value {
    fn from_data(node: Node<'_>, _opts: &MapOptions) -> Result<Self, DataError> {
        Ok(node.to_value())
    }
}

impl ToData for Vec2 {
    fn to_data(&self) -> Value {
        Value::Array(vec![self.x.to_data(), self.y.to_data()])
    }
}

impl FromData for Vec2 {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        match node.kind() {
            Kind::Array => {
                let [x, y] = <[f32; 2]>::from_data(node, opts)?;
                Ok(Vec2 { x, y })
            }
            Kind::Object | Kind::Element => {
                let obj = __macro::object(node, opts, &["x", "y"])?;
                let get = |k: &str| match __macro::field::<f32>(obj, k, opts)? {
                    Some(v) => Ok(v),
                    None => Err(__macro::missing_field(obj, k)),
                };
                Ok(Vec2 { x: get("x")?, y: get("y")? })
            }
            _ => Err(expected(node, "a vec2 ([x, y])")),
        }
    }

    fn from_items(items: &[Node<'_>], key: &str, opts: &MapOptions) -> Result<Option<Self>, DataError> {
        match items {
            [_, _] => {
                let [x, y] = <[f32; 2]>::from_items(items, key, opts)?.unwrap_or_default();
                Ok(Some(Vec2 { x, y }))
            }
            [_, _, last, ..] => Err(item_count_err(last.pos(), 2, items.len())),
            _ => items.first().map(|n| Self::from_data(*n, opts)).transpose(),
        }
    }
}

/// `"#rrggbbaa"` or `"#rrggbb"` (any hex case).
pub(crate) fn parse_color(s: &str) -> Option<Color> {
    let h = s.strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    let a = if h.len() == 8 { b(6)? } else { 255 };
    Some(Color::new(b(0)?, b(2)?, b(4)?, a))
}

/// `"#rrggbbaa"` in lowercase hex.
pub(crate) fn color_text(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
}

impl ToData for Color {
    fn to_data(&self) -> Value {
        Value::String(color_text(*self))
    }
}

impl FromData for Color {
    fn from_data(node: Node<'_>, opts: &MapOptions) -> Result<Self, DataError> {
        const WHAT: &str = "a color (\"#rrggbbaa\" or [r, g, b, a])";
        match node.kind() {
            Kind::String => {
                let s = node.as_str().unwrap_or("");
                parse_color(s).ok_or_else(|| {
                    DataError::new(node.pos(), format!("expected {WHAT}, found {}", quote_json(clip(s))))
                })
            }
            Kind::Array if node.len() == 3 => {
                let [r, g, b] = <[u8; 3]>::from_data(node, opts)?;
                Ok(Color::new(r, g, b, 255))
            }
            Kind::Array if node.len() == 4 => {
                let [r, g, b, a] = <[u8; 4]>::from_data(node, opts)?;
                Ok(Color::new(r, g, b, a))
            }
            Kind::Array => Err(DataError::new(node.pos(), format!("expected 3 or 4 items, found {}", node.len()))),
            _ => Err(expected(node, WHAT)),
        }
    }
}

impl Document {
    /// Reads the node as a `T` (see [`FromData`]).
    ///
    /// ```
    /// use brightkiln::data::{Document, MapOptions};
    ///
    /// let doc = Document::parse_json(r#"{"sizes": [3, 300]}"#).unwrap();
    /// let sizes = doc.node(doc.root()).unwrap().get("sizes").unwrap().id();
    /// assert_eq!(doc.map::<Vec<u16>>(sizes, &MapOptions::default()).unwrap(), vec![3, 300]);
    /// let err = doc.map::<Vec<u8>>(sizes, &MapOptions::default()).unwrap_err();
    /// assert_eq!(err.to_string(), "line 1, column 15: [1]: out of range for u8: 300");
    /// ```
    pub fn map<T: FromData>(&self, id: NodeId, opts: &MapOptions) -> Result<T, DataError> {
        let node = self.node(id).ok_or_else(|| DataError::plain(NO_NODE))?;
        T::from_data(node, opts)
    }

    /// A document holding `value` (see [`ToData`]).
    pub fn from_data<T: ToData + ?Sized>(value: &T) -> Result<Document, DataError> {
        Document::from_value(&value.to_data())
    }
}

/// Reads JSON text straight into a `T`.
///
/// ```
/// use brightkiln::data::{self, MapOptions, WriteOptions};
///
/// let v: Vec<(String, f32)> = data::from_json(r#"[["a", 0.5], ["b", 2]]"#, &MapOptions::default()).unwrap();
/// assert_eq!(v, vec![("a".to_string(), 0.5), ("b".to_string(), 2.0)]);
/// assert_eq!(data::to_json(&v, &WriteOptions::compact()).unwrap(), r#"[["a",0.5],["b",2.0]]"#);
/// ```
pub fn from_json<T: FromData>(text: &str, opts: &MapOptions) -> Result<T, DataError> {
    let doc = Document::parse_json(text)?;
    doc.map(doc.root(), opts)
}

/// Writes a `T` as JSON text.
pub fn to_json<T: ToData + ?Sized>(value: &T, opts: &WriteOptions) -> Result<String, DataError> {
    let doc = Document::from_data(value)?;
    doc.to_json(doc.root(), opts)
}

/// Reads brightkiln's binary form straight into a `T` (default [`ReadOptions`]).
pub fn from_binary<T: FromData>(bytes: &[u8], opts: &MapOptions) -> Result<T, DataError> {
    let doc = Document::read_binary(bytes, &ReadOptions::default())?;
    doc.map(doc.root(), opts)
}

/// Writes a `T` in brightkiln's binary form.
pub fn to_binary<T: ToData + ?Sized>(value: &T, opts: &WriteOptions) -> Result<Vec<u8>, DataError> {
    let doc = Document::from_data(value)?;
    doc.to_binary(doc.root(), opts)
}

// ---- XML elements read in place -------------------------------------------------------------------------------

/// `xmlns` and `xmlns:*` attributes declare namespaces; they are never fields.
fn is_xmlns(name: &str) -> bool {
    name == "xmlns" || name.starts_with("xmlns:")
}

/// The text directly in an element (its strings and CDATA sections, comments skipped).
fn own_text(el: Node<'_>) -> String {
    el.items().filter(|c| matches!(c.kind(), Kind::String | Kind::CData)).filter_map(|c| c.text()).collect()
}

/// An element with no attributes (namespace declarations aside) and no child elements: read as its text.
fn text_only(el: Node<'_>) -> bool {
    el.attrs().all(|(n, _)| is_xmlns(n)) && !el.items().any(|c| c.kind() == Kind::Element)
}

/// A string of whitespace only, read from text: an empty element, so a struct or map with nothing in it.
fn blank_text(node: Node<'_>, opts: &MapOptions) -> bool {
    text(node, opts).is_some_and(|t| t.trim().is_empty())
}

/// With [`Unknown::Error`]: every attribute and child element of `el` names a field, and its own text is only
/// whitespace unless `#text` is a field.
fn check_element_fields(el: Node<'_>, known: &[&str]) -> Result<(), DataError> {
    let unknown = |pos: Pos, name: &str| DataError::new(pos, format!("unknown field {}", quote_json(clip(name))));
    if let Some((n, _)) = el.attrs().find(|(n, _)| !is_xmlns(n) && !known.contains(n)) {
        return Err(unknown(el.attr_pos(n).unwrap_or(el.pos()), n));
    }
    for c in el.items() {
        match c.kind() {
            Kind::Element if !known.contains(&c.name().unwrap_or("")) => {
                return Err(unknown(c.pos(), c.name().unwrap_or("")));
            }
            Kind::String | Kind::CData if !known.contains(&"#text") && !c.text().unwrap_or("").trim().is_empty() => {
                return Err(unknown(c.pos(), "#text"));
            }
            _ => {}
        }
    }
    Ok(())
}

enum Pick<'a> {
    Node(Node<'a>),
    Text(NodeId),
}

/// An element as a field value: itself, or (text-only) its text as a string node in `tmp`.
fn pick<'a>(el: Node<'a>, tmp: &mut Document) -> Result<Pick<'a>, DataError> {
    Ok(if text_only(el) { Pick::Text(tmp.loose_str(&own_text(el), el.pos())?) } else { Pick::Node(el) })
}

fn resolve<'a>(picks: Vec<Pick<'a>>, tmp: &'a Document) -> Vec<Node<'a>> {
    picks
        .into_iter()
        .filter_map(|p| match p {
            Pick::Node(n) => Some(n),
            Pick::Text(id) => tmp.node(id),
        })
        .collect()
}

/// Calls `f` with the items element `el` holds for the field `key`: the attribute `key` (as a string at the
/// attribute's position), or every child element named `key`, or for `#text` the element's own text.
fn with_items<R>(el: Node<'_>, key: &str, f: impl FnOnce(&[Node<'_>]) -> Result<R, DataError>) -> Result<R, DataError> {
    let mut tmp = Document::empty();
    let mut picks = Vec::new();
    if key == "#text" {
        picks.push(Pick::Text(tmp.loose_str(&own_text(el), el.pos())?));
    } else {
        let kids: Vec<Node<'_>> = el.items().filter(|c| c.kind() == Kind::Element && c.name() == Some(key)).collect();
        if let Some(v) = el.attr(key).filter(|_| !is_xmlns(key)) {
            if let Some(k) = kids.first() {
                return Err(DataError::new(
                    k.pos(),
                    format!("{} is both an attribute and a child element", quote_json(clip(key))),
                ));
            }
            picks.push(Pick::Text(tmp.loose_str(v, el.attr_pos(key).unwrap_or(el.pos()))?));
        }
        for k in kids {
            picks.push(pick(k, &mut tmp)?);
        }
    }
    f(&resolve(picks, &tmp))
}

/// A map read from an element: an entry per attribute and per child element name, in order.
fn element_map<K: DataKey, V: FromData>(el: Node<'_>, opts: &MapOptions) -> Result<BTreeMap<K, V>, DataError> {
    let o = MapOptions { from_text: true, ..*opts };
    let mut names: Vec<(&str, Pos)> = Vec::new();
    for (n, _) in el.attrs().filter(|(n, _)| !is_xmlns(n)) {
        names.push((n, el.attr_pos(n).unwrap_or(el.pos())));
    }
    for c in el.items().filter(|c| c.kind() == Kind::Element) {
        let n = c.name().unwrap_or("");
        if !names.iter().any(|(m, _)| *m == n) {
            names.push((n, c.pos()));
        }
    }
    let mut map = BTreeMap::new();
    for (n, pos) in names {
        let key = K::from_key(n)
            .ok_or_else(|| DataError::new(pos, format!("expected an integer key, found {}", quote_json(clip(n)))))?;
        let v = with_items(el, n, |items| V::from_items(items, n, &o)).map_err(|e| e.in_key(n))?;
        if let Some(v) = v {
            map.insert(key, v);
        }
    }
    Ok(map)
}

/// Reads XML text straight into a `T`: the document's root element is read in place. A struct's fields are the
/// element's attributes or child elements of the same name (repeated children fill a `Vec`), and `#text` (a
/// field renamed `as "#text"`) is the element's own text. An element with only text is read as that text, an
/// empty one as a struct or map with every field missing. All values are read as if
/// [`MapOptions::from_text`] were on, since XML holds only text. Positions are kept, attributes' included.
///
/// ```
/// use brightkiln::bk_data_struct;
/// use brightkiln::collide::Vec2;
/// use brightkiln::data::{self, MapOptions, WriteOptions};
///
/// #[derive(Debug, PartialEq)]
/// struct Item {
///     name: String,
///     count: u32,
/// }
/// bk_data_struct!(Item { name, count = 1 });
///
/// #[derive(Debug, PartialEq)]
/// struct Player {
///     name: String,
///     hp: i32,
///     pos: Vec2,
///     items: Vec<Item>,
/// }
/// bk_data_struct!(Player { name, hp, pos, items as "item" });
///
/// let text = r#"<player name="Ada" hp="90">
///   <pos x="1" y="2.5"/>
///   <item name="key"/>
///   <item name="coin" count="12"/>
/// </player>"#;
/// let p: Player = data::from_xml(text, &MapOptions::default()).unwrap();
/// assert_eq!(p.pos, Vec2 { x: 1.0, y: 2.5 });
/// assert_eq!(p.items[1], Item { name: "coin".into(), count: 12 });
///
/// let back = data::to_xml(&p, "player", &WriteOptions::compact()).unwrap();
/// assert_eq!(data::from_xml::<Player>(&back, &MapOptions::default()).unwrap(), p);
///
/// let err = data::from_xml::<Player>(r#"<player name="Bo" hp="lots"><pos x="0" y="0"/></player>"#,
///     &MapOptions::default()).unwrap_err();
/// assert_eq!(err.to_string(), r#"line 1, column 19: hp: expected an integer, found "lots""#);
/// ```
pub fn from_xml<T: FromData>(text: &str, opts: &MapOptions) -> Result<T, DataError> {
    let doc = Document::parse_xml(text)?;
    let root = doc.xml_element().and_then(|id| doc.node(id));
    let root = root.ok_or_else(|| DataError::plain("the XML has no root element"))?;
    let o = MapOptions { from_text: true, ..*opts };
    let mut tmp = Document::empty();
    let picks = vec![pick(root, &mut tmp)?];
    T::from_data(resolve(picks, &tmp)[0], &o)
}

/// Writes a `T` as an XML element named `name` (see [`to_element`]).
pub fn to_xml<T: ToData + ?Sized>(value: &T, name: &str, opts: &WriteOptions) -> Result<String, DataError> {
    let doc = Document::from_value(&to_element(name, value)?)?;
    doc.to_xml(doc.root(), opts)
}

/// A `T` as an XML element named `name`, the form [`from_xml`] reads back: in an object, plain values become
/// attributes (numbers as in JSON, floats exactly, non-finite ones as `NaN`, `inf` and `-inf`, bytes as
/// base64), objects child elements, arrays one child element per item, `"#text"` the element's text; nulls
/// are left out. A value other than an object becomes the element's text. Fails for an array (or an array in
/// an array), XML nodes, and keys that are not XML names. Note that an `Option` holding an empty string reads
/// back as `None`, as with any text-only source.
///
/// ```
/// use brightkiln::data::{self, Value, WriteOptions};
///
/// let v = Value::Object(vec![
///     ("id".into(), Value::Int(7)),
///     ("tag".into(), Value::Array(vec!["a".into(), "b".into()])),
///     ("#text".into(), "hi".into()),
/// ]);
/// let doc = brightkiln::data::Document::from_value(&data::to_element("x", &v).unwrap()).unwrap();
/// let text = doc.to_xml(doc.root(), &WriteOptions::compact()).unwrap();
/// assert_eq!(text, r#"<x id="7"><tag>a</tag><tag>b</tag>hi</x>"#);
/// ```
pub fn to_element<T: ToData + ?Sized>(name: &str, value: &T) -> Result<Value, DataError> {
    let v = value.to_data();
    if matches!(v, Value::Array(_)) {
        return Err(DataError::plain("an array cannot be written as one element (wrap it in a struct)"));
    }
    Value::from_plain(name, &plain_form(v))
}

fn finite_text(v: Value) -> Value {
    match v {
        Value::Float(f) if f.is_nan() => Value::String("NaN".into()),
        Value::Float(f) if f.is_infinite() => Value::String(if f > 0.0 { "inf" } else { "-inf" }.into()),
        v => v,
    }
}

/// A value in the plain form of [`Value::from_plain`]: plain object entries become `@` attributes.
fn plain_form(v: Value) -> Value {
    match v {
        Value::Object(entries) => Value::Object(
            entries
                .into_iter()
                .map(|(k, v)| match v {
                    Value::Object(_) => (k, plain_form(v)),
                    Value::Array(items) => (k, Value::Array(items.into_iter().map(plain_form).collect())),
                    v if k == "#text" => (k, finite_text(v)),
                    v => (format!("@{k}"), finite_text(v)),
                })
                .collect(),
        ),
        v => finite_text(v),
    }
}

/// Reads CSV text straight into a `T` (usually a `Vec` of structs read with `header` on, or a `Vec` of tuples
/// without). Values are read as if [`MapOptions::from_text`] were on.
///
/// ```
/// use brightkiln::bk_data_struct;
/// use brightkiln::data::{self, CsvOptions, MapOptions, WriteOptions};
///
/// #[derive(Debug, PartialEq)]
/// struct Row {
///     name: String,
///     score: f32,
///     note: Option<String>,
/// }
/// bk_data_struct!(Row { name, score, note });
///
/// let csv = CsvOptions { header: true, ..CsvOptions::default() };
/// let text = "name,score,note\nAda,9.5,\nBo,7,late\n";
/// let rows: Vec<Row> = data::from_csv(text, &csv, &MapOptions::default()).unwrap();
/// assert_eq!(rows[1], Row { name: "Bo".into(), score: 7.0, note: Some("late".into()) });
/// assert_eq!(rows[0].note, None);
/// let out = data::to_csv(&rows, &WriteOptions::default()).unwrap();
/// assert_eq!(out, "name,score,note\nAda,9.5,\nBo,7.0,late\n");
/// ```
pub fn from_csv<T: FromData>(text: &str, csv: &CsvOptions, opts: &MapOptions) -> Result<T, DataError> {
    let ro = ReadOptions { csv: *csv, ..ReadOptions::default() };
    let doc = Document::read_csv(text.as_bytes(), &ro)?;
    doc.map(doc.root(), &MapOptions { from_text: true, ..*opts })
}

/// Writes a `T` (a list of rows: structs, maps, arrays or tuples) as CSV text.
pub fn to_csv<T: ToData + ?Sized>(value: &T, opts: &WriteOptions) -> Result<String, DataError> {
    let doc = Document::from_data(value)?;
    doc.to_csv(doc.root(), opts)
}

/// Helpers for [`bk_data_struct!`](crate::bk_data_struct) and [`bk_data_enum!`](crate::bk_data_enum); not a
/// stable API.
#[doc(hidden)]
pub mod __macro {
    use super::*;

    /// Checks that `node` is an object and, with [`Unknown::Error`], that every key is one of `known`.
    pub fn object<'a>(node: Node<'a>, opts: &MapOptions, known: &[&str]) -> Result<Node<'a>, DataError> {
        if node.kind() == Kind::Element {
            if opts.unknown_fields == Unknown::Error {
                check_element_fields(node, known)?;
            }
            return Ok(node);
        }
        if blank_text(node, opts) || (opts.from_text && node.kind() == Kind::String && known.contains(&"#text")) {
            return Ok(node);
        }
        if node.kind() != Kind::Object {
            return Err(expected(node, "an object"));
        }
        if opts.unknown_fields == Unknown::Error {
            if let Some((k, n)) = node.entries().find(|(k, _)| !known.contains(k)) {
                return Err(DataError::new(n.pos(), format!("unknown field {}", quote_json(clip(k)))));
            }
        }
        Ok(node)
    }

    /// The field `key` of `obj`, if present.
    pub fn field<T: FromData>(obj: Node<'_>, key: &str, opts: &MapOptions) -> Result<Option<T>, DataError> {
        if obj.kind() == Kind::Element {
            let o = MapOptions { from_text: true, ..*opts };
            return with_items(obj, key, |items| T::from_items(items, key, &o)).map_err(|e| e.in_key(key));
        }
        if obj.kind() == Kind::String {
            return match key {
                "#text" => T::from_data(obj, opts).map(Some).map_err(|e| e.in_key(key)),
                _ => Ok(None),
            };
        }
        match obj.get(key) {
            Some(n) => T::from_data(n, opts).map(Some).map_err(|e| e.in_key(key)),
            None => Ok(None),
        }
    }

    /// The field `key` of `obj`, `T::missing()`, or a "missing field" error.
    pub fn required<T: FromData>(obj: Node<'_>, key: &str, opts: &MapOptions) -> Result<T, DataError> {
        match field(obj, key, opts)? {
            Some(v) => Ok(v),
            None => T::missing().ok_or_else(|| missing_field(obj, key)),
        }
    }

    pub fn missing_field(obj: Node<'_>, key: &str) -> DataError {
        DataError::new(obj.pos(), format!("missing field {}", quote_json(key)))
    }

    /// The text of an enum value.
    pub fn enum_text<'a>(node: Node<'a>) -> Result<&'a str, DataError> {
        node.as_str().ok_or_else(|| expected(node, "a string"))
    }

    pub fn not_one_of(node: Node<'_>, got: &str, names: &[&str]) -> DataError {
        not_one_of_at(node.pos(), got, names)
    }

    /// The "is not one of" error at `pos`.
    pub fn not_one_of_at<S: AsRef<str>>(pos: Pos, got: &str, names: &[S]) -> DataError {
        let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
        DataError::new(pos, format!("{} is not one of: {}", quote_json(clip(got)), names.join(", ")))
    }

    /// Where the field `key` of an object or XML element was read (the container's position when absent).
    pub fn field_pos(obj: Node<'_>, key: &str) -> Pos {
        if let Some(p) = obj.attr_pos(key) {
            return p;
        }
        let child = match obj.kind() {
            Kind::Element => obj.items().find(|c| c.kind() == Kind::Element && c.name() == Some(key)),
            _ => obj.get(key),
        };
        child.map_or(obj.pos(), |c| c.pos())
    }
}

/// Implements [`ToData`](crate::data::ToData) and [`FromData`](crate::data::FromData) for a struct with named
/// fields, written as an object with an entry per field (in the order listed).
///
/// List every field (a forgotten one is a compile error):
///
/// - `name`: the entry `"name"`; required unless its type is an `Option` (missing reads as `None`).
/// - `name = expr`: used when the entry is missing.
/// - `name as "key"`, `name as "key" = expr`: a different entry name.
/// - `skip name = expr`: never written; always `expr` when read.
///
/// Entries the struct has no field for are ignored, or an error with
/// [`Unknown::Error`](crate::data::Unknown). Field types are any [`FromData`](crate::data::FromData) types,
/// nested structs included. Errors name the path: `players[1].hp: out of range for i32: 4294967296`.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::data::{self, MapOptions, WriteOptions};
/// use brightkiln::bk_data_struct;
///
/// #[derive(Debug, PartialEq)]
/// struct Player {
///     name: String,
///     hp: i32,
///     pos: Vec2,
///     title: Option<String>,
///     seen: u32,
/// }
/// bk_data_struct!(Player { name, hp = 100, pos as "position", title, skip seen = 0 });
///
/// let p: Player = data::from_json(r#"{"name": "Ada", "position": [1, 2.5]}"#, &MapOptions::default()).unwrap();
/// assert_eq!(p, Player { name: "Ada".into(), hp: 100, pos: Vec2 { x: 1.0, y: 2.5 }, title: None, seen: 0 });
/// assert_eq!(
///     data::to_json(&p, &WriteOptions::compact()).unwrap(),
///     r#"{"name":"Ada","hp":100,"position":[1.0,2.5],"title":null}"#
/// );
///
/// let text = r#"[{"name": "Bo", "hp": "x", "position": [0, 0]}]"#;
/// let err = data::from_json::<Vec<Player>>(text, &MapOptions::default()).unwrap_err();
/// assert_eq!(err.to_string(), "line 1, column 23: [0].hp: expected an integer, found a string");
/// ```
#[macro_export]
macro_rules! bk_data_struct {
    ($t:ident { $($body:tt)* }) => {
        $crate::bk_data_struct!(@parse $t [] [] $($body)*);
    };
    (@parse $t:ident [$($f:tt)*] [$($s:tt)*]) => {
        $crate::bk_data_struct!(@gen $t [$($f)*] [$($s)*]);
    };
    (@parse $t:ident [$($f:tt)*] [$($s:tt)*] skip $name:ident = $d:expr $(, $($rest:tt)*)?) => {
        $crate::bk_data_struct!(@parse $t [$($f)*] [$($s)* ($name, $d)] $($($rest)*)?);
    };
    (@parse $t:ident [$($f:tt)*] [$($s:tt)*] $name:ident as $key:literal = $d:expr $(, $($rest:tt)*)?) => {
        $crate::bk_data_struct!(@parse $t [$($f)* ($name, $key, [$d])] [$($s)*] $($($rest)*)?);
    };
    (@parse $t:ident [$($f:tt)*] [$($s:tt)*] $name:ident as $key:literal $(, $($rest:tt)*)?) => {
        $crate::bk_data_struct!(@parse $t [$($f)* ($name, $key, [])] [$($s)*] $($($rest)*)?);
    };
    (@parse $t:ident [$($f:tt)*] [$($s:tt)*] $name:ident = $d:expr $(, $($rest:tt)*)?) => {
        $crate::bk_data_struct!(@parse $t [$($f)* ($name, stringify!($name), [$d])] [$($s)*] $($($rest)*)?);
    };
    (@parse $t:ident [$($f:tt)*] [$($s:tt)*] $name:ident $(, $($rest:tt)*)?) => {
        $crate::bk_data_struct!(@parse $t [$($f)* ($name, stringify!($name), [])] [$($s)*] $($($rest)*)?);
    };
    (@gen $t:ident [$(($name:ident, $key:expr, [$($d:expr)?]))*] [$(($sname:ident, $sd:expr))*]) => {
        impl $crate::data::ToData for $t {
            fn to_data(&self) -> $crate::data::Value {
                $crate::data::Value::Object(::std::vec![
                    $((::std::string::String::from($key), $crate::data::ToData::to_data(&self.$name)),)*
                ])
            }
        }
        impl $crate::data::FromData for $t {
            fn from_data(
                node: $crate::data::Node<'_>,
                opts: &$crate::data::MapOptions,
            ) -> ::std::result::Result<Self, $crate::data::DataError> {
                let obj = $crate::data::__macro::object(node, opts, &[$($key),*])?;
                ::std::result::Result::Ok($t {
                    $($name: $crate::bk_data_struct!(@get obj opts ($key) $(($d))?),)*
                    $($sname: $sd,)*
                })
            }
        }
    };
    (@get $obj:ident $opts:ident ($key:expr)) => {
        $crate::data::__macro::required($obj, $key, $opts)?
    };
    (@get $obj:ident $opts:ident ($key:expr) ($d:expr)) => {
        match $crate::data::__macro::field($obj, $key, $opts)? {
            ::std::option::Option::Some(v) => v,
            ::std::option::Option::None => $d,
        }
    };
}

/// Implements [`ToData`](crate::data::ToData) and [`FromData`](crate::data::FromData) for an enum without data,
/// written as a string per variant: `Variant` as its own name, `Variant as "text"` as that text. Reading other
/// text is an error listing the choices.
///
/// ```
/// use brightkiln::data::{self, MapOptions};
/// use brightkiln::bk_data_enum;
///
/// #[derive(Debug, PartialEq)]
/// enum Difficulty {
///     Easy,
///     Hard,
/// }
/// bk_data_enum!(Difficulty { Easy as "easy", Hard as "hard" });
///
/// assert_eq!(data::from_json::<Difficulty>(r#""hard""#, &MapOptions::default()).unwrap(), Difficulty::Hard);
/// let err = data::from_json::<Difficulty>(r#""purple""#, &MapOptions::default()).unwrap_err();
/// assert_eq!(err.to_string(), r#"line 1, column 1: "purple" is not one of: easy, hard"#);
/// ```
#[macro_export]
macro_rules! bk_data_enum {
    ($t:ident { $($body:tt)* }) => {
        $crate::bk_data_enum!(@parse $t [] $($body)*);
    };
    (@parse $t:ident [$($v:tt)*]) => {
        $crate::bk_data_enum!(@gen $t [$($v)*]);
    };
    (@parse $t:ident [$($v:tt)*] $name:ident as $key:literal $(, $($rest:tt)*)?) => {
        $crate::bk_data_enum!(@parse $t [$($v)* ($name, $key)] $($($rest)*)?);
    };
    (@parse $t:ident [$($v:tt)*] $name:ident $(, $($rest:tt)*)?) => {
        $crate::bk_data_enum!(@parse $t [$($v)* ($name, stringify!($name))] $($($rest)*)?);
    };
    (@gen $t:ident [$(($name:ident, $key:expr))*]) => {
        impl $crate::data::ToData for $t {
            fn to_data(&self) -> $crate::data::Value {
                $crate::data::Value::String(::std::string::String::from(match self {
                    $($t::$name => $key,)*
                }))
            }
        }
        impl $crate::data::FromData for $t {
            fn from_data(
                node: $crate::data::Node<'_>,
                _opts: &$crate::data::MapOptions,
            ) -> ::std::result::Result<Self, $crate::data::DataError> {
                let s = $crate::data::__macro::enum_text(node)?;
                $(if s == $key {
                    return ::std::result::Result::Ok($t::$name);
                })*
                ::std::result::Result::Err($crate::data::__macro::not_one_of(node, s, &[$($key),*]))
            }
        }
    };
}
