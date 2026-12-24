# Imaging

brightkiln reads, changes and writes images: rasters in any pixel format, their metadata, every codec it has
(PNG and APNG, JPEG, WebP, TIFF, GIF, BMP, QOI and the PNM family, and PSD's flattened image), filters, resampling, colour adjustments,
compositing, pipelines of steps and batch runs over many files. All of it is written in brightkiln itself, and it
is the same library from every language: Rust (`brightkiln::imaging`), C (`bk_img_*`, [C API](c-api.md#imaging))
and Python (`brightkiln.imaging`, [reference](reference.md#imaging)). The C and Python calls run the Rust code, so
an image decoded, changed or encoded from any of them gives the same bytes.

This guide explains how the parts fit together, with each idea shown from Rust, C and Python. Every option and step is
listed in the Rust documentation of `brightkiln::imaging` (`cargo doc --open`), which this guide links to by name; [the
C API's reference list](c-api.md#imaging) names every `bk_img_` function, and the [Python
reference](reference.md#imaging) every Python name. The [tutorial](tutorial.md#20-images-and-photos) has a shorter
introduction in Python, and the image_lab demo is a complete program in each language
([Rust](../demos/imaging/image_lab.rs), [C](../demos/imaging/image_lab.c), [Python](../demos/imaging/image_lab.py)): it
writes a picture in every format and reads it back, makes an animation, runs operations, a pipeline document and a batch
run with progress and a cancel, and the three write the same files byte for byte.

Layered documents (layers, groups, masks, adjustment layers), the image editor's model, have a guide of their own:
[the image editor](editor.md).

Every example below is run by the test suite: the Rust ones as doctests, the C ones compiled against the built
library, the Python ones in a temporary folder.

## The shape of it

| Idea | Rust | C | Python |
|---|---|---|---|
| an image | `Raster` | `BkImgRaster *` | `Raster` |
| its metadata | `ImageMeta` | `BkImgMeta *` | `Meta` |
| a pixel layout | `PixelFormat` | `BkImgPixelFormat` | `PixelFormat` (`RGBA8`, ...) |
| a file format | `Format` | `BK_IMG_FORMAT_*` | `Format` |
| reading and writing | `decode`, `open`, `encode`, `save`, `probe` | `bk_img_decode`, `_open`, `_encode`, `_save`, `_probe` | `decode`, `open`, `encode`, `save`, `probe` |
| options | structs (`OpenOptions`, `png::EncodeOptions`, ...) | JSON text | keyword arguments (made into the same text) |
| threads, cancel, progress | `threads` fields, `Arc<AtomicBool>`, `Progress` | `BkControl *` | `Control` |
| one operation | a function (`filter::gaussian_blur`) or a `Step` | `bk_img_apply` with a step as text | a `Raster` method (`r.gaussian_blur(...)`) |
| pictures a step needs | the step's fields | `BkImgSources *` | a `Raster` given as the option |
| steps in order | `Pipeline` | `BkImgPipeline *` | `Pipeline` |
| many inputs | `Batch`, `RunOptions` | `BkImgBatch *`, `bk_img_batch_run` | `Batch`, `Batch.run` |
| what a run did | `Report` | `BkImgReport *` | `Report` |
| errors | `ImagingError` (an `ErrorKind`), `DataError` for text | a negative code, `bk_img_error`, `bk_data_error_*` | `ImagingError` subclasses, `data.DataError` |

Options have one schema everywhere: the text form of pipeline and batch documents. A Rust struct's fields are its
keys, the C API takes the JSON text itself, and Python's keyword arguments are turned into that text, so
`quality=90` in Python, `{"jpeg": {"quality": 90}}` in C and `jpeg::EncodeOptions { quality: 90, .. }` in Rust
are the same setting, checked the same way.

## A first example

Make a picture, write it as PNG, read it back and make a smaller WebP of it.

```rust
use brightkiln::imaging::{self, resample, EncodeOptions, PixelFormat, Raster};

// a 64 x 48 gradient
let mut px = Vec::new();
for y in 0..48u32 {
    for x in 0..64u32 {
        px.extend_from_slice(&[(x * 4) as u8, (y * 5) as u8, 128, 255]);
    }
}
let r = Raster::from_bytes(64, 48, PixelFormat::RGBA8, &px).unwrap();

let png = imaging::encode(&r, &Default::default(), &EncodeOptions::Png(Default::default())).unwrap();
let back = imaging::decode(&png, &Default::default()).unwrap();
assert_eq!(back.format, imaging::Format::Png);
assert_eq!(back.raster.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes(), px);

let small = resample::resize(&back.raster, 32, 24, &Default::default()).unwrap();
let webp = imaging::encode(&small, &back.meta, &EncodeOptions::WebP(Default::default())).unwrap();
let p = imaging::probe(&webp).unwrap();
assert_eq!((p.format, p.width, p.height), (imaging::Format::WebP, 32, 24));
```

```python
from brightkiln import imaging

px = bytes(v for y in range(48) for x in range(64) for v in (x * 4, y * 5, 128, 255))
r = imaging.Raster.from_bytes(64, 48, imaging.RGBA8, px)

png = imaging.encode(r, "png")
back = imaging.decode(png)
assert back.format == imaging.Format.PNG
assert back.raster.tobytes(imaging.RGBA8) == px

small = back.raster.resize(exact=[32, 24])
webp = imaging.encode(small, "webp", meta=back.meta)
p = imaging.probe(webp)
assert (p.format, p.width, p.height) == (imaging.Format.WEBP, 32, 24)
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    static uint8_t px[64 * 48 * 4];
    for (uint32_t y = 0; y < 48; y++)
        for (uint32_t x = 0; x < 64; x++) {
            uint8_t *p = px + (y * 64 + x) * 4;
            p[0] = (uint8_t)(x * 4); p[1] = (uint8_t)(y * 5); p[2] = 128; p[3] = 255;
        }
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    if (bk_img_raster_from_bytes(64, 48, &rgba, px, sizeof px, 0, &r) != BK_OK) return 1;

    uint8_t *png = NULL;
    size_t png_len = 0;
    if (bk_img_encode(r, NULL, "{\"png\": {}}", 11, NULL, &png, &png_len) != BK_OK) return 1;
    BkImgDecoded back;
    if (bk_img_decode(png, png_len, NULL, 0, NULL, &back) != BK_OK) return 1;
    bk_buffer_free(png, png_len);

    BkImgImage small;
    const char *step = "{\"resize\": {\"exact\": [32, 24]}}";
    if (bk_img_apply(back.raster, back.meta, step, strlen(step), NULL, NULL, &small) != BK_OK) return 1;
    uint8_t *webp = NULL;
    size_t webp_len = 0;
    if (bk_img_encode(small.raster, small.meta, "{\"webp\": {}}", 12, NULL, &webp, &webp_len) != BK_OK) return 1;
    BkImgProbe p;
    if (bk_img_probe(webp, webp_len, &p) != BK_OK) return 1;
    printf("%ux%u, %zu bytes\n", p.width, p.height, webp_len);
    int ok = p.format == BK_IMG_FORMAT_WEBP && p.width == 32 && p.height == 24;
    bk_buffer_free(webp, webp_len);

    bk_img_raster_free(small.raster);
    bk_img_meta_free(small.meta);
    bk_img_raster_free(back.raster);
    bk_img_meta_free(back.meta);
    bk_img_raster_free(r);
    return ok ? 0 : 1;
}
```

In C, every call returns `BK_OK` (0) or a negative code, and gives its results through pointers. Handles a call
makes are the caller's to free (`bk_img_raster_free`, `bk_img_meta_free`, ...; null is fine), and bytes it makes
are freed with `bk_buffer_free`. Python frees both when the objects are collected.

## Rasters

A raster is an image in one `PixelFormat`: a mode (grey, grey and alpha, RGB, RGBA, indexed with a palette of up
to 256 colours, or CMYK ink), a depth (8 or 16 bits, or 32-bit floats) and a colour space (sRGB-encoded or linear
light). Alpha is straight, not premultiplied. Pixels are stored in square tiles of 256 x 256 that copies share
until one is written, so a copy is cheap and keeping an earlier version costs only the tiles that changed.

Pixels go in and out in any format, converted on the way: a rectangle at a time (`read_rect` / `write_rect`,
`bk_img_raster_read` / `_write`, `Raster.tobytes` / `write`), one pixel as normalized RGBA floats (`get_pixel` /
`set_pixel`), or the whole image converted to another format (`convert`, with a background for dropped alpha,
luma weights, a palette and dithering as options). 16-bit and float samples are in the machine's byte order.

```rust
use brightkiln::imaging::{ConvertOptions, PixelFormat, Raster};
use brightkiln::Rect;

let mut r = Raster::new(4, 2, PixelFormat::RGBA8).unwrap();
r.fill([1.0, 0.5, 0.0, 1.0]);
r.set_pixel(3, 1, [0.0, 0.0, 1.0, 0.5]);

let mut row = vec![0u8; 4 * 3];
r.read_rect(Rect { x: 0, y: 1, w: 4, h: 1 }, PixelFormat::RGB8, &mut row, 4 * 3).unwrap();
assert_eq!(&row[..3], &[255, 128, 0]);

let grey = r.convert(PixelFormat::GREY16, &ConvertOptions::default()).unwrap();
assert_eq!(grey.format(), PixelFormat::GREY16);

let copy = r.clone(); // shares every tile
assert_eq!(copy.shared_tiles(&r), 1);
```

```python
from brightkiln import imaging

r = imaging.Raster.new(4, 2, imaging.RGBA8)
r.fill((1.0, 0.5, 0.0, 1.0))
r.set_pixel(3, 1, (0.0, 0.0, 1.0, 0.5))
assert r.tobytes(imaging.RGB8, rect=(0, 1, 4, 1))[:3] == bytes([255, 128, 0])

grey = r.convert(imaging.GREY16)
assert grey.format == imaging.GREY16

with r.edit() as a:                 # a numpy copy, written back when the block ends (needs numpy)
    a[0, 0] = (9, 9, 9, 255)
assert r.tobytes(rect=(0, 0, 1, 1)) == bytes([9, 9, 9, 255])
```

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    if (bk_img_raster_new(4, 2, &rgba, &r) != BK_OK) return 1;
    float orange[4] = {1.0f, 0.5f, 0.0f, 1.0f};
    if (bk_img_raster_fill(r, orange) != BK_OK) return 1;

    uint8_t row[4 * 3];
    BkImgRect second = {0, 1, 4, 1};
    if (bk_img_raster_read(r, &second, &rgb, row, sizeof row, 0) != BK_OK) return 1;
    printf("%u %u %u\n", row[0], row[1], row[2]); /* 255 128 0 */

    BkImgPixelFormat grey16 = {BK_IMG_MODE_GREY, BK_IMG_DEPTH_U16, BK_IMG_SPACE_SRGB};
    BkImgRaster *grey = NULL;
    if (bk_img_raster_convert(r, &grey16, NULL, 0, NULL, &grey) != BK_OK) return 1;
    uint32_t w, h;
    BkImgPixelFormat f;
    if (bk_img_raster_info(grey, &w, &h, &f) != BK_OK) return 1;
    int ok = row[0] == 255 && row[1] == 128 && f.mode == BK_IMG_MODE_GREY && f.depth == BK_IMG_DEPTH_U16;
    bk_img_raster_free(grey);
    bk_img_raster_free(r);
    return ok ? 0 : 1;
}
```

In Python, `to_numpy` / `from_numpy` / `edit` move pixels to and from numpy arrays (copies: the tiles are never
one block of memory), and `Raster.from_surface` / `to_surface` (Rust and C have the same) move them to and from
the drawing `Surface` of the game side.

## Files

`decode` reads a file's bytes (`open` a path) in any format brightkiln reads, found from the content, and gives
the raster, the metadata, the format and any warnings (damage that was skipped). `encode` / `save` write one by
its options; `save` with no format takes it from the file name's extension. `probe` reads only the header: format,
size, whether it is animated. Animations (GIF, APNG, animated WebP) have their own calls, `decode_animated` and so
on, covered [below](#animations-and-pages).

| Format | Reads | Writes |
|---|---|---|
| PNG, APNG | every colour type and depth, interlaced, animated | every colour type and depth, palette and grey reduction, animated |
| JPEG | every process but hierarchical: baseline, extended (12-bit), progressive, lossless, arithmetic coding; CMYK and YCCK | the same processes and depths, scan scripts, optimized tables, restarts |
| WebP | lossless and lossy with alpha, animated | lossless and lossy with alpha (sizes and PSNR targets), animated |
| TIFF | strips and tiles, deflate, LZW, PackBits, CCITT and JPEG, several pages | strips and tiles, deflate, LZW, PackBits, CCITT Group 4 (bilevel) and JPEG, several pages |
| GIF | still and animated | still and animated, with an in-house quantizer |
| BMP, QOI, PNM (PBM, PGM, PPM, PAM, PFM) | all | all |
| PSD, PSB (`Format::Psd`) | the flattened image: greyscale, RGB, CMYK, indexed and bitmap at 1, 8 and 16 bits | no (documents read and write the layers: see the [editor guide](editor.md#psd)) |

Decoding is safe on any input: a damaged or hostile file gives an error, never a crash, and `limits` caps the
size and memory a file may ask for.

### Options

Options are the batch document's schema. Opening takes the `open` keys (`limits`, `strict`, `allow_partial`,
`expand_palette`, `keep_metadata`, `page`, `apply_orientation`, ...). Encoding takes one key, the format's, holding
its options (`{"png": {"compression": "small"}}`, `{"webp": {"lossy": {"quality": 80}}}`), or a format with no
options as a name (`"qoi"`). Converting takes the convert step's keys (`background`, `luma_weights`, `dither`,
...).

```rust
use brightkiln::imaging::{jpeg, EncodeOptions, OpenOptions};

// from text, as C and Python give them
let o = EncodeOptions::from_text(r#"{"jpeg": {"quality": 90, "progressive": true}}"#).unwrap();
let EncodeOptions::Jpeg(j) = &o else { panic!() };
assert!(j.quality == 90 && j.progressive);
// the same in code, written back as the normal form (defaults left out)
let same = EncodeOptions::Jpeg(jpeg::EncodeOptions { quality: 90, progressive: true, ..Default::default() });
assert_eq!(same.to_text().unwrap(), r#"{"jpeg": {"quality": 90, "progressive": true}}"#);

let open = OpenOptions::from_text(r#"{"limits": {"max_width": 4096}, "strict": true}"#).unwrap();
assert!(open.strict && open.limits.max_width == 4096);
```

```python
from brightkiln import imaging

r = imaging.Raster.new(16, 16, imaging.RGB8)
a = imaging.encode(r, "jpeg", quality=90, progressive=True)       # keyword arguments: the format's keys
b = imaging.encode(r, "jpeg", **{"quality": 90, "progressive": True})
assert a == b

print(imaging.default_options("encode", "webp"))                 # {"webp": {}}: the defaults
print(imaging.normalize_options("encode", '{"jpeg": {"quality": 75}}'))  # {"jpeg": {}}: 75 is the default

pic = imaging.decode(a, limits={"max_width": 4096}, strict=True)
assert pic.raster.size == (16, 16)
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    if (bk_img_raster_new(16, 16, &rgb, &r) != BK_OK) return 1;
    const char *jpeg = "{\"jpeg\": {\"quality\": 90, \"progressive\": true}}";
    uint8_t *data = NULL;
    size_t len = 0;
    if (bk_img_encode(r, NULL, jpeg, strlen(jpeg), NULL, &data, &len) != BK_OK) return 1;

    /* the defaults as text, and a text in its normal form (defaults left out) */
    char text[4096];
    size_t n = 0;
    if (bk_img_options_default(BK_IMG_OPTIONS_ENCODE, BK_IMG_FORMAT_WEBP, (uint8_t *)text, sizeof text, &n) != BK_OK)
        return 1;
    printf("%.*s\n", (int)n, text);
    const char *t = "{\"jpeg\": {\"quality\": 75}}";
    if (bk_img_options_normalize(BK_IMG_OPTIONS_ENCODE, t, strlen(t), (uint8_t *)text, sizeof text, &n) != BK_OK)
        return 1;
    printf("%.*s\n", (int)n, text); /* {"jpeg": {}} */

    const char *open = "{\"limits\": {\"max_width\": 4096}, \"strict\": true}";
    BkImgDecoded d;
    if (bk_img_decode(data, len, open, strlen(open), NULL, &d) != BK_OK) return 1;
    bk_buffer_free(data, len);
    bk_img_raster_free(d.raster);
    bk_img_meta_free(d.meta);
    bk_img_raster_free(r);
    return 0;
}
```

The C calls that give text (`bk_img_options_default`, `bk_img_format_name`, ...) write up to `cap` bytes, not
zero-terminated, and the full length in `*len`: call with `cap` 0 to learn the length.

### Metadata

`ImageMeta` (`BkImgMeta *`, `Meta`) holds what files say about an image: EXIF orientation and the raw EXIF block,
density, gamma and chromaticities, the sRGB intent, an ICC profile, the time it was changed, significant bits, a
background colour, text entries (PNG's tEXt, zTXt and iTXt, XMP), and the PNG chunks and JPEG segments the decoder
did not know. Each encoder writes what its format can hold. Files open upright: the decoder applies the EXIF
orientation (`apply_orientation`, on by default) and sets it to 1.

```python
from brightkiln import imaging

m = imaging.Meta()
m.density = (300, 300, "inch")
m.add_text("Comment", "made by image_lab")
data = imaging.encode(imaging.Raster.new(8, 8, imaging.RGB8), "png", meta=m)
back = imaging.decode(data).meta
assert back.text[0].key == "Comment" and back.text[0].value == "made by image_lab"
print(back.density)   # PNG stores metres: (11811, 11811, 'meter')
```

```rust
use brightkiln::imaging::{self, Density, DensityUnit, EncodeOptions, Format, ImageMeta, PixelFormat, Raster, TextEntry};

let meta = ImageMeta {
    density: Some(Density { x: 300, y: 300, unit: DensityUnit::Inch }),
    text: vec![TextEntry::new("Comment", "made by image_lab")],
    ..ImageMeta::default()
};
let r = Raster::new(8, 8, PixelFormat::RGB8).unwrap();
let png = imaging::encode(&r, &meta, &EncodeOptions::for_format(Format::Png).unwrap()).unwrap();
let back = imaging::decode(&png, &Default::default()).unwrap().meta;
assert_eq!(back.text_value("Comment"), Some("made by image_lab"));
println!("{:?}", back.density); // PNG stores metres: 11811 a metre
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    BkImgMeta *m = NULL;
    if (bk_img_raster_new(8, 8, &rgb, &r) != BK_OK || bk_img_meta_new(&m) != BK_OK) return 1;

    BkImgMetaFields f = {0};
    f.has_density = 1;
    f.density_x = f.density_y = 300;
    f.density_unit = BK_IMG_DENSITY_INCH;
    if (bk_img_meta_update_fields(m, &f, BK_IMG_META_SET_DENSITY) != BK_OK) return 1;   /* that field alone */
    BkImgText comment = {0};
    comment.key = "Comment", comment.key_len = 7;
    comment.value = "made by image_lab", comment.value_len = 17;
    if (bk_img_meta_insert_text(m, 0, &comment) != BK_OK) return 1;

    uint8_t *png = NULL;
    size_t len = 0, at = 0, n = 0;
    const char *o = "{\"png\": {}}";
    if (bk_img_encode(r, m, o, strlen(o), NULL, &png, &len) != BK_OK) return 1;
    BkImgDecoded back;
    if (bk_img_decode(png, len, NULL, 0, NULL, &back) != BK_OK) return 1;
    uint8_t value[32];
    int ok = bk_img_meta_find_text(back.meta, "Comment", 7, &at) == 1
             && bk_img_meta_text(back.meta, at, BK_IMG_TEXT_VALUE, value, sizeof value, &n) == BK_OK
             && n == 17 && memcmp(value, "made by image_lab", 17) == 0;
    bk_img_meta_fields(back.meta, &f);
    ok = ok && f.density_x == 11811 && f.density_unit == BK_IMG_DENSITY_METER;          /* PNG stores metres */

    bk_img_raster_free(back.raster);
    bk_img_meta_free(back.meta);
    bk_buffer_free(png, len);
    bk_img_meta_free(m);
    bk_img_raster_free(r);
    return ok ? 0 : 1;
}
```

## Controls: threads, cancelling and progress

Long calls take a control: how many threads to use (0, the default, is one per core), a cancel flag any thread may
set, and, for batch runs, progress counts any thread may read. Results never depend on the thread count: work is
always cut the same way, so one thread and sixteen give the same bytes. A cancelled call stops soon after the flag
is set and gives the kind `cancelled` (`ErrorKind::Cancelled`, `BK_ERR_CANCELLED`, `imaging.Cancelled`); a call
given a control whose flag is already set does not start.

In Rust, the options carry the threads (`threads` fields, `EncodeOptions::with_threads`) and the cancel flag
(`cancel: Option<Arc<AtomicBool>>` in filter, adjustment, apply and run options); a `Runner` does the same for
your own work. In C and Python one control object holds all three, and is safe to share between threads.

```python
import threading
from brightkiln import imaging

big = imaging.Raster.new(3000, 3000, imaging.RGB8)
ctl = imaging.Control(threads=2)
threading.Timer(0.01, ctl.cancel).start()          # another thread cancels
try:
    big.gaussian_blur(sigma_x=80, method="exact", control=ctl)
except imaging.Cancelled:
    print("cancelled")
ctl.reset()                                        # the flag stays set until reset
small = imaging.Raster.new(64, 64, imaging.RGB8).gaussian_blur(sigma_x=2, control=ctl)
```

```rust
use brightkiln::imaging::filter::{gaussian_blur, FilterOptions, GaussianBlur};
use brightkiln::imaging::{ErrorKind, PixelFormat, Raster};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

let stop = Arc::new(AtomicBool::new(false));
let base = FilterOptions { threads: 2, cancel: Some(stop.clone()), ..Default::default() };
let blur = GaussianBlur { base, ..GaussianBlur::new(2.0) };
let r = Raster::new(64, 64, PixelFormat::RGB8).unwrap();

stop.store(true, Ordering::Relaxed); // any thread may do this, at any time
assert_eq!(gaussian_blur(&r, &blur).unwrap_err().kind, ErrorKind::Cancelled); // already set: it does not start
stop.store(false, Ordering::Relaxed);
assert!(gaussian_blur(&r, &blur).is_ok());
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkControl *ctl = NULL;
    if (bk_control_new(&ctl) != BK_OK) return 1;
    bk_control_set_threads(ctl, 2);
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    if (bk_img_raster_new(64, 64, &rgb, &r) != BK_OK) return 1;
    const char *blur = "{\"gaussian_blur\": {\"sigma_x\": 2}}";

    bk_control_cancel(ctl);                    /* any thread may do this, at any time */
    BkImgImage out;
    int32_t code = bk_img_apply(r, NULL, blur, strlen(blur), NULL, ctl, &out);
    int ok = code == BK_ERR_CANCELLED;             /* already set: the call does not start */

    bk_control_reset(ctl);
    ok = ok && bk_img_apply(r, NULL, blur, strlen(blur), NULL, ctl, &out) == BK_OK;
    bk_img_raster_free(out.raster);
    bk_img_meta_free(out.meta);
    bk_img_raster_free(r);
    bk_control_free(ctl);
    return ok ? 0 : 1;
}
```

Decoders and encoders check the flag only before they start (the codecs take no cancel flag); filters,
adjustments, resampling, conversion, quantizing, pipelines and batch runs check it as they go.

## Operations

Every operation is a step: blurs, sharpening, convolution, median, morphology, noise and edges; resizing,
cropping, padding, rotating and affine transforms; tone and colour adjustments, levels and curves, auto levels and
equalizing; alpha; converting and quantizing; overlays; orientation; metadata edits. In Rust each is a function
(`filter::gaussian_blur`, `resample::resize`, `adjust::levels`, ...) and a `Step` variant; in C, `bk_img_apply`
runs one step given as its text; in Python each step is a `Raster` method with the step's keys as keyword
arguments. A step does exactly what calling its function does, so the three agree to the byte.

```rust
use brightkiln::imaging::batch::{Pipeline, Step};
use brightkiln::imaging::filter::{self, GaussianBlur};
use brightkiln::imaging::{PixelFormat, Raster};

let mut r = Raster::new(40, 30, PixelFormat::RGBA8).unwrap();
r.set_pixel(20, 15, [1.0, 1.0, 1.0, 1.0]);
let blur = GaussianBlur { sigma_x: 2.0, sigma_y: 2.0, ..Default::default() };
let a = filter::gaussian_blur(&r, &blur).unwrap();

// the same as a step, from its text (what C and Python send)
let step = Step::from_text(r#"{"gaussian_blur": {"sigma_x": 2, "sigma_y": 2}}"#, &Default::default(), &mut Default::default())
    .unwrap();
let b = Pipeline::new().then(step).apply(&r, &Default::default(), &Default::default()).unwrap();
assert_eq!(a, b.raster);
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    if (bk_img_raster_new(40, 30, &rgba, &r) != BK_OK) return 1;
    float white[4] = {1, 1, 1, 1}, spread[4];
    bk_img_raster_set_pixel(r, 20, 15, white);

    const char *blur = "{\"gaussian_blur\": {\"sigma_x\": 2, \"sigma_y\": 2}}";
    const char *small = "{\"resize\": {\"long_edge\": 20}}";
    BkImgImage soft, out;
    if (bk_img_apply(r, NULL, blur, strlen(blur), NULL, NULL, &soft) != BK_OK) return 1;
    bk_img_raster_get_pixel(soft.raster, 22, 15, spread);
    if (bk_img_apply(soft.raster, soft.meta, small, strlen(small), NULL, NULL, &out) != BK_OK) return 1;
    uint32_t w = 0, h = 0;
    bk_img_raster_info(out.raster, &w, &h, NULL);

    bk_img_raster_free(out.raster);
    bk_img_meta_free(out.meta);
    bk_img_raster_free(soft.raster);
    bk_img_meta_free(soft.meta);
    bk_img_raster_free(r);
    return spread[3] > 0 && w == 20 && h == 15 ? 0 : 1;
}
```

```python
from brightkiln import imaging

r = imaging.Raster.new(40, 30, imaging.RGBA8)
r.set_pixel(20, 15, (1.0, 1.0, 1.0, 1.0))
a = r.gaussian_blur(sigma_x=2, sigma_y=2)
b = r.apply({"gaussian_blur": {"sigma_x": 2, "sigma_y": 2}})        # any step as a dict (or its JSON text)
assert a.tobytes() == b.tobytes()

small = r.resize(long_edge=20).sharpen().levels(master={"in_black": 0.1})
print(imaging.step_names()[:6])                       # every step the library has, in order
print(imaging.normalize_step('{"resize": {"long_edge": 20, "only_shrink": false}}'))
```

Keys left out take their defaults, those of the options struct (`GaussianBlur::default()` has both sigmas 1, so
`sigma_y` is given here too); `normalize_step` (`bk_img_step_normalize`, `Step::to_text`) shows what a step reads
as.

### Steps that need pictures: sources

Some steps use a second picture: an overlay's image, a mask, an alpha channel from grey, an ICC profile's bytes.
In a pipeline document they are file names, read when the document is read. For one-off calls from C they come
from a sources handle by name (`bk_img_sources_add_image`, `_add_bytes`), and one-off calls never read files; in
Python, give the `Raster` (or bytes) itself as the option's value and it is passed the same way. In Rust the step's
fields hold the pictures.

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *photo = NULL, *logo = NULL;
    if (bk_img_raster_new(64, 48, &rgba, &photo) != BK_OK || bk_img_raster_new(8, 8, &rgba, &logo) != BK_OK)
        return 1;
    float white[4] = {1, 1, 1, 1};
    bk_img_raster_fill(logo, white);

    BkImgSources *src = NULL;
    if (bk_img_sources_new(&src) != BK_OK) return 1;
    if (bk_img_sources_add_image(src, "logo", 4, logo) != BK_OK) return 1;
    const char *step = "{\"overlay\": {\"image\": \"logo\", \"anchor\": \"bottom_right\", \"margin\": [2, 2], "
                       "\"opacity\": 0.8}}";
    BkImgImage out;
    int ok = bk_img_apply(photo, NULL, step, strlen(step), src, NULL, &out) == BK_OK;

    /* a name the sources do not hold is an error that names it */
    const char *missing = "{\"overlay\": {\"image\": \"nope.png\"}}";
    BkImgImage none;
    ok = ok && bk_img_apply(photo, NULL, missing, strlen(missing), src, NULL, &none) == BK_ERR_INVALID;

    bk_img_raster_free(out.raster);
    bk_img_meta_free(out.meta);
    bk_img_sources_free(src);
    bk_img_raster_free(logo);
    bk_img_raster_free(photo);
    return ok ? 0 : 1;
}
```

```rust
use brightkiln::imaging::batch::{Anchor, Overlay, Pipeline, Step};
use brightkiln::imaging::composite::Composite;
use brightkiln::imaging::{PixelFormat, Raster};

let photo = Raster::new(64, 48, PixelFormat::RGBA8).unwrap();
let mut logo = Raster::new(8, 8, PixelFormat::RGBA8).unwrap();
logo.fill([1.0; 4]);
let mut overlay = Overlay::new(logo, Anchor::BottomRight);
overlay.margin = (2, 2);
overlay.composite = Composite { opacity: 0.8, ..Composite::default() };
let p = Pipeline::new().then(Step::Overlay(Box::new(overlay)));
let out = p.apply(&photo, &Default::default(), &Default::default()).unwrap();
assert_ne!(out.raster.get_pixel(60, 44), photo.get_pixel(60, 44));
```

```python
from brightkiln import imaging

photo = imaging.Raster.new(64, 48, imaging.RGBA8)
logo = imaging.Raster.new(8, 8, imaging.RGBA8)
logo.fill((1, 1, 1, 1))
out = photo.overlay(image=logo, anchor="bottom_right", margin=[2, 2], opacity=0.8)
assert out.get_pixel(60, 44) != photo.get_pixel(60, 44)
```

Operations on two images and operations that give data have their own calls: `blend` and `composite`, `histogram`,
`auto_levels_settings` (the levels auto levels would apply, as a levels step), `edges` (magnitude and direction),
`quantize` (one palette for several images) and the fixed palettes.

## Animations and pages

An animation (`AnimatedRaster`, `BkImgAnim *`, `Animation`) is a canvas with frames placed on it, each with its
delay, disposal and blending, a play count and a background. `decode_animated` reads GIF, APNG and animated WebP
(any other file gives one frame), `canvases` composes every full canvas, `from_canvases` builds the frames back
from full pictures (each cut to what changed), and `encode_animated` writes GIF, APNG or WebP. APNG and WebP
choose for each frame the smallest of the frame as given or the changed rectangle (`frame_layout`, on by default).
A pipeline run on an animation works on its composed canvases and rebuilds the frames, so a blur or an adjustment
is exact.

```python
from brightkiln import imaging

frames = []
for i in range(4):
    c = imaging.Raster.new(32, 32, imaging.RGBA8)
    c.fill((0.1, 0.1, 0.3, 1))
    c.write(bytes([255, 200, 0, 255]) * 64, rect=(i * 8, 12, 8, 8))   # a square moving right
    frames.append(c)
anim = imaging.Animation.from_canvases(frames, [(1, 10)] * 4, crop=True)
gif = imaging.encode_animated(anim, "gif")
back = imaging.decode_animated(gif).animation
assert len(back) == 4
assert back.canvases()[3].tobytes() == frames[3].tobytes()
```

```rust
use brightkiln::imaging::{self, AnimatedRaster, Delay, EncodeOptions, Format, PixelFormat, Raster};
use brightkiln::Rect;

let frames: Vec<Raster> = (0..4)
    .map(|i| {
        let mut c = Raster::new(32, 32, PixelFormat::RGBA8).unwrap();
        c.fill([0.1, 0.1, 0.3, 1.0]);
        let square = [255, 200, 0, 255].repeat(64);
        c.write_rect(Rect { x: i * 8, y: 12, w: 8, h: 8 }, PixelFormat::RGBA8, &square, 32).unwrap(); // moving right
        c
    })
    .collect();
let pictures = frames.iter().map(|f| (f.clone(), Delay { num: 1, den: 10 }));
let anim = AnimatedRaster::from_canvases(pictures, true).unwrap();
let gif = imaging::encode_animated(&anim, &EncodeOptions::for_format(Format::Gif).unwrap()).unwrap();
let back = imaging::decode_animated(&gif, &Default::default()).unwrap().animation;
assert_eq!(back.frames.len(), 4);
let last = back.canvases(&Default::default()).unwrap().last().unwrap().unwrap();
assert_eq!(last.to_bytes(), frames[3].to_bytes());
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *frames[4] = {0};
    BkImgFrame delays[4];
    memset(delays, 0, sizeof delays);
    float blue[4] = {0.1f, 0.1f, 0.3f, 1};
    uint8_t square[8 * 8 * 4];
    for (int i = 0; i < 64; i++) memcpy(square + 4 * i, "\xff\xc8\x00\xff", 4);
    for (uint32_t i = 0; i < 4; i++) {
        BkImgRect at = {i * 8, 12, 8, 8};                                        /* a square moving right */
        if (bk_img_raster_new(32, 32, &rgba, &frames[i]) != BK_OK || bk_img_raster_fill(frames[i], blue) != BK_OK) return 1;
        if (bk_img_raster_write(frames[i], &at, &rgba, square, sizeof square, 0) != BK_OK) return 1;
        delays[i].delay_num = 1, delays[i].delay_den = 10;
    }
    BkImgAnim *anim = NULL;
    const BkImgRaster *const *pictures = (const BkImgRaster *const *)frames;
    if (bk_img_anim_from_canvases(pictures, delays, 4, 1, &anim) != BK_OK) return 1;

    uint8_t *gif = NULL;
    size_t len = 0;
    const char *o = "{\"gif\": {}}";
    if (bk_img_encode_animated(anim, o, strlen(o), NULL, &gif, &len) != BK_OK) return 1;
    BkImgDecodedAnim back;
    if (bk_img_decode_animated(gif, len, NULL, 0, NULL, &back) != BK_OK) return 1;
    BkImgAnimInfo info;
    bk_img_anim_info(back.anim, &info);
    BkImgRaster *last = NULL;
    if (bk_img_anim_compose(back.anim, 3, NULL, 0, NULL, &last) != BK_OK) return 1;
    int ok = info.frames == 4 && bk_img_raster_equal(last, frames[3]) == 1;

    bk_img_raster_free(last);
    bk_img_anim_free(back.anim);
    bk_buffer_free(gif, len);
    bk_img_anim_free(anim);
    for (int i = 0; i < 4; i++) bk_img_raster_free(frames[i]);
    return ok ? 0 : 1;
}
```

TIFF files can hold several pages: `tiff_pages` lists them, decoding with `{"page": i}` reads one, and
`encode_pages` (`tiff::encode_pages`, `bk_img_tiff_encode_pages`) writes several.

## Pipelines

A pipeline is a list of steps applied in order to an image, or to every composed canvas of an animation. Build one
in code, or read it from a `brightkiln_pipeline` document; write it back with `to_text` / `save`. The document is
the same in every language, so a pipeline saved from Python runs from C or Rust unchanged.

```json
{
  "format": "brightkiln_pipeline",
  "version": 1,
  "steps": [
    {"auto_orient": {}},
    {"resize": {"long_edge": 1200, "only_shrink": true}},
    {"overlay": {"image": "logo.png", "anchor": "bottom_right", "margin": [16, 16], "opacity": 0.8}},
    {"meta": {"keep_only": ["icc"]}}
  ]
}
```

Reading is strict: an unknown key, a wrong type, a value outside the range its operation takes, an unknown step or
format is an error with its line, column and the path to the value. Relative paths are joined to a base folder
(`load` uses the document's own); pictures a step names are read when the document is read, from a sources handle
first (C), the `pictures` given (Python) or disk.

```rust
use brightkiln::imaging::batch::{Pipeline, Size, Step};
use brightkiln::imaging::{PixelFormat, Raster};

let text = r#"{"format": "brightkiln_pipeline", "version": 1, "steps": [
    {"resize": {"long_edge": 32}},
    {"brightness_contrast": {"contrast": 1.2}}
]}"#;
let p = Pipeline::from_text(text, &Default::default()).unwrap();
assert!(matches!(p.steps[0], Step::Resize { size: Size::LongEdge(32), .. }));

let photo = Raster::new(64, 40, PixelFormat::RGB8).unwrap();
let out = p.apply(&photo, &Default::default(), &Default::default()).unwrap();
assert_eq!((out.raster.width(), out.raster.height()), (32, 20));

// written back in its normal form, read back equal
let again = Pipeline::from_text(&p.to_text("".as_ref()).unwrap(), &Default::default()).unwrap();
assert_eq!(again, p);

// an error names the place
let bad = r#"{"format": "brightkiln_pipeline", "version": 1, "steps": [{"resize": {"long_edge": -3}}]}"#;
let e = Pipeline::from_text(bad, &Default::default()).unwrap_err();
println!("{e}"); // line 1, column ..: steps[0].resize.long_edge: expected a whole number ...
assert!(e.to_string().contains("steps[0].resize.long_edge: expected a whole number"));
```

```python
from brightkiln import imaging, data

p = imaging.Pipeline().then("resize", long_edge=32).then("brightness_contrast", contrast=1.2)
out = p.apply(imaging.Raster.new(64, 40, imaging.RGB8))
assert out.size == (32, 20)

text = p.to_text()
assert imaging.Pipeline.from_text(text).names() == ["resize", "brightness_contrast"]

try:
    imaging.Pipeline([{"resize": {"long_edge": -3}}])
except data.DataError as e:
    print(e.line, e.column, e.path, e.message)
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    const char *doc = "{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": ["
                      "{\"resize\": {\"long_edge\": 32}}, {\"brightness_contrast\": {\"contrast\": 1.2}}]}";
    BkImgPipeline *p = NULL;
    if (bk_img_pipeline_from_text(doc, strlen(doc), NULL, 0, NULL, &p) != BK_OK) return 1;

    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *photo = NULL;
    if (bk_img_raster_new(64, 40, &rgb, &photo) != BK_OK) return 1;
    BkImgImage out;
    if (bk_img_pipeline_apply(p, photo, NULL, NULL, 0, NULL, &out) != BK_OK) return 1;
    uint32_t w, h;
    BkImgPixelFormat f;
    bk_img_raster_info(out.raster, &w, &h, &f);
    printf("%ux%u\n", w, h); /* 32x20 */

    /* an error in the text: BK_ERR_INVALID of kind BK_IMG_E_TEXT, placed by bk_data_error_* */
    const char *bad = "{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": [{\"resize\": {\"long_edge\": -3}}]}";
    BkImgPipeline *q = NULL;
    int32_t code = bk_img_pipeline_from_text(bad, strlen(bad), NULL, 0, NULL, &q);
    uint32_t kind = 0;
    uint8_t has_offset = 0;
    uint64_t offset = 0;
    bk_img_error(&kind, &has_offset, &offset);
    uint32_t line = 0, column = 0;
    uint64_t at = 0;
    bk_data_error_position(&line, &column, &at);
    printf("%d %u line %u column %u\n", code, kind, line, column);
    int ok = w == 32 && h == 20 && code == BK_ERR_INVALID && kind == BK_IMG_E_TEXT && line == 1;

    bk_img_raster_free(out.raster);
    bk_img_meta_free(out.meta);
    bk_img_raster_free(photo);
    bk_img_pipeline_free(p);
    return ok ? 0 : 1;
}
```

### Custom steps

A step of your own code runs inside a pipeline like any other: `Step::Custom` in Rust, a `BkImgCustomStep` (a
`run` function, a `release` function and a `user` pointer) in C, any function of `(raster, meta)` in Python. It
gets the image and gives a new one (or the same); an error fails the step with its message. In a batch run it may
be called on several threads at once, for different images, so it must be safe to call that way (Python's take the
interpreter lock, one call at a time). A pipeline with a custom step has no text form.

```python
from brightkiln import imaging

def stamp(raster, meta):
    out = raster.copy()
    out.set_pixel(0, 0, (1, 0, 0, 1))
    return out

p = imaging.Pipeline().then("resize", exact=[16, 16]).custom(stamp, "stamp")
out = p.apply(imaging.Raster.new(32, 32, imaging.RGBA8))
assert p.names() == ["resize", "stamp"] and out.get_pixel(0, 0) == (1.0, 0.0, 0.0, 1.0)
```

```rust
use brightkiln::imaging::batch::{CustomStep, Pipeline, Size, Step};
use brightkiln::imaging::{PixelFormat, Raster};

let stamp = CustomStep::new("stamp", |mut r: Raster, meta| {
    r.set_pixel(0, 0, [1.0, 0.0, 0.0, 1.0]);
    Ok((r, meta))
});
let small = Step::from_text(r#"{"resize": {"exact": [16, 16]}}"#, &Default::default(), &mut Default::default()).unwrap();
assert!(matches!(small, Step::Resize { size: Size::Exact(16, 16), .. }));
let p = Pipeline::new().then(small).then(Step::Custom(stamp));
let photo = Raster::new(32, 32, PixelFormat::RGBA8).unwrap();
let out = p.apply(&photo, &Default::default(), &Default::default()).unwrap();
assert_eq!(p.steps[1].name(), "stamp");
assert_eq!(out.raster.get_pixel(0, 0), Some([1.0, 0.0, 0.0, 1.0]));
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

static int32_t stamp(void *user, const BkImgRaster *raster, const BkImgMeta *meta, BkImgImage *out) {
    (void)user, (void)meta;
    float red[4] = {1, 0, 0, 1};
    int32_t code = bk_img_raster_clone(raster, &out->raster);   /* out->meta stays null: the input's is kept */
    return code != BK_OK ? code : bk_img_raster_set_pixel(out->raster, 0, 0, red);
}

int main(void) {
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *photo = NULL;
    BkImgPipeline *p = NULL;
    const char *small = "{\"resize\": {\"exact\": [16, 16]}}";
    BkImgCustomStep step = {stamp, NULL, NULL};
    if (bk_img_raster_new(32, 32, &rgba, &photo) != BK_OK || bk_img_pipeline_new(&p) != BK_OK) return 1;
    if (bk_img_pipeline_insert_step(p, 0, small, strlen(small), NULL) != BK_OK) return 1;
    if (bk_img_pipeline_insert_custom(p, 1, "stamp", 5, &step) != BK_OK) return 1;

    BkImgImage out;
    float px[4];
    if (bk_img_pipeline_apply(p, photo, NULL, NULL, 0, NULL, &out) != BK_OK) return 1;
    bk_img_raster_get_pixel(out.raster, 0, 0, px);
    bk_img_raster_free(out.raster);
    bk_img_meta_free(out.meta);
    bk_img_pipeline_free(p);
    bk_img_raster_free(photo);
    return px[0] == 1 && px[1] == 0 ? 0 : 1;
}
```

In C, `run` gets handles it must not free (they live only during the call), and gives new handles through its
`BkImgImage *out` (a null raster or meta keeps the input's); `bk_img_set_error` gives its failure a kind and a
message. `release` is called once with `user` when the last pipeline or batch holding the step is freed. The
[C API guide](c-api.md#imaging) has a complete example.

## Batch runs

A batch runs a pipeline over many inputs and writes the results. Inputs are files, folders (with a selection by
extension, glob, size and depth), file bytes, rasters and animations; outputs go into a folder, named by a
template (`{stem}_{width}.{ext}`, `{dir}`, `{index}`, ...), or stay in memory in the report. The output format is
the input's by default, or chosen by `output_format` (one format for all, or by the input's format with a
fallback). `existing` says what to do when a file is there already (`replace`, `skip`, `skip_up_to_date`,
`error`), and `open` how inputs are read.

Before anything is decoded the run plans every item: its format, its output name, names that would collide
(ignoring ASCII case, as the Mac's and Windows' disks do), files that exist, and outputs that would write over an
input. Then items run on worker threads, admitted in order while they fit the memory budget
(`max_in_flight_bytes`) and the count (`in_flight`), and are written in order. Files are written under a temporary
name and renamed when done, so a failure or a cancel never leaves a partial file. A run never panics or throws for
a bad item: it gives a report with a result per item, in order.

Run options are `in_flight`, `max_in_flight_bytes`, `stop_on_error` and `dry_run` (plan only, or decode and run
without writing); threads, the cancel flag and progress come from the control. `on_item` is called with each item's
final result, in item order, on the calling thread; from C and Python its return value can cancel the run.

A batch is built in code (inputs in memory have no text form) or read from a `brightkiln_batch` document, which
adds `inputs`, `output`, `output_format`, `existing` and `open` to the pipeline's `steps`. A batch built in code
sets those keys (and `animation_in`, `animation_out`) as the document writes them: Rust through its fields, C with
`bk_img_batch_set_settings(batch, "{\"existing\": \"skip\"}", len)` (and `bk_img_batch_settings` to read them),
Python with `batch.existing = "skip"`, `batch.output_format = {"fixed": {"webp": {}}}` or
`batch.set_settings(existing="skip", ...)` (0.36):

```python
import os
from brightkiln import imaging

os.makedirs("photos")
for i, (w, h) in enumerate([(120, 80), (80, 120), (64, 64)]):
    r = imaging.Raster.new(w, h, imaging.RGB8)
    r.fill((i / 3, 0.5, 0.8))
    imaging.save(f"photos/p{i}.png", r)

doc = """{
  "format": "brightkiln_batch",
  "version": 1,
  "inputs": [{"folder": {"path": "photos", "select": {"extensions": ["png"]}}}],
  "steps": [{"resize": {"long_edge": 40}}],
  "output": {"folder": {"path": "thumbs", "template": "{stem}_{width}x{height}.{ext}"}},
  "output_format": {"fixed": {"webp": {"lossy": {"quality": 80}}}},
  "existing": "replace"
}"""
batch = imaging.Batch.from_text(doc)
ctl = imaging.Control()

def show(item):
    p = ctl.progress                        # readable from any thread while the run goes
    print(f"item {item.index + 1} of {p.total}, {item.name}: {item.status}")

report = batch.run(control=ctl, on_item=show)
print(report.summary)                       # 3 items: 3 done
assert sorted(os.listdir("thumbs")) == ["p0_40x27.webp", "p1_27x40.webp", "p2_40x40.webp"]

# cancelled from on_item after the first item: the rest are not written
report = imaging.Batch.from_text(doc.replace('"thumbs"', '"cut"')).run(
    on_item=lambda item: item.index == 0, in_flight=1)
assert report.cancelled and report.totals.done >= 1 and report.totals.not_run >= 1
assert len(os.listdir("cut")) == report.totals.done
```

```rust
use brightkiln::imaging::batch::{Batch, Input, ItemStatus, Output, Pipeline, Progress, RunOptions, Size, Step};
use brightkiln::imaging::{PixelFormat, Raster};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

let pipeline = Pipeline::new().then(Step::Resize { size: Size::LongEdge(40), only_shrink: false,
    options: Default::default() });
let mut batch = Batch::new(pipeline, Output::Memory);
for (i, (w, h)) in [(120, 80), (80, 120), (64, 64)].into_iter().enumerate() {
    let raster = Raster::new(w, h, PixelFormat::RGB8).unwrap();
    batch = batch.input(Input::Image { name: format!("p{i}.png"), raster, meta: Default::default() });
}

let progress = Arc::new(Progress::new());
let p = progress.clone();
let o = RunOptions {
    on_item: Some(Arc::new(move |item| {
        let s = p.snapshot();
        println!("item {} of {}, {}: {:?}", item.index + 1, s.total, item.name, item.status);
    })),
    progress: progress.clone(),
    ..Default::default()
};
let report = batch.run(&o);
assert_eq!(report.summary(), "3 items: 3 done");
let out = &report.items[1].outputs[0];
assert_eq!((out.width, out.height, out.bytes.is_some()), (27, 40, true));

// cancelled after the first item: a flag the callback sets
let cancel = Arc::new(AtomicBool::new(false));
let c = cancel.clone();
let o = RunOptions {
    in_flight: 1,
    cancel: Some(cancel.clone()),
    on_item: Some(Arc::new(move |item| if item.index == 0 { c.store(true, Ordering::Relaxed) })),
    ..Default::default()
};
let report = batch.run(&o);
assert!(report.cancelled && matches!(report.items[0].status, ItemStatus::Done));
assert!(report.items.iter().any(|i| matches!(i.status, ItemStatus::NotRun)));
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

typedef struct {
    BkControl *ctl;
    size_t stop_after; /* cancel once this item is final */
} Watch;

/* called in item order, on the thread that called bk_img_batch_run */
static int32_t on_item(void *user, const BkImgItem *item) {
    Watch *w = user;
    BkImgProgress p;
    bk_control_progress(w->ctl, &p);
    printf("item %zu of %zu, %.*s: %u\n", item->index + 1, p.total, (int)item->name_len, item->name, item->status);
    return item->index == w->stop_after; /* non-zero cancels the run */
}

int main(void) {
    const char *doc = "{\"format\": \"brightkiln_batch\", \"version\": 1, \"steps\": [{\"resize\": {\"long_edge\": 40}}], \"output\": \"memory\"}";
    BkImgBatch *b = NULL;
    if (bk_img_batch_from_text(doc, strlen(doc), NULL, 0, NULL, &b) != BK_OK) return 1;
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    uint32_t sizes[3][2] = {{120, 80}, {80, 120}, {64, 64}};
    for (int i = 0; i < 3; i++) {
        BkImgRaster *r = NULL;
        char name[8];
        int n = snprintf(name, sizeof name, "p%d.png", i);
        if (bk_img_raster_new(sizes[i][0], sizes[i][1], &rgb, &r) != BK_OK) return 1;
        if (bk_img_batch_add_input_raster(b, name, (size_t)n, r, NULL) != BK_OK) return 1;
        bk_img_raster_free(r); /* the batch keeps its own copy */
    }
    BkControl *ctl = NULL;
    bk_control_new(&ctl);
    Watch all = {ctl, 99};
    BkImgReport *rep = NULL;
    if (bk_img_batch_run(b, NULL, 0, ctl, on_item, &all, &rep) != BK_OK) return 1;
    BkImgTotals t;
    bk_img_report_totals(rep, &t);
    BkImgOutput o;
    bk_img_report_item_output(rep, 1, 0, &o);
    int ok = t.done == 3 && o.width == 27 && o.height == 40;
    bk_img_report_free(rep);

    Watch first = {ctl, 0};
    const char *one = "{\"in_flight\": 1}";
    if (bk_img_batch_run(b, one, strlen(one), ctl, on_item, &first, &rep) != BK_OK) return 1;
    bk_img_report_totals(rep, &t);
    ok = ok && t.cancelled && t.done >= 1 && t.not_run >= 1;
    bk_img_report_free(rep);
    bk_control_reset(ctl); /* the cancel flag stays set after the run */

    bk_control_free(ctl);
    bk_img_batch_free(b);
    return ok ? 0 : 1;
}
```

Items cancelled before they were written report `not_run`; with more than one item in flight, items already
running when the flag is set may still finish. A control's flag stays set after a run cancelled through it:
reset it before running again.

### Reports

A report holds each item's result (its status: `done`, `skipped` with a reason, `failed` with the error and the
step and frame it came from, `not_run`; or `planned` / `processed` in a dry run), its outputs (name, path, format,
size, and the bytes of a memory output), its warnings, the totals, a one-line summary and the run's own problems
(an input folder that cannot be listed, say). `to_text` / `save` write it as a `brightkiln_report` document, with
paths relative to a folder, for other programs to read.

```python
from brightkiln import imaging

batch = imaging.Batch(imaging.Pipeline([{"resize": {"exact": [8, 8]}}]))
batch.add_input(imaging.Raster.new(16, 16, imaging.RGB8), name="good.png")
batch.add_input(b"not an image", name="bad.png")
report = batch.run()
print(report.summary)                                 # 2 items: 1 done, 1 failed
good, bad = report.items
assert good.status == "done" and good.outputs[0].data[:4] == b"\x89PNG"
assert bad.status == "failed" and bad.error_kind == "format"
print(report.to_text().splitlines()[1])               #   "format": "brightkiln_report",
```

```rust
use brightkiln::imaging::batch::{Batch, Input, ItemStatus, Output, Pipeline, Step};
use brightkiln::imaging::{ErrorKind, ImageMeta, PixelFormat, Raster};

let small = Step::from_text(r#"{"resize": {"exact": [8, 8]}}"#, &Default::default(), &mut Default::default()).unwrap();
let mut batch = Batch::new(Pipeline::new().then(small), Output::Memory);
let raster = Raster::new(16, 16, PixelFormat::RGB8).unwrap();
batch.inputs.push(Input::Image { name: "good.png".into(), raster, meta: ImageMeta::default() });
batch.inputs.push(Input::Bytes { name: "bad.png".into(), bytes: b"not an image".to_vec() });
let report = batch.run(&Default::default());
println!("{}", report.summary()); // 2 items: 1 done, 1 failed
let (good, bad) = (&report.items[0], &report.items[1]);
assert_eq!(good.status, ItemStatus::Done);
assert!(good.outputs[0].bytes.as_ref().unwrap().starts_with(b"\x89PNG"));
assert!(matches!(&bad.status, ItemStatus::Failed(e) if e.kind == ErrorKind::Format));
assert!(report.to_text("".as_ref()).contains("brightkiln_report"));
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    BkImgPipeline *p = NULL;
    BkImgBatch *batch = NULL;
    BkImgReport *report = NULL;
    const char *small = "{\"resize\": {\"exact\": [8, 8]}}";
    if (bk_img_raster_new(16, 16, &rgb, &r) != BK_OK || bk_img_pipeline_new(&p) != BK_OK) return 1;
    if (bk_img_pipeline_insert_step(p, 0, small, strlen(small), NULL) != BK_OK || bk_img_batch_new(p, &batch) != BK_OK) return 1;
    if (bk_img_batch_add_input_raster(batch, "good.png", 8, r, NULL) != BK_OK) return 1;
    if (bk_img_batch_add_input_bytes(batch, "bad.png", 7, (const uint8_t *)"not an image", 12) != BK_OK) return 1;
    if (bk_img_batch_run(batch, NULL, 0, NULL, NULL, NULL, &report) != BK_OK) return 1;

    uint8_t line[128];
    size_t n = 0;
    bk_img_report_summary(report, line, sizeof line, &n);
    printf("%.*s\n", (int)n, (const char *)line);                 /* 2 items: 1 done, 1 failed */
    BkImgItem good, bad;
    if (bk_img_report_item(report, 0, &good) != BK_OK || bk_img_report_item(report, 1, &bad) != BK_OK) return 1;
    printf("%.*s: %.*s\n", (int)bad.name_len, (const char *)bad.name, (int)bad.error_len, (const char *)bad.error);
    int ok = good.status == BK_IMG_ITEM_DONE && bad.status == BK_IMG_ITEM_FAILED && bad.error_kind == BK_IMG_E_FORMAT;

    uint8_t *png = NULL;
    size_t len = 0;
    ok = ok && bk_img_report_item_output_bytes(report, 0, 0, &png, &len) == BK_OK && memcmp(png, "\x89PNG", 4) == 0;
    bk_buffer_free(png, len);
    bk_img_report_free(report);
    bk_img_batch_free(batch);
    bk_img_pipeline_free(p);
    bk_img_raster_free(r);
    return ok ? 0 : 1;
}
```

## Colour management

A raster's values mean colours only through a colour profile: sRGB's code 255 red is a less saturated red than
Display P3's. brightkiln keeps the profile an image file holds in its metadata (`ImageMeta::icc`, PNG's colour
chunks) and never applies it unless asked, so every decode, operation and encode works on the stored values as
before. When colours must be carried from one profile to another, `imaging::color` reads ICC profiles and converts
between them.

**Profiles.** `Profile` reads ICC version 2 and 4 profiles of the two kinds screens, cameras and image files use
most: RGB matrix/TRC (three colorants and three tone curves) and grey TRC. Other kinds (lookup tables, CMYK, Lab,
device links) are refused with a format error; `ProfileInfo::read` (`bk_img_icc_header`,
`imaging.profile_header`) describes any profile without refusing it, so it can be kept as it is. sRGB, linear sRGB
and Display P3 are built in, and `Profile::rgb` / `Profile::grey` build others from chromaticities and a curve
(`Curve`: gamma, sampled, or an ICC parametric function), written as ICC version 4 profiles that `Profile::icc`
gives back to embed. `Profile::from_meta` finds an image's profile from its metadata (the ICC profile, else the sRGB
chunk, else gamma and chromaticities). Two profiles are equal when they map colours the same way, whatever their
names.

**Transforms.** A `Transform` maps colours from one profile to another by the relative colorimetric intent: each
sample decoded by its source curve, through the two colorant matrices, encoded by the destination's curve; colours
outside the destination clip. It runs on whole rasters (`apply`, on threads) or packed pixels in place
(`apply_pixels`), and gives exactly what its documented rule gives, code for code (checked against an independent
reference, and against Little CMS within one code). The `convert_profile` step does it inside pipelines and on a
raster with its metadata: from the image's own profile (or `assume`d sRGB) to `to`, embedding `to` by default.
Loading a document (`profile` in `LoadOptions`) and exporting one (`profile` in `ExportOptions`) convert the same
way; option and step text names a profile as `"srgb"`, `"linear_srgb"`, `"display_p3"` or `{"icc": "<base64>"}`.

```rust
use brightkiln::imaging::color::{Curve, Primaries, Profile, Transform};
use brightkiln::imaging::{ImageMeta, PixelFormat, Raster, Runner};

let red = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[255, 0, 0]).unwrap();
let t = Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap();
assert_eq!(t.apply(&red, &Runner::default()).unwrap().to_bytes(), vec![234, 51, 35]);

// a profile of your own, embedded in metadata and found there again
let g22 = Profile::rgb(&Primaries::SRGB, Curve::Gamma(2.2), "sRGB primaries, gamma 2.2").unwrap();
let meta = ImageMeta { icc: Some(g22.to_meta()), ..ImageMeta::default() };
assert_eq!(Profile::from_meta(&meta).unwrap(), Some(g22.clone()));
assert_eq!(Profile::parse(g22.icc()).unwrap(), g22);
```

```python
from brightkiln import imaging

red = imaging.Raster.from_bytes(1, 1, imaging.RGB8, bytes([255, 0, 0]))
t = imaging.Transform(imaging.Profile.srgb(), imaging.Profile.display_p3())
assert t.apply(red).tobytes() == bytes([234, 51, 35])
assert red.convert_profile(to=imaging.Profile.display_p3()).tobytes() == bytes([234, 51, 35])

g22 = imaging.Profile.rgb(imaging.SRGB_PRIMARIES, imaging.Curve.gamma(2.2), "sRGB primaries, gamma 2.2")
meta = imaging.Meta()
meta.icc = (g22.name, g22.icc)
assert imaging.Profile.from_meta(meta) == g22
assert imaging.profile_header(g22.icc).supported
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgProfile *srgb = NULL, *p3 = NULL, *g22 = NULL;
    if (bk_img_profile_builtin("srgb", 4, &srgb) != BK_OK) return 1;
    if (bk_img_profile_builtin("display_p3", 10, &p3) != BK_OK) return 1;
    BkImgTransform *t = NULL;
    if (bk_img_transform_new(srgb, p3, &t) != BK_OK) return 1;
    uint8_t px[4] = {255, 0, 0, 255};
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    if (bk_img_transform_apply_pixels(t, &rgba, px, sizeof px) != BK_OK) return 1;
    int ok = px[0] == 234 && px[1] == 51 && px[2] == 35;

    /* a profile of your own: sRGB's primaries and a gamma of 2.2 */
    BkImgPrimaries pr = {{0.3127, 0.3290}, {0.64, 0.33}, {0.30, 0.60}, {0.15, 0.06}};
    BkImgCurve gamma = {BK_IMG_CURVE_GAMMA, 0, {2.2, 0, 0, 0, 0, 0, 0}, NULL, 0};
    const char *name = "sRGB primaries, gamma 2.2";
    if (bk_img_profile_rgb(&pr, &gamma, name, strlen(name), &g22) != BK_OK) return 1;
    uint8_t icc[1024];
    size_t n = 0;
    if (bk_img_profile_icc(g22, icc, sizeof icc, &n) != BK_OK || n > sizeof icc) return 1;
    BkImgIccHeader h;
    if (bk_img_icc_header(icc, n, &h, NULL, 0, NULL) != BK_OK) return 1;
    ok = ok && h.supported == 1 && memcmp(h.space, "RGB ", 4) == 0;

    bk_img_transform_free(t);
    bk_img_profile_free(g22);
    bk_img_profile_free(p3);
    bk_img_profile_free(srgb);
    return ok ? 0 : 1;
}
```

Layered documents have a working profile, can be drawn in linear light, and are shown through a monitor profile:
see [the image editor](editor.md#colour).

## Errors and limits

Every failure has a kind:

| Kind | Means | Rust | C | Python |
|---|---|---|---|---|
| format | a malformed file, or something brightkiln does not support | `ErrorKind::Format` | `BK_ERR_DECODE`, `BK_IMG_E_FORMAT` | `FormatError` |
| limit | a size or memory limit passed | `ErrorKind::Limit` | `BK_ERR_LIMIT`, `BK_IMG_E_LIMIT` | `LimitError` |
| io | a file could not be read or written | `ErrorKind::Io` | `BK_ERR_IO`, `BK_IMG_E_IO` | `ImagingIOError` (an `OSError`) |
| invalid | arguments that do not fit (a rectangle outside the image, a raster a format cannot hold) | `ErrorKind::Invalid` | `BK_ERR_INVALID`, `BK_IMG_E_INVALID` | `InvalidError` (a `ValueError`) |
| cancelled | stopped through the cancel flag | `ErrorKind::Cancelled` | `BK_ERR_CANCELLED`, `BK_IMG_E_CANCELLED` | `Cancelled` |
| text | option or document text refused | `DataError` | `BK_ERR_INVALID`, `BK_IMG_E_TEXT` | `data.DataError` |

An error about a place in a file gives the byte (`ImagingError::offset`, `bk_img_error`'s offset, the exception's
`offset`); a text error gives the line, column and path to the value (`DataError`, `bk_data_error_position` /
`_path` / `_text`, `DataError.line` / `column` / `path`). In C, the message is `bk_last_error_message`, and the
record stays until the thread's next imaging call (frees leave it alone, so a garbage collector freeing a handle
between a failing call and the reading of its error keeps it). Warnings (damage skipped, data cut short with
`allow_partial`) come with the decoded image (`Opened::warnings`, `bk_img_warning_count` / `bk_img_warning`,
`Decoded.warnings`).

```python
from brightkiln import imaging, data

png = imaging.encode(imaging.Raster.new(8, 8, imaging.RGB8), "png")
try:
    imaging.decode(png[:40] + b"\0" * 8 + png[48:])
except imaging.FormatError as e:
    print(e.kind, e.offset, e.message)
try:
    imaging.decode(png, limits={"max_width": 4})
except imaging.LimitError as e:
    print(e)
try:
    imaging.encode(imaging.Raster.new(8, 8, imaging.RGB8), "jpeg", quality=101)
except data.DataError as e:
    print(e.path, e.message)
```

```rust
use brightkiln::imaging::{self, EncodeOptions, ErrorKind, Format, Limits, OpenOptions, PixelFormat, Raster};

let r = Raster::new(8, 8, PixelFormat::RGB8).unwrap();
let png = imaging::encode(&r, &Default::default(), &EncodeOptions::for_format(Format::Png).unwrap()).unwrap();
let mut damaged = png.clone();
damaged[40..48].fill(0);
let e = imaging::decode(&damaged, &OpenOptions::default()).unwrap_err();
assert_eq!(e.kind, ErrorKind::Format);
println!("{e} (at {:?})", e.offset);

let small = OpenOptions { limits: Limits { max_width: 4, ..Limits::default() }, ..OpenOptions::default() };
assert_eq!(imaging::decode(&png, &small).unwrap_err().kind, ErrorKind::Limit);
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    uint8_t *png = NULL, *none = NULL;
    size_t len = 0, no_len = 0;
    const char *o = "{\"png\": {}}", *small = "{\"limits\": {\"max_width\": 4}}", *bad = "{\"jpeg\": {\"quality\": 101}}";
    if (bk_img_raster_new(8, 8, &rgb, &r) != BK_OK || bk_img_encode(r, NULL, o, strlen(o), NULL, &png, &len) != BK_OK) return 1;

    BkImgDecoded out;
    if (bk_img_decode(png, len, small, strlen(small), NULL, &out) != BK_ERR_LIMIT) return 2;
    memset(png + 40, 0, 8);                                     /* damage it */
    if (bk_img_decode(png, len, NULL, 0, NULL, &out) != BK_ERR_DECODE) return 3;
    uint32_t kind = 0;
    uint8_t has_offset = 0, why[256];
    uint64_t offset = 0;
    bk_img_error(&kind, &has_offset, &offset);
    size_t n = bk_last_error_message(why, sizeof why);
    printf("%.*s (at %llu)\n", (int)(n < sizeof why ? n : sizeof why), (const char *)why, (unsigned long long)offset);
    if (kind != BK_IMG_E_FORMAT) return 4;

    if (bk_img_encode(r, NULL, bad, strlen(bad), NULL, &none, &no_len) != BK_ERR_INVALID) return 5;
    bk_img_error(&kind, &has_offset, &offset);                  /* option text refused: bk_data_error_* say where */
    bk_buffer_free(png, len);
    bk_img_raster_free(r);
    return kind == BK_IMG_E_TEXT ? 0 : 6;
}
```

`limits` (`Limits` in Rust) caps the width, height, pixel count, memory and metadata a file may ask for; files
from outside should be read with limits that fit what the program expects. Batch runs also cap the memory in
flight, and read inputs with the batch's `open` options.

## Where the numbers come from

The codecs and operations are written from the published format descriptions and the operations' definitions,
and are checked against reference tools in the test suite: libpng and Pillow, libjpeg-turbo and the JPEG
committee's reference decoder, libwebp (`dwebp`, `cwebp`), libtiff, giflib and gifsicle, apngdis, and Pillow,
scipy and scikit-image for filters, resampling, adjustments and whole pipelines. Results are deterministic:
the same inputs give the same bytes on every run and with any thread count, and the C and Python calls give the
Rust bytes.
