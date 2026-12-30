//! The C API for templates (`bk_templates_*`) and the sanitizer (`bk_sanitizer_*`).
#![allow(clippy::missing_safety_doc)]

use crate::data::{Document, Value};
use crate::ffi_collide::{lock, out, yes};
use crate::ffi_data::*;
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_html_make::{doc_copy, made, maybe, text_out};
use crate::ffi_imaging::free_keep;
use crate::ffi_tiles::text;
use crate::web::sanitize::{RemovedKind, Sanitizer};
use crate::web::template::Templates;
use crate::BK_OK;
use std::os::raw::c_char;
use std::sync::Mutex;

/// `bk_sanitizer_set_flags`: keep addresses that go by the page they are on, such as `/a` and `#top` (the one that is on at first).
pub const BK_SANITIZE_RELATIVE: u32 = 1;
/// `bk_sanitizer_set_flags`: keep comments.
pub const BK_SANITIZE_COMMENTS: u32 = 2;
/// `bk_sanitizer_set_flags`: keep `data-` attributes. Some script libraries run what is in theirs.
pub const BK_SANITIZE_DATA_ATTRIBUTES: u32 = 4;
/// `bk_sanitizer_set_flags`: keep what is in elements that are not on the list, such as the text of a `<font>`.
pub const BK_SANITIZE_KEEP_TEXT: u32 = 8;

/// Templates that use each other, by name. Free with `bk_templates_free`.
#[allow(dead_code)]
pub struct BkTemplates {
    _private: [u8; 0],
}

/// Cleans HTML from people you do not trust: it has a list of what is kept. Free with `bk_sanitizer_free`.
#[allow(dead_code)]
pub struct BkSanitizer {
    _private: [u8; 0],
}

static TEMPLATES: Mutex<Option<Table<Templates>>> = Mutex::new(None);
static SANITIZERS: Mutex<Option<Table<Sanitizer>>> = Mutex::new(None);

fn with_templates(t: *const BkTemplates, f: impl FnOnce(&mut Templates) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let h = find(&TEMPLATES, t as usize, "templates")?;
        let mut g = lock(&h);
        f(&mut g)
    })
}

/// A copy, for what keeps them.
pub(crate) fn templates_copy(t: *const BkTemplates) -> Result<Templates, i32> {
    let h = find(&TEMPLATES, t as usize, "templates")?;
    let g = lock(&h).clone();
    Ok(g)
}

pub(crate) fn sanitizer_copy(s: *const BkSanitizer) -> Result<Sanitizer, i32> {
    let h = find(&SANITIZERS, s as usize, "sanitizer")?;
    let g = lock(&h).clone();
    Ok(g)
}

/// Names with spaces between them.
fn words(s: *const c_char, len: usize, what: &str) -> Result<Vec<String>, i32> {
    Ok(maybe(s, len, what)?.unwrap_or("").split_ascii_whitespace().map(String::from).collect())
}

// ------------------------------------------------------------------ templates

/// Makes a set with no templates.
#[no_mangle]
pub unsafe extern "C" fn bk_templates_new(out_templates: *mut *mut BkTemplates) -> i32 {
    drun(|| {
        let o = out(out_templates, "the new templates")?;
        *o = add(&TEMPLATES, Templates::new()) as *mut BkTemplates;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_templates_free(templates: *mut BkTemplates) -> i32 {
    if templates.is_null() {
        return BK_OK;
    }
    free_keep(&TEMPLATES, templates as usize, "templates")
}

/// How many sets of templates are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_templates_live_handles() -> usize {
    table(&TEMPLATES, |t| t.len())
}

/// Sets how templates are filled in. `schemes` are the ones that an address from a value may have, with spaces between them (null: `http
/// https mailto`); `comments` 1 keeps the templates' comments; the limits in `data` (may be null) are for the page that is made.
#[no_mangle]
pub unsafe extern "C" fn bk_templates_set_options(
    templates: *mut BkTemplates,
    schemes: *const c_char,
    schemes_len: usize,
    comments: u32,
    data: *const BkDataOptions,
) -> i32 {
    with_templates(templates, |t| {
        let mut o = crate::web::template::TemplateOptions::default();
        if maybe(schemes, schemes_len, "schemes")?.is_some() {
            o.schemes = words(schemes, schemes_len, "schemes")?;
        }
        o.comments = crate::ffi_html::switch(comments, "comments")?;
        o.limits = options(data)?.0.limits;
        t.options = o;
        Ok(BK_OK)
    })
}

/// Reads a template (UTF-8) and adds it, or puts it in the place of the one with its name. It is a whole page if it starts with `<!DOCTYPE
/// html>` or `<html`, else a part of one; for a part that goes into an element such as a `tbody` or `svg svg`, that is the `context` (null:
/// any). Another template uses it as `<bk-name>`. What is wrong gives `BK_ERR_DECODE`, with its place in `bk_data_error_position`.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_templates_add(
    templates: *mut BkTemplates,
    name: *const c_char,
    name_len: usize,
    s: *const c_char,
    len: usize,
    context: *const c_char,
    context_len: usize,
) -> i32 {
    with_templates(templates, |t| {
        let (name, s) = (text(name, name_len, "name")?, text(s, len, "template")?);
        match maybe(context, context_len, "context")? {
            Some(c) => t.add_in(name, s, c),
            None => t.add(name, s),
        }
        .map_err(decode)?;
        Ok(BK_OK)
    })
}

/// Adds every `.html` file in a folder (`path_len` bytes of path, the system's), not in those inside it, under its name without the ending.
/// If one cannot be read, none is added.
#[no_mangle]
pub unsafe extern "C" fn bk_templates_load(templates: *mut BkTemplates, path: *const c_char, path_len: usize) -> i32 {
    with_templates(templates, |t| {
        t.load(path_in(path, path_len)?).map_err(|e| match e.kind {
            crate::data::ErrorKind::Io => made(e),
            _ => decode(e),
        })?;
        Ok(BK_OK)
    })
}

/// Writes the templates' names, in order and with a line end after each (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_templates_names(
    templates: *const BkTemplates,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_templates(templates, |t| text_out(&t.names().flat_map(|n| [n, "\n"]).collect::<String>(), buf, cap, len))
}

/// Checks that all the components that the templates use are there, with the slots that something is put in: `BK_ERR_INVALID` if not.
#[no_mangle]
pub unsafe extern "C" fn bk_templates_check(templates: *const BkTemplates) -> i32 {
    with_templates(templates, |t| t.check().map(|()| BK_OK).map_err(bad))
}

/// Fills in the template with that name from a document's data. The new document's root is an array of what is in the page. A name that the
/// data does not have, or a value that cannot be where it is put, is `BK_ERR_INVALID`, with its place in the template in
/// `bk_data_error_position`.
#[no_mangle]
pub unsafe extern "C" fn bk_templates_render(
    templates: *const BkTemplates,
    name: *const c_char,
    name_len: usize,
    data: *const BkDataDoc,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let (t, d) = (templates_copy(templates)?, doc_copy(data)?);
        *o = add_doc(t.render(text(name, name_len, "name")?, &d).map_err(bad)?);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ the sanitizer

/// Makes a sanitizer with the HTML Standard's list, which has no pictures, forms or styles, or with `empty` 1 one with nothing on its list. It
/// never keeps scripts, frames, `on...` attributes or `javascript:`.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_new(empty: u32, out_sanitizer: *mut *mut BkSanitizer) -> i32 {
    drun(|| {
        let o = out(out_sanitizer, "the new sanitizer")?;
        let s = if crate::ffi_html::switch(empty, "empty")? { Sanitizer::nothing() } else { Sanitizer::new() };
        *o = add(&SANITIZERS, s) as *mut BkSanitizer;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_free(sanitizer: *mut BkSanitizer) -> i32 {
    if sanitizer.is_null() {
        return BK_OK;
    }
    free_keep(&SANITIZERS, sanitizer as usize, "sanitizer")
}

/// How many sanitizers are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_sanitizer_live_handles() -> usize {
    table(&SANITIZERS, |t| t.len())
}

/// Changes a sanitizer, unless it is asked for what none does.
fn edit(s: *mut BkSanitizer, f: impl FnOnce(Sanitizer) -> Result<Sanitizer, i32>) -> i32 {
    drun(|| {
        let h = find(&SANITIZERS, s as usize, "sanitizer")?;
        let mut g = lock(&h);
        let new = f(g.clone())?;
        new.check().map_err(bad)?;
        *g = new;
        Ok(BK_OK)
    })
}

fn refs(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

/// Keeps elements with that name (`img`, `svg image`), and these attributes on them, with spaces between them (null: none). If it keeps
/// them already, the attributes are added. Asking for what is never kept is `BK_ERR_INVALID`, here and in the calls below, and
/// changes nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_allow_element(
    sanitizer: *mut BkSanitizer,
    name: *const c_char,
    name_len: usize,
    attributes: *const c_char,
    attributes_len: usize,
) -> i32 {
    edit(sanitizer, |s| {
        let attributes = words(attributes, attributes_len, "attributes")?;
        Ok(s.allow_element(text(name, name_len, "name")?, &refs(&attributes)))
    })
}

/// Takes out elements with that name: with all that is in them, or with `keep_inside` 1 the element alone.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_remove_element(
    sanitizer: *mut BkSanitizer,
    name: *const c_char,
    name_len: usize,
    keep_inside: u32,
) -> i32 {
    edit(sanitizer, |s| {
        let name = text(name, name_len, "name")?;
        Ok(match crate::ffi_html::switch(keep_inside, "keep_inside")? {
            true => s.unwrap_element(name),
            false => s.remove_element(name),
        })
    })
}

/// Keeps these attributes, with spaces between them, on every element. With `id` and `name`, a text can take the names that a page's scripts
/// look for.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_allow_attributes(
    sanitizer: *mut BkSanitizer,
    names: *const c_char,
    len: usize,
) -> i32 {
    edit(sanitizer, |s| Ok(s.allow_attributes(&refs(&words(names, len, "names")?))))
}

/// Takes these attributes, with spaces between them, out everywhere.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_remove_attributes(
    sanitizer: *mut BkSanitizer,
    names: *const c_char,
    len: usize,
) -> i32 {
    edit(sanitizer, |s| Ok(s.remove_attributes(&refs(&words(names, len, "names")?))))
}

/// Keeps these CSS properties, with spaces between them, in `style` attributes, with values that are plain: words, numbers, colours, sums.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_allow_styles(
    sanitizer: *mut BkSanitizer,
    properties: *const c_char,
    len: usize,
) -> i32 {
    edit(sanitizer, |s| Ok(s.allow_styles(&refs(&words(properties, len, "properties")?))))
}

/// Keeps addresses with this scheme, such as `tel` (at first `http`, `https` and `mailto`).
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_allow_scheme(
    sanitizer: *mut BkSanitizer,
    scheme: *const c_char,
    len: usize,
) -> i32 {
    edit(sanitizer, |s| Ok(s.allow_scheme(text(scheme, len, "scheme")?)))
}

/// Takes out addresses with this scheme.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_remove_scheme(
    sanitizer: *mut BkSanitizer,
    scheme: *const c_char,
    len: usize,
) -> i32 {
    edit(sanitizer, |s| Ok(s.remove_scheme(text(scheme, len, "scheme")?)))
}

/// Gives each link this `rel`, in the place of its own: `nofollow ugc` tells search engines that the link is not yours.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_link_rel(sanitizer: *mut BkSanitizer, rel: *const c_char, len: usize) -> i32 {
    edit(sanitizer, |s| Ok(s.link_rel(text(rel, len, "rel")?)))
}

/// Says what else is kept: `BK_SANITIZE_*` flags, in the place of those that were set.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_set_flags(sanitizer: *mut BkSanitizer, flags: u32) -> i32 {
    edit(sanitizer, |s| {
        if flags > 15 {
            return Err(crate::ffi_collide::invalid(format!("flags {flags:#x} has bits that are no BK_SANITIZE_*")));
        }
        let on = |f| flags & f != 0;
        let s = s.relative_addresses(on(BK_SANITIZE_RELATIVE)).comments(on(BK_SANITIZE_COMMENTS));
        Ok(s.data_attributes(on(BK_SANITIZE_DATA_ATTRIBUTES)).keep_text(on(BK_SANITIZE_KEEP_TEXT)))
    })
}

/// Sets the limits for reading, those in `data` (null: the usual ones).
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_set_limits(sanitizer: *mut BkSanitizer, data: *const BkDataOptions) -> i32 {
    edit(sanitizer, |s| Ok(s.limits(options(data)?.0.limits)))
}

/// 1 if elements with that name are kept, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_allows(sanitizer: *const BkSanitizer, name: *const c_char, len: usize) -> i32 {
    drun(|| Ok(yes(sanitizer_copy(sanitizer)?.allows(text(name, len, "name")?))))
}

/// Cleans HTML (UTF-8) that goes into a `context` element, such as `tbody` or `svg svg` (null: a `div` or the like): up to `cap` bytes to
/// `buf`, full length to `*clean_len`. Any text can be cleaned; only the limits are errors.
///
/// `out_report` may be null. Otherwise it gets a new document: an array of the first 1,000 things that were taken out, objects with `kind`
/// (`element` with all that was in it, `tags` without it, `attribute`, `value` for one that is on the list, or `comment`),
/// `element`, `name` (the attribute's, or empty), `line`, `column` and `offset`.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_clean(
    sanitizer: *const BkSanitizer,
    html: *const c_char,
    len: usize,
    context: *const c_char,
    context_len: usize,
    buf: *mut u8,
    cap: usize,
    clean_len: *mut usize,
    out_report: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        out(clean_len, "the length")?;
        let s = sanitizer_copy(sanitizer)?;
        let context = maybe(context, context_len, "context")?.unwrap_or("div");
        let html = text(html, len, "HTML")?;
        if out_report.is_null() {
            return text_out(&s.clean_in(html, context).map_err(decode)?, buf, cap, clean_len);
        }
        let cleaned = s.clean_report(html, context).map_err(decode)?;
        let list = cleaned.removed.iter().map(|r| {
            let kind = match r.kind {
                RemovedKind::Element => "element",
                RemovedKind::Tags => "tags",
                RemovedKind::Attribute => "attribute",
                RemovedKind::Value => "value",
                RemovedKind::Comment => "comment",
            };
            let text = |t: &str| Value::String(t.to_string());
            Value::Object(vec![
                ("kind".into(), text(kind)),
                ("element".into(), text(&r.element)),
                ("name".into(), text(&r.attribute)),
                ("line".into(), Value::Int(r.pos.line.into())),
                ("column".into(), Value::Int(r.pos.column.into())),
                ("offset".into(), Value::Int(r.pos.offset as i64)),
            ])
        });
        *out(out_report, "the new document")? =
            add_doc(Document::from_value(&Value::Array(list.collect())).map_err(bad)?);
        text_out(&cleaned.html, buf, cap, clean_len)
    })
}

/// Cleans what is in an element of a page, such as its `<body>`. The element itself stays as it is.
#[no_mangle]
pub unsafe extern "C" fn bk_sanitizer_clean_node(sanitizer: *const BkSanitizer, doc: *mut BkDataDoc, elem: u32) -> i32 {
    drun(|| {
        let s = sanitizer_copy(sanitizer)?;
        let h = find_doc(doc)?;
        let mut d = lock(&h);
        let id = node(&d, elem)?.id();
        s.clean_node(&mut d, id).map_err(bad)?;
        Ok(BK_OK)
    })
}
