//! The C API for making pages and style sheets in code (`bk_html_page`, `bk_html_add` and the like, `bk_css_rule`). Pages are
//! `BkDataDoc` documents; a rule of CSS is its text.
#![allow(clippy::missing_safety_doc)]

use crate::data::{DataError, Document, ErrorKind, Kind, NodeId, Value};
use crate::ffi_collide::{lock, out, put, yes};
use crate::ffi_data::*;
use crate::ffi_ecs::slice;
use crate::ffi_tiles::text;
use crate::web::css::{self, Item, Rule, StyleSheet};
use crate::web::html::{add_child, split_name, Child, Element, Page};
use crate::{BK_ERR_IO, BK_OK};
use std::os::raw::c_char;

/// An error of making something: `BK_ERR_IO` for a file, else what was asked cannot be.
pub(crate) fn made(e: DataError) -> i32 {
    match e.kind {
        ErrorKind::Io => derr(BK_ERR_IO, e),
        _ => bad(e),
    }
}

/// Text that may be left out (null).
pub(crate) fn maybe<'a>(s: *const c_char, len: usize, what: &str) -> Result<Option<&'a str>, i32> {
    if s.is_null() && len == 0 {
        return Ok(None);
    }
    text(s, len, what).map(Some)
}

/// Writes text to the caller's buffer.
pub(crate) fn text_out(t: &str, buf: *mut u8, cap: usize, len: *mut usize) -> Result<i32, i32> {
    out(len, "the length")?;
    bytes_out(t.as_bytes(), buf, cap, len);
    Ok(BK_OK)
}

/// Pairs of names and values.
pub(crate) fn pairs<'a>(p: *const BkDataAttr, n: usize, what: &str) -> Result<Vec<(&'a str, &'a str)>, i32> {
    let one = |a: &BkDataAttr| Ok((text(a.name, a.name_len, what)?, text(a.value, a.value_len, "value")?));
    slice(p, n, what)?.iter().map(one).collect()
}

/// A copy of a document, so that only one is locked at a time.
pub(crate) fn doc_copy(doc: *const BkDataDoc) -> Result<Document, i32> {
    let h = find_doc(doc)?;
    let d = lock(&h).clone();
    Ok(d)
}

/// Where something is added: the node, or for 0 the top of the document, which becomes an array if it is null.
fn place(d: &mut Document, parent: u32) -> Result<NodeId, i32> {
    if parent != 0 {
        return node(d, parent).map(|n| n.id());
    }
    let root = d.root();
    if d.node(root).is_some_and(|n| n.kind() == Kind::Null) {
        d.set(root, Value::Array(Vec::new())).map_err(bad)?;
    }
    Ok(root)
}

fn add_to(doc: *mut BkDataDoc, parent: u32, out_node: *mut u32, child: impl FnOnce() -> Result<Child, i32>) -> i32 {
    // (what is added may be a copy of the document itself, so it is made before this one is locked)
    drun(|| {
        let child = child()?;
        let h = find_doc(doc)?;
        let mut d = lock(&h);
        let at = place(&mut d, parent)?;
        put(out_node, add_child(&mut d, at, child).map_err(bad)?.map_or(0, NodeId::get));
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ pages and elements

/// Makes a page: `<!DOCTYPE html>`, a `<head>` with the title that says it is in UTF-8 and fits a phone's screen, and an empty `<body>`.
/// `lang` is its language, such as `de` (null: `en`). `head` and `body` get these elements' ids; both may be null. Free the
/// document with `bk_data_doc_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_html_page(
    title: *const c_char,
    title_len: usize,
    lang: *const c_char,
    lang_len: usize,
    out_doc: *mut *mut BkDataDoc,
    head: *mut u32,
    body: *mut u32,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let mut page = Page::new(text(title, title_len, "title")?);
        if let Some(lang) = maybe(lang, lang_len, "language")? {
            page = page.lang(lang);
        }
        let d = page.to_document().map_err(bad)?;
        for (name, to) in [("head", head), ("body", body)] {
            put(to, d.query(name).map_err(bad)?.map_or(0, |n| n.id().get()));
        }
        *o = add_doc(d);
        Ok(BK_OK)
    })
}

/// Adds an element at the end of what is in `parent`: `p`, or `svg circle` and `math mi` for those of SVG and MathML. It gets the attributes
/// and, if `s` is not null, that text. Its id goes to `*out_node` (may be null).
///
/// `parent` is an element, or 0 for the top of the document: then a new document (`bk_data_doc_new`) holds a part of a page. All
/// text is escaped when the page is written. What HTML has no way to write is `BK_ERR_INVALID`, and nothing is added.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_html_add(
    doc: *mut BkDataDoc,
    parent: u32,
    name: *const c_char,
    name_len: usize,
    attrs: *const BkDataAttr,
    attr_count: usize,
    s: *const c_char,
    len: usize,
    out_node: *mut u32,
) -> i32 {
    add_to(doc, parent, out_node, || {
        let (space, name) = split_name(text(name, name_len, "name")?);
        let mut e = Element::new(space, name);
        for (name, value) in pairs(attrs, attr_count, "attribute")? {
            e = e.attr(name, value);
        }
        Ok(match maybe(s, len, "text")? {
            Some(t) if !t.is_empty() => e.child(t),
            _ => e,
        }
        .into())
    })
}

/// Adds text at the end of what is in `parent` (as for `bk_html_add`).
#[no_mangle]
pub unsafe extern "C" fn bk_html_add_text(
    doc: *mut BkDataDoc,
    parent: u32,
    s: *const c_char,
    len: usize,
    out_node: *mut u32,
) -> i32 {
    add_to(doc, parent, out_node, || Ok(text(s, len, "text")?.into()))
}

/// Adds a comment at the end of what is in `parent` (as for `bk_html_add`).
#[no_mangle]
pub unsafe extern "C" fn bk_html_add_comment(
    doc: *mut BkDataDoc,
    parent: u32,
    s: *const c_char,
    len: usize,
    out_node: *mut u32,
) -> i32 {
    add_to(doc, parent, out_node, || Ok(Child::comment(text(s, len, "comment")?)))
}

/// Adds ready-made HTML at the end of what is in `parent`, read as in that place. It becomes part of the page as it is, scripts and all:
/// only for HTML that you trust (`bk_sanitizer_clean` is for other). `*out_node` (may be null) gets the first node of it, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_html_add_trusted(
    doc: *mut BkDataDoc,
    parent: u32,
    s: *const c_char,
    len: usize,
    out_node: *mut u32,
) -> i32 {
    add_to(doc, parent, out_node, || Ok(Child::trusted_html(text(s, len, "HTML")?)))
}

/// Adds a copy of all that is in another document, such as `bk_markdown_to_document` makes, at the end of what is in `parent`.
/// `*out_node` (may be null) gets the first node of it, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_html_add_document(
    doc: *mut BkDataDoc,
    parent: u32,
    other: *const BkDataDoc,
    out_node: *mut u32,
) -> i32 {
    add_to(doc, parent, out_node, || Ok(doc_copy(other)?.into()))
}

fn change(
    doc: *mut BkDataDoc,
    elem: u32,
    f: impl FnOnce(&mut Document, NodeId) -> Result<Result<i32, DataError>, i32>,
) -> i32 {
    with_doc(doc, |d| {
        let id = element(d, elem)?.id();
        f(d, id)?.map_err(bad)
    })
}

/// Adds classes, separated by spaces, that the element does not have yet.
#[no_mangle]
pub unsafe extern "C" fn bk_html_add_class(doc: *mut BkDataDoc, elem: u32, classes: *const c_char, len: usize) -> i32 {
    change(doc, elem, |d, id| Ok(d.add_class(id, text(classes, len, "classes")?).map(|()| BK_OK)))
}

/// Takes classes, separated by spaces, away from an element.
#[no_mangle]
pub unsafe extern "C" fn bk_html_remove_class(
    doc: *mut BkDataDoc,
    elem: u32,
    classes: *const c_char,
    len: usize,
) -> i32 {
    change(doc, elem, |d, id| Ok(d.remove_class(id, text(classes, len, "classes")?).map(|()| BK_OK)))
}

/// 1 if the element has the class, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_html_has_class(
    doc: *const BkDataDoc,
    elem: u32,
    class_name: *const c_char,
    len: usize,
) -> i32 {
    with_doc(doc, |d| Ok(yes(element(d, elem)?.has_class(text(class_name, len, "class")?))))
}

/// Sets a CSS property in the element's `style`. The value is one value and no more, which can end in `!important`: a text that would
/// end the declaration is `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_html_set_style(
    doc: *mut BkDataDoc,
    elem: u32,
    property: *const c_char,
    property_len: usize,
    value: *const c_char,
    value_len: usize,
) -> i32 {
    change(doc, elem, |d, id| {
        let (p, v) = (text(property, property_len, "property")?, text(value, value_len, "value")?);
        Ok(d.set_style(id, p, v).map(|()| BK_OK))
    })
}

/// Takes a CSS property out of the element's `style`: 1 if it was there, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_html_remove_style(
    doc: *mut BkDataDoc,
    elem: u32,
    property: *const c_char,
    property_len: usize,
) -> i32 {
    change(doc, elem, |d, id| Ok(d.remove_style(id, text(property, property_len, "property")?).map(yes)))
}

/// Writes the value of a CSS property in the element's own `style`, without `!important` (up to `cap` bytes, full length to `*len`): 1, or
/// 0 if it is not there. `important` (may be null) gets 1 if it is `!important`, else 0. Style sheets are not looked at.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_html_style(
    doc: *const BkDataDoc,
    elem: u32,
    property: *const c_char,
    property_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
    important: *mut u32,
) -> i32 {
    with_doc(doc, |d| {
        let found = element(d, elem)?.style(text(property, property_len, "property")?);
        text_out(&found.as_ref().map(|d| d.value_text()).unwrap_or_default(), buf, cap, len)?;
        put(important, found.as_ref().is_some_and(|d| d.important).into());
        Ok(yes(found.is_some()))
    })
}

/// Checks that browsers read the subtree at `node`, once it is written, as the same tree: 1, or 0 with the first place that comes out
/// otherwise written to `buf` (up to `cap` bytes, full length to `*len`), such as `p > div: browsers read this as another tree`. HTML has rules
/// for what can be where, and text cannot say it all. `node` 0 is the whole document.
#[no_mangle]
pub unsafe extern "C" fn bk_html_check(
    doc: *const BkDataDoc,
    node_id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        let id = if node_id == 0 { d.root() } else { node(d, node_id)?.id() };
        let found = d.check_html(id).err();
        text_out(found.as_ref().map_or("", |e| &e.message), buf, cap, len)?;
        Ok(yes(found.is_none()))
    })
}

// ------------------------------------------------------------------ CSS

/// Text that is all declarations and rules, for the inside of a rule.
fn items(t: &str) -> Result<Vec<Item>, i32> {
    let opts = css::CssOptions { max_errors: 1, ..Default::default() };
    let (items, errors) = css::read_declarations(t, &opts).map_err(bad)?;
    match errors.first() {
        Some(e) => Err(bad(DataError::at(e.pos, format!("what is inside a rule has an error: {}", e.code)))),
        None => Ok(items),
    }
}

/// Writes a rule of a style sheet as CSS (up to `cap` bytes, full length to `*len`), ending in a line end: the `selectors`, then its
/// properties with their values, then `inside`, which is the text of rules in it (may be null). A sheet is the text of its rules, one after
/// the other. A selector or a value that would end the rule, or hold more than it should, is `BK_ERR_INVALID`.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_css_rule(
    selectors: *const c_char,
    selectors_len: usize,
    properties: *const BkDataAttr,
    property_count: usize,
    inside: *const c_char,
    inside_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    drun(|| {
        let properties = pairs(properties, property_count, "property")?;
        let mut rule = Rule::style(text(selectors, selectors_len, "selectors")?, &properties).map_err(bad)?;
        for i in items(maybe(inside, inside_len, "inside")?.unwrap_or(""))? {
            rule.push(i);
        }
        text_out(&format!("{rule}\n"), buf, cap, len)
    })
}

/// Writes an at-rule as `bk_css_rule` does: its `name` without the `@`, and its conditions (`prelude`, may be null). With no properties
/// and `inside` null it ends in a `;`, as an `@import` does; else it has a block.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_css_at_rule(
    name: *const c_char,
    name_len: usize,
    prelude: *const c_char,
    prelude_len: usize,
    properties: *const BkDataAttr,
    property_count: usize,
    inside: *const c_char,
    inside_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    drun(|| {
        let prelude = maybe(prelude, prelude_len, "prelude")?.unwrap_or("");
        let mut rule = Rule::at(text(name, name_len, "name")?, prelude).map_err(bad)?;
        for (name, value) in pairs(properties, property_count, "property")? {
            rule.push(css::Declaration::new(name, value).map_err(bad)?);
        }
        if let Some(t) = maybe(inside, inside_len, "inside")? {
            rule.block.get_or_insert_with(Default::default);
            items(t)?.into_iter().for_each(|i| rule.push(i));
        }
        text_out(&format!("{rule}\n"), buf, cap, len)
    })
}

/// Writes a style sheet (UTF-8) as the text for a `<style>` element, where a `</style` in one of its strings would end the element (up
/// to `cap` bytes, full length to `*len`). The sheet is read first, so what is wrong in it is left out as browsers do.
#[no_mangle]
pub unsafe extern "C" fn bk_css_style_text(
    s: *const c_char,
    s_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    drun(|| {
        let sheet = StyleSheet::parse(text(s, s_len, "style sheet")?).map_err(decode)?;
        text_out(&sheet.to_style_text(), buf, cap, len)
    })
}
