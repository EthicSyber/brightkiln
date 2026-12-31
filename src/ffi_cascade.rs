//! The C API for the cascade: what each element of a page looks like (`bk_css_cascade_*`, `bk_css_styles_*`).
#![allow(clippy::missing_safety_doc)]

use crate::data::{Document, NodeId, Pos, Value};
use crate::ffi_collide::{invalid, lock, out, yes};
use crate::ffi_data::*;
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_html::{sized, switch};
use crate::ffi_html_make::{doc_copy, text_out};
use crate::ffi_imaging::free_keep;
use crate::ffi_text::{new_rich, BkRichText};
use crate::ffi_tiles::text;
use crate::web::css::{Cascade, ComputedStyle, CssOptions, Media, Origin, SheetOptions, StyleSheet, Styles};
use crate::BK_OK;
use std::os::raw::{c_char, c_void};
use std::sync::{Arc, Mutex};

/// `bk_css_cascade_add`: a sheet of the browser's own.
pub const BK_CSS_ORIGIN_BROWSER: u32 = 0;
/// `bk_css_cascade_add`: what the person reading wants for every page.
pub const BK_CSS_ORIGIN_USER: u32 = 1;
/// `bk_css_cascade_add`: a sheet of the page.
pub const BK_CSS_ORIGIN_AUTHOR: u32 = 2;

/// Style sheets in the order they count in, for a screen or paper. Free with `bk_css_cascade_free`.
#[allow(dead_code)]
pub struct BkCssCascade {
    _private: [u8; 0],
}

/// The styles of a document's elements. Free with `bk_css_styles_free`.
#[allow(dead_code)]
pub struct BkCssStyles {
    _private: [u8; 0],
}

/// The screen or paper that `@media` is about. Fill it with `bk_css_media_default` first. `struct_size` is as in `BkHtmlOptions`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkCssMedia {
    /// `sizeof(BkCssMedia)` as the caller's header has it (`bk_css_media_default` sets it).
    pub struct_size: usize,
    /// The width of the window or the page in CSS pixels, of which 96 are an inch on paper (1280).
    pub width: f64,
    /// Its height (720).
    pub height: f64,
    /// How many of the screen's dots there are for a CSS pixel, along one side (1).
    pub scale: f64,
    /// Other features, each a name and a value: `prefers-color-scheme` and `dark`, `hover` and `none`. Those left out are as on a
    /// desktop computer in its light colours, or on paper.
    pub features: *const BkDataAttr,
    /// How many there are (0).
    pub feature_count: usize,
    /// 1 for paper: `print` and not `screen` (0).
    pub print: u32,
    /// 0 (room for later fields).
    pub reserved: u32,
}

/// Finds the style sheets that a page or an `@import` asks for (`bk_css_cascade_add`, `bk_css_cascade_add_page`). It is used only until the call
/// that it is given to returns, on that thread, and no handle is locked while it runs.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkCssFiles {
    /// Handed back to `read`.
    pub user: *mut c_void,
    /// Gets a sheet's address (UTF-8, not ended by a zero), made whole by the address of what asks for it. If there is one, puts its
    /// bytes in `*out_css` and `*out_len` and returns 1: they are copied, and must stay until `read` is called again or the
    /// call it is for returns. Returns 0 if there is none, or a negative number to give up.
    pub read: Option<
        unsafe extern "C" fn(
            user: *mut c_void,
            address: *const c_char,
            address_len: usize,
            out_css: *mut *const u8,
            out_len: *mut usize,
        ) -> i32,
    >,
}

static CASCADES: Mutex<Option<Table<Arc<Cascade>>>> = Mutex::new(None);
static STYLES: Mutex<Option<Table<Styles>>> = Mutex::new(None);

fn media_arg(p: *const BkCssMedia) -> Result<Media, i32> {
    let Some(m) = sized(p, "BkCssMedia")? else { return Ok(Media::default()) };
    for (v, name) in [(m.width, "width"), (m.height, "height"), (m.scale, "scale")] {
        if !(0.0..=1e9).contains(&v) {
            return Err(invalid(format!("BkCssMedia.{name} must be from 0 to 1e9, not {v}")));
        }
    }
    let mut media = match switch(m.print, "BkCssMedia.print")? {
        true => Media::paper(m.width, m.height),
        false => Media::screen(m.width, m.height),
    };
    media.scale = m.scale;
    for f in slice(m.features, m.feature_count, "features")? {
        media.set(text(f.name, f.name_len, "feature")?, text(f.value, f.value_len, "value")?).map_err(bad)?;
    }
    Ok(media)
}

/// Fills `*media` with a desktop computer's screen: 1280 by 720, a dot for each pixel, light colours, a mouse.
#[no_mangle]
pub unsafe extern "C" fn bk_css_media_default(media: *mut BkCssMedia) -> i32 {
    drun(|| {
        let m = Media::default();
        *out(media, "the media")? = BkCssMedia {
            struct_size: std::mem::size_of::<BkCssMedia>(),
            width: m.width,
            height: m.height,
            scale: m.scale,
            features: std::ptr::null(),
            feature_count: 0,
            print: 0,
            reserved: 0,
        };
        Ok(BK_OK)
    })
}

/// 1 if media queries, as they are after `@media` (UTF-8), are true for `media` (null: the default), else 0. One that cannot be read is
/// not true, as in browsers. A feature or value in `media` that there is not gives `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_css_media_matches(media: *const BkCssMedia, query: *const c_char, len: usize) -> i32 {
    drun(|| Ok(yes(media_arg(media)?.matches(text(query, len, "query")?))))
}

/// Makes a cascade for a screen or paper (null: the default). With `browser` 1 it has HTML's own style sheet and minds HTML's old
/// attributes, as browsers do; with 0 it has nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_css_cascade_new(
    media: *const BkCssMedia,
    browser: u32,
    out_cascade: *mut *mut BkCssCascade,
) -> i32 {
    drun(|| {
        let o = out(out_cascade, "the new cascade")?;
        let media = media_arg(media)?;
        let c = if switch(browser, "browser")? { Cascade::new(media) } else { Cascade::bare(media) };
        *o = add(&CASCADES, Arc::new(c)) as *mut BkCssCascade;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_css_cascade_free(cascade: *mut BkCssCascade) -> i32 {
    if cascade.is_null() {
        return BK_OK;
    }
    free_keep(&CASCADES, cascade as usize, "cascade")
}

/// How many cascades are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_css_cascade_live_handles() -> usize {
    table(&CASCADES, |t| t.len())
}

type Files<'a> = dyn FnMut(&str) -> Option<StyleSheet> + 'a;

/// Changes a cascade with `f`, which gets what finds sheets. No lock is held if that is a callback. After a mistake the cascade is as
/// it was.
fn edit(
    c: *mut BkCssCascade,
    files: *const BkCssFiles,
    f: impl FnOnce(&mut Cascade, &mut Files) -> Result<(), i32>,
) -> Result<i32, i32> {
    let h = find(&CASCADES, c as usize, "cascade")?;
    // SAFETY: the caller promises a callback or null.
    let Some(files) = (unsafe { files.as_ref() }) else {
        f(Arc::make_mut(&mut lock(&h)), &mut |_| None)?;
        return Ok(BK_OK);
    };
    let read = files.read.ok_or_else(|| invalid("BkCssFiles.read is null"))?;
    let mut wrong = None;
    let old = lock(&h).clone();
    let mut new = old.as_ref().clone();
    f(&mut new, &mut |address| {
        if wrong.is_some() {
            return None;
        }
        let (mut css, mut len) = (std::ptr::null(), 0);
        // SAFETY: the callback was given for this.
        let done = unsafe { read(files.user, address.as_ptr().cast(), address.len(), &mut css, &mut len) };
        let sheet = match done {
            0 => return None,
            ..=-1 => Err(invalid(format!("the callback for style sheets gave up ({done})"))),
            _ => raw(css.cast(), len, "style sheet")
                .and_then(|b| StyleSheet::read(b, &CssOptions::default()).map_err(decode)),
        };
        sheet.map_err(|e| wrong = Some(e)).ok()
    })?;
    if let Some(e) = wrong {
        return Err(e);
    }
    let mut g = lock(&h);
    if !Arc::ptr_eq(&g, &old) {
        return Err(invalid("the cascade was changed while its callback ran"));
    }
    *g = Arc::new(new);
    Ok(BK_OK)
}

/// Adds a style sheet (its bytes, as for `bk_css_parse`) after those that are there. Bad CSS never fails.
///
/// `origin` is a `BK_CSS_ORIGIN_*`. `media` are media queries as in a `<link>`'s `media` attribute (null: none): if they are not true, the
/// sheet is left out. `address` is the sheet's own (null: none). `files` finds what its `@import`s ask for (null: they are left
/// out); sheets that ask for each other in a circle are left out, and so are those after a thousand.
#[no_mangle]
pub unsafe extern "C" fn bk_css_cascade_add(
    cascade: *mut BkCssCascade,
    css: *const u8,
    css_len: usize,
    origin: u32,
    media: *const c_char,
    media_len: usize,
    address: *const c_char,
    address_len: usize,
    files: *const BkCssFiles,
) -> i32 {
    drun(|| {
        let origin = match origin {
            BK_CSS_ORIGIN_BROWSER => Origin::Browser,
            BK_CSS_ORIGIN_USER => Origin::User,
            BK_CSS_ORIGIN_AUTHOR => Origin::Author,
            _ => return Err(invalid(format!("origin {origin} is no BK_CSS_ORIGIN_*"))),
        };
        let media = text(media, media_len, "media")?;
        let address = text(address, address_len, "address")?;
        let sheet =
            StyleSheet::read(raw(css.cast(), css_len, "style sheet")?, &CssOptions::default()).map_err(decode)?;
        edit(cascade, files, |c, files| {
            c.add_with(sheet, &SheetOptions { origin, media, address }, files);
            Ok(())
        })
    })
}

/// Adds the sheets of an HTML page, in its order: what is in its `<style>`s, and those its `<link rel=stylesheet>`s ask `files` for (null: they
/// are left out). `address` is the page's own (null: none).
#[no_mangle]
pub unsafe extern "C" fn bk_css_cascade_add_page(
    cascade: *mut BkCssCascade,
    doc: *const BkDataDoc,
    address: *const c_char,
    address_len: usize,
    files: *const BkCssFiles,
) -> i32 {
    drun(|| {
        let address = text(address, address_len, "address")?;
        let page = doc_copy(doc)?;
        edit(cascade, files, |c, files| {
            c.add_page(&page, address, files);
            Ok(())
        })
    })
}

/// Works out the styles of all of a document's elements, but those in a `<template>`. They are for the document as it is now, and know nodes by
/// their ids: when it changes, ask again.
#[no_mangle]
pub unsafe extern "C" fn bk_css_cascade_styles(
    cascade: *const BkCssCascade,
    doc: *const BkDataDoc,
    out_styles: *mut *mut BkCssStyles,
) -> i32 {
    drun(|| {
        let o = out(out_styles, "the new styles")?;
        let c = lock(&*find(&CASCADES, cascade as usize, "cascade")?).clone();
        let h = find_doc(doc)?;
        let styles = c.styles(&lock(&h));
        *o = add(&STYLES, styles) as *mut BkCssStyles;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ styles

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_free(styles: *mut BkCssStyles) -> i32 {
    if styles.is_null() {
        return BK_OK;
    }
    free_keep(&STYLES, styles as usize, "styles")
}

/// How many styles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_css_styles_live_handles() -> usize {
    table(&STYLES, |t| t.len())
}

fn with_styles(s: *const BkCssStyles, f: impl FnOnce(&Styles) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let h = find(&STYLES, s as usize, "styles")?;
        let g = lock(&h);
        f(&g)
    })
}

fn style(s: &Styles, node: u32) -> Result<&ComputedStyle, i32> {
    let found = NodeId::from_raw(node).and_then(|id| s.by_id(id));
    found.ok_or_else(|| invalid(format!("node {node} has no style (it is no element, or in a template)")))
}

/// How many elements have a style.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_count(styles: *const BkCssStyles, count: *mut usize) -> i32 {
    with_styles(styles, |s| {
        *out(count, "the count")? = s.len();
        Ok(BK_OK)
    })
}

/// 1 if the node has a style, else 0: it is no element, or in a `<template>`. All other calls give `BK_ERR_INVALID` for such a node.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_has(styles: *const BkCssStyles, node_id: u32) -> i32 {
    with_styles(styles, |s| Ok(yes(NodeId::from_raw(node_id).is_some_and(|id| s.by_id(id).is_some()))))
}

/// A property's value as CSS, computed and written as `getComputedStyle()` does in browsers (up to `cap` bytes, full length to `*len`): 1, or
/// 0 for a property that is not known here and a custom one without a value. Shorthands can be asked for too, but `background`; one
/// that no single value can say is empty.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_get(
    styles: *const BkCssStyles,
    node_id: u32,
    name: *const c_char,
    name_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_styles(styles, |s| {
        let v = style(s, node_id)?.get(text(name, name_len, "property")?);
        text_out(v.as_deref().unwrap_or(""), buf, cap, len)?;
        Ok(yes(v.is_some()))
    })
}

/// A length in pixels: 1 with it in `*px`, or 0 for what is no length, such as `auto`. If there is a percentage in it, it is of `*whole`, and
/// with `whole` null there is no answer then.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_px(
    styles: *const BkCssStyles,
    node_id: u32,
    name: *const c_char,
    name_len: usize,
    whole: *const f64,
    px: *mut f64,
) -> i32 {
    with_styles(styles, |s| {
        let o = out(px, "the length")?;
        // SAFETY: the caller promises a number or null.
        let whole = unsafe { whole.as_ref() }.copied();
        if whole.is_some_and(|w| !w.is_finite()) {
            return Err(invalid("*whole must be a finite number"));
        }
        let v = style(s, node_id)?.px(text(name, name_len, "property")?, whole);
        *o = v.unwrap_or(0.0);
        Ok(yes(v.is_some()))
    })
}

/// A plain number, such as `opacity`, `font-weight`, `flex-grow`, and `line-height` where it is one: 1 with it in `*number`, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_number(
    styles: *const BkCssStyles,
    node_id: u32,
    name: *const c_char,
    name_len: usize,
    number: *mut f64,
) -> i32 {
    with_styles(styles, |s| {
        let o = out(number, "the number")?;
        let v = style(s, node_id)?.number(text(name, name_len, "property")?);
        *o = v.unwrap_or(0.0);
        Ok(yes(v.is_some()))
    })
}

/// A colour in sRGB, with `currentcolor` looked up: 1 with red, green, blue and alpha, 0 to 1, in `rgba` (room for 4), or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_color(
    styles: *const BkCssStyles,
    node_id: u32,
    name: *const c_char,
    name_len: usize,
    rgba: *mut f32,
) -> i32 {
    with_styles(styles, |s| {
        let o = out(rgba as *mut [f32; 4], "the colour")?;
        let v = style(s, node_id)?.color(text(name, name_len, "property")?);
        *o = v.unwrap_or_default();
        Ok(yes(v.is_some()))
    })
}

/// What the style says of text, as CSS that the text engine reads (up to `cap` bytes, full length to `*len`): for
/// `bk_rich_text_new`, `bk_rich_text_push_span` and the like.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_text_style(
    styles: *const BkCssStyles,
    node_id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_styles(styles, |s| text_out(&style(s, node_id)?.text_style().to_css(), buf, cap, len))
}

/// All of an element's values as a new document: an object with the text of each property that is computed (no shorthands), and then of
/// its custom properties.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_values(
    styles: *const BkCssStyles,
    node_id: u32,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    with_styles(styles, |s| {
        let o = out(out_doc, "the new document")?;
        let s = style(s, node_id)?;
        let own = ComputedStyle::properties().map(|p| (p.to_string(), Value::String(s.get(p).unwrap_or_default())));
        let custom = s.custom_properties().map(|(n, v)| (n.to_string(), Value::String(v.to_string())));
        *o = add_doc(Document::from_value(&Value::Object(own.chain(custom).collect())).map_err(bad)?);
        Ok(BK_OK)
    })
}

/// The declarations that set a property of an element, or one of a shorthand's, as a new document: an array from the strongest to the weakest,
/// so the first is the one that counts, unless its value is `revert` or `revert-layer`. HTML's old attributes are not among them.
///
/// Each is an object: `name` (as it was written: `margin` also where `margin-top` was asked for), `value`, `important`, `selector` (its rule's; null
/// for the `style` attribute), `specificity` (an array of 3: ids, classes, types), `origin` (a `BK_CSS_ORIGIN_*`), `layer`
/// (`base.buttons`; null for none), `sheet` (its number, from 0, in the order in which they were read; null for the `style` attribute and
/// the browser's own), and `line`, `column` and `offset` in its sheet or attribute.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_declarations(
    styles: *const BkCssStyles,
    node_id: u32,
    name: *const c_char,
    name_len: usize,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    with_styles(styles, |s| {
        let o = out(out_doc, "the new document")?;
        style(s, node_id)?;
        let Some(id) = NodeId::from_raw(node_id) else { return Ok(BK_OK) };
        let maybe = |t: Option<String>| t.map_or(Value::Null, Value::String);
        let int = |n: u64| Value::Int(n as i64);
        let all = s.declarations_by_id(id, text(name, name_len, "property")?).into_iter().map(|d| {
            let Pos { line, column, offset } = d.pos;
            let counts = [d.specificity.ids, d.specificity.classes, d.specificity.types];
            let all = [
                ("name", Value::String(d.name)),
                ("value", Value::String(d.value)),
                ("important", Value::Bool(d.important)),
                ("selector", maybe(d.selector)),
                ("specificity", Value::Array(counts.map(|n| int(n.into())).to_vec())),
                ("origin", int(d.origin as u64)),
                ("layer", maybe(d.layer)),
                ("sheet", d.sheet.map_or(Value::Null, |n| int(n as u64))),
                ("line", int(line.into())),
                ("column", int(column.into())),
                ("offset", int(offset)),
            ];
            Value::Object(all.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
        });
        *o = add_doc(Document::from_value(&Value::Array(all.collect())).map_err(bad)?);
        Ok(BK_OK)
    })
}

/// The text of an element and all in it (node 0: of the whole document), with its styles, as new rich text for the text engine. `doc` is the document
/// that the styles are of. What is not shown is left out, blocks start lines of their own, and each `<a href>` is a span with a tag.
///
/// `out_links` (null: not wanted) gets a new document, an array with an object for each link: its `href`, and the `node` of its
/// `<a>`. A span's tag is its link's place there, counted from 1.
#[no_mangle]
pub unsafe extern "C" fn bk_css_styles_rich_text(
    styles: *const BkCssStyles,
    doc: *const BkDataDoc,
    node_id: u32,
    out_rich: *mut *mut BkRichText,
    out_links: *mut *mut BkDataDoc,
) -> i32 {
    with_styles(styles, |s| {
        let o = out(out_rich, "the new rich text")?;
        let page = {
            let h = find_doc(doc)?;
            let d = lock(&h);
            s.rich_text(node(&d, if node_id == 0 { d.root().get() } else { node_id })?)
        };
        // SAFETY: the caller promises a place for a handle, or null.
        if let Some(links) = unsafe { out_links.as_mut() } {
            let of = |l: crate::web::css::TextLink| {
                let node = Value::Int(l.node.get().into());
                Value::Object(vec![("href".into(), Value::String(l.href)), ("node".into(), node)])
            };
            let all = Value::Array(page.links.into_iter().map(of).collect());
            *links = add_doc(Document::from_value(&all).map_err(bad)?);
        }
        *o = new_rich(page.text);
        Ok(BK_OK)
    })
}
