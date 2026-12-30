//! The C API for pictures made for web pages (`bk_web_picture_*`, `bk_web_sprites_make`, `bk_web_icons_*`, `bk_web_files_*`).
#![allow(clippy::missing_safety_doc)]

use crate::data::{DataError, Document};
use crate::ffi_collide::{lock, out, put};
use crate::ffi_data::{self, add_doc, drun, BkDataDoc};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_html::{sized, switch};
use crate::ffi_html_make::{maybe, text_out};
use crate::ffi_imaging::{bad, copy_out, free_keep, ierr, irun, new_raster, path_arg, raster, BkImgRaster};
use crate::ffi_tiles::text;
use crate::web::html::Element;
use crate::web::pictures::{self, IconFiles, IconSet, Picture, PictureFiles, SpriteFiles, SpriteSheet, WebFile};
use crate::web::site::Site;
use crate::BK_OK;
use std::os::raw::c_char;
use std::sync::Mutex;

/// Files that were made for a site, and what shows them on a page. Free with `bk_web_files_free`.
#[allow(dead_code)]
pub struct BkWebFiles {
    _private: [u8; 0],
}

/// How a picture is made into files of several sizes. Fill it with `bk_web_picture_default` first, `struct_size` included.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkWebPicture {
    /// `sizeof(BkWebPicture)` as the caller's header has it (`bk_web_picture_default` sets it).
    pub struct_size: usize,
    /// The widths in pixels (null, the default: 480, 960, 1440 and 1920). A picture is never made larger.
    pub widths: *const u32,
    /// How many `widths` there are.
    pub width_count: usize,
    /// How wide the page shows it, as `sizes` in HTML says it: `(max-width: 40em) 100vw, 40em` (null, the default: `100vw`).
    pub sizes: *const c_char,
    /// The length of `sizes` in bytes.
    pub sizes_len: usize,
    /// The quality of WebP and JPEG, 1 to 100 (80 by default).
    pub quality: u32,
    /// 1: keep every pixel, for drawings and screenshots (0 by default).
    pub lossless: u32,
    /// 1, the default: browsers fetch it only when it is about to be seen. 0 is for what is at the top of a page.
    pub lazy: u32,
}

/// How a site's icons are made. Fill it with `bk_web_icons_default` first, `struct_size` included.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkWebIcons {
    /// `sizeof(BkWebIcons)` as the caller's header has it (`bk_web_icons_default` sets it).
    pub struct_size: usize,
    /// The name under an icon on a home screen, where about 12 letters fit (null, the default: the site's name).
    pub short_name: *const c_char,
    /// The length of `short_name` in bytes.
    pub short_name_len: usize,
    /// How a phone opens the site from its home screen: `browser` (null, the default), `minimal-ui`, `standalone` or `fullscreen`.
    pub display: *const c_char,
    /// The length of `display` in bytes.
    pub display_len: usize,
    /// The same icon as an SVG picture, which new browsers show in its place (null, the default: none).
    pub svg: *const c_char,
    /// The length of `svg` in bytes.
    pub svg_len: usize,
    /// What is behind the clear parts where phones show none, as `0xRRGGBB` (white by default).
    pub background: u32,
    /// The colour of the browser's own bars around the site, as `0xRRGGBB`, or `BK_WEB_NO_COLOR`, the default.
    pub theme: u32,
}

/// `BkWebIcons.theme`: the browser's own colours.
pub const BK_WEB_NO_COLOR: u32 = 0xFFFF_FFFF;

/// A picture for a sheet of sprites.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkWebSprite {
    /// Its name, which becomes part of a CSS class: ASCII letters, digits, `-` and `_`.
    pub name: *const c_char,
    /// The length of `name` in bytes.
    pub name_len: usize,
    /// The picture.
    pub raster: *const BkImgRaster,
}

/// What was made.
pub(crate) enum Files {
    Picture(PictureFiles),
    Sprites(SpriteFiles),
    Icons(IconFiles),
}

impl Files {
    fn files(&self) -> &[WebFile] {
        match self {
            Files::Picture(p) => &p.files,
            Files::Sprites(s) => &s.files,
            Files::Icons(i) => &i.files,
        }
    }

    pub(crate) fn add_to(&self, site: &mut Site) -> Result<(), DataError> {
        match self {
            Files::Icons(i) => site.icons(i),
            _ => self.files().iter().try_for_each(|f| site.add_file(&f.address, &f.bytes)),
        }
    }
}

static FILES: Mutex<Option<Table<Files>>> = Mutex::new(None);

pub(crate) fn web_files<R>(f: *const BkWebFiles, go: impl FnOnce(&Files) -> Result<R, i32>) -> Result<R, i32> {
    let h = find(&FILES, f as usize, "web files")?;
    let g = lock(&h);
    go(&g)
}

fn color(c: u32, what: &str) -> Result<[u8; 3], i32> {
    match c.to_be_bytes() {
        [0, r, g, b] => Ok([r, g, b]),
        _ => Err(bad(format!("{what} is {c:#x}, which is no 0xRRGGBB"))),
    }
}

/// Opens a picture from disk (`path_len` bytes of path, the system's) as pages show it: turned as its camera says, in sRGB colours. Free it
/// with `bk_img_raster_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_web_picture_open(
    path: *const c_char,
    path_len: usize,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_raster, "the new raster")?;
        *o = new_raster(pictures::open(path_arg(path, path_len)?).map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// The defaults for a picture.
#[no_mangle]
pub unsafe extern "C" fn bk_web_picture_default(options: *mut BkWebPicture) -> i32 {
    irun(|| {
        *out(options, "the options")? = BkWebPicture {
            struct_size: std::mem::size_of::<BkWebPicture>(),
            widths: std::ptr::null(),
            width_count: 0,
            sizes: std::ptr::null(),
            sizes_len: 0,
            quality: 80,
            lossless: 0,
            lazy: 1,
        };
        Ok(BK_OK)
    })
}

/// Makes a picture's files: each size as WebP, and as JPEG or PNG for older browsers. Their addresses start with `name`: `images/pot` gives
/// `images/pot-480.webp`. `alt` says what is to be seen, for people who cannot see it (empty: it is only decoration). `options` may be null.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_web_picture_make(
    picture: *const BkImgRaster,
    name: *const c_char,
    name_len: usize,
    alt: *const c_char,
    alt_len: usize,
    options: *const BkWebPicture,
    out_files: *mut *mut BkWebFiles,
) -> i32 {
    irun(|| {
        let o = out(out_files, "the new files")?;
        let mut p = Picture::new(text(name, name_len, "name")?, maybe(alt, alt_len, "alternative text")?.unwrap_or(""));
        if let Some(c) = sized(options, "BkWebPicture")? {
            if !c.widths.is_null() {
                p = p.widths(slice(c.widths, c.width_count, "widths")?);
            }
            if let Some(s) = maybe(c.sizes, c.sizes_len, "sizes")? {
                p = p.sizes(s);
            }
            let quality = u8::try_from(c.quality).ok().filter(|q| (1..=100).contains(q));
            p = p.quality(quality.ok_or_else(|| bad(format!("quality is {}, not 1 to 100", c.quality)))?);
            p = p.lossless(switch(c.lossless, "lossless")?).lazy(switch(c.lazy, "lazy")?);
        }
        *o = add(&FILES, Files::Picture(p.make(&raster(picture)?).map_err(ierr)?)) as *mut BkWebFiles;
        Ok(BK_OK)
    })
}

/// Puts small pictures into one file, with a style sheet that shows each. `images/icons` gives `images/icons.webp`, `images/icons.css` and
/// the CSS class `icons`. `scale` is how many pixels of the pictures are one of the page (1, or 2 for sharp ones on screens with small
/// pixels); `png` 1 writes a PNG file in place of a WebP one.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_web_sprites_make(
    address: *const c_char,
    address_len: usize,
    sprites: *const BkWebSprite,
    count: usize,
    scale: u32,
    png: u32,
    out_files: *mut *mut BkWebFiles,
) -> i32 {
    irun(|| {
        let o = out(out_files, "the new files")?;
        let mut sheet = SpriteSheet::new(text(address, address_len, "address")?);
        sheet.scale(scale);
        sheet.png(switch(png, "png")?);
        for s in slice(sprites, count, "sprites")? {
            sheet.add(text(s.name, s.name_len, "name")?, &raster(s.raster)?).map_err(ierr)?;
        }
        *o = add(&FILES, Files::Sprites(sheet.make().map_err(ierr)?)) as *mut BkWebFiles;
        Ok(BK_OK)
    })
}

/// The defaults for a site's icons.
#[no_mangle]
pub unsafe extern "C" fn bk_web_icons_default(options: *mut BkWebIcons) -> i32 {
    irun(|| {
        let none = std::ptr::null();
        *out(options, "the options")? = BkWebIcons {
            struct_size: std::mem::size_of::<BkWebIcons>(),
            short_name: none,
            short_name_len: 0,
            display: none,
            display_len: 0,
            svg: none,
            svg_len: 0,
            background: 0x00FF_FFFF,
            theme: BK_WEB_NO_COLOR,
        };
        Ok(BK_OK)
    })
}

/// Makes the icons of a site of that name from a square picture of at least 512 pixels: `favicon.ico`, `apple-touch-icon.png`, `icon-192.png`,
/// `icon-512.png`, `icon-maskable-512.png` and `site.webmanifest`, which belong at the start of a site. `options` may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_web_icons_make(
    picture: *const BkImgRaster,
    name: *const c_char,
    name_len: usize,
    options: *const BkWebIcons,
    out_files: *mut *mut BkWebFiles,
) -> i32 {
    irun(|| {
        let o = out(out_files, "the new files")?;
        let mut set = IconSet::new(text(name, name_len, "name")?);
        if let Some(c) = sized(options, "BkWebIcons")? {
            if let Some(t) = maybe(c.short_name, c.short_name_len, "short_name")? {
                set = set.short_name(t);
            }
            if let Some(t) = maybe(c.display, c.display_len, "display")? {
                set = set.display(t);
            }
            if let Some(t) = maybe(c.svg, c.svg_len, "svg")? {
                set = set.svg(t);
            }
            set = set.background(color(c.background, "background")?);
            if c.theme != BK_WEB_NO_COLOR {
                set = set.theme(color(c.theme, "theme")?);
            }
        }
        *o = add(&FILES, Files::Icons(set.make(&raster(picture)?).map_err(ierr)?)) as *mut BkWebFiles;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_web_files_free(files: *mut BkWebFiles) -> i32 {
    if files.is_null() {
        return BK_OK;
    }
    free_keep(&FILES, files as usize, "web files")
}

/// How many of these handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_web_files_live_handles() -> usize {
    table(&FILES, |t| t.len())
}

fn with_files(files: *const BkWebFiles, f: impl FnOnce(&Files) -> Result<i32, i32>) -> i32 {
    drun(|| web_files(files, f))
}

/// How many files there are, to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_web_files_count(files: *const BkWebFiles, count: *mut usize) -> i32 {
    with_files(files, |f| {
        *out(count, "the count")? = f.files().len();
        Ok(BK_OK)
    })
}

fn one(f: &Files, index: usize) -> Result<&WebFile, i32> {
    let n = f.files().len();
    f.files().get(index).ok_or_else(|| crate::ffi_collide::invalid(format!("there is no file {index}: there are {n}")))
}

/// Writes a file's address in a site, such as `images/pot-480.webp` (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_web_files_address(
    files: *const BkWebFiles,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_files(files, |f| text_out(&one(f, index)?.address, buf, cap, len))
}

/// Copies what is in a file (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_web_files_bytes(
    files: *const BkWebFiles,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_files(files, |f| {
        out(len, "the length")?;
        copy_out(&one(f, index)?.bytes, buf, cap, len);
        Ok(BK_OK)
    })
}

fn as_doc(elements: Vec<Element>) -> Result<*mut BkDataDoc, i32> {
    let mut d = Document::new();
    let root = d.root();
    d.set(root, crate::data::Value::Array(Vec::new())).map_err(ffi_data::bad)?;
    for e in elements {
        e.add_to(&mut d, root).map_err(ffi_data::bad)?;
    }
    Ok(add_doc(d))
}

/// Makes a new document with what shows a picture, a `<picture>` or `<img>`, or with the links for icons, which go in a page's `<head>`. `root` is
/// put in front of the files' addresses: `site:` on a page of a `BkSite`, else `/` or `../`. For sprites there is `bk_web_sprite_element`.
#[no_mangle]
pub unsafe extern "C" fn bk_web_files_element(
    files: *const BkWebFiles,
    root: *const c_char,
    root_len: usize,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    with_files(files, |f| {
        let o = out(out_doc, "the new document")?;
        let root = maybe(root, root_len, "root")?.unwrap_or("");
        *o = as_doc(match f {
            Files::Picture(p) => vec![p.element(root)],
            Files::Icons(i) => i.links(root),
            Files::Sprites(_) => {
                return Err(crate::ffi_collide::invalid("these are sprites: use bk_web_sprite_element"));
            }
        })?;
        Ok(BK_OK)
    })
}

fn sprites(f: &Files) -> Result<&SpriteFiles, i32> {
    match f {
        Files::Sprites(s) => Ok(s),
        _ => Err(crate::ffi_collide::invalid("these files are no sprites")),
    }
}

/// Makes a new document with the element that shows a sprite. `label` says what it is or does, for people who cannot see it (empty: it is
/// decoration, and not told).
#[no_mangle]
pub unsafe extern "C" fn bk_web_sprite_element(
    files: *const BkWebFiles,
    name: *const c_char,
    name_len: usize,
    label: *const c_char,
    label_len: usize,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    with_files(files, |f| {
        let o = out(out_doc, "the new document")?;
        let (name, label) = (text(name, name_len, "name")?, maybe(label, label_len, "label")?.unwrap_or(""));
        let e = sprites(f)?.element(name, label);
        let e = e.ok_or_else(|| crate::ffi_collide::invalid(format!("there is no sprite {name:?}")))?;
        *o = as_doc(vec![e])?;
        Ok(BK_OK)
    })
}

/// Where a sprite is in its sheet, in its pixels: any of `x`, `y`, `w` and `h` may be null. `index` counts as the sprites were given. The
/// sheet's own size goes to `sheet_w` and `sheet_h` (may be null).
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_web_sprite_place(
    files: *const BkWebFiles,
    index: usize,
    x: *mut u32,
    y: *mut u32,
    w: *mut u32,
    h: *mut u32,
    sheet_w: *mut u32,
    sheet_h: *mut u32,
) -> i32 {
    with_files(files, |f| {
        let all = sprites(f)?;
        let s = all.sprites.get(index);
        let s = s.ok_or_else(|| {
            crate::ffi_collide::invalid(format!("there is no sprite {index}: there are {}", all.sprites.len()))
        })?;
        let places = [(x, s.x), (y, s.y), (w, s.width), (h, s.height), (sheet_w, all.width), (sheet_h, all.height)];
        places.into_iter().for_each(|(to, v)| put(to, v));
        Ok(BK_OK)
    })
}
