//! The C API for building sites (`bk_site_*`).
#![allow(clippy::missing_safety_doc)]

use crate::data::{DataError, Document, Value};
use crate::ffi_collide::{invalid, lock, out, yes};
use crate::ffi_data::*;
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_html::{sized, switch};
use crate::ffi_html_make::{doc_copy, made, maybe, text_out};
use crate::ffi_imaging::free_keep;
use crate::ffi_markdown::{given, User};
use crate::ffi_pictures::{web_files, BkWebFiles};
use crate::ffi_template::{templates_copy, BkTemplates};
use crate::ffi_tiles::text;
use crate::web::site::{ProblemKind, Report, Site, SitePage};
use crate::BK_OK;
use std::os::raw::{c_char, c_void};
use std::sync::{Arc, Mutex};

/// The values of `BkSitePage`'s `in_menu`, `in_sitemap` and `in_search` beside 0 (no) and 1 (yes): yes, but not for `404.html`.
pub const BK_SITE_USUAL: u32 = 2;

/// A site to be built. Free with `bk_site_free`.
#[allow(dead_code)]
pub struct BkSite {
    _private: [u8; 0],
}

/// What a page has beside its address, title and text. Fill it with `bk_site_page_default` first, `struct_size` included. Texts are
/// UTF-8 with their lengths; null is for "not given".
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkSitePage {
    /// `sizeof(BkSitePage)` as the caller's header has it (`bk_site_page_default` sets it).
    pub struct_size: usize,
    /// Its name in menus, if that is not its title.
    pub menu_title: *const c_char,
    /// The length of `menu_title` in bytes.
    pub menu_title_len: usize,
    /// What it is about, which search engines show (not given: the start of its first paragraph).
    pub description: *const c_char,
    /// The length of `description` in bytes.
    pub description_len: usize,
    /// The file it was written in, such as `docs/clay.md`, by which links in other files name it. Links in the page's own text then start
    /// from that file.
    pub source: *const c_char,
    /// The length of `source` in bytes.
    pub source_len: usize,
    /// The address of the page that it is under in the menu (not given: the one whose address its own starts with).
    pub under: *const c_char,
    /// The length of `under` in bytes.
    pub under_len: usize,
    /// The day of its last change, `2026-12-30`, for the sitemap.
    pub changed: *const c_char,
    /// The length of `changed` in bytes.
    pub changed_len: usize,
    /// Anything its layout needs to know, which is copied (may be null).
    pub data: *const BkDataDoc,
    /// 1: it is under no page in the menu (`under` is not looked at).
    pub under_none: u32,
    /// Whether it is in the menu, and so has pages before and after it: 0, 1 or `BK_SITE_USUAL`, the default.
    pub in_menu: u32,
    /// Whether the sitemap has it (as `in_menu`).
    pub in_sitemap: u32,
    /// Whether the search index has it (as `in_menu`).
    pub in_search: u32,
    /// 1: it is the first page of a part, such as a book: it has no page before it, and the last one under it has none after it.
    pub starts_part: u32,
}

/// Makes the pages of a site (`bk_site_set_layout`). What holds for `BkMarkdownCode`'s callbacks holds for these.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkSiteLayout {
    /// Handed back to every callback.
    pub user: *mut c_void,
    /// Makes a page from `view`, which the library frees after the call. It has what the templates of a site get:
    ///
    /// | Name | What it is |
    /// |---|---|
    /// | `site` | `name`, `url`, `lang` |
    /// | `page` | `title`, `description`, `address`, `url`, `data` |
    /// | `body` | what is in the page, as HTML (`bk_html_add_trusted`) |
    /// | `menu`, `trail` | lists of `title`, `link`, `here`, `inside` |
    /// | `previous`, `next` | `title` and `link`, or null |
    /// | `headings` | a list of `id`, `level`, `text`, `link` |
    ///
    /// Put a new document with the page (`bk_html_page`) in `*out_page` and return 1: the library frees it. Return 0 for the plain layout,
    /// or a negative number to give up.
    pub make:
        Option<unsafe extern "C" fn(user: *mut c_void, view: *const BkDataDoc, out_page: *mut *mut BkDataDoc) -> i32>,
    /// Called once when the callback is not needed any more (may be null).
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

/// Says where links lead that name a file no page was made from (`bk_site_set_elsewhere`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkSiteElsewhere {
    /// Handed back to every callback.
    pub user: *mut c_void,
    /// Gets the file, from the folder that all sources are in, and what is after the `#` (both UTF-8, not ended by a zero). Write up to
    /// `cap` bytes of the link to `buf` and its full length to `*len`, and return 1; if it did not fit, the call comes again with
    /// more room. Return 0 if it leads nowhere, or a negative number to give up.
    pub find: Option<
        unsafe extern "C" fn(
            user: *mut c_void,
            file: *const c_char,
            file_len: usize,
            place: *const c_char,
            place_len: usize,
            buf: *mut c_char,
            cap: usize,
            len: *mut usize,
        ) -> i32,
    >,
    /// Called once when the callback is not needed any more (may be null).
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

// (an `Arc`, so that no lock is held while a callback runs)
static SITES: Mutex<Option<Table<Arc<Site>>>> = Mutex::new(None);

fn site_arc(s: *const BkSite) -> Result<Arc<Site>, i32> {
    let h = find(&SITES, s as usize, "site")?;
    let g = lock(&h).clone();
    Ok(g)
}

fn edit(s: *mut BkSite, f: impl FnOnce(&mut Site) -> Result<(), i32>) -> i32 {
    drun(|| {
        let h = find(&SITES, s as usize, "site")?;
        let mut g = lock(&h);
        f(Arc::make_mut(&mut g))?;
        Ok(BK_OK)
    })
}

/// Changes a callback, and lets the old one go only when the site is not locked any more: its `release` may use the site.
fn swap(s: *mut BkSite, f: impl FnOnce(&mut Site) -> Result<(), i32>) -> i32 {
    drun(|| {
        let h = find(&SITES, s as usize, "site")?;
        let mut g = lock(&h);
        let mut new = g.as_ref().clone();
        f(&mut new)?;
        let old = std::mem::replace(&mut *g, Arc::new(new));
        drop(g);
        drop(old);
        Ok(BK_OK)
    })
}

/// Makes a site with no pages. The address is where it will be: `https://example.com/` or, in a folder of one, `https://example.com/kiln/`.
#[no_mangle]
pub unsafe extern "C" fn bk_site_new(
    address: *const c_char,
    address_len: usize,
    name: *const c_char,
    name_len: usize,
    out_site: *mut *mut BkSite,
) -> i32 {
    drun(|| {
        let o = out(out_site, "the new site")?;
        let site = Site::new(text(address, address_len, "address")?, text(name, name_len, "name")?).map_err(bad)?;
        *o = add(&SITES, Arc::new(site)) as *mut BkSite;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_site_free(site: *mut BkSite) -> i32 {
    if site.is_null() {
        return BK_OK;
    }
    free_keep(&SITES, site as usize, "site")
}

/// How many sites are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_site_live_handles() -> usize {
    table(&SITES, |t| t.len())
}

/// The defaults of a page.
#[no_mangle]
pub unsafe extern "C" fn bk_site_page_default(page: *mut BkSitePage) -> i32 {
    drun(|| {
        let none = std::ptr::null();
        *out(page, "the page")? = BkSitePage {
            struct_size: std::mem::size_of::<BkSitePage>(),
            menu_title: none,
            menu_title_len: 0,
            description: none,
            description_len: 0,
            source: none,
            source_len: 0,
            under: none,
            under_len: 0,
            changed: none,
            changed_len: 0,
            data: std::ptr::null(),
            under_none: 0,
            in_menu: BK_SITE_USUAL,
            in_sitemap: BK_SITE_USUAL,
            in_search: BK_SITE_USUAL,
            starts_part: 0,
        };
        Ok(BK_OK)
    })
}

/// Adds a page at an address of the site: empty for the first, `guides/audio/`, `404.html`. What is in it is a copy of `content`, such as
/// `bk_markdown_to_document` makes. The title is plain text; null: the text of the first `<h1>` in it. `page` has the rest (null:
/// the defaults).
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_site_add_page(
    site: *mut BkSite,
    address: *const c_char,
    address_len: usize,
    title: *const c_char,
    title_len: usize,
    content: *const BkDataDoc,
    page: *const BkSitePage,
) -> i32 {
    drun(|| {
        let address = maybe(address, address_len, "address")?.unwrap_or("");
        let content = doc_copy(content)?;
        let mut p = match maybe(title, title_len, "title")? {
            Some(t) => SitePage::new(address, t).child(content),
            None => SitePage::from_document(address, content).map_err(bad)?,
        };
        if let Some(o) = sized(page, "BkSitePage")? {
            if let Some(t) = maybe(o.menu_title, o.menu_title_len, "menu_title")? {
                p = p.menu_title(t);
            }
            if let Some(t) = maybe(o.description, o.description_len, "description")? {
                p = p.description(t);
            }
            if let Some(t) = maybe(o.source, o.source_len, "source")? {
                p = p.source(t);
            }
            let under = maybe(o.under, o.under_len, "under")?;
            if switch(o.under_none, "under_none")? {
                p = p.under(None);
            } else if under.is_some() {
                p = p.under(under);
            }
            if let Some(t) = maybe(o.changed, o.changed_len, "changed")? {
                p = p.changed(t);
            }
            if !o.data.is_null() {
                p = p.data(doc_copy(o.data)?);
            }
            if o.in_menu != BK_SITE_USUAL {
                p = p.in_menu(switch(o.in_menu, "in_menu")?);
            }
            if o.in_sitemap != BK_SITE_USUAL {
                p = p.in_sitemap(switch(o.in_sitemap, "in_sitemap")?);
            }
            if o.in_search != BK_SITE_USUAL {
                p = p.in_search(switch(o.in_search, "in_search")?);
            }
            p = p.starts_part(switch(o.starts_part, "starts_part")?);
        }
        Ok(edit(site, |s| s.add(p).map_err(bad)))
    })
}

/// Adds a file from memory: a style sheet, a script, a picture.
#[no_mangle]
pub unsafe extern "C" fn bk_site_add_file(
    site: *mut BkSite,
    address: *const c_char,
    address_len: usize,
    bytes: *const u8,
    len: usize,
) -> i32 {
    edit(site, |s| {
        let bytes = crate::ffi_ecs::slice(bytes, len, "the file")?;
        s.add_file(text(address, address_len, "address")?, bytes).map_err(bad)
    })
}

/// Adds pictures, sprites or icons that were made (`bk_web_picture_make` and the like). For icons, every page also gets their links.
#[no_mangle]
pub unsafe extern "C" fn bk_site_add_files(site: *mut BkSite, files: *const BkWebFiles) -> i32 {
    edit(site, |s| web_files(files, |f| f.add_to(s).map_err(bad)))
}

/// Adds a file from disk, which is read when the site is built. The path (UTF-8) starts from the folder of `bk_site_set_folder`; it is
/// also its name for links in pages with a `source`.
#[no_mangle]
pub unsafe extern "C" fn bk_site_copy(
    site: *mut BkSite,
    path: *const c_char,
    path_len: usize,
    address: *const c_char,
    address_len: usize,
) -> i32 {
    edit(site, |s| s.copy(text(path, path_len, "path")?, text(address, address_len, "address")?).map_err(made))
}

/// Adds all files in a folder and the folders in it, but for those whose names start with a dot. The address is empty or ends with `/`.
/// After an error, some of the files can be in the site already.
#[no_mangle]
pub unsafe extern "C" fn bk_site_copy_folder(
    site: *mut BkSite,
    path: *const c_char,
    path_len: usize,
    address: *const c_char,
    address_len: usize,
) -> i32 {
    edit(site, |s| {
        let address = maybe(address, address_len, "address")?.unwrap_or("");
        s.copy_folder(text(path, path_len, "path")?, address).map_err(made)
    })
}

/// Sets the folder that the paths of `bk_site_copy` start from (at first the one the program runs in).
#[no_mangle]
pub unsafe extern "C" fn bk_site_set_folder(site: *mut BkSite, path: *const c_char, path_len: usize) -> i32 {
    edit(site, |s| {
        s.folder(path_in(path, path_len)?);
        Ok(())
    })
}

/// Sets the language the site is in, such as `de` (at first `en`).
#[no_mangle]
pub unsafe extern "C" fn bk_site_set_lang(site: *mut BkSite, lang: *const c_char, len: usize) -> i32 {
    edit(site, |s| {
        s.lang(text(lang, len, "language")?);
        Ok(())
    })
}

/// Adds a copy of all that is in a document at the end of every page's `<head>`. Its links can start with `site:`.
#[no_mangle]
pub unsafe extern "C" fn bk_site_add_head(site: *mut BkSite, elements: *const BkDataDoc) -> i32 {
    drun(|| {
        let d = doc_copy(elements)?;
        Ok(edit(site, |s| {
            s.add_head(d.into());
            Ok(())
        }))
    })
}

/// Links every page to a style sheet of the site.
#[no_mangle]
pub unsafe extern "C" fn bk_site_stylesheet(site: *mut BkSite, address: *const c_char, len: usize) -> i32 {
    edit(site, |s| {
        s.stylesheet(text(address, len, "address")?);
        Ok(())
    })
}

/// Makes each page with the template of that name, from a copy of the templates. This and `bk_site_set_layout` take each other's place.
#[no_mangle]
pub unsafe extern "C" fn bk_site_set_templates(
    site: *mut BkSite,
    templates: *const BkTemplates,
    name: *const c_char,
    name_len: usize,
) -> i32 {
    swap(site, |s| {
        s.templates(templates_copy(templates)?, text(name, name_len, "name")?);
        Ok(())
    })
}

/// Lets a callback make each page (null: the plain layout again). It is copied. If this call fails, the callback is not taken and
/// never released.
#[no_mangle]
pub unsafe extern "C" fn bk_site_set_layout(site: *mut BkSite, layout: *const BkSiteLayout) -> i32 {
    swap(site, |s| {
        // SAFETY: the caller promises a callback or null.
        let Some(l) = (unsafe { layout.as_ref() }) else {
            s.no_layout();
            return Ok(());
        };
        let make = l.make.ok_or_else(|| invalid("BkSiteLayout.make is null"))?;
        let user = User(l.user, l.release);
        s.layout(move |v| {
            let user = &user;
            let view = OwnDoc(add_doc(v.data()?));
            let mut page = std::ptr::null_mut();
            // SAFETY: the callback was given for this.
            let done = unsafe { make(user.0, view.0, &mut page) };
            match given(done, page, "the layout")? {
                Some(page) => Ok(page),
                None => v.plain(),
            }
        });
        Ok(())
    })
}

/// A document that a callback gets, freed whatever happens.
struct OwnDoc(*mut BkDataDoc);

impl Drop for OwnDoc {
    fn drop(&mut self) {
        // SAFETY: made by `add_doc`; if the callback freed it, this is only an error.
        unsafe { bk_data_doc_free(self.0) };
    }
}

/// Lets a callback say where links lead that name a file no page was made from (null: they are problems, as at first). It is copied. If
/// this call fails, the callback is not taken and never released.
#[no_mangle]
pub unsafe extern "C" fn bk_site_set_elsewhere(site: *mut BkSite, elsewhere: *const BkSiteElsewhere) -> i32 {
    swap(site, |s| {
        // SAFETY: the caller promises a callback or null.
        let Some(e) = (unsafe { elsewhere.as_ref() }) else {
            s.set_elsewhere(None);
            return Ok(());
        };
        let find = e.find.ok_or_else(|| invalid("BkSiteElsewhere.find is null"))?;
        let user = User(e.user, e.release);
        s.set_elsewhere(Some(Arc::new(move |file: &str, place: &str| {
            let user = &user;
            let err = |why: &str| DataError::plain(format!("the callback for links to {file} {why}"));
            let (f, p) = (file.as_ptr().cast(), place.as_ptr().cast());
            let mut buf = vec![0u8; 1024];
            // (a second time only for a longer link)
            for _ in 0..2 {
                let mut len = 0;
                let to = buf.as_mut_ptr().cast();
                // SAFETY: the callback was given for this, and `buf` has that many bytes.
                match unsafe { find(user.0, f, file.len(), p, place.len(), to, buf.len(), &mut len) } {
                    code @ ..=-1 => return Err(err(&format!("gave up ({code})"))),
                    0 => return Ok(None),
                    _ if len <= buf.len() => {
                        buf.truncate(len);
                        return String::from_utf8(buf).map(Some).map_err(|_| err("gave a link that is not UTF-8"));
                    }
                    _ if len > 1 << 20 => break,
                    _ => buf = vec![0; len],
                }
            }
            Err(err("gave a link that is too long, or longer each time"))
        })));
        Ok(())
    })
}

/// Does not follow links to addresses that start with this: `reference/rust/` in the site, for pages that something else puts there, or
/// `/shop/` beside it.
#[no_mangle]
pub unsafe extern "C" fn bk_site_allow(site: *mut BkSite, start: *const c_char, len: usize) -> i32 {
    edit(site, |s| {
        s.allow(text(start, len, "start")?);
        Ok(())
    })
}

/// Sets where the search index is written (at first `search.json`; null: there is none): a JSON array with `[page's title, heading, address,
/// text]` for each heading.
#[no_mangle]
pub unsafe extern "C" fn bk_site_set_search_index(site: *mut BkSite, address: *const c_char, len: usize) -> i32 {
    edit(site, |s| {
        s.search_index(maybe(address, len, "address")?);
        Ok(())
    })
}

/// Sets where the sitemap for search engines is written (at first `sitemap.xml`; null: there is none).
#[no_mangle]
pub unsafe extern "C" fn bk_site_set_sitemap(site: *mut BkSite, address: *const c_char, len: usize) -> i32 {
    edit(site, |s| {
        s.sitemap(maybe(address, len, "address")?);
        Ok(())
    })
}

fn string(t: &str) -> Value {
    Value::String(t.to_string())
}

fn kind_name(k: ProblemKind) -> &'static str {
    match k {
        ProblemKind::NotThere => "not-there",
        ProblemKind::NoSlash => "no-slash",
        ProblemKind::NoPlace => "no-place",
        ProblemKind::LeavesSite => "leaves-site",
        ProblemKind::BadAddress => "bad-address",
        ProblemKind::NoSource => "no-source",
        ProblemKind::TwoPlaces => "two-places",
        ProblemKind::SameFile => "same-file",
        ProblemKind::NotInMenu => "not-in-menu",
        ProblemKind::OtherTree => "other-tree",
    }
}

fn report(r: &Report, more: &[(&str, usize)]) -> Result<Document, i32> {
    let object = |list: Vec<(&str, Value)>| Value::Object(list.into_iter().map(|(k, v)| (k.into(), v)).collect());
    let problems = r.problems.iter().map(|p| {
        object(vec![
            ("place", string(&p.place)),
            ("what", string(&p.what)),
            ("kind", string(kind_name(p.kind))),
            ("message", string(&p.kind.to_string())),
        ])
    });
    let outside = r.outside.iter().map(|l| object(vec![("place", string(&l.place)), ("link", string(&l.link))]));
    let mut all: Vec<_> = more.iter().map(|(name, n)| (*name, Value::Int(*n as i64))).collect();
    all.push(("links", Value::Int(r.links as i64)));
    all.push(("problems", Value::Array(problems.collect())));
    all.push(("outside", Value::Array(outside.collect())));
    Document::from_value(&object(all)).map_err(bad)
}

/// Makes every page and follows every link: 1 if nothing is wrong, else 0. `*out_report` (may be null) gets a new document, an object with
/// `links` (how many were followed), `problems` (objects with `place`, `what`, `message`, and `kind`: `not-there`, `no-slash`, `no-place`,
/// `leaves-site`, `bad-address`, `no-source`, `two-places`, `same-file`, `not-in-menu`, `other-tree`) and `outside` (links to other sites,
/// which are not looked at: `place` and `link`).
#[no_mangle]
pub unsafe extern "C" fn bk_site_check(site: *const BkSite, out_report: *mut *mut BkDataDoc) -> i32 {
    drun(|| {
        let r = site_arc(site)?.check().map_err(made)?;
        if !out_report.is_null() {
            *out(out_report, "the report")? = add_doc(report(&r, &[])?);
        }
        Ok(yes(r.problems.is_empty()))
    })
}

/// Writes one page as HTML, as it will be (up to `cap` bytes, full length to `*len`). Its links are not checked.
#[no_mangle]
pub unsafe extern "C" fn bk_site_page_html(
    site: *const BkSite,
    address: *const c_char,
    address_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    drun(|| {
        out(len, "the length")?;
        let address = maybe(address, address_len, "address")?.unwrap_or("");
        text_out(&site_arc(site)?.page_html(address).map_err(made)?, buf, cap, len)
    })
}

/// Writes the site to a folder, which is made if there is none. With a problem that `bk_site_check` would find, it is `BK_ERR_INVALID`
/// with all of them in `bk_last_error`, and nothing is written.
///
/// Built again into the same folder, files that are the same are left alone, and those that the last build wrote and this one does not are
/// taken away. A folder that has other things in it, and no `.brightkiln-site` from an earlier build, is refused.
///
/// `*out_result` (may be null) gets a new document like `bk_site_check`'s, with `pages`, `files`, `written` and `removed` too.
#[no_mangle]
pub unsafe extern "C" fn bk_site_build(
    site: *const BkSite,
    folder: *const c_char,
    folder_len: usize,
    out_result: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let b = site_arc(site)?.build(path_in(folder, folder_len)?).map_err(made)?;
        if !out_result.is_null() {
            let more = [("pages", b.pages), ("files", b.files), ("written", b.written), ("removed", b.removed)];
            *out(out_result, "the result")? = add_doc(report(&b.report, &more)?);
        }
        Ok(BK_OK)
    })
}
