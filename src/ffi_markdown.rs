//! The C API for Markdown (`bk_markdown_*`) and formulas (`bk_formula_*`).
#![allow(clippy::missing_safety_doc)]

use crate::data::DataError;
use crate::ffi_collide::{invalid, lock, out};
use crate::ffi_data::*;
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_html_make::text_out;
use crate::ffi_imaging::free_keep;
use crate::ffi_template::{sanitizer_copy, BkSanitizer};
use crate::ffi_tiles::text;
use crate::web::formula::mathml;
use crate::web::markdown::Markdown;
use crate::BK_OK;
use std::os::raw::{c_char, c_void};
use std::sync::{Arc, Mutex};

/// `bk_markdown_new`: tables, rows with `|` between the cells.
pub const BK_MARKDOWN_TABLES: u32 = 1;
/// `bk_markdown_new`: `~~this~~` as text that is struck out.
pub const BK_MARKDOWN_STRIKETHROUGH: u32 = 2;
/// `bk_markdown_new`: `- [ ]` and `- [x]` as items with a box.
pub const BK_MARKDOWN_TASK_LISTS: u32 = 4;
/// `bk_markdown_new`: links of `https://a.org`, `www.a.org` and `me@a.org` where they are in the text.
pub const BK_MARKDOWN_BARE_LINKS: u32 = 8;
/// `bk_markdown_new`: headings get an `id` made from their words, as GitHub names them.
pub const BK_MARKDOWN_HEADING_IDS: u32 = 16;
/// `bk_markdown_new`: formulas in TeX's notation as MathML: `$x^2$` in running text, `$$x^2$$` on a line of its own (see
/// `bk_formula_to_mathml`).
pub const BK_MARKDOWN_FORMULAS: u32 = 32;
/// `bk_markdown_new`: CommonMark and nothing else.
pub const BK_MARKDOWN_COMMONMARK: u32 = 0;
/// `bk_markdown_new`: CommonMark with GitHub's additions, all of the above but the headings' ids and formulas.
pub const BK_MARKDOWN_DEFAULT: u32 = 15;

/// Makes HTML from Markdown. Free with `bk_markdown_free`.
#[allow(dead_code)]
pub struct BkMarkdown {
    _private: [u8; 0],
}

/// Makes the element for a block of code (`bk_markdown_set_code_blocks`).
///
/// The callbacks here and in `bk_site_set_layout` run on the thread of the call that needs them, and while they run, no handle is locked: they
/// may use the whole library. What they change in the handle that they belong to counts from the next call on.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkMarkdownCode {
    /// Handed back to every callback.
    pub user: *mut c_void,
    /// Gets what is written behind the fence (`rust` and what follows it; empty if there is nothing) and the code, both UTF-8 and not ended
    /// by a zero. To take the block, make a document with what is to be there, put it in `*out_doc` and return 1: the library frees
    /// it. Return 0 for the usual `<pre>`, or a negative number to give up.
    pub make: Option<
        unsafe extern "C" fn(
            user: *mut c_void,
            info: *const c_char,
            info_len: usize,
            code: *const c_char,
            code_len: usize,
            out_doc: *mut *mut BkDataDoc,
        ) -> i32,
    >,
    /// Called once when the callback is not needed any more (may be null).
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

/// What belongs to a callback, released with its last use.
pub(crate) struct User(pub *mut c_void, pub Option<unsafe extern "C" fn(user: *mut c_void)>);

// SAFETY: whoever sets a callback promises that it and its `user` can be used on every thread that uses its handle.
unsafe impl Send for User {}
unsafe impl Sync for User {}

impl Drop for User {
    fn drop(&mut self) {
        if let Some(release) = self.1 {
            // SAFETY: given for this, and called once.
            unsafe { release(self.0) };
        }
    }
}

/// What a callback that returned `code` gave: the document it made, which is taken over, or none.
pub(crate) fn given(code: i32, doc: *mut BkDataDoc, what: &str) -> Result<Option<crate::data::Document>, DataError> {
    let d = (!doc.is_null()).then(|| {
        let d = crate::ffi_html_make::doc_copy(doc);
        // SAFETY: the callback handed it over; a wrong handle is only an error.
        unsafe { bk_data_doc_free(doc) };
        d
    });
    match (code, d) {
        (..=-1, _) => Err(DataError::plain(format!("the callback for {what} gave up ({code})"))),
        (0, _) => Ok(None),
        (_, Some(Ok(d))) => Ok(Some(d)),
        _ => Err(DataError::plain(format!("the callback for {what} gave no document"))),
    }
}

// (an `Arc`, so that no lock is held while a callback runs)
static MARKDOWNS: Mutex<Option<Table<Arc<Markdown>>>> = Mutex::new(None);

pub(crate) fn markdown_arc(m: *const BkMarkdown) -> Result<Arc<Markdown>, i32> {
    let h = find(&MARKDOWNS, m as usize, "Markdown")?;
    let g = lock(&h).clone();
    Ok(g)
}

fn edit(m: *mut BkMarkdown, f: impl FnOnce(&mut Markdown) -> Result<(), i32>) -> i32 {
    drun(|| {
        let h = find(&MARKDOWNS, m as usize, "Markdown")?;
        let mut g = lock(&h);
        let mut new = g.as_ref().clone();
        f(&mut new)?;
        // (the old one's callback is released once the lock is)
        let old = std::mem::replace(&mut *g, Arc::new(new));
        drop(g);
        drop(old);
        Ok(BK_OK)
    })
}

/// Makes a reader of Markdown with `BK_MARKDOWN_*` flags.
#[no_mangle]
pub unsafe extern "C" fn bk_markdown_new(flags: u32, out_markdown: *mut *mut BkMarkdown) -> i32 {
    drun(|| {
        let o = out(out_markdown, "the new Markdown")?;
        if flags > 63 {
            return Err(invalid(format!("flags {flags:#x} has bits that are no BK_MARKDOWN_*")));
        }
        let mut m = Markdown::new();
        m.set_flags(flags);
        *o = add(&MARKDOWNS, Arc::new(m)) as *mut BkMarkdown;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_markdown_free(markdown: *mut BkMarkdown) -> i32 {
    if markdown.is_null() {
        return BK_OK;
    }
    free_keep(&MARKDOWNS, markdown as usize, "Markdown")
}

/// How many readers of Markdown are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_markdown_live_handles() -> usize {
    table(&MARKDOWNS, |t| t.len())
}

/// Lets a callback make the elements for blocks of code, to colour them (null: the usual `<pre>` again). It is copied. If this call fails, the
/// callback is not taken and never released.
#[no_mangle]
pub unsafe extern "C" fn bk_markdown_set_code_blocks(markdown: *mut BkMarkdown, code: *const BkMarkdownCode) -> i32 {
    edit(markdown, |m| {
        // SAFETY: the caller promises a callback or null.
        let Some(c) = (unsafe { code.as_ref() }) else {
            m.set_code_blocks(None);
            return Ok(());
        };
        let make = c.make.ok_or_else(|| invalid("BkMarkdownCode.make is null"))?;
        let user = User(c.user, c.release);
        m.set_code_blocks(Some(Arc::new(move |info: &str, code: &str| {
            let user = &user;
            let mut doc = std::ptr::null_mut();
            // SAFETY: the callback was given for this.
            let done =
                unsafe { make(user.0, info.as_ptr().cast(), info.len(), code.as_ptr().cast(), code.len(), &mut doc) };
            let doc = given(done, doc, "blocks of code")?;
            doc.map(|d| crate::web::html::el("div").child(d).to_document()).transpose()?.map_or(Ok(None), |d| {
                let inner = d.node(d.root()).and_then(|r| r.at(0)).map(|n| n.id());
                inner.map(|id| d.inner_html(id)).transpose()
            })
        })));
        Ok(())
    })
}

/// Cleans all that comes out with a copy of the sanitizer (null: with none), for texts from people you do not trust.
#[no_mangle]
pub unsafe extern "C" fn bk_markdown_set_sanitizer(markdown: *mut BkMarkdown, sanitizer: *const BkSanitizer) -> i32 {
    edit(markdown, |m| {
        m.set_sanitizer(if sanitizer.is_null() { None } else { Some(sanitizer_copy(sanitizer)?) });
        Ok(())
    })
}

/// Sets the limits, those in `data` (null: the usual ones).
#[no_mangle]
pub unsafe extern "C" fn bk_markdown_set_limits(markdown: *mut BkMarkdown, data: *const BkDataOptions) -> i32 {
    edit(markdown, |m| {
        m.set_limits(options(data)?.0.limits);
        Ok(())
    })
}

/// Writes the HTML for a text (UTF-8), as goes into a `<div>` or the like (up to `cap` bytes, full length to `*html_len`). Every text is
/// Markdown; only the limits and a callback can fail.
#[no_mangle]
pub unsafe extern "C" fn bk_markdown_to_html(
    markdown: *const BkMarkdown,
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    html_len: *mut usize,
) -> i32 {
    drun(|| {
        out(html_len, "the length")?;
        let html = markdown_arc(markdown)?.to_html(text(s, len, "text")?).map_err(decode)?;
        text_out(&html, buf, cap, html_len)
    })
}

/// The same as a new document, whose root is an array of what is in the text.
#[no_mangle]
pub unsafe extern "C" fn bk_markdown_to_document(
    markdown: *const BkMarkdown,
    s: *const c_char,
    len: usize,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        *o = add_doc(markdown_arc(markdown)?.to_document(text(s, len, "text")?).map_err(decode)?);
        Ok(BK_OK)
    })
}

/// Writes the MathML for a formula in TeX's notation (UTF-8, without `$` around it): a `<math>` element, as goes into a page (up to `cap`
/// bytes, full length to `*html_len`). `display` 1 is for one on a line of its own, with big sums, 0 for running text. If the
/// formula cannot be read, `bk_data_error_position` has the place. docs/web.md lists what can be written.
#[no_mangle]
pub unsafe extern "C" fn bk_formula_to_mathml(
    s: *const c_char,
    len: usize,
    display: i32,
    buf: *mut u8,
    cap: usize,
    html_len: *mut usize,
) -> i32 {
    drun(|| {
        out(html_len, "the length")?;
        let html = mathml(text(s, len, "formula")?, display != 0).map_err(decode)?;
        text_out(&html, buf, cap, html_len)
    })
}
