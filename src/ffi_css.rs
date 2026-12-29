//! The C API for CSS: parsed sheets as `BkDataDoc` documents (`bk_css_*`), and selectors on documents (`bk_css_selector_*`,
//! `bk_data_query` and the like).
#![allow(clippy::missing_safety_doc)]

use crate::data::{Document, Node};
use crate::ffi_collide::{list, lock, out, yes};
use crate::ffi_data::*;
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_html::{encoding_or_none, sized, BK_ENCODING_NONE, BK_ENCODING_UTF8};
use crate::ffi_tiles::text;
use crate::web::css::{self, CssOptions, Selector, SelectorOptions, StyleSheet};
use crate::BK_OK;
use std::os::raw::c_char;
use std::sync::Mutex;

/// CSS selectors, read once to be used often. Free with `bk_css_selector_free`.
#[allow(dead_code)]
pub struct BkCssSelector {
    _private: [u8; 0],
}

/// How much a selector counts for when rules disagree: ids first, then classes, then types.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkCssSpecificity {
    /// Ids.
    pub ids: u32,
    /// Classes, attributes and pseudo-classes.
    pub classes: u32,
    /// Element names and pseudo-elements.
    pub types: u32,
}

/// How CSS is read, beside `BkDataOptions` (whose limits hold for it: how deeply brackets nest, but never more than 1000, the
/// longest token, how many components, the input's size). Fill it with `bk_css_options_default` first. `struct_size` is as in
/// `BkHtmlOptions`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkCssOptions {
    /// `sizeof(BkCssOptions)` as the caller's header has it (`bk_css_options_default` sets it).
    pub struct_size: usize,
    /// For `bk_css_parse`: the encoding (a `BK_ENCODING_*`), where something outside the sheet says it; only a byte order mark
    /// wins over it. `BK_ENCODING_NONE`, the default: the sheet is asked (`@charset`).
    pub encoding: u32,
    /// For `bk_css_parse`: the encoding of a sheet that nothing says one for (`BK_ENCODING_UTF8` by default; browsers take that
    /// of the page).
    pub fallback: u32,
    /// How many errors to report (0 by default).
    pub max_errors: u32,
    /// 0 (room for later fields).
    pub reserved: u32,
}

static SELECTORS: Mutex<Option<Table<Selector>>> = Mutex::new(None);

fn css_options(data: *const BkDataOptions, css: *const BkCssOptions) -> Result<CssOptions, i32> {
    let limits = options(data)?.0.limits;
    let Some(o) = sized(css, "BkCssOptions")? else { return Ok(CssOptions { limits, ..CssOptions::default() }) };
    Ok(CssOptions {
        limits,
        max_errors: o.max_errors as usize,
        encoding: encoding_or_none(o.encoding, "encoding")?,
        fallback: encoding_or_none(o.fallback, "fallback")?.unwrap_or_default(),
    })
}

/// Fills `*opts` with the defaults: `struct_size` set, the sheet asked for its encoding and UTF-8 if it says none, no errors
/// reported.
#[no_mangle]
pub unsafe extern "C" fn bk_css_options_default(opts: *mut BkCssOptions) -> i32 {
    drun(|| {
        *out(opts, "the options")? = BkCssOptions {
            struct_size: std::mem::size_of::<BkCssOptions>(),
            encoding: BK_ENCODING_NONE,
            fallback: BK_ENCODING_UTF8,
            max_errors: 0,
            reserved: 0,
        };
        Ok(BK_OK)
    })
}

/// Reads a style sheet's bytes into a new document. Bad CSS never fails, only the limits in `data` do. `data` and `css` may be
/// null.
///
/// The root is an object: `encoding` (the name of the one the sheet was read in), `rules`, and `errors`, an array of up to
/// `css->max_errors` objects with `code`, `line`, `column` and `offset`. Every rule, declaration and component is an object
/// with a `type`, and its node keeps its place:
///
/// - `rule`: `at` (an at-rule's name, null for a style rule), `text` (what is before the block, as text), `prelude` (the same
///   as an array of components), `items` (the declarations and rules in its block, null if it has none)
/// - `declaration`: `name`, `text` (the value as text, without `!important`), `important`, `value` (an array of components)
/// - `function`: `name`, `args`; `block`: `bracket` (`(`, `[` or `{`), `items`
/// - `number`, `percentage`, `dimension`: `value`, `text` (as it was written); a dimension has a `unit` too
/// - `ident`, `string`, `url`, `at-keyword`, `delim`: `value`; `hash`: `value`, `id` (whether it can be an id selector)
/// - `unicode-range`: `start`, `end`; `close` (a bracket that closes nothing): `bracket`
/// - `whitespace`, `colon`, `semicolon`, `comma`, `cdo`, `cdc`, `bad-string`, `bad-url`: nothing more
#[no_mangle]
pub unsafe extern "C" fn bk_css_parse(
    bytes: *const u8,
    len: usize,
    data: *const BkDataOptions,
    css: *const BkCssOptions,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let opts = css_options(data, css)?;
        let b = raw(bytes as *const c_char, len, "input")?;
        let sheet = StyleSheet::read(b, &opts).map_err(decode)?;
        *o = add_doc(sheet.to_data(StyleSheet::encoding(b, &opts)).map_err(decode)?);
        Ok(BK_OK)
    })
}

/// Reads what is in a block or in an HTML `style` attribute (UTF-8): an object with `items`, which are declarations and rules as
/// `bk_css_parse` has them, and `errors`.
#[no_mangle]
pub unsafe extern "C" fn bk_css_parse_declarations(
    s: *const c_char,
    len: usize,
    data: *const BkDataOptions,
    css: *const BkCssOptions,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let opts = css_options(data, css)?;
        let (items, errors) = css::read_declarations(text(s, len, "text")?, &opts).map_err(decode)?;
        *o = add_doc(css::items_to_data(&items, &errors).map_err(decode)?);
        Ok(BK_OK)
    })
}

/// Reads a value, a rule's prelude, or anything else (UTF-8) as an array of components, which are as `bk_css_parse` has them.
#[no_mangle]
pub unsafe extern "C" fn bk_css_parse_components(
    s: *const c_char,
    len: usize,
    data: *const BkDataOptions,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let opts = css_options(data, std::ptr::null())?;
        let list = StyleSheet::components(text(s, len, "text")?, &opts).map_err(decode)?;
        *o = add_doc(css::components_to_data(&list).map_err(decode)?);
        Ok(BK_OK)
    })
}

/// Writes any text as a CSS name, with `\` before what a name cannot have (up to `cap` bytes, full length to `*quoted_len`):
/// for ids and classes that go into a selector.
#[no_mangle]
pub unsafe extern "C" fn bk_css_quote_ident(
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    quoted_len: *mut usize,
) -> i32 {
    drun(|| {
        out(quoted_len, "the length")?;
        bytes_out(css::quote_ident(text(s, len, "text")?).as_bytes(), buf, cap, quoted_len);
        Ok(BK_OK)
    })
}

/// Writes any text as a CSS string in double quotes, as `bk_css_quote_ident`.
#[no_mangle]
pub unsafe extern "C" fn bk_css_quote_string(
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    quoted_len: *mut usize,
) -> i32 {
    drun(|| {
        out(quoted_len, "the length")?;
        bytes_out(css::quote_string(text(s, len, "text")?).as_bytes(), buf, cap, quoted_len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ selectors

/// Whichever of a document's nodes a call is about: `None` for 0, all of it.
fn place(d: &Document, n: u32) -> Result<Option<Node<'_>>, i32> {
    if n == 0 {
        return Ok(None);
    }
    node(d, n).map(Some)
}

fn first(s: &Selector, d: &Document, n: u32, found: *mut u32) -> Result<i32, i32> {
    let o = out(found, "the node")?;
    *o = 0;
    let hit = match place(d, n)? {
        None => s.first_in(d),
        Some(at) => s.query(at),
    };
    *o = hit.map_or(0, |h| h.id().get());
    Ok(yes(hit.is_some()))
}

fn all(s: &Selector, d: &Document, n: u32, arr: *mut u32, cap: usize, count: *mut usize) -> Result<i32, i32> {
    let hits = match place(d, n)? {
        None => s.all_in(d),
        Some(at) => s.query_all(at),
    };
    let ids: Vec<u32> = hits.iter().map(|h| h.id().get()).collect();
    list(&ids, arr, cap, count)
}

fn nearest(s: &Selector, d: &Document, n: u32, found: *mut u32) -> Result<i32, i32> {
    let o = out(found, "the node")?;
    *o = 0;
    let hit = s.closest(node(d, n)?);
    *o = hit.map_or(0, |h| h.id().get());
    Ok(yes(hit.is_some()))
}

fn selector_arg(s: *const c_char, len: usize) -> Result<Selector, i32> {
    Selector::parse(text(s, len, "selector")?).map_err(decode)
}

/// The first element under `node` that the CSS selector (UTF-8) matches, in the document's order: 1 with it in `*found`, or 0.
/// `node` 0 is the whole document, its root included; from another node, that node itself is not looked at. What is wrong with a
/// selector gives `BK_ERR_DECODE`, with its place in `bk_data_error_position`.
///
/// Works on HTML and XML. To use one selector often, or with namespaces, make a `BkCssSelector`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_query(
    doc: *const BkDataDoc,
    node_id: u32,
    selector: *const c_char,
    selector_len: usize,
    found: *mut u32,
) -> i32 {
    with_doc(doc, |d| first(&selector_arg(selector, selector_len)?, d, node_id, found))
}

/// Every element under `node` that the CSS selector matches, in the document's order (see `bk_data_query`): up to `cap` ids to
/// `arr` and their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_query_all(
    doc: *const BkDataDoc,
    node_id: u32,
    selector: *const c_char,
    selector_len: usize,
    arr: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_doc(doc, |d| all(&selector_arg(selector, selector_len)?, d, node_id, arr, cap, count))
}

/// 1 if the node is an element that the CSS selector matches, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_data_matches(
    doc: *const BkDataDoc,
    node_id: u32,
    selector: *const c_char,
    selector_len: usize,
) -> i32 {
    with_doc(doc, |d| Ok(yes(selector_arg(selector, selector_len)?.matches(node(d, node_id)?))))
}

/// The nearest element that the CSS selector matches, `node` itself or one that it is in: 1 with it in `*found`, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_data_closest(
    doc: *const BkDataDoc,
    node_id: u32,
    selector: *const c_char,
    selector_len: usize,
    found: *mut u32,
) -> i32 {
    with_doc(doc, |d| nearest(&selector_arg(selector, selector_len)?, d, node_id, found))
}

fn with_selector(s: *const BkCssSelector, f: impl FnOnce(&Selector) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let h = find(&SELECTORS, s as usize, "selector")?;
        let g = lock(&h);
        f(&g)
    })
}

/// Runs `f` on a selector and a document. (Whoever else has both takes them in this order too.)
fn with_both(
    s: *const BkCssSelector,
    doc: *const BkDataDoc,
    f: impl FnOnce(&Selector, &Document) -> Result<i32, i32>,
) -> i32 {
    with_selector(s, |s| {
        let h = find_doc(doc)?;
        let d = lock(&h);
        f(s, &d)
    })
}

/// Reads CSS selectors (UTF-8): `nav a[href]`, or several with commas between. What is wrong gives `BK_ERR_DECODE`, with its
/// place in `bk_data_error_position`.
///
/// `namespaces` (`namespace_count` of them) are what prefixes such as `svg|a` stand for: a prefix (`name`) and a namespace
/// (`value`) each; the prefix "" is for names without one. `max_length` is the longest selector in bytes (0: 10,000) and
/// `max_depth` how deeply selectors may nest (0: 16; never more than 100).
#[no_mangle]
pub unsafe extern "C" fn bk_css_selector_new(
    s: *const c_char,
    len: usize,
    namespaces: *const BkDataAttr,
    namespace_count: usize,
    max_length: usize,
    max_depth: usize,
    out_selector: *mut *mut BkCssSelector,
) -> i32 {
    drun(|| {
        let o = out(out_selector, "the new selector")?;
        let mut spaces = Vec::new();
        for n in slice(namespaces, namespace_count, "namespace")? {
            spaces.push((text(n.name, n.name_len, "prefix")?, text(n.value, n.value_len, "namespace")?));
        }
        let usual = SelectorOptions::default();
        let or = |v, usual| if v == 0 { usual } else { v };
        let opts = SelectorOptions {
            namespaces: &spaces,
            max_length: or(max_length, usual.max_length),
            max_depth: or(max_depth, usual.max_depth),
        };
        let s = Selector::parse_with(text(s, len, "selector")?, &opts).map_err(decode)?;
        *o = add(&SELECTORS, s) as *mut BkCssSelector;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_css_selector_free(selector: *mut BkCssSelector) -> i32 {
    if selector.is_null() {
        return BK_OK;
    }
    crate::ffi_imaging::free_keep(&SELECTORS, selector as usize, "selector")
}

/// How many selectors are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_css_selector_live_handles() -> usize {
    table(&SELECTORS, |t| t.len())
}

/// Writes the selectors as text, in the standard's form (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_css_selector_text(
    selector: *const BkCssSelector,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_selector(selector, |s| {
        out(len, "the length")?;
        bytes_out(s.to_string().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// How much each of the selectors counts for, in order: up to `cap` to `arr` and their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_css_selector_specificities(
    selector: *const BkCssSelector,
    arr: *mut BkCssSpecificity,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_selector(selector, |s| {
        let of = |s: css::Specificity| BkCssSpecificity { ids: s.ids, classes: s.classes, types: s.types };
        let all: Vec<BkCssSpecificity> = s.specificities().into_iter().map(of).collect();
        list(&all, arr, cap, count)
    })
}

/// `bk_data_query` with a selector that is read already.
#[no_mangle]
pub unsafe extern "C" fn bk_css_selector_query(
    selector: *const BkCssSelector,
    doc: *const BkDataDoc,
    node_id: u32,
    found: *mut u32,
) -> i32 {
    with_both(selector, doc, |s, d| first(s, d, node_id, found))
}

/// `bk_data_query_all` with a selector that is read already.
#[no_mangle]
pub unsafe extern "C" fn bk_css_selector_query_all(
    selector: *const BkCssSelector,
    doc: *const BkDataDoc,
    node_id: u32,
    arr: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_both(selector, doc, |s, d| all(s, d, node_id, arr, cap, count))
}

/// `bk_data_matches` with a selector that is read already.
#[no_mangle]
pub unsafe extern "C" fn bk_css_selector_matches(
    selector: *const BkCssSelector,
    doc: *const BkDataDoc,
    node_id: u32,
) -> i32 {
    with_both(selector, doc, |s, d| Ok(yes(s.matches(node(d, node_id)?))))
}

/// `bk_data_closest` with a selector that is read already.
#[no_mangle]
pub unsafe extern "C" fn bk_css_selector_closest(
    selector: *const BkCssSelector,
    doc: *const BkDataDoc,
    node_id: u32,
    found: *mut u32,
) -> i32 {
    with_both(selector, doc, |s, d| nearest(s, d, node_id, found))
}
