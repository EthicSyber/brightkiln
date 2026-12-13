/* editor_lab: the image editor's library from C, with no window (0.34, growing piece by piece).
 *
 *     cc -Iinclude examples/editor_lab.c -Ltarget/release -lbrightkiln -o editor_lab
 *     LD_LIBRARY_PATH=target/release ./editor_lab OUT_FOLDER [--threads N]    (DYLD_LIBRARY_PATH on macOS)
 *
 * It builds a layered document from formulas: a sky, a sun with stripes clipped to it, a group of two hills (the far
 * one through a mask) and a warming adjustment over everything. Then it flattens the document, draws a rectangle of
 * it, hides the adjustment (and counts the canvas tiles that changed), draws it with a renderer that keeps its
 * tiles, and turns it to 16 bits. Everything goes into OUT_FOLDER/document (made if missing), with a summary of the
 * layers. Then (1b1) its files, in OUT_FOLDER/files: it saves the document as scene.bkimage, reads it back (equal)
 * and its preview, exports it as a JPEG, imports flat.png as a document, and writes each layer to its own file,
 * trimmed, in layers/. Then (1b2a) a zip archive, in OUT_FOLDER/archive: lab.zip packs the flattened PNG and the
 * .bkimage file (stored, and deflated), the layer files and a note with a Unicode name, is read back and checked
 * against the files, and its entries are copied as they are into copy.zip, one renamed. Then (1b2b) OpenRaster, in
 * OUT_FOLDER/openraster: the document saved as scene.ora (what OpenRaster cannot hold baked into pixels, each change
 * a warning, printed), opened again, its layers listed and flattened into flat.png (the same picture as the
 * document's). Then (1b3b) PSD, in OUT_FOLDER/psd: the document saved as scene.psd (the warnings printed), opened
 * again with its warnings, its layers listed and flattened, and the file's flattened image decoded through
 * bk_img_open into composite.png. Then (2a1) the history, in OUT_FOLDER/history: the 8-bit document edited in five
 * named steps (a brush stroke of twelve dabs, the sun moved, an opacity slider merged into one step, the warm layer
 * hidden, the near hill removed), each step's bytes listed, then two steps undone and one redone, each with the
 * canvas tiles it changed, drawn by one renderer. Then (2a2) the session recorded as it went is saved as
 * session.json, read back and played onto the document as it was, giving the same document (flattened into
 * played.png). Then (2b) selections, in OUT_FOLDER/selection: an ellipse, a rectangle added, a lasso taken out, the
 * magic wand met with it, grown and feathered, each step's selected pixels counted (no canvas tile changes), the
 * result saved as selection.png, the warming layer masked by it (masked.png), undone and redone, and the session
 * saved as session.json and played back. Then (2c1) painting, in OUT_FOLDER/painting, inside an ellipse selected,
 * recorded with hashes: a brush stroke with pen pressure on a new layer (it grows), an eraser stroke painted live in
 * three parts (each part's tiles counted), a clone of the sun, the far hill's mask painted, a colour picked and
 * painted with an image tip, then (2c2) a bucket fill, a gradient over the sky, and shapes (a rectangle filled and
 * stroked, an ellipse, a polygon with round joins, a line with round caps); each step's changed tiles listed, the
 * result flattened into painted.png, and the session saved as session.json and played back (its hashes checked).
 * Then (2d1) geometry, in OUT_FOLDER/geometry, recorded with hashes: an ellipse selected and its bounds, the canvas
 * cropped with a margin around it, cropped to the selection (what is outside dropped), grown with the old canvas at
 * the bottom right, turned a quarter turn, mirrored, turned by 15 degrees (the canvas growing to fit) and
 * resampled; each step's canvas and bytes kept listed, the result saved as turned.png, three steps undone and one
 * redone (redone.png), and the session saved as session.json and played back. Then (2d2) layer transforms, in
 * OUT_FOLDER/transforms, recorded with hashes: the sun and its stripes moved, the stripes turned a quarter turn, the
 * hills flipped, the far hill's mask moved on its own, the sky tilted (a parallelogram) and the near hill put in
 * perspective (a quad), a rectangle of the sky moved and squeezed into a quad, the selection moved and scaled; what
 * each layer shows listed, the result saved as transformed.png, each step's bytes kept listed, three steps undone
 * and one redone (redone.png), and the session saved as session.json and played back. Then (2d3) text layers, in
 * OUT_FOLDER/text: a title and a skewed note added, edited, moved, flipped, turned with the canvas, one rasterized,
 * saved as a version 5 text.bkimage and played back. Then (2e) filters, in OUT_FOLDER/filters, recorded with hashes:
 * a soft ellipse selected, the sky blurred inside it, the far hill's mask smoothed, the sun sharpened and brightened
 * (two steps as one), a preview of the near hill's median replaced by a newer blur's preview of the view's lower half
 * (its progress, saved as preview.png) and applied; each step's changed tiles listed, the result saved as
 * filtered.png, two steps undone and one redone, and the session saved as session.json and played back. Then (3a)
 * the canvas view, in OUT_FOLDER/view: a view of 240 x 160 pixels sharing the document's render cache, an ellipse
 * selected, fitted, then rendered headless at 1/3, 1/2, 100%, 200% and 800% (the pixel grid shows) about one point
 * (zoom_*.png), at a device scale of 2 (retina_200.png), with the selection's ants at two phases (ants_0.png,
 * ants_3.png), with a user grid, the sun's bounds, two guides and a static outline (overlays.png), and after the
 * stripes are hidden, which redraws only the chunks over them (changed.png, the chunks counted); the canvas pixel
 * under the view's centre, and level 2 of the tile pyramid (level_2.png). Then (3b) the editor's UI, in OUT_FOLDER/ui:
 * a menu bar (File with a Recent submenu, Edit, View with a Zoom submenu), a context menu on the canvas viewport and
 * shortcuts (one only while the canvas has focus), driven headless from the keyboard and the pointer; the events
 * listed, three frames drawn (view_menu.png, context.png, file_menu.png), the shortcuts written as shortcuts.txt,
 * then changed from text and a colliding change refused. Then (3b2) a layer's properties in a modal dialog: the
 * name typed, the box and the slider changed from the keyboard, OK answered by a dialog that holds while a question
 * stacked over it is answered (dialog.png), then a message of the result (message.png); the events listed. Then
 * (3b2b) colours: a colour dialog at 16 bits answered from its hex and hue fields (its codes, floats and the recent
 * colours listed), and a picker at 8 bits with presets clicked on its square and a preset (picker.png). Then (4a)
 * colour, in OUT_FOLDER/color: the working profile, the document converted to Display P3 (p3.png) and drawn in linear
 * light (linear.png, linear.bkimage of version 3), a view through an sRGB display (display_srgb.png) and a swatch's
 * colour there, an export to sRGB with the profile embedded (export_srgb.png) and a profile of its own (gamma18.icc).
 * Then (4b) the image browser, in OUT_FOLDER/browser (the current folder for that section, so the paths it prints
 * are relative to it): four pictures and a folder with fixed dates in pictures/, listed by name, size and dimensions
 * (the details read on worker threads), thumbnails made twice through a disk cache in cache/ (decoded, then found on
 * disk; the cache's file names listed), and a save dialog driven headless: a name typed over an existing file, the
 * replace question answered Yes, the path and the format's text printed (POSIX: chdir, getcwd and utime). Then
 * (5a1) guides, in OUT_FOLDER/guides: three guides kept in the document, read back from guides.bkimage (version 4)
 * and guides.psd, moved by a crop (undone); a view's ruler marks (pixels along the top, millimetres down the left);
 * with snapping on, a guide dragged out of the left ruler onto the canvas's centre, the sun moved until an edge
 * meets a guide, a free transform set by numbers (turned, mirrored, widened), a colour sampled for the app, and a
 * crop box drawn with a 3:2 ratio, then set by numbers and committed (the guides moving with it); the result in
 * final.png and the steps listed.
 * examples/editor_lab.rs (Rust) and python/editor_lab.py (Python) do the same work and write the same files, byte for byte
 * (python/tests/test_editor_lab.py checks it). POSIX only (mkdir, opendir). */
#include <dirent.h>
#include <errno.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <utime.h>
#include "brightkiln.h"

#define W 320
#define H 200

static const char *out_dir;
static BkControl *ctl;
static char summary[32768];
static size_t summary_len;

static const char *BLEND_NAMES[19] = {"normal",     "multiply",   "screen",     "overlay",  "darken",
                                      "lighten",    "color_dodge", "color_burn", "hard_light", "soft_light",
                                      "difference", "exclusion",  "add",        "subtract", "divide",
                                      "hue",        "saturation", "color",      "luminosity"};
static const char *KINDS[5] = {"other", "pixels", "group", "adjustment", "text"};

/* Stops with the library's message when a call fails. */
static void check(int32_t code, const char *what) {
    if (code == BK_OK) return;
    char m[512];
    size_t n = bk_last_error_message((uint8_t *)m, sizeof m - 1);
    m[n < sizeof m - 1 ? n : sizeof m - 1] = 0;
    fprintf(stderr, "editor_lab: %s: %s (%d)\n", what, m, code);
    exit(1);
}

static const char *at(const char *rel) {
    static char buf[4096];
    snprintf(buf, sizeof buf, "%s/%s", out_dir, rel);
    return buf;
}

static void make_dir(const char *p) {
    if (mkdir(p, 0777) != 0 && errno != EEXIST) {
        fprintf(stderr, "editor_lab: cannot make %s\n", p);
        exit(1);
    }
}

static void line(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void line(const char *fmt, ...) {
    va_list a;
    va_start(a, fmt);
    int n = vsnprintf(summary + summary_len, sizeof summary - summary_len - 1, fmt, a);
    va_end(a);
    if (n > 0) summary_len += (size_t)n;
    summary[summary_len++] = '\n';
}

static void save(const char *rel, BkImgRaster *r) {
    const char *p = at(rel);
    check(bk_img_save(p, strlen(p), r, NULL, NULL, 0, ctl), rel);
    bk_img_raster_free(r);
}

static BkImgPixelFormat RGBA8 = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};

/* An RGBA picture from a formula (integer arithmetic, so every language makes the same bytes). */
static BkImgRaster *picture(int w, int h, void (*f)(int, int, uint8_t *)) {
    uint8_t *px = calloc((size_t)w * h * 4, 1);
    for (int y = 0; y < h; y++)
        for (int x = 0; x < w; x++) f(x, y, px + ((size_t)y * w + x) * 4);
    BkImgRaster *r = NULL;
    check(bk_img_raster_from_bytes((uint32_t)w, (uint32_t)h, &RGBA8, px, (size_t)w * h * 4, 0, &r), "a picture");
    free(px);
    return r;
}

static void put4(uint8_t *p, int r, int g, int b, int a) {
    p[0] = (uint8_t)r, p[1] = (uint8_t)g, p[2] = (uint8_t)b, p[3] = (uint8_t)a;
}

static void sky(int x, int y, uint8_t *p) { put4(p, x * 255 / 319, 80 + y * 100 / 199, 200 - y * 150 / 199, 255); }

static void sun(int x, int y, uint8_t *p) {
    int d = (2 * x - 95) * (2 * x - 95) + (2 * y - 95) * (2 * y - 95);
    if (d <= 95 * 95) put4(p, 255, 200, 60, 255);
}

static void stripes(int x, int y, uint8_t *p) {
    if (((x + y) / 8) % 2 == 0) put4(p, 40, 20, 120, 255);
}

static void far_hill(int x, int y, uint8_t *p) {
    int t = x % 64 - 32;
    if (y >= 20 + t * t / 40) put4(p, 30, 120, 40, 255);
}

static void near_hill(int x, int y, uint8_t *p) {
    int t = (x + 100) % 80 - 40;
    if (y >= 10 + t * t / 60) put4(p, 20, 90, 30, 255);
}

static uint64_t add_pixels(BkImgDoc *doc, uint64_t parent, size_t index, const char *name, BkImgRaster *r, int x,
                           int y) {
    BkImgNewLayer n = {parent, index, name, strlen(name)};
    uint64_t id = 0;
    check(bk_img_doc_add_pixels(doc, &n, r, x, y, &id), name);
    bk_img_raster_free(r);
    return id;
}

static void set(BkImgDoc *doc, uint64_t id, uint32_t blend, float opacity, uint8_t clip) {
    BkImgLayerInfo i;
    check(bk_img_doc_layer_info(doc, id, &i), "layer info");
    i.blend = blend, i.opacity = opacity, i.clip = clip;
    check(bk_img_doc_layer_set_info(doc, id, &i), "layer settings");
}

/* The document: five layers in the document's own stack, two in the group. */
static BkImgDoc *build(void) {
    BkImgDoc *doc = NULL;
    check(bk_img_doc_new(W, H, BK_IMG_DEPTH_U8, &doc), "the document");
    add_pixels(doc, 0, 0, "sky", picture(W, H, sky), 0, 0);
    uint64_t s = add_pixels(doc, 0, 1, "sun", picture(96, 96, sun), 200, 30);
    set(doc, s, BK_IMG_LAYER_BLEND_SCREEN, 1.0f, 0);
    uint64_t st = add_pixels(doc, 0, 2, "stripes", picture(96, 96, stripes), 200, 30);
    set(doc, st, BK_IMG_LAYER_BLEND_MULTIPLY, 0.5f, 1);
    BkImgNewLayer g = {0, 3, "hills", 5};
    uint64_t hills = 0;
    check(bk_img_doc_add_group(doc, &g, 0, &hills), "hills");
    set(doc, hills, BK_IMG_LAYER_BLEND_NORMAL, 0.875f, 0);
    uint64_t far = add_pixels(doc, hills, 0, "far hill", picture(W, 80, far_hill), 0, 120);
    static uint8_t ramp[W * 60];
    for (int y = 0; y < 60; y++)
        for (int x = 0; x < W; x++) ramp[y * W + x] = (uint8_t)(x * 255 / 319);
    BkImgPixelFormat grey = {BK_IMG_MODE_GREY, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *m = NULL;
    check(bk_img_raster_from_bytes(W, 60, &grey, ramp, sizeof ramp, 0, &m), "the ramp");
    BkImgLayerMask where = {0, 140, 1, 1};
    check(bk_img_doc_layer_set_mask(doc, far, &where, m), "the mask");
    bk_img_raster_free(m);
    add_pixels(doc, hills, 1, "near hill", picture(W, 60, near_hill), 0, 140);
    const char *hsl = "{\"hsl\": {\"hue\": 12, \"saturation\": 1.25}}";
    BkImgNewLayer a = {0, 4, "warm", 4};
    uint64_t warm = 0;
    check(bk_img_doc_add_adjustment(doc, &a, hsl, strlen(hsl), &warm), "warm");
    set(doc, warm, BK_IMG_LAYER_BLEND_NORMAL, 0.75f, 0);
    return doc;
}

/* One line per layer of the stack of `parent`, depth first, indented by group. */
static void describe(BkImgDoc *doc, uint64_t parent, int depth) {
    size_t n = 0;
    check(bk_img_doc_layer_count(doc, parent, &n), "count");
    for (size_t i = 0; i < n; i++) {
        uint64_t id = 0;
        check(bk_img_doc_layer_at(doc, parent, i, &id), "layer");
        BkImgLayerInfo li;
        check(bk_img_doc_layer_info(doc, id, &li), "info");
        char name[64];
        size_t len = 0;
        check(bk_img_doc_layer_name(doc, id, (uint8_t *)name, sizeof name, &len), "name");
        line("%*s%llu %s \"%.*s\" %s %.3f%s%s", depth * 2, "", (unsigned long long)id, KINDS[li.kind], (int)len, name,
             BLEND_NAMES[li.blend], li.opacity, li.clip ? " clipped" : "", li.has_mask ? " masked" : "");
        if (li.kind == BK_IMG_LAYER_GROUP) describe(doc, id, depth + 1);
    }
}

/* The document's files (1b1): saved, read back, exported, imported, and layer by layer. */
static void files(BkImgDoc *doc) {
    make_dir(at("files"));
    char path[4096];
    snprintf(path, sizeof path, "%s", at("files/scene.bkimage"));
    check(bk_img_doc_save(doc, path, strlen(path), NULL, 0, ctl), "save");
    BkImgLoaded back;
    check(bk_img_doc_open(path, strlen(path), NULL, 0, ctl, &back), "open");
    FILE *f = fopen(path, "rb");
    if (!f) check(BK_ERR_IO, "read scene.bkimage");
    fseek(f, 0, SEEK_END);
    long size = ftell(f);
    fseek(f, 0, SEEK_SET);
    uint8_t *file = malloc((size_t)size);
    if (!file || fread(file, 1, (size_t)size, f) != (size_t)size) check(BK_ERR_IO, "read scene.bkimage");
    fclose(f);
    line("scene.bkimage: %ld bytes, read back %s", size, bk_img_doc_equal(doc, back.doc) == 1 ? "equal" : "different");
    bk_img_doc_free(back.doc);
    BkImgRaster *prev = NULL;
    check(bk_img_doc_read_preview(file, (size_t)size, NULL, 0, &prev), "preview");
    free(file);
    uint32_t pw = 0, ph = 0;
    BkImgPixelFormat pf;
    check(bk_img_raster_info(prev, &pw, &ph, &pf), "preview");
    line("preview: %ux%u", pw, ph);
    save("files/preview.png", prev);

    const char *jpeg = "{\"format\": {\"jpeg\": {\"quality\": 90}}}";
    snprintf(path, sizeof path, "%s", at("files/scene.jpg"));
    check(bk_img_doc_export_to(doc, path, strlen(path), jpeg, strlen(jpeg), ctl), "export");

    snprintf(path, sizeof path, "%s", at("document/flat.png"));
    BkImgLoaded flat;
    check(bk_img_doc_open(path, strlen(path), NULL, 0, ctl, &flat), "import");
    size_t n = 0;
    uint64_t first = 0;
    check(bk_img_doc_layer_count(flat.doc, 0, &n), "count");
    check(bk_img_doc_layer_at(flat.doc, 0, 0, &first), "layer");
    char name[64];
    size_t len = 0;
    check(bk_img_doc_layer_name(flat.doc, first, (uint8_t *)name, sizeof name, &len), "name");
    uint32_t w = 0, h = 0, depth = 0;
    check(bk_img_doc_info(flat.doc, &w, &h, &depth), "info");
    line("imported flat.png: %zu layer \"%.*s\", %ux%u, %d-bit", n, (int)len, name, w, h,
         depth == BK_IMG_DEPTH_U16 ? 16 : 8);
    bk_img_doc_free(flat.doc);

    const char *lo = "{\"names\": \"{index:2}-{name}\", \"trim\": true}";
    snprintf(path, sizeof path, "%s", at("files/layers"));
    size_t written = 0;
    check(bk_img_doc_export_layers_to(doc, path, strlen(path), lo, strlen(lo), ctl, &written), "layers");
    line("layers: %zu files", written);
}

/* A file under the output folder, whole (free it). */
static uint8_t *slurp(const char *rel, size_t *len) {
    FILE *f = fopen(at(rel), "rb");
    if (!f) check(BK_ERR_IO, rel);
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    uint8_t *b = malloc(n > 0 ? (size_t)n : 1);
    if (!b || fread(b, 1, (size_t)n, f) != (size_t)n) check(BK_ERR_IO, rel);
    fclose(f);
    *len = (size_t)n;
    return b;
}

static int by_name(const void *a, const void *b) {
    return strcmp(*(char *const *)a, *(char *const *)b);
}

static void zadd(BkZipWriter *w, const char *name, const uint8_t *data, size_t len, const char *opts) {
    check(bk_zip_writer_add(w, name, strlen(name), data, len, opts, opts ? strlen(opts) : 0), name);
}

/* A zip archive of the files (1b2a): written, read back and checked, its names made safe, and copied raw. */
static void archive(void) {
    make_dir(at("archive"));
    enum { MAX = 64 };
    const char *names[MAX];
    char *own[MAX];
    uint8_t *data[MAX];
    size_t lens[MAX];
    int stored[MAX];
    size_t n = 0;
    names[n] = "document/flat.png", own[n] = NULL, stored[n] = 1, data[n] = slurp(names[n], &lens[n]), n++;
    names[n] = "files/scene.bkimage", own[n] = NULL, stored[n] = 0, data[n] = slurp(names[n], &lens[n]), n++;
    char *layer_files[MAX];
    size_t count = 0;
    DIR *d = opendir(at("files/layers"));
    if (!d) check(BK_ERR_IO, "files/layers");
    struct dirent *de;
    while ((de = readdir(d)) != NULL && count < MAX - 4) {
        if (de->d_name[0] != '.') layer_files[count++] = strdup(de->d_name);
    }
    closedir(d);
    qsort(layer_files, count, sizeof layer_files[0], by_name);
    for (size_t i = 0; i < count; i++) {
        char rel[512];
        snprintf(rel, sizeof rel, "files/layers/%s", layer_files[i]);
        own[n] = strdup(rel);
        names[n] = own[n], stored[n] = 0, data[n] = slurp(rel, &lens[n]), n++;
        free(layer_files[i]);
    }
    const char *note = "brightkiln editor_lab, 1b2a\n";

    BkZipWriter *w = NULL;
    check(bk_zip_writer_new(&w), "zip writer");
    zadd(w, "mimetype", (const uint8_t *)"application/x-brightkiln-lab", 28, "{\"method\": \"stored\"}");
    for (size_t i = 0; i < n; i++) {
        if (i == 2) check(bk_zip_writer_add_dir(w, "files/layers", 12, NULL, 0), "dir");
        zadd(w, names[i], data[i], lens[i], stored[i] ? "{\"method\": \"stored\"}" : "{\"level\": 9}");
    }
    zadd(w, "notes/\xc3\xbc" "ber.txt", (const uint8_t *)note, strlen(note),
         "{\"time\": [2026, 11, 26, 12, 0, 0], \"modified\": 1764158400, \"comment\": \"a note\"}");
    check(bk_zip_writer_set_comment(w, (const uint8_t *)"editor_lab", 10), "comment");
    char path[4096];
    snprintf(path, sizeof path, "%s", at("archive/lab.zip"));
    check(bk_zip_writer_save(w, path, strlen(path)), "lab.zip");
    bk_zip_writer_free(w);

    BkZipReader *r = NULL;
    check(bk_zip_reader_open(path, strlen(path), NULL, 0, &r), "open lab.zip");
    BkZipArchive a;
    check(bk_zip_reader_info(r, &a), "info");
    size_t zip_len = 0;
    free(slurp("archive/lab.zip", &zip_len));
    line("lab.zip: %zu entries, %zu bytes", a.count, zip_len);
    size_t matching = 0;
    for (size_t i = 0; i <= n; i++) {
        const char *nm = i < n ? names[i] : "notes/\xc3\xbc" "ber.txt";
        const uint8_t *want = i < n ? data[i] : (const uint8_t *)note;
        size_t want_len = i < n ? lens[i] : strlen(note);
        size_t at_i = 0;
        if (bk_zip_reader_find(r, nm, strlen(nm), &at_i) != 1) check(BK_ERR_INVALID, nm);
        uint8_t *got = NULL;
        size_t got_len = 0;
        check(bk_zip_reader_read(r, at_i, &got, &got_len), nm);
        matching += got_len == want_len && memcmp(got, want, got_len) == 0;
        bk_buffer_free(got, got_len);
    }
    line("read back: %zu files match", matching);
    size_t safe = 0;
    for (size_t i = 0; i < a.count; i++) {
        BkZipEntry e;
        check(bk_zip_reader_entry(r, i, &e), "entry");
        char buf[512];
        size_t len = 0;
        safe += bk_zip_safe_path(e.name, e.name_len, (uint8_t *)buf, sizeof buf, &len) == BK_OK;
    }
    line("safe paths: %zu of %zu", safe, a.count);

    check(bk_zip_writer_new(&w), "zip writer");
    for (size_t i = 1; i < a.count; i++) {
        BkZipEntry e;
        check(bk_zip_reader_entry(r, i, &e), "entry");
        const char *rename = strcmp(e.name, "notes/\xc3\xbc" "ber.txt") == 0 ? "notes/uber.txt" : NULL;
        check(bk_zip_writer_add_raw(w, r, i, rename, rename ? strlen(rename) : 0), "copy");
    }
    snprintf(path, sizeof path, "%s", at("archive/copy.zip"));
    check(bk_zip_writer_save(w, path, strlen(path)), "copy.zip");
    bk_zip_writer_free(w);
    size_t copy_len = 0;
    free(slurp("archive/copy.zip", &copy_len));
    line("copy.zip: %zu entries, %zu bytes", a.count - 1, copy_len);
    bk_zip_reader_free(r);
    for (size_t i = 0; i < n; i++) {
        free(data[i]);
        free(own[i]);
    }
}

/* A raster's pixels in its own format (free them). */
static uint8_t *pixels(BkImgRaster *r, size_t *len) {
    uint64_t n = 0;
    BkImgPixelFormat pf;
    check(bk_img_raster_byte_size(r, &n), "size");
    check(bk_img_raster_info(r, NULL, NULL, &pf), "info");
    uint8_t *buf = malloc((size_t)n + 1);
    if (!buf) check(BK_ERR_INVALID, "memory");
    check(bk_img_raster_read(r, NULL, &pf, buf, (size_t)n, 0), "read");
    *len = (size_t)n;
    return buf;
}

/* The warnings of the last call, one line each. */
static size_t warning_lines(int print) {
    size_t n = bk_img_warning_count();
    for (size_t i = 0; print && i < n; i++) {
        uint32_t kind = 0;
        uint8_t has = 0;
        uint64_t off = 0;
        char m[1024];
        size_t len = 0;
        check(bk_img_warning(i, &kind, &has, &off, (uint8_t *)m, sizeof m, &len), "warning");
        line("  %.*s", (int)(len < sizeof m ? len : sizeof m), m);
    }
    return n;
}

/* OpenRaster (1b2b): saved with its warnings, opened again and compared. */
static void openraster(BkImgDoc *doc) {
    make_dir(at("openraster"));
    char path[4096];
    snprintf(path, sizeof path, "%s", at("openraster/scene.ora"));
    check(bk_img_doc_save_ora(doc, path, strlen(path), NULL, 0, ctl), "save_ora");
    size_t size = 0;
    free(slurp("openraster/scene.ora", &size));
    line("scene.ora: %zu bytes, %zu warnings", size, bk_img_warning_count());
    warning_lines(1);
    BkImgLoaded back;
    check(bk_img_doc_open(path, strlen(path), NULL, 0, ctl, &back), "open scene.ora");
    size_t nw = warning_lines(0);
    size_t count = 0;
    check(bk_img_doc_ids(back.doc, NULL, 0, &count), "ids");
    uint32_t w = 0, h = 0, depth = 0;
    check(bk_img_doc_info(back.doc, &w, &h, &depth), "info");
    line("reopened: %s, %zu layers, %d-bit, %zu warnings", back.kind == BK_IMG_DOC_OPENRASTER ? "OpenRaster" : "?",
         count, depth == BK_IMG_DEPTH_U16 ? 16 : 8, nw);
    describe(back.doc, 0, 1);
    BkImgRaster *a = NULL, *b = NULL;
    check(bk_img_doc_flatten(back.doc, ctl, &a), "flatten");
    check(bk_img_doc_flatten(doc, ctl, &b), "flatten");
    size_t la = 0, lb = 0;
    uint8_t *pa = pixels(a, &la), *pb = pixels(b, &lb);
    line("flattened: %s pixels", la == lb && memcmp(pa, pb, la) == 0 ? "the same" : "different");
    free(pa);
    free(pb);
    bk_img_raster_free(b);
    save("openraster/flat.png", a);
    bk_img_doc_free(back.doc);
}

/* PSD (1b3b): saved with its warnings, opened again with its warnings, and its flattened image decoded. */
static void psd(BkImgDoc *doc) {
    make_dir(at("psd"));
    char path[4096];
    snprintf(path, sizeof path, "%s", at("psd/scene.psd"));
    check(bk_img_doc_save_psd(doc, path, strlen(path), NULL, 0, ctl), "save_psd");
    size_t size = 0;
    free(slurp("psd/scene.psd", &size));
    line("scene.psd: %zu bytes, %zu warnings", size, bk_img_warning_count());
    warning_lines(1);
    BkImgLoaded back;
    check(bk_img_doc_open(path, strlen(path), NULL, 0, ctl, &back), "open scene.psd");
    size_t nw = bk_img_warning_count();
    size_t count = 0;
    check(bk_img_doc_ids(back.doc, NULL, 0, &count), "ids");
    uint32_t w = 0, h = 0, depth = 0;
    check(bk_img_doc_info(back.doc, &w, &h, &depth), "info");
    line("reopened: %s, %zu layers, %d-bit, %zu warnings", back.kind == BK_IMG_DOC_PSD ? "PSD" : "?", count,
         depth == BK_IMG_DEPTH_U16 ? 16 : 8, nw);
    warning_lines(1);
    describe(back.doc, 0, 1);
    BkImgRaster *a = NULL, *b = NULL;
    check(bk_img_doc_flatten(back.doc, ctl, &a), "flatten");
    check(bk_img_doc_flatten(doc, ctl, &b), "flatten");
    size_t la = 0, lb = 0;
    uint8_t *pa = pixels(a, &la), *pb = pixels(b, &lb);
    line("flattened: %s pixels", la == lb && memcmp(pa, pb, la) == 0 ? "the same" : "different");
    free(pa);
    free(pb);
    bk_img_raster_free(a);
    bk_img_raster_free(b);
    bk_img_doc_free(back.doc);
    BkImgDecoded c;
    check(bk_img_open(path, strlen(path), NULL, 0, ctl, &c), "open scene.psd as an image");
    uint32_t cw = 0, ch = 0;
    check(bk_img_raster_info(c.raster, &cw, &ch, NULL), "raster info");
    line("composite: %s, %ux%u, %zu warnings", c.format == BK_IMG_FORMAT_PSD ? "PSD" : "?", cw, ch,
         bk_img_warning_count());
    bk_img_meta_free(c.meta);
    save("psd/composite.png", c.raster);
}

static void dab(int x, int y, uint8_t *p) {
    (void)x, (void)y;
    put4(p, 250, 240, 220, 255);
}

/* The name of step i of a document's history. */
static const char *step_name(BkImgDoc *doc, size_t i, uint64_t *bytes) {
    static char buf[256];
    size_t n = 0;
    check(bk_img_doc_history_step(doc, i, (uint8_t *)buf, sizeof buf - 1, &n, bytes), "a step");
    buf[n < sizeof buf - 1 ? n : sizeof buf - 1] = 0;
    return buf;
}

static void begin(BkImgDoc *doc, const char *name, const char *merge) {
    check(bk_img_doc_step_begin(doc, name, strlen(name), merge, merge ? strlen(merge) : 0), name);
}

/* The history (2a1): five named steps, two undone and one redone, drawn by one renderer. */
static void history(BkImgDoc *src) {
    make_dir(at("history"));
    BkImgDoc *doc = NULL;
    check(bk_img_doc_clone(src, &doc), "a copy");
    check(bk_img_doc_history_on(doc, NULL), "history");
    check(bk_img_doc_record_start(doc), "recording");
    const uint64_t sky = 1, sun = 2, stripes = 3, near = 6, warm = 7;
    begin(doc, "brush", NULL);
    BkImgRaster *d = picture(6, 6, dab);
    uint8_t px[6 * 6 * 4];
    check(bk_img_raster_read(d, NULL, &RGBA8, px, sizeof px, 0), "a dab");
    bk_img_raster_free(d);
    for (uint32_t k = 0; k < 12; k++) {
        BkImgRect rc = {20 + 10 * k, 20 + (k * k) % 15, 6, 6};
        check(bk_img_doc_layer_write(doc, sky, &rc, &RGBA8, px, sizeof px, 0), "a dab");
    }
    check(bk_img_doc_step_end(doc), "brush");
    BkImgLayerInfo li;
    begin(doc, "move sun", NULL);
    check(bk_img_doc_layer_info(doc, sun, &li), "sun");
    li.x += 40;
    check(bk_img_doc_layer_set_info(doc, sun, &li), "move sun");
    check(bk_img_doc_step_end(doc), "move sun");
    const float op[3] = {0.625f, 0.75f, 0.875f};
    for (int k = 0; k < 3; k++) {
        begin(doc, "opacity", "stripes opacity");
        check(bk_img_doc_layer_info(doc, stripes, &li), "stripes");
        li.opacity = op[k];
        check(bk_img_doc_layer_set_info(doc, stripes, &li), "opacity");
        check(bk_img_doc_step_end(doc), "opacity");
    }
    begin(doc, "hide warm", NULL);
    check(bk_img_doc_layer_info(doc, warm, &li), "warm");
    li.visible = 0;
    check(bk_img_doc_layer_set_info(doc, warm, &li), "hide warm");
    check(bk_img_doc_step_end(doc), "hide warm");
    begin(doc, "remove near hill", NULL);
    check(bk_img_doc_remove(doc, near), "remove near hill");
    check(bk_img_doc_step_end(doc), "remove near hill");

    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(doc, &hi), "history");
    size_t n = hi.undo_steps + hi.redo_steps;
    line("history: %zu steps, %llu bytes", n, (unsigned long long)hi.bytes);
    for (size_t i = 0; i < n; i++) {
        uint64_t b = 0;
        const char *name = step_name(doc, i, &b);
        line("  %s: %llu bytes", name, (unsigned long long)b);
    }
    BkImgRenderer *view = NULL;
    check(bk_img_renderer_new(&view), "renderer");
    BkImgRaster *r = NULL;
    check(bk_img_renderer_render(view, doc, NULL, ctl, &r), "render");
    save("history/edited.png", r);
    const int redo[3] = {0, 0, 1};
    for (int k = 0; k < 3; k++) {
        check(bk_img_doc_history_info(doc, &hi), "history");
        char name[256];
        snprintf(name, sizeof name, "%s", step_name(doc, redo[k] ? hi.undo_steps : hi.undo_steps - 1, NULL));
        uint64_t before = 0;
        check(bk_img_doc_stamp(doc, &before), "stamp");
        int32_t done = redo[k] ? bk_img_doc_redo(doc) : bk_img_doc_undo(doc);
        if (done < 0) check(done, redo[k] ? "redo" : "undo");
        size_t changed = 0;
        check(bk_img_doc_changed_since(doc, before, NULL, 0, &changed), "changes");
        line("%s \"%s\": %zu tiles changed", redo[k] ? "redo" : "undo", name, changed);
        check(bk_img_renderer_render(view, doc, NULL, ctl, &r), "render");
        check(bk_img_doc_history_info(doc, &hi), "history");
        if (!redo[k] && hi.redo_steps == 2) {
            save("history/undone.png", r);
        } else {
            bk_img_raster_free(r);
        }
    }
    check(bk_img_renderer_render(view, doc, NULL, ctl, &r), "render");
    save("history/redone.png", r);
    uint64_t drawn = 0;
    check(bk_img_renderer_stats(view, &drawn, NULL), "stats");
    line("renderer: %llu tiles drawn", (unsigned long long)drawn);
    check(bk_img_doc_history_info(doc, &hi), "history");
    line("history: %zu to undo, %zu to redo", hi.undo_steps, hi.redo_steps);
    /* the session as a script (2a2), played back onto the document as it was */
    BkImgScript *script = NULL;
    check(bk_img_doc_record_take(doc, &script), "the script");
    const char *p = at("history/session.json");
    check(bk_img_script_save(script, p, strlen(p), 0), "session.json");
    size_t entries = 0;
    check(bk_img_script_info(script, NULL, NULL, NULL, &entries), "the script");
    struct stat st;
    if (stat(p, &st) != 0) check(BK_ERR_IO, "session.json");
    line("session.json: %lld bytes, %zu entries", (long long)st.st_size, entries);
    bk_img_script_free(script);
    check(bk_img_script_load(p, strlen(p), &script), "session.json");
    BkImgDoc *played = NULL;
    check(bk_img_doc_clone(src, &played), "a copy");
    check(bk_img_script_play(script, played, ctl), "playing");
    int32_t same = bk_img_doc_equal(played, doc);
    line("played back: %s document", same == 1 ? "the same" : "another");
    check(bk_img_doc_flatten(played, ctl, &r), "flatten");
    save("history/played.png", r);
    bk_img_script_free(script);
    bk_img_doc_free(played);
    bk_img_renderer_free(view);
    bk_img_doc_free(doc);
}

/* The pixels a selection holds (its codes above 0) and their sum; 0 for none. */
static void selected(BkImgDoc *doc, size_t *n, unsigned long long *sum) {
    BkImgRaster *s = NULL;
    *n = 0;
    *sum = 0;
    check(bk_img_doc_selection(doc, &s), "the selection");
    if (!s) return;
    size_t len = 0;
    uint8_t *v = pixels(s, &len);
    for (size_t i = 0; i < len; i++) {
        *n += v[i] != 0;
        *sum += v[i];
    }
    free(v);
    bk_img_raster_free(s);
}

/* Selections (2b): made and changed in named steps, a layer masked by one, the session played back. */
static void selections(BkImgDoc *src, size_t threads) {
    make_dir(at("selection"));
    BkImgDoc *doc = NULL;
    check(bk_img_doc_clone(src, &doc), "a copy");
    check(bk_img_doc_history_on(doc, NULL), "history");
    check(bk_img_doc_set_threads(doc, (uint32_t)threads), "threads");
    check(bk_img_doc_record_start(doc), "recording");
    uint64_t stamp = 0;
    check(bk_img_doc_stamp(doc, &stamp), "stamp");
    const float lasso[] = {60, 40, 120, 30, 140, 90, 90, 70.5f, 50, 100};
    const char *wand = "{\"tolerance\": 24}";
    const char *names[6] = {"ellipse", "add rectangle", "subtract lasso", "add wand", "grow 4", "feather 3"};
    for (int k = 0; k < 6; k++) {
        switch (k) {
        case 0: check(bk_img_doc_select_ellipse(doc, 30, 15, 140, 100, BK_IMG_SELECT_REPLACE, 1), names[k]); break;
        case 1: check(bk_img_doc_select_rect(doc, 150.5f, 60, 90, 40.25f, BK_IMG_SELECT_ADD, 0), names[k]); break;
        case 2: check(bk_img_doc_select_lasso(doc, lasso, 5, BK_IMG_SELECT_SUBTRACT, 1), names[k]); break;
        case 3: check(bk_img_doc_select_wand(doc, 5, 5, wand, strlen(wand), BK_IMG_SELECT_ADD), names[k]); break;
        case 4: check(bk_img_doc_select_grow(doc, 4), names[k]); break;
        default: check(bk_img_doc_select_feather(doc, 3), names[k]); break;
        }
        size_t n = 0;
        unsigned long long sum = 0;
        selected(doc, &n, &sum);
        line("%s: %zu pixels selected, %llu in all", names[k], n, sum);
    }
    size_t changed = 0;
    check(bk_img_doc_changed_since(doc, stamp, NULL, 0, &changed), "changes");
    line("selecting changed %zu tiles", changed);
    BkImgRaster *r = NULL;
    check(bk_img_doc_selection(doc, &r), "the selection");
    save("selection/selection.png", r);
    uint64_t before = 0;
    check(bk_img_doc_stamp(doc, &before), "stamp");
    check(bk_img_doc_selection_to_mask(doc, 7), "the mask");
    check(bk_img_doc_changed_since(doc, before, NULL, 0, &changed), "changes");
    line("warm masked by the selection: %zu tiles changed", changed);
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("selection/masked.png", r);
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(doc, &hi), "history");
    char steps[1024] = "steps: ";
    for (size_t i = 0; i < hi.undo_steps + hi.redo_steps; i++) {
        if (i) strncat(steps, ", ", sizeof steps - strlen(steps) - 1);
        strncat(steps, step_name(doc, i, NULL), sizeof steps - strlen(steps) - 1);
    }
    line("%s", steps);
    if (bk_img_doc_undo(doc) < 0 || bk_img_doc_undo(doc) < 0 || bk_img_doc_redo(doc) < 0) check(-1, "undo");
    size_t n = 0;
    unsigned long long sum = 0;
    selected(doc, &n, &sum);
    line("undone twice, redone once: %zu pixels selected", n);
    BkImgScript *script = NULL;
    check(bk_img_doc_record_take(doc, &script), "the script");
    const char *p = at("selection/session.json");
    check(bk_img_script_save(script, p, strlen(p), 0), "session.json");
    size_t entries = 0;
    check(bk_img_script_info(script, NULL, NULL, NULL, &entries), "the script");
    struct stat st;
    if (stat(p, &st) != 0) check(BK_ERR_IO, "session.json");
    line("session.json: %lld bytes, %zu entries", (long long)st.st_size, entries);
    bk_img_script_free(script);
    check(bk_img_script_load(p, strlen(p), &script), "session.json");
    BkImgDoc *played = NULL;
    check(bk_img_doc_clone(src, &played), "a copy");
    check(bk_img_script_play(script, played, ctl), "playing");
    line("played back: %s document", bk_img_doc_equal(played, doc) == 1 ? "the same" : "another");
    bk_img_script_free(script);
    bk_img_doc_free(played);
    bk_img_doc_free(doc);
}

/* A wave of n points with pressures in eighths (exact in every language), as x, y, pressure triples. */
static void wave(float *p, int n, int x0, int dx, int y0) {
    for (int i = 0; i < n; i++) {
        p[i * 3] = (float)(x0 + dx * i);
        p[i * 3 + 1] = (float)(y0 - (i % 3) * 12);
        p[i * 3 + 2] = (float)((i % 8) + 1) / 8.0f;
    }
}

static size_t tiles_since(BkImgDoc *doc, uint64_t since) {
    size_t n = 0;
    check(bk_img_doc_changed_since(doc, since, NULL, 0, &n), "changes");
    return n;
}

static uint64_t stamp_of(BkImgDoc *doc) {
    uint64_t s = 0;
    check(bk_img_doc_stamp(doc, &s), "stamp");
    return s;
}

/* Painting (2c1): strokes inside a selection, live and whole, recorded with hashes and played back. */
static void painting(BkImgDoc *src, size_t threads) {
    make_dir(at("painting"));
    BkImgDoc *doc = NULL;
    check(bk_img_doc_clone(src, &doc), "a copy");
    check(bk_img_doc_history_on(doc, NULL), "history");
    check(bk_img_doc_set_threads(doc, (uint32_t)threads), "threads");
    check(bk_img_doc_record_start_hashed(doc), "recording");
    check(bk_img_doc_select_ellipse(doc, 20, 10, 280, 180, BK_IMG_SELECT_REPLACE, 1), "ellipse");
    BkImgRaster *empty = NULL;
    check(bk_img_raster_from_bytes(0, 0, &RGBA8, NULL, 0, 0, &empty), "an empty raster");
    uint64_t paint = add_pixels(doc, 0, 5, "paint", empty, 64, 32);
    float p[27];
    /* a brush stroke with pen pressure on size and opacity */
    uint64_t st = stamp_of(doc);
    const char *orange = "{\"color\": [1, 0.5, 0.125, 1], \"brush\": {\"size\": 18, \"hardness\": 0.5, \"flow\": 0.75, "
                         "\"size_pressure\": 1, \"opacity_pressure\": 0.5}}";
    wave(p, 9, 40, 30, 150);
    check(bk_img_doc_stroke(doc, paint, orange, strlen(orange), NULL, p, 9), "brush");
    BkImgLayerInfo li;
    check(bk_img_doc_layer_info(doc, paint, &li), "paint");
    line("brush: %zu tiles, the layer now %ux%u at %d,%d", tiles_since(doc, st), li.width, li.height, li.x, li.y);
    /* an eraser stroke, live in three parts */
    const char *rubber = "{\"tool\": \"eraser\", \"brush\": {\"size\": 10, \"spacing\": 0.5}}";
    check(bk_img_doc_stroke_begin(doc, paint, rubber, strlen(rubber), NULL), "eraser");
    wave(p, 7, 70, 35, 140);
    const size_t from[3] = {0, 2, 5}, count[3] = {2, 3, 2};
    for (int k = 0; k < 3; k++) {
        st = stamp_of(doc);
        check(bk_img_doc_stroke_add(doc, p + from[k] * 3, count[k]), "eraser");
        line("eraser, %zu points: %zu tiles", count[k], tiles_since(doc, st));
    }
    check(bk_img_doc_stroke_end(doc), "eraser");
    /* the sun cloned onto the paint layer, 120 pixels left */
    st = stamp_of(doc);
    const char *clone = "{\"tool\": \"clone\", \"layer\": 2, \"dx\": 120, \"brush\": {\"size\": 40}}";
    wave(p, 4, 90, 20, 90);
    check(bk_img_doc_stroke(doc, paint, clone, strlen(clone), NULL, p, 4), "clone");
    line("clone: %zu tiles", tiles_since(doc, st));
    /* the far hill's mask painted black (hidden there) */
    st = stamp_of(doc);
    const char *black = "{\"mask\": true, \"color\": [0, 0, 0, 1], \"brush\": {\"size\": 24}}";
    wave(p, 5, 30, 60, 175);
    check(bk_img_doc_stroke(doc, 5, black, strlen(black), NULL, p, 5), "mask");
    line("mask: %zu tiles", tiles_since(doc, st));
    /* a colour picked from the merged image, painted with an image tip */
    float c[4];
    const char *square = "{\"radius\": 2}";
    check(bk_img_doc_pick(doc, 230, 70, square, strlen(square), c), "pick");
    unsigned codes[4];
    for (int k = 0; k < 4; k++) codes[k] = (unsigned)((double)c[k] * 255.0 + 0.5);
    line("picked at 230,70: %u %u %u %u", codes[0], codes[1], codes[2], codes[3]);
    uint8_t dv[49];
    for (int i = 0; i < 49; i++) {
        int v = 255 - 60 * (abs(i % 7 - 3) + abs(i / 7 - 3));
        dv[i] = (uint8_t)(v < 0 ? 0 : v);
    }
    BkImgPixelFormat grey = {BK_IMG_MODE_GREY, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *tip = NULL;
    check(bk_img_raster_from_bytes(7, 7, &grey, dv, sizeof dv, 0, &tip), "the tip");
    char tipped[256];
    snprintf(tipped, sizeof tipped, "{\"color\": [%.9g, %.9g, %.9g, %.9g], \"brush\": {\"size\": 14, \"spacing\": 0.75}}",
             (double)c[0], (double)c[1], (double)c[2], (double)c[3]);
    st = stamp_of(doc);
    wave(p, 6, 150, 25, 60);
    check(bk_img_doc_stroke(doc, paint, tipped, strlen(tipped), tip, p, 6), "tip");
    bk_img_raster_free(tip);
    line("tip: %zu tiles", tiles_since(doc, st));
    /* a bucket fill of the merged image's colours near the middle, half opaque */
    st = stamp_of(doc);
    const char *fill = "{\"color\": [0.25, 0.5, 1, 1], \"tolerance\": 40, \"sample\": \"merged\", \"opacity\": 0.5}";
    check(bk_img_doc_fill(doc, paint, 160, 100, fill, strlen(fill)), "fill");
    line("fill: %zu tiles", tiles_since(doc, st));
    /* a gradient over the sky, multiplied */
    st = stamp_of(doc);
    const char *grad = "{\"start\": [0, 0], \"end\": [160, 50], \"stops\": [[0, [1, 0.75, 0.5, 1]], [0.5, [1, 1, 1, 1]], "
                       "[1, [0.5, 0.75, 1, 1]]], \"spread\": \"reflect\", \"blend\": \"multiply\", \"opacity\": 0.75}";
    check(bk_img_doc_gradient(doc, 1, grad, strlen(grad)), "gradient");
    line("gradient: %zu tiles", tiles_since(doc, st));
    /* shapes */
    st = stamp_of(doc);
    const char *rect = "{\"shape\": \"rect\", \"x\": 40.5, \"y\": 30, \"w\": 60, \"h\": 40, \"fill\": [1, 1, 0.5, 0.75], "
                       "\"stroke\": [0.25, 0.125, 0, 1], \"width\": 4}";
    check(bk_img_doc_shape(doc, paint, rect, strlen(rect), NULL, 0), "rectangle");
    const char *ell = "{\"shape\": \"ellipse\", \"x\": 200, \"y\": 120, \"w\": 70, \"h\": 36, \"fill\": [0.5, 0, 0.5, 1], "
                      "\"antialias\": false}";
    check(bk_img_doc_shape(doc, paint, ell, strlen(ell), NULL, 0), "ellipse");
    const float tri[] = {120, 150, 180, 110, 150, 175};
    const char *poly = "{\"shape\": \"polygon\", \"stroke\": [0, 0.5, 0.25, 1], \"width\": 6, \"join\": \"round\"}";
    check(bk_img_doc_shape(doc, paint, poly, strlen(poly), tri, 3), "polygon");
    const float bent[] = {60, 170, 100, 140, 130, 165};
    const char *ln = "{\"shape\": \"line\", \"stroke\": [1, 0.25, 0.25, 1], \"width\": 5, \"cap\": \"round\", "
                     "\"join\": \"bevel\"}";
    check(bk_img_doc_shape(doc, paint, ln, strlen(ln), bent, 3), "line");
    line("shapes: %zu tiles", tiles_since(doc, st));
    BkImgRaster *r = NULL;
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("painting/painted.png", r);
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(doc, &hi), "history");
    char steps[1024] = "steps: ";
    for (size_t i = 0; i < hi.undo_steps + hi.redo_steps; i++) {
        if (i) strncat(steps, ", ", sizeof steps - strlen(steps) - 1);
        strncat(steps, step_name(doc, i, NULL), sizeof steps - strlen(steps) - 1);
    }
    line("%s", steps);
    BkImgScript *script = NULL;
    check(bk_img_doc_record_take(doc, &script), "the script");
    const char *path = at("painting/session.json");
    check(bk_img_script_save(script, path, strlen(path), 0), "session.json");
    size_t entries = 0;
    check(bk_img_script_info(script, NULL, NULL, NULL, &entries), "the script");
    struct stat sb;
    if (stat(path, &sb) != 0) check(BK_ERR_IO, "session.json");
    line("session.json: %lld bytes, %zu entries, %s", (long long)sb.st_size, entries,
         bk_img_script_has_hashes(script) == 1 ? "with hashes" : "without hashes");
    bk_img_script_free(script);
    check(bk_img_script_load(path, strlen(path), &script), "session.json");
    BkImgDoc *played = NULL;
    check(bk_img_doc_clone(src, &played), "a copy");
    check(bk_img_script_play(script, played, ctl), "playing");
    line("played back: %s document", bk_img_doc_equal(played, doc) == 1 ? "the same" : "another");
    bk_img_script_free(script);
    bk_img_doc_free(played);
    bk_img_doc_free(doc);
}

/* The canvas's size and what the newest step keeps. */
static void canvas_line(BkImgDoc *doc, const char *what) {
    uint32_t w = 0, h = 0, depth = 0;
    check(bk_img_doc_info(doc, &w, &h, &depth), "info");
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(doc, &hi), "history");
    uint64_t bytes = 0;
    step_name(doc, hi.undo_steps - 1, &bytes);
    line("%s: %ux%u, %llu bytes kept", what, w, h, (unsigned long long)bytes);
}

static void geometry(BkImgDoc *src, size_t threads) {
    make_dir(at("geometry"));
    BkImgDoc *doc = NULL;
    check(bk_img_doc_clone(src, &doc), "a copy");
    check(bk_img_doc_history_on(doc, NULL), "history");
    check(bk_img_doc_set_threads(doc, (uint32_t)threads), "threads");
    check(bk_img_doc_record_start_hashed(doc), "recording");
    check(bk_img_doc_select_ellipse(doc, 60, 20, 160, 120.5f, BK_IMG_SELECT_REPLACE, 1), "ellipse");
    BkImgRect b;
    check(bk_img_doc_selection_bounds(doc, &b), "bounds");
    line("selection bounds: %ux%u at %u,%u", b.w, b.h, b.x, b.y);
    /* a margin around the canvas, then the selection's bounds with what is outside dropped */
    check(bk_img_doc_crop(doc, -10, -6, W + 20, H + 12, 0), "crop");
    canvas_line(doc, "crop with a margin");
    check(bk_img_doc_crop_to_selection(doc, 1), "crop to the selection");
    canvas_line(doc, "crop to the selection");
    uint32_t w = 0, h = 0, depth = 0;
    check(bk_img_doc_info(doc, &w, &h, &depth), "info");
    const char *corner = "{\"anchor\": \"bottom_right\"}";
    check(bk_img_doc_canvas_size(doc, w + 40, h + 20, corner, strlen(corner)), "canvas size");
    canvas_line(doc, "canvas size");
    check(bk_img_doc_orient(doc, 6), "rotate 90");
    canvas_line(doc, "rotate 90");
    check(bk_img_doc_orient(doc, 2), "flip");
    canvas_line(doc, "flip horizontal");
    const char *bilinear = "{\"sampler\": \"bilinear\"}";
    check(bk_img_doc_rotate(doc, 15, bilinear, strlen(bilinear)), "rotate 15");
    canvas_line(doc, "rotate 15");
    check(bk_img_doc_image_size(doc, 150, 160, NULL, 0), "image size");
    canvas_line(doc, "image size");
    BkImgRaster *r = NULL;
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("geometry/turned.png", r);
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(doc, &hi), "history");
    char steps[1024] = "steps: ";
    for (size_t i = 0; i < hi.undo_steps + hi.redo_steps; i++) {
        if (i) strncat(steps, ", ", sizeof steps - strlen(steps) - 1);
        strncat(steps, step_name(doc, i, NULL), sizeof steps - strlen(steps) - 1);
    }
    line("%s", steps);
    for (int k = 0; k < 3; k++) {
        if (bk_img_doc_undo(doc) < 0) check(-1, "undo");
    }
    if (bk_img_doc_redo(doc) < 0) check(-1, "redo");
    check(bk_img_doc_info(doc, &w, &h, &depth), "info");
    line("undone three times, redone once: %ux%u", w, h);
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("geometry/redone.png", r);
    BkImgScript *script = NULL;
    check(bk_img_doc_record_take(doc, &script), "the script");
    const char *path = at("geometry/session.json");
    check(bk_img_script_save(script, path, strlen(path), 0), "session.json");
    size_t entries = 0;
    check(bk_img_script_info(script, NULL, NULL, NULL, &entries), "the script");
    struct stat sb;
    if (stat(path, &sb) != 0) check(BK_ERR_IO, "session.json");
    line("session.json: %lld bytes, %zu entries", (long long)sb.st_size, entries);
    bk_img_script_free(script);
    check(bk_img_script_load(path, strlen(path), &script), "session.json");
    BkImgDoc *played = NULL;
    check(bk_img_doc_clone(src, &played), "a copy");
    check(bk_img_script_play(script, played, ctl), "playing");
    line("played back: %s document", bk_img_doc_equal(played, doc) == 1 ? "the same" : "another");
    bk_img_script_free(script);
    bk_img_doc_free(played);
    bk_img_doc_free(doc);
}

/* What a layer's parts show ("both", "content" or "mask"), as a line. */
static void shows(BkImgDoc *doc, const char *what, uint64_t id, const char *parts) {
    char opts[64];
    snprintf(opts, sizeof opts, "{\"parts\": \"%s\"}", parts);
    int32_t b[4];
    check(bk_img_doc_content_bounds(doc, id, opts, strlen(opts), b), "bounds");
    if (b[2] == 0) {
        line("%s: shows nothing", what);
    } else {
        line("%s: shows %dx%d at %d,%d", what, b[2], b[3], b[0], b[1]);
    }
}

/* The selection's bounds, as a line. */
static void selection_line(BkImgDoc *doc, const char *what) {
    BkImgRect b;
    check(bk_img_doc_selection_bounds(doc, &b), "bounds");
    if (b.w == 0) {
        line("%s: nothing selected", what);
    } else {
        line("%s: selection %ux%u at %u,%u", what, b.w, b.h, b.x, b.y);
    }
}

/* The map taking the rectangle (x, y, w, h) onto four corners. */
static void quad(double x, double y, double w, double h, const double corners[8], double map[9]) {
    const double rect[4] = {x, y, w, h};
    check(bk_img_projective_quad(rect, corners, map), "a quad");
}

static void transforms(BkImgDoc *src, size_t threads) {
    make_dir(at("transforms"));
    BkImgDoc *doc = NULL;
    check(bk_img_doc_clone(src, &doc), "a copy");
    check(bk_img_doc_history_on(doc, NULL), "history");
    check(bk_img_doc_set_threads(doc, (uint32_t)threads), "threads");
    check(bk_img_doc_record_start_hashed(doc), "recording");
    const uint64_t sky = 1, sun = 2, stripes = 3, hills = 4, far = 5, near = 6;
    check(bk_img_doc_translate(doc, sun, -40, 25, NULL, 0), "move");
    shows(doc, "move the sun", sun, "both");
    check(bk_img_doc_translate(doc, stripes, -40, 25, NULL, 0), "move");
    shows(doc, "move the stripes with it", stripes, "both");
    check(bk_img_doc_orient_layer(doc, stripes, 6, NULL, 0), "turn");
    shows(doc, "turn the stripes", stripes, "both");
    check(bk_img_doc_orient_layer(doc, hills, 2, NULL, 0), "flip");
    shows(doc, "flip the hills", hills, "both");
    const char *mask = "{\"parts\": \"mask\"}";
    check(bk_img_doc_translate(doc, far, 40, 0, mask, strlen(mask)), "move the mask");
    shows(doc, "move the far hill's mask", far, "mask");
    double map[9];
    const double tilt[8] = {16, -8, 336, 8, 320, 216, 0, 200};
    quad(0, 0, 320, 200, tilt, map);
    const char *bilinear = "{\"sampler\": \"bilinear\"}";
    check(bk_img_doc_transform(doc, sky, map, bilinear, strlen(bilinear)), "tilt");
    shows(doc, "tilt the sky", sky, "both");
    const double keystone[8] = {40, 140, 280, 140, 320, 200, 0, 200};
    quad(0, 140, 320, 60, keystone, map);
    check(bk_img_doc_transform(doc, near, map, NULL, 0), "perspective");
    shows(doc, "near hill in perspective", near, "both");
    check(bk_img_doc_select_rect(doc, 20, 20, 80, 50, BK_IMG_SELECT_REPLACE, 0), "rectangle");
    check(bk_img_doc_move_selected(doc, sky, 0, 30, 10), "move the contents");
    selection_line(doc, "move a part of the sky");
    const double squeeze[8] = {60, 30, 120, 35, 130, 80, 50, 80};
    quad(50, 30, 80, 50, squeeze, map);
    check(bk_img_doc_transform_selected(doc, sky, 0, map, NULL, 0), "squeeze");
    selection_line(doc, "squeeze it");
    check(bk_img_doc_select_translate(doc, -10, 5), "move the selection");
    selection_line(doc, "move the selection");
    const double grow[6] = {1.5, 0, 0, 0, 1.5, 0};
    check(bk_img_projective_from_affine(grow, map), "a scale");
    check(bk_img_doc_select_transform(doc, map, 1), "scale the selection");
    selection_line(doc, "scale the selection");
    BkImgRaster *r = NULL;
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("transforms/transformed.png", r);
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(doc, &hi), "history");
    char steps[1024] = "steps: ", kept[1024] = "kept: ";
    for (size_t i = 0; i < hi.undo_steps + hi.redo_steps; i++) {
        uint64_t bytes = 0;
        if (i) {
            strncat(steps, ", ", sizeof steps - strlen(steps) - 1);
            strncat(kept, ", ", sizeof kept - strlen(kept) - 1);
        }
        strncat(steps, step_name(doc, i, &bytes), sizeof steps - strlen(steps) - 1);
        char n[32];
        snprintf(n, sizeof n, "%llu", (unsigned long long)bytes);
        strncat(kept, n, sizeof kept - strlen(kept) - 1);
    }
    line("%s", steps);
    line("%s", kept);
    for (int k = 0; k < 3; k++) {
        if (bk_img_doc_undo(doc) < 0) check(-1, "undo");
    }
    if (bk_img_doc_redo(doc) < 0) check(-1, "redo");
    check(bk_img_doc_history_info(doc, &hi), "history");
    line("undone three times, redone once: %zu to undo", (size_t)hi.undo_steps);
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("transforms/redone.png", r);
    BkImgScript *script = NULL;
    check(bk_img_doc_record_take(doc, &script), "the script");
    const char *path = at("transforms/session.json");
    check(bk_img_script_save(script, path, strlen(path), 0), "session.json");
    size_t entries = 0;
    check(bk_img_script_info(script, NULL, NULL, NULL, &entries), "the script");
    struct stat sb;
    if (stat(path, &sb) != 0) check(BK_ERR_IO, "session.json");
    line("session.json: %lld bytes, %zu entries", (long long)sb.st_size, entries);
    bk_img_script_free(script);
    check(bk_img_script_load(path, strlen(path), &script), "session.json");
    BkImgDoc *played = NULL;
    check(bk_img_doc_clone(src, &played), "a copy");
    check(bk_img_script_play(script, played, ctl), "playing");
    line("played back: %s document", bk_img_doc_equal(played, doc) == 1 ? "the same" : "another");
    bk_img_script_free(script);
    bk_img_doc_free(played);
    bk_img_doc_free(doc);
}

/* The lines and carets of a text layer's layout, as a line. */
static void laid_out(BkImgDoc *doc, const char *what, uint64_t id) {
    uint8_t *data = NULL;
    size_t len = 0;
    check(bk_img_doc_text_layout(doc, id, &data, &len), "layout");
    size_t lines = 0, carets = 0;
    const char *key = "\"carets\": [";
    size_t k = strlen(key);
    for (size_t i = 0; i + k <= len; i++) {
        if (memcmp(data + i, key, k) != 0) continue;
        lines++;
        carets++;
        for (size_t j = i + k; j < len && data[j] != ']'; j++) {
            if (data[j] == ',') carets++;
        }
    }
    bk_buffer_free(data, len);
    line("%s: %zu lines, %zu carets", what, lines, carets);
}

static uint64_t add_text(BkImgDoc *doc, const char *name, const char *settings) {
    BkImgNewLayer place = {0, 0, name, strlen(name)};
    size_t n = 0;
    check(bk_img_doc_layer_count(doc, 0, &n), "layers");
    place.index = n;
    uint64_t id = 0;
    check(bk_img_doc_add_text(doc, &place, settings, strlen(settings), NULL, &id), name);
    return id;
}

/* Text layers (2d3): a title and a note added, edited, moved, flipped and turned with the canvas, one rasterized,
   undone and redone, saved as a version 5 .bkimage, played back. */
static void texts(BkImgDoc *src, size_t threads) {
    make_dir(at("text"));
    BkImgDoc *doc = NULL;
    check(bk_img_doc_clone(src, &doc), "a copy");
    check(bk_img_doc_history_on(doc, NULL), "history");
    check(bk_img_doc_set_threads(doc, (uint32_t)threads), "threads");
    check(bk_img_doc_record_start_hashed(doc), "recording");
    uint64_t t = add_text(doc, "title",
                          "{\"text\": \"brightkiln\\neditor lab\", \"size\": 28, \"color\": [1, 0.95, 0.8, 1], "
                          "\"align\": \"centre\", \"placement\": [1, 0, 160, 0, 1, 12]}");
    shows(doc, "add a title", t, "both");
    uint64_t n = add_text(doc, "note",
                          "{\"text\": \"Hills at dusk\", \"size\": 14, \"color\": [0.1, 0.1, 0.2, 0.85], "
                          "\"align\": \"right\", \"placement\": [1, -0.125, 300, 0.0625, 1, 160]}");
    shows(doc, "add a note, skewed", n, "both");
    const char *edit = "{\"text\": \"brightkiln\\nimage editor\", \"line_spacing\": 1.25}";
    check(bk_img_doc_set_text(doc, t, edit, strlen(edit)), "edit the title");
    laid_out(doc, "edit the title", t);
    check(bk_img_doc_translate(doc, n, -6, 4, NULL, 0), "move");
    shows(doc, "move the note", n, "both");
    check(bk_img_doc_orient_layer(doc, t, 2, NULL, 0), "flip");
    shows(doc, "flip the title", t, "both");
    check(bk_img_doc_orient(doc, 6), "turn");
    canvas_line(doc, "turn the canvas");
    check(bk_img_doc_rasterize(doc, n), "rasterize");
    BkImgLayerInfo li;
    check(bk_img_doc_layer_info(doc, n, &li), "the note");
    line("rasterize the note: %s", KINDS[li.kind < 5 ? li.kind : 0]);
    BkImgRaster *r = NULL;
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("text/text.png", r);
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(doc, &hi), "history");
    char steps[1024] = "steps: ";
    for (size_t i = 0; i < hi.undo_steps + hi.redo_steps; i++) {
        if (i) strncat(steps, ", ", sizeof steps - strlen(steps) - 1);
        strncat(steps, step_name(doc, i, NULL), sizeof steps - strlen(steps) - 1);
    }
    line("%s", steps);
    for (int k = 0; k < 2; k++) {
        if (bk_img_doc_undo(doc) < 0) check(-1, "undo");
    }
    if (bk_img_doc_redo(doc) < 0) check(-1, "redo");
    check(bk_img_doc_history_info(doc, &hi), "history");
    line("undone twice, redone once: %zu to undo", (size_t)hi.undo_steps);
    uint8_t *file = NULL;
    size_t len = 0;
    check(bk_img_doc_to_bkimage(doc, NULL, 0, ctl, &file, &len), "text.bkimage");
    FILE *f = fopen(at("text/text.bkimage"), "wb");
    if (!f || fwrite(file, 1, len, f) != len || fclose(f) != 0) check(BK_ERR_IO, "text.bkimage");
    unsigned version = len > 21 ? (unsigned)file[20] | (unsigned)file[21] << 8 : 0;
    BkImgLoaded back = {0};
    check(bk_img_doc_load(file, len, NULL, 0, ctl, &back), "text.bkimage");
    line("text.bkimage: version %u, reads back as %s document", version,
         bk_img_doc_equal(back.doc, doc) == 1 ? "the same" : "another");
    bk_img_doc_free(back.doc);
    bk_buffer_free(file, len);
    BkImgScript *script = NULL;
    check(bk_img_doc_record_take(doc, &script), "the script");
    const char *path = at("text/session.json");
    check(bk_img_script_save(script, path, strlen(path), 0), "session.json");
    size_t entries = 0;
    check(bk_img_script_info(script, NULL, NULL, NULL, &entries), "the script");
    struct stat sb;
    if (stat(path, &sb) != 0) check(BK_ERR_IO, "session.json");
    line("session.json: %lld bytes, %zu entries", (long long)sb.st_size, entries);
    bk_img_script_free(script);
    check(bk_img_script_load(path, strlen(path), &script), "session.json");
    BkImgDoc *played = NULL;
    check(bk_img_doc_clone(src, &played), "a copy");
    check(bk_img_script_play(script, played, ctl), "playing");
    line("played back: %s document", bk_img_doc_equal(played, doc) == 1 ? "the same" : "another");
    bk_img_script_free(script);
    bk_img_doc_free(played);
    bk_img_doc_free(doc);
}

static BkImgPipeline *pipeline(const char *steps) {
    char t[512];
    snprintf(t, sizeof t, "{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": %s}", steps);
    BkImgPipeline *p = NULL;
    check(bk_img_pipeline_from_text(t, strlen(t), "", 0, NULL, &p), "a pipeline");
    return p;
}

static void filter(BkImgDoc *doc, const char *what, uint64_t id, uint8_t mask, const char *steps) {
    BkImgPipeline *p = pipeline(steps);
    uint64_t st = stamp_of(doc);
    check(bk_img_doc_filter(doc, id, mask, p), what);
    line("%s: %zu tiles", what, tiles_since(doc, st));
    bk_img_pipeline_free(p);
}

/* Filters (2e): the sky blurred, a mask smoothed and the sun sharpened inside a soft selection, a preview replaced
   by a newer one and applied, undone and redone, played back. */
static void filters(BkImgDoc *src, size_t threads) {
    make_dir(at("filters"));
    BkImgDoc *doc = NULL;
    check(bk_img_doc_clone(src, &doc), "a copy");
    check(bk_img_doc_history_on(doc, NULL), "history");
    check(bk_img_doc_set_threads(doc, (uint32_t)threads), "threads");
    check(bk_img_doc_record_start_hashed(doc), "recording");
    const uint64_t sky = 1, sun = 2, far = 5, near = 6;
    check(bk_img_doc_select_ellipse(doc, 40, 30, 240, 140, 0, 1), "ellipse");
    check(bk_img_doc_select_feather(doc, 6), "feather");
    selection_line(doc, "select a soft ellipse");
    filter(doc, "blur the sky", sky, 0, "[{\"gaussian_blur\": {\"sigma_x\": 4, \"sigma_y\": 4}}]");
    filter(doc, "smooth the far hill's mask", far, 1, "[{\"median\": {\"radius\": 3}}]");
    filter(doc, "sharpen and brighten the sun", sun, 0,
           "[{\"unsharp_mask\": {\"amount\": 1, \"sigma\": 1.5}}, {\"brightness_contrast\": {\"contrast\": 0.15}}]");
    BkImgPipeline *median = pipeline("[{\"median\": {\"radius\": 6}}]");
    BkImgPipeline *blur = pipeline("[{\"gaussian_blur\": {\"sigma_x\": 2.5, \"sigma_y\": 2.5}}]");
    BkImgPreview *first = NULL, *p = NULL;
    check(bk_img_doc_preview(doc, near, 0, median, NULL, &first), "a preview");
    BkImgRect view = {0, 100, 320, 100};
    check(bk_img_doc_preview(doc, near, 0, blur, &view, &p), "a newer preview");
    check(bk_img_preview_free(first), "the first preview");
    line("preview the near hill's median, then a blur instead");
    uint32_t state = 0;
    check(bk_img_preview_wait(p, -1, &state), "waiting");
    if (state != BK_IMG_PREVIEW_DONE) check(-1, "the preview did not finish");
    uint64_t done = 0, total = 0;
    check(bk_img_preview_progress(p, &done, &total), "progress");
    line("preview: done, %llu of %llu tiles", (unsigned long long)done, (unsigned long long)total);
    BkImgRaster *r = NULL;
    check(bk_img_preview_render(p, doc, &view, ctl, &r), "the preview");
    save("filters/preview.png", r);
    uint64_t st = stamp_of(doc);
    check(bk_img_doc_apply_preview(doc, p), "apply the preview");
    line("apply the preview: %zu tiles", tiles_since(doc, st));
    bk_img_preview_free(p);
    bk_img_pipeline_free(median);
    bk_img_pipeline_free(blur);
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("filters/filtered.png", r);
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(doc, &hi), "history");
    char steps[1024] = "steps: ";
    for (size_t i = 0; i < hi.undo_steps + hi.redo_steps; i++) {
        if (i) strncat(steps, ", ", sizeof steps - strlen(steps) - 1);
        strncat(steps, step_name(doc, i, NULL), sizeof steps - strlen(steps) - 1);
    }
    line("%s", steps);
    for (int k = 0; k < 2; k++) {
        if (bk_img_doc_undo(doc) < 0) check(-1, "undo");
    }
    if (bk_img_doc_redo(doc) < 0) check(-1, "redo");
    check(bk_img_doc_history_info(doc, &hi), "history");
    line("undone twice, redone once: %zu to undo", (size_t)hi.undo_steps);
    BkImgScript *script = NULL;
    check(bk_img_doc_record_take(doc, &script), "the script");
    const char *path = at("filters/session.json");
    check(bk_img_script_save(script, path, strlen(path), 0), "session.json");
    size_t entries = 0;
    check(bk_img_script_info(script, NULL, NULL, NULL, &entries), "the script");
    struct stat sb;
    if (stat(path, &sb) != 0) check(BK_ERR_IO, "session.json");
    line("session.json: %lld bytes, %zu entries", (long long)sb.st_size, entries);
    bk_img_script_free(script);
    check(bk_img_script_load(path, strlen(path), &script), "session.json");
    BkImgDoc *played = NULL;
    check(bk_img_doc_clone(src, &played), "a copy");
    check(bk_img_script_play(script, played, ctl), "playing");
    line("played back: %s document", bk_img_doc_equal(played, doc) == 1 ? "the same" : "another");
    bk_img_script_free(script);
    bk_img_doc_free(played);
    bk_img_doc_free(doc);
}

static void view_line(BkImgView *v, const char *what) {
    double z = 0;
    int64_t ox = 0, oy = 0;
    check(bk_img_view_zoom(v, &z), "zoom");
    check(bk_img_view_origin(v, &ox, &oy), "origin");
    line("view: %s %.4f, origin %lld %lld", what, z, (long long)ox, (long long)oy);
}

/* The canvas view (3a): headless renders at several zooms, a device scale of 2, the ants at two phases, grids,
 * bounds and guides, and a document change redrawing only its chunks. */
static void canvas_view(BkImgDoc *doc, size_t threads) {
    make_dir(at("view"));
    check(bk_img_doc_set_threads(doc, (uint32_t)threads), "threads");
    check(bk_img_doc_select_ellipse(doc, 60, 40, 200, 120, 0, 1), "ellipse");
    BkImgCache *cache = NULL;
    check(bk_img_doc_cache(doc, &cache), "the document's cache");
    BkImgView *v = NULL;
    check(bk_img_view_new(240, 160, 1.0, &v), "a view");
    check(bk_img_view_set_cache(v, cache), "sharing the cache");
    check(bk_img_view_set_threads(v, (uint32_t)threads), "threads");
    check(bk_img_view_fit(v, doc), "fit");
    view_line(v, "fitted at");
    const char *names[5] = {"33", "50", "100", "200", "800"};
    const double zooms[5] = {1.0 / 3.0, 0.5, 1.0, 2.0, 8.0};
    const double anchor[2] = {60, 40};
    char rel[64];
    BkImgRaster *r = NULL;
    for (int k = 0; k < 5; k++) {
        check(bk_img_view_set_zoom(v, zooms[k], anchor), "zoom");
        check(bk_img_view_render(v, doc, &r), "render");
        snprintf(rel, sizeof rel, "view/zoom_%s.png", names[k]);
        save(rel, r);
        view_line(v, "zoom");
    }
    int64_t cx = 0, cy = 0;
    check(bk_img_view_pixel_at(v, 120, 80, &cx, &cy), "pixel_at");
    line("view: the centre shows canvas pixel %lld %lld", (long long)cx, (long long)cy);
    BkImgView *hi = NULL;
    check(bk_img_view_new(480, 320, 2.0, &hi), "a view");
    check(bk_img_view_set_cache(hi, cache), "sharing the cache");
    check(bk_img_view_set_threads(hi, (uint32_t)threads), "threads");
    check(bk_img_view_set_zoom(hi, 2.0, anchor), "zoom");
    check(bk_img_view_render(hi, doc, &r), "render");
    uint32_t w = 0, h = 0;
    check(bk_img_raster_info(r, &w, &h, NULL), "size");
    line("view: scale 2, %ux%u pixels", w, h);
    save("view/retina_200.png", r);
    bk_img_view_free(hi);
    check(bk_img_view_fit(v, doc), "fit");
    for (int phase = 0; phase <= 3; phase += 3) {
        check(bk_img_view_set_ants_phase(v, (uint8_t)phase), "ants");
        check(bk_img_view_render(v, doc, &r), "render");
        snprintf(rel, sizeof rel, "view/ants_%d.png", phase);
        save(rel, r);
    }
    const char *s = "{\"grid\": {\"spacing\": 32, \"subdivisions\": 4}, \"bounds\": 2, "
                    "\"outline\": {\"static\": [255, 64, 0]}}";
    check(bk_img_view_set_settings(v, s, strlen(s)), "settings");
    const char *g = "[{\"vertical\": 160}, {\"horizontal\": 100.5}]";
    check(bk_img_doc_set_guides(doc, g, strlen(g)), "guides");
    check(bk_img_view_render(v, doc, &r), "render");
    save("view/overlays.png", r);
    uint64_t done = 0, all = 0;
    check(bk_img_view_progress(v, NULL, &all), "progress");
    BkImgLayerInfo li;
    check(bk_img_doc_layer_info(doc, 3, &li), "stripes");
    li.visible = 0;
    check(bk_img_doc_layer_set_info(doc, 3, &li), "hide the stripes");
    check(bk_img_view_update(v, doc), "update");
    check(bk_img_view_wait(v, -1, NULL), "wait");
    check(bk_img_view_progress(v, &done, NULL), "progress");
    line("view: hiding the stripes redrew %llu of %llu chunks", (unsigned long long)done, (unsigned long long)all);
    check(bk_img_view_render(v, doc, &r), "render");
    save("view/changed.png", r);
    bk_img_view_free(v);
    uint32_t n = 0, lw = 0, lh = 0;
    check(bk_img_doc_level_count(doc, &n), "levels");
    check(bk_img_doc_level_size(doc, 2, &lw, &lh), "level 2");
    line("pyramid: %u levels, level 2 is %ux%u", n, lw, lh);
    BkImgRenderer *rend = NULL;
    check(bk_img_renderer_new_cached(cache, &rend), "a renderer");
    check(bk_img_renderer_render_level(rend, doc, 2, NULL, ctl, &r), "level 2");
    save("view/level_2.png", r);
    bk_img_renderer_free(rend);
    bk_img_cache_free(cache);
}

/* The editor's UI (3b): a menu bar, a submenu, a context menu on the canvas viewport and shortcuts, driven by keys
 * and the pointer headless; the events, the shortcuts text and three drawn frames. */
static BkUi *eu;

static uint32_t eu_cmd(const char *name) {
    uint32_t id = 0;
    check(bk_ui_command_add(eu, name, strlen(name), &id), name);
    return id;
}

static uint32_t eu_menu(uint32_t parent, const char *title) {
    uint32_t id = 0;
    check(bk_ui_add_menu(eu, parent, title, strlen(title), &id), title);
    return id;
}

static uint32_t eu_item(uint32_t menu, const char *text, uint32_t command) {
    uint32_t id = 0;
    check(bk_ui_add_menu_item(eu, menu, text, strlen(text), command, &id), text);
    return id;
}

static void eu_shot(const char *rel) {
    BkSurface *s = NULL;
    bk_surface_new(480, 300, &s);
    BkImgRaster *r = NULL;
    check(bk_surface_fill(s, 0x10121AFFu), "fill");
    check(bk_ui_draw(eu, s), "draw");
    check(bk_img_raster_from_surface(s, &r), "raster");
    bk_surface_free(s);
    save(rel, r);
}

static void eu_click(int button, int x, int y) {
    bk_ui_pointer_button(eu, button, 1, x, y);
    bk_ui_pointer_button(eu, button, 0, x, y);
}

static void editor_ui(void) {
    uint32_t col, bar, canvas, paper, w;
    make_dir(at("ui"));
    check(bk_ui_new(480, 300, &eu), "ui");
    check(bk_ui_set_platform(eu, BK_UI_PLATFORM_OTHER), "platform");
    BkUiSize fill = {BK_UI_SIZE_FILL, 1}, fit = {BK_UI_SIZE_FIT, 0};
    check(bk_ui_add_column(eu, BK_UI_ROOT, &col), "column");
    check(bk_ui_set_size(eu, col, fill, fill), "size");
    check(bk_ui_add_menu_bar(eu, col, &bar), "bar");
    check(bk_ui_set_size(eu, bar, fill, fit), "size");
    BkSurface *ps = NULL;
    bk_surface_new(32, 32, &ps);
    check(bk_surface_fill(ps, 0x466058FFu), "fill");
    check(bk_ui_register_image(eu, ps, &paper), "image");
    bk_surface_free(ps);
    check(bk_ui_add_viewport(eu, col, paper, &canvas), "viewport");
    check(bk_ui_set_size(eu, canvas, fill, fill), "size");
    check(bk_ui_set_scope_name(eu, canvas, "canvas", 6), "scope");
    uint32_t open = eu_cmd("file.open"), save_c = eu_cmd("file.save"), undo = eu_cmd("edit.undo");
    uint32_t redo = eu_cmd("edit.redo"), grid = eu_cmd("view.grid"), fitc = eu_cmd("view.fit");
    uint32_t actual = eu_cmd("view.actual"), brush = eu_cmd("tool.brush");
    check(bk_ui_command_set_check(eu, grid, BK_UI_CHECK_CHECK, 0), "check");
    check(bk_ui_command_set_check(eu, fitc, BK_UI_CHECK_RADIO, 1), "radio");
    check(bk_ui_command_set_check(eu, actual, BK_UI_CHECK_RADIO, 1), "radio");
    check(bk_ui_command_set_checked(eu, fitc, 1), "checked");
    check(bk_ui_command_set_enabled(eu, redo, 0), "enabled");
    const struct {
        uint32_t cmd;
        const char *keys;
        uint32_t scope;
    } binds[6] = {{open, "primary+o", 0}, {save_c, "primary+s", 0}, {undo, "primary+z", 0},
                  {redo, "primary+shift+z", 0}, {grid, "primary+quote", 0}, {brush, "b", canvas}};
    for (int i = 0; i < 6; i++)
        check(bk_ui_shortcut_bind(eu, binds[i].cmd, binds[i].keys, strlen(binds[i].keys), binds[i].scope), "bind");
    uint32_t file = eu_menu(bar, "&File");
    eu_item(file, "&Open...", open);
    eu_item(file, "&Save", save_c);
    check(bk_ui_add_menu_separator(eu, file, &w), "separator");
    uint32_t recent = eu_menu(file, "&Recent");
    eu_item(recent, "hills.bkimage", 0);
    eu_item(recent, "sky.bkimage", 0);
    uint32_t edit = eu_menu(bar, "&Edit");
    eu_item(edit, "&Undo", undo);
    eu_item(edit, "&Redo", redo);
    uint32_t view = eu_menu(bar, "&View");
    eu_item(view, "Show &grid", grid);
    check(bk_ui_add_menu_separator(eu, view, &w), "separator");
    uint32_t zoom = eu_menu(view, "&Zoom");
    eu_item(zoom, "&Fit", fitc);
    eu_item(zoom, "&Actual size", actual);
    uint32_t context = eu_menu(col, "Canvas");
    eu_item(context, "&Undo", undo);
    uint32_t grid_row = eu_item(context, "Show &grid", grid);
    check(bk_ui_set_context_menu(eu, canvas, context), "context");
    uint32_t count = 0;
    check(bk_ui_command_count(eu, &count), "count");
    line("ui: %u commands, %d menus", count, 5);

    bk_ui_key(eu, BK_K_V, 1, BK_UI_MOD_ALT);
    bk_ui_key(eu, BK_K_DOWN, 1, 0);
    bk_ui_key(eu, BK_K_RIGHT, 1, 0);
    bk_ui_key(eu, BK_K_DOWN, 1, 0);
    eu_shot("ui/view_menu.png");
    bk_ui_key(eu, BK_K_RETURN, 1, 0);
    bk_ui_key(eu, BK_K_QUOTE, 1, BK_UI_MOD_CTRL);
    bk_ui_key(eu, BK_K_B, 1, 0);
    check(bk_ui_focus(eu, canvas), "focus");
    bk_ui_key(eu, BK_K_B, 1, 0);
    eu_click(3, 300, 200);
    eu_shot("ui/context.png");
    BkUiRect r;
    if (bk_ui_menu_row_rect(eu, grid_row, &r) != 1) check(BK_ERR_INVALID, "no grid row");
    bk_ui_pointer_moved(eu, r.x + r.w / 2, r.y + r.h / 2);
    eu_click(1, r.x + r.w / 2, r.y + r.h / 2);
    if (bk_ui_menu_title_rect(eu, file, &r) != 1) check(BK_ERR_INVALID, "no File title");
    eu_click(1, r.x + 4, r.y + 4);
    if (bk_ui_menu_row_rect(eu, recent, &r) != 1) check(BK_ERR_INVALID, "no Recent row");
    bk_ui_pointer_moved(eu, r.x + 4, r.y + 4);
    eu_shot("ui/file_menu.png");
    bk_ui_key(eu, BK_K_ESCAPE, 1, 0);
    bk_ui_key(eu, BK_K_ESCAPE, 1, 0);
    BkUiEvent e;
    char text[256];
    size_t n = 0;
    while (bk_ui_poll(eu, &e) == 1) {
        if (e.kind == BK_UI_EVENT_COMMAND) {
            check(bk_ui_command_name(eu, (uint32_t)e.data, (uint8_t *)text, sizeof text - 1, &n), "name");
            text[n < sizeof text ? n : sizeof text - 1] = 0;
            line("ui: command %s (widget %u)", n ? text : "(unnamed)", e.widget);
        } else if (e.kind == BK_UI_EVENT_MENU_OPENED || e.kind == BK_UI_EVENT_MENU_CLOSED) {
            check(bk_ui_text(eu, e.widget, (uint8_t *)text, sizeof text - 1, &n), "title");
            text[n < sizeof text ? n : sizeof text - 1] = 0;
            line("ui: %s %s (widget %u)", e.kind == BK_UI_EVENT_MENU_OPENED ? "opened" : "closed", text, e.widget);
        } else {
            line("ui: event %u (widget %u)", e.kind, e.widget);
        }
    }
    const char *tf[2] = {"false", "true"};
    line("ui: grid %s, actual size %s, fit %s", tf[bk_ui_command_checked(eu, grid) == 1],
         tf[bk_ui_command_checked(eu, actual) == 1], tf[bk_ui_command_checked(eu, fitc) == 1]);
    char all[1024];
    check(bk_ui_shortcuts_text(eu, (uint8_t *)all, sizeof all, &n), "shortcuts");
    FILE *f = fopen(at("ui/shortcuts.txt"), "wb");
    if (!f || fwrite(all, 1, n, f) != n || fclose(f) != 0) check(BK_ERR_IO, "shortcuts.txt");
    const char *t1 = "brightkiln shortcuts 1\nfile.save = f2\n";
    check(bk_ui_set_shortcuts_text(eu, t1, strlen(t1), NULL), "set shortcuts");
    uint32_t scope = 0;
    check(bk_ui_shortcut_get(eu, save_c, 0, (uint8_t *)text, sizeof text - 1, &n, &scope), "shortcut");
    char label[64];
    size_t ln = 0;
    check(bk_ui_shortcut_label(eu, text, n, (uint8_t *)label, sizeof label - 1, &ln), "label");
    label[ln < sizeof label ? ln : sizeof label - 1] = 0;
    line("ui: save is now %s", label);
    const char *t2 = "brightkiln shortcuts 1\nfile.open = f2\n";
    uint32_t at_line = 0;
    if (bk_ui_set_shortcuts_text(eu, t2, strlen(t2), &at_line) != BK_ERR_INVALID) check(BK_ERR_INVALID, "refused");
    n = bk_last_error_message((uint8_t *)all, sizeof all - 1);
    all[n < sizeof all ? n : sizeof all - 1] = 0;
    const char *msg = strstr(all, ": ");
    line("ui: refused at line %u: %s", at_line, msg ? msg + 2 : all);
    check(bk_ui_free(eu), "free");
}

/* The events so far, one line each (3b2's kinds by name). */
static void ed_log(void) {
    BkUiEvent e;
    while (bk_ui_poll(eu, &e) == 1) {
        if (e.kind == BK_UI_EVENT_CLICKED) {
            line("dialogs: clicked (widget %u)", e.widget);
        } else if (e.kind == BK_UI_EVENT_CHANGED) {
            line("dialogs: changed (widget %u)", e.widget);
        } else if (e.kind == BK_UI_EVENT_SUBMITTED) {
            line("dialogs: submitted (widget %u)", e.widget);
        } else if (e.kind == BK_UI_EVENT_DIALOG_CLOSED) {
            line("dialogs: dialog_closed %llu (widget %u)", (unsigned long long)e.data, e.widget);
        } else if (e.kind == BK_UI_EVENT_DIALOG_RESPONSE) {
            line("dialogs: dialog_response %llu (widget %u)", (unsigned long long)e.data, e.widget);
        } else {
            line("dialogs: event %u (widget %u)", e.kind, e.widget);
        }
    }
}

static uint32_t ed_focused(void) {
    uint32_t w = 0;
    bk_ui_focused(eu, &w);
    return w;
}

static size_t ed_open(void) {
    size_t n = 0;
    check(bk_ui_dialogs(eu, NULL, 0, &n), "dialogs");
    return n;
}

/* The editor's dialogs (3b2): a layer's properties in a dialog that holds, a question stacked over it and a
 * message, driven by keys headless; the events and two drawn frames. */
static void editor_dialogs(void) {
    uint32_t col, w, props_button, props, body, name, visible, opacity, ok, question, message;
    check(bk_ui_new(480, 300, &eu), "ui");
    check(bk_ui_set_platform(eu, BK_UI_PLATFORM_OTHER), "platform");
    check(bk_ui_add_column(eu, BK_UI_ROOT, &col), "column");
    check(bk_ui_add_label(eu, col, "Layers: Sun, Hills, Sky", 23, &w), "label");
    check(bk_ui_add_button(eu, col, "Layer properties...", 19, &props_button), "button");
    check(bk_ui_add_dialog(eu, "Layer properties", 16, &props), "dialog");
    check(bk_ui_dialog_body(eu, props, &body), "body");
    check(bk_ui_add_label(eu, body, "Name:", 5, &w), "label");
    check(bk_ui_add_text_input(eu, body, "Sun", 3, &name), "input");
    check(bk_ui_add_checkbox(eu, body, "Visible", 7, 1, &visible), "checkbox");
    check(bk_ui_add_label(eu, body, "Opacity:", 8, &w), "label");
    check(bk_ui_add_slider(eu, body, 0, 100, 100, &opacity), "slider");
    check(bk_ui_add_dialog_button(eu, props, "OK", 2, 1, &ok), "OK");
    check(bk_ui_add_dialog_button(eu, props, "Cancel", 6, 0, &w), "Cancel");
    check(bk_ui_set_dialog_default(eu, props, ok), "default");
    check(bk_ui_set_dialog_cancel(eu, props, 1, 0), "cancel");
    check(bk_ui_set_dialog_hold(eu, props, 1), "hold");
    line("dialogs: properties %u (body %u), %zu dialogs open", props, body, ed_open());

    check(bk_ui_focus(eu, props_button), "focus");
    check(bk_ui_open_dialog(eu, props), "open");
    line("dialogs: focus on %u inside %u", ed_focused(), props);
    bk_ui_key(eu, BK_K_A, 1, BK_UI_MOD_CTRL);
    bk_ui_type_text(eu, "Morning sun", 11);
    bk_ui_key(eu, BK_K_TAB, 1, 0);
    bk_ui_key(eu, BK_K_SPACE, 1, 0);
    bk_ui_key(eu, BK_K_TAB, 1, 0);
    for (int i = 0; i < 3; i++) bk_ui_key(eu, BK_K_LEFT, 1, 0);
    bk_ui_key(eu, BK_K_RETURN, 1, 0);
    ed_log();
    const char *q = "Apply the changes to Sun?\nThis can be undone.";
    check(bk_ui_question_dialog(eu, "Apply", 5, q, strlen(q), BK_UI_BUTTONS_YES_NO_CANCEL, &question), "question");
    line("dialogs: %zu open, focus on %u", ed_open(), ed_focused());
    eu_shot("ui/dialog.png");
    bk_ui_key(eu, BK_K_RETURN, 1, 0);
    ed_log();
    line("dialogs: question gone %s", bk_ui_contains(eu, question) == 0 ? "true" : "false");
    check(bk_ui_close_dialog(eu, props, BK_UI_ANSWER_YES), "close");
    ed_log();
    char nm[128], text[256];
    size_t n = 0;
    float v = 0;
    check(bk_ui_text(eu, name, (uint8_t *)nm, sizeof nm - 1, &n), "name");
    nm[n < sizeof nm ? n : sizeof nm - 1] = 0;
    check(bk_ui_value(eu, opacity, &v), "value");
    snprintf(text, sizeof text, "Name: %s\nVisible: %s\nOpacity: %.1f", nm,
             bk_ui_checked(eu, visible) == 1 ? "true" : "false", (double)v);
    check(bk_ui_message_dialog(eu, "Layer properties", 16, text, strlen(text), &message), "message");
    eu_shot("ui/message.png");
    bk_ui_key(eu, BK_K_ESCAPE, 1, 0);
    ed_log();
    line("dialogs: message %u closed, focus back on %u, %zu open", message, ed_focused(), ed_open());
    char *rest = text;
    for (char *nl; (nl = strchr(rest, '\n')) != NULL; rest = nl + 1) {
        *nl = 0;
        line("dialogs: %s", rest);
    }
    line("dialogs: %s", rest);
    check(bk_ui_free(eu), "free");
}

static uint32_t ec_part(uint32_t picker, uint32_t which) {
    uint32_t w = 0;
    check(bk_ui_color_picker_part(eu, picker, which, &w), "part");
    return w;
}

static void ec_click(int x, int y) {
    bk_ui_pointer_moved(eu, x, y);
    bk_ui_pointer_button(eu, 1, 1, x, y);
    bk_ui_pointer_button(eu, 1, 0, x, y);
}

/* The editor's colours (3b2b): a colour dialog at 16 bits answered from its fields, and a picker at 8 bits used by
 * the pointer; the colours, the recent colours and a drawn frame. */
static void editor_colours(void) {
    uint32_t row, picker, d, p;
    uint16_t c[4], start[4] = {255, 200, 40, 255}, black[4] = {0, 0, 0, 65535};
    check(bk_ui_new(520, 420, &eu), "ui");
    check(bk_ui_set_platform(eu, BK_UI_PLATFORM_OTHER), "platform");
    BkUiSize fill = {BK_UI_SIZE_FILL, 1};
    check(bk_ui_add_row(eu, BK_UI_ROOT, &row), "row");
    check(bk_ui_set_size(eu, row, fill, fill), "size");
    check(bk_ui_add_color_picker(eu, row, start, 8, &picker), "picker");
    uint32_t presets[3] = {0xC83C32FFu, 0x3CA05AFFu, 0x286ED2C8u};
    check(bk_ui_set_color_picker_swatches(eu, picker, presets, 3), "swatches");

    check(bk_ui_color_dialog(eu, "Fill colour", 11, black, 16, &d), "dialog");
    check(bk_ui_dialog_color_picker(eu, d, &p), "dialog picker");
    const char *texts[2] = {"#3080c0", "200"};
    uint32_t which[2] = {BK_UI_PICKER_HEX, BK_UI_PICKER_HUE_FIELD};
    for (int i = 0; i < 2; i++) {
        check(bk_ui_focus(eu, ec_part(p, which[i])), "focus");
        bk_ui_key(eu, BK_K_A, 1, BK_UI_MOD_CTRL);
        bk_ui_type_text(eu, texts[i], strlen(texts[i]));
    }
    bk_ui_key(eu, BK_K_RETURN, 1, 0);
    float f[4];
    check(bk_ui_color_picker_value(eu, p, c, NULL), "value");
    check(bk_ui_color_picker_float(eu, p, f), "floats");
    BkUiEvent e;
    while (bk_ui_poll(eu, &e) == 1) {
        if (e.kind == BK_UI_EVENT_CHANGED) {
            line("colours: changed (widget %u)", e.widget);
        } else if (e.kind == BK_UI_EVENT_CLICKED) {
            line("colours: clicked (widget %u)", e.widget);
        } else if (e.kind == BK_UI_EVENT_DIALOG_CLOSED) {
            line("colours: dialog_closed %llu (widget %u)", (unsigned long long)e.data, e.widget);
        } else {
            line("colours: event %u (widget %u)", e.kind, e.widget);
        }
    }
    line("colours: fill %u %u %u %u at 16 bits", c[0], c[1], c[2], c[3]);
    line("colours: as floats %.6f %.6f %.6f %.6f", (double)f[0], (double)f[1], (double)f[2], (double)f[3]);
    char text[512];
    size_t n = 0;
    check(bk_ui_recent_colors_text(eu, (uint8_t *)text, sizeof text - 1, &n), "recent");
    while (n > 0 && text[n - 1] == '\n') n--;
    text[n] = 0;
    for (size_t i = 0; i < n; i++)
        if (text[i] == '\n') text[i] = ' ';
    line("colours: recent %s", text);
    check(bk_ui_remove(eu, d), "remove");

    BkUiRect r;
    check(bk_ui_layout(eu), "layout");
    if (bk_ui_rect(eu, ec_part(picker, BK_UI_PICKER_SQUARE), &r) != 1) check(BK_ERR_INVALID, "no square");
    ec_click(r.x + r.w / 2, r.y + r.h / 2);
    check(bk_ui_color_picker_value(eu, picker, c, NULL), "value");
    line("colours: square %u %u %u %u", c[0], c[1], c[2], c[3]);
    /* The third preset: the swatch row holds old, new, then the presets' row. */
    uint32_t sw_row = 0, kids[8];
    size_t nk = 0;
    check(bk_ui_parent(eu, ec_part(picker, BK_UI_PICKER_NEW), &sw_row), "parent");
    check(bk_ui_children(eu, sw_row, kids, 8, &nk), "children");
    uint32_t presets_row = kids[nk - 1];
    check(bk_ui_children(eu, presets_row, kids, 8, &nk), "children");
    if (bk_ui_rect(eu, kids[2], &r) != 1) check(BK_ERR_INVALID, "no swatch");
    ec_click(r.x + 2, r.y + 2);
    check(bk_ui_color_picker_value(eu, picker, c, NULL), "value");
    check(bk_ui_text(eu, ec_part(picker, BK_UI_PICKER_HEX), (uint8_t *)text, sizeof text - 1, &n), "hex");
    text[n] = 0;
    line("colours: preset %u %u %u %u (%s)", c[0], c[1], c[2], c[3], text);
    int changed = 0;
    while (bk_ui_poll(eu, &e) == 1)
        if (e.kind == BK_UI_EVENT_CHANGED) changed++;
    size_t owned = 0;
    check(bk_ui_owned_image_count(eu, &owned), "owned");
    line("colours: %d changes, %zu images owned", changed, owned);
    BkSurface *s = NULL;
    bk_surface_new(520, 420, &s);
    BkImgRaster *rr = NULL;
    check(bk_surface_fill(s, 0x10121AFFu), "fill");
    check(bk_ui_draw(eu, s), "draw");
    check(bk_img_raster_from_surface(s, &rr), "raster");
    bk_surface_free(s);
    save("ui/picker.png", rr);
    check(bk_ui_free(eu), "free");
}

/* A layer's picture for the browser grid: 48 + 13i % 80 by 36 + 7i % 60, from integer arithmetic. */
static BkSurface *layer_picture(uint32_t i) {
    uint32_t w = 48 + (i * 13) % 80, h = 36 + (i * 7) % 60;
    uint8_t *px = malloc((size_t)w * h * 4);
    if (!px) check(BK_ERR_INVALID, "memory");
    for (uint32_t y = 0; y < h; y++) {
        for (uint32_t x = 0; x < w; x++) {
            uint8_t *p = px + ((size_t)y * w + x) * 4;
            p[0] = (uint8_t)(((x * 255 / (w - 1)) ^ (i * 29)) & 255);
            p[1] = (uint8_t)(y * 255 / (h - 1));
            p[2] = (uint8_t)((i * 41) % 256);
            p[3] = 255;
        }
    }
    BkSurface *s = NULL;
    bk_surface_from_rgba(w, h, px, (size_t)w * h * 4, &s);
    free(px);
    if (!s) check(BK_ERR_INVALID, "picture");
    return s;
}

/* The browser grid's items: 40 layers, keys their numbers. */
static size_t et_count(void *user, int32_t has_parent, uint64_t parent) {
    (void)user, (void)has_parent, (void)parent;
    return 40;
}

static void et_row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *row) {
    char label[64];
    (void)user, (void)has_parent, (void)parent;
    if (index == 0)
        snprintf(label, sizeof label, "The sun over the far hills");
    else
        snprintf(label, sizeof label, "Layer %zu", index);
    bk_ui_row_add_cell(row, label, strlen(label));
}

static uint32_t et_grid;
static int et_changed;

/* Lay out; the keys asked for since the last call into `keys` (the "changed" events counted). */
static size_t et_drain(uint64_t *keys, size_t cap) {
    size_t n = 0;
    BkUiEvent e;
    check(bk_ui_layout(eu), "layout");
    while (bk_ui_poll(eu, &e) == 1) {
        if (e.kind == BK_UI_EVENT_THUMBNAIL_WANTED && n < cap) keys[n++] = e.data;
        if (e.kind == BK_UI_EVENT_CHANGED) et_changed++;
    }
    return n;
}

static void et_give(const uint64_t *keys, size_t n, int parity) {
    for (size_t i = 0; i < n; i++) {
        if (parity >= 0 && (int)(keys[i] % 2) != parity) continue;
        BkSurface *s = layer_picture((uint32_t)keys[i]);
        check(bk_ui_set_thumbnail(eu, et_grid, keys[i], s), "thumbnail");
        bk_surface_free(s);
    }
}

static void et_usage(const char *what) {
    size_t n = 0, b = 0;
    check(bk_ui_thumbnail_usage(eu, et_grid, &n, &b), "usage");
    line("thumbs: %s: %zu copies, %zu bytes", what, n, b);
}

static void et_state(const char *what) {
    uint64_t sel[64], cur = 0;
    size_t n = 0;
    char text[512] = "";
    check(bk_ui_selection(eu, et_grid, sel, 64, &n), "selection");
    for (size_t i = 0; i < n && i < 64; i++)
        snprintf(text + strlen(text), sizeof text - strlen(text), "%s%llu", i ? " " : "", (unsigned long long)sel[i]);
    long long c = bk_ui_view_cursor(eu, et_grid, &cur) == 1 ? (long long)cur : -1;
    line("thumbs: %s: cursor %lld, selection [%s]", what, c, text);
}

static void et_shot(const char *rel) {
    BkSurface *s = NULL;
    bk_surface_new(400, 260, &s);
    BkImgRaster *r = NULL;
    check(bk_surface_fill(s, 0x10121AFFu), "fill");
    check(bk_ui_draw(eu, s), "draw");
    check(bk_img_raster_from_surface(s, &r), "raster");
    bk_surface_free(s);
    save(rel, r);
}

/* The editor's browser grid (3b3): 40 layer pictures as thumbnails, given late (the even ones first), moved through
 * by keys, a context menu on an item, the byte budget and the grid's end; the events and two drawn frames. */
static void editor_thumbs(void) {
    uint64_t asked[64], end[64];
    size_t cols = 0;
    uint32_t menu, item, first = 0, w = 0, h = 0;
    BkUiRowSource src = {NULL, et_count, et_row, NULL, NULL, NULL, NULL};
    BkUiSize fill = {BK_UI_SIZE_FILL, 1};
    et_changed = 0;
    check(bk_ui_new(400, 260, &eu), "ui");
    check(bk_ui_set_platform(eu, BK_UI_PLATFORM_OTHER), "platform");
    check(bk_ui_add_thumbnail_grid(eu, BK_UI_ROOT, &et_grid), "grid");
    check(bk_ui_set_size(eu, et_grid, fill, fill), "size");
    check(bk_ui_set_thumbnail_size(eu, et_grid, 64), "thumbnail size");
    check(bk_ui_set_view_source(eu, et_grid, &src), "source");
    size_t n = et_drain(asked, 64);
    check(bk_ui_grid_columns(eu, et_grid, &cols), "columns");
    line("thumbs: grid %u, %zu columns, %zu asked for, %llu to %llu", et_grid, cols, n,
         (unsigned long long)asked[0], (unsigned long long)asked[n - 1]);
    et_give(asked, n, 0);
    et_usage("the even ones given");
    if (bk_ui_thumbnail_image(eu, et_grid, 0, &first) != 1) check(BK_ERR_INVALID, "no copy");
    check(bk_ui_image_size(eu, first, &w, &h), "size");
    line("thumbs: the first copy %ux%u (image %#x)", w, h, first);
    et_shot("ui/thumbs.png");
    et_give(asked, n, 1);
    check(bk_ui_focus(eu, et_grid), "focus");
    bk_ui_key(eu, BK_K_RIGHT, 1, 0);
    bk_ui_key(eu, BK_K_RIGHT, 1, 0);
    bk_ui_key(eu, BK_K_DOWN, 1, 0);
    et_state("right, right, down");
    bk_ui_key(eu, BK_K_DOWN, 1, BK_UI_MOD_SHIFT);
    et_state("shift+down");
    menu = eu_menu(BK_UI_ROOT, "Layer");
    item = eu_item(menu, "Show in layers", 0);
    (void)item;
    check(bk_ui_set_context_menu(eu, et_grid, menu), "context menu");
    check(bk_ui_layout(eu), "layout");
    BkUiRect r;
    if (bk_ui_thumbnail_rect(eu, et_grid, 6, &r) != 1) check(BK_ERR_INVALID, "item 6 does not show");
    int x = r.x + r.w / 2, y = r.y + r.h / 2;
    bk_ui_pointer_button(eu, 3, 1, x, y);
    uint32_t open[8];
    size_t nopen = 0;
    check(bk_ui_open_menus(eu, open, 8, &nopen), "open menus");
    char what[64];
    snprintf(what, sizeof what, "right press on 6 (open menus: %zu)", nopen);
    et_state(what);
    bk_ui_pointer_button(eu, 3, 0, x, y);
    check(bk_ui_close_menus(eu), "close");
    check(bk_ui_set_thumbnail_budget(eu, et_grid, 0), "budget");
    et_usage("budget 0");
    bk_ui_key(eu, BK_K_END, 1, 0);
    size_t ne = et_drain(end, 64);
    char ks[512] = "";
    for (size_t i = 0; i < ne; i++)
        snprintf(ks + strlen(ks), sizeof ks - strlen(ks), "%s%llu", i ? " " : "", (unsigned long long)end[i]);
    line("thumbs: end: asked for %s", ks);
    et_give(end, ne, -1);
    et_usage("end given");
    et_state("end");
    et_drain(end, 64);
    size_t owned = 0;
    check(bk_ui_owned_image_count(eu, &owned), "owned");
    line("thumbs: %d selection changes, %zu images owned", et_changed, owned);
    et_shot("ui/thumbs_end.png");
    check(bk_ui_free(eu), "free");
}

/* ------------------------------------------------------------------ the tool controller (3c3, 3c4) */

/* A tool session: the controller, the document, the view, the clock and what the events said. */
static BkImgTools *tt;
static BkImgDoc *td;
static BkImgView *tv;
static double tclock;
static char tnotes[4096];
static size_t tnotes_len;

static void tnote(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void tnote(const char *fmt, ...) {
    if (tnotes_len) tnotes_len += (size_t)snprintf(tnotes + tnotes_len, sizeof tnotes - tnotes_len, ", ");
    va_list a;
    va_start(a, fmt);
    int n = vsnprintf(tnotes + tnotes_len, sizeof tnotes - tnotes_len, fmt, a);
    va_end(a);
    if (n > 0) tnotes_len += (size_t)n;
}

/* What a tool event says (steps, refusals, colours picked, text wanted, layers chosen). */
static void tdrain(void) {
    BkImgToolEvent e;
    while (bk_img_tools_poll(tt, &e) == 1) {
        switch (e.kind) {
        case BK_IMG_TOOL_EVENT_STEP_MADE: tnote("step %.*s", (int)e.text_len, e.text); break;
        case BK_IMG_TOOL_EVENT_REFUSED: tnote("refused %.*s", (int)e.text_len, e.text); break;
        case BK_IMG_TOOL_EVENT_COLOR_PICKED:
            tnote("picked %u %u %u %u%s", e.color[0], e.color[1], e.color[2], e.color[3],
                  e.background ? " (background)" : "");
            break;
        case BK_IMG_TOOL_EVENT_TEXT_WANTED:
            tnote("text wanted for %llu at %.2f %.2f (\"%.*s\")", (unsigned long long)e.layer, e.x, e.y,
                  (int)e.text_len, e.text);
            break;
        case BK_IMG_TOOL_EVENT_LAYER_CHOSEN: tnote("layer %llu", (unsigned long long)e.layer); break;
        case BK_IMG_TOOL_EVENT_SAMPLED:
            tnote("sampled %u %u %u %u", e.color[0], e.color[1], e.color[2], e.color[3]);
            break;
        default: break;
        }
    }
}

static double ttick(void) {
    tclock += 1.0;
    return tclock;
}

static void tsend(uint32_t kind, uint32_t device, uint32_t buttons, const BkImgToolSample *s, size_t n) {
    BkImgToolInput e;
    memset(&e, 0, sizeof e);
    e.kind = kind;
    e.pointer = device == BK_IMG_DEVICE_MOUSE ? 0 : 1;
    e.device = device;
    e.button = BK_IMG_BUTTON_PRIMARY;
    e.buttons = buttons;
    e.samples = s;
    e.sample_count = n;
    check(bk_img_tools_event(tt, td, tv, &e), "an event");
    tdrain();
}

static BkImgToolSample tsample(double x, double y, double time, float pressure) {
    BkImgToolSample s = {0, 0, time, pressure, {0, 0}};
    check(bk_img_view_to_screen(tv, x, y, &s.x, &s.y), "to the screen");
    return s;
}

static void tkey(int32_t key) {
    BkImgToolInput e;
    memset(&e, 0, sizeof e);
    e.kind = BK_IMG_INPUT_KEY;
    e.key = key;
    e.down = 1;
    check(bk_img_tools_event(tt, td, tv, &e), "a key");
    tdrain();
}

static void tfollow(double ax, double ay, double bx, double by);

/* A mouse drag from canvas point a to b in four moves. */
static void tdrag(double ax, double ay, double bx, double by) {
    BkImgToolSample s = tsample(ax, ay, ttick(), 1.0f);
    tsend(BK_IMG_INPUT_DOWN, BK_IMG_DEVICE_MOUSE, 1, &s, 1);
    tfollow(ax, ay, bx, by);
}

/* The moves of a drag from canvas point a to b (pressed already), four of them, and the release. */
static void tfollow(double ax, double ay, double bx, double by) {
    BkImgToolSample s;
    for (int k = 1; k <= 4; k++) {
        double f = k / 4.0;
        s = tsample(ax + (bx - ax) * f, ay + (by - ay) * f, ttick(), 1.0f);
        tsend(BK_IMG_INPUT_MOVE, BK_IMG_DEVICE_MOUSE, 1, &s, 1);
    }
    s = tsample(bx, by, ttick(), 1.0f);
    tsend(BK_IMG_INPUT_UP, BK_IMG_DEVICE_MOUSE, 1, &s, 1);
}

static void tcommand(const char *name) {
    int32_t ran = 0;
    check(bk_img_tools_run_command(tt, td, tv, name, strlen(name), &ran), name);
    tdrain();
}

static void ttool(uint32_t tool, uint64_t layer) {
    check(bk_img_tools_set_tool(tt, td, tv, tool), "a tool");
    check(bk_img_tools_set_layer(tt, layer), "a layer");
    tdrain();
}

/* A pen stroke through canvas points (x, y, pressure triples), `per` samples an event. */
static void tpen(uint32_t device, const double *pts, size_t n, size_t per) {
    BkImgToolSample s = tsample(pts[0], pts[1], ttick(), (float)pts[2]);
    tsend(BK_IMG_INPUT_DOWN, device, 1, &s, 1);
    BkImgToolSample chunk[16];
    for (size_t i = 1; i < n; i += per) {
        double t = ttick();
        size_t m = 0;
        for (size_t k = i; k < n && k < i + per; k++, m++) {
            chunk[m] = tsample(pts[3 * k], pts[3 * k + 1], t + (double)m * 0.01, (float)pts[3 * k + 2]);
        }
        tsend(BK_IMG_INPUT_MOVE, device, 1, chunk, m);
    }
    s = tsample(pts[3 * (n - 1)], pts[3 * (n - 1) + 1], ttick(), (float)pts[3 * (n - 1) + 2]);
    tsend(BK_IMG_INPUT_UP, device, 1, &s, 1);
}

static void tline(const char *what) {
    tnotes[tnotes_len] = 0;
    line("tools: %s: %s", what, tnotes);
    tnotes_len = 0;
}

static void tshot(const char *rel) {
    check(bk_img_tools_update_view(tt, td, tv), "showing");
    uint32_t state = 0;
    check(bk_img_view_wait(tv, -1, &state), "waiting");
    BkImgRaster *r = NULL;
    check(bk_img_view_pixels(tv, &r), "the view");
    save(rel, r);
}

/* The tool controller (3c3, 3c4): a scripted session through a view at scale 1.5 (selections, a move, a free
   transform, a smoothed pen stroke with pressure, the pen's eraser end, a fill, a gradient with an end dragged, an
   eyedropper pick, text, a crop), the view turned and mirrored with the brush's outline over it, the steps played
   back from a script. */
static void editor_tools(BkImgDoc *src, size_t threads) {
    make_dir(at("tools"));
    check(bk_img_doc_clone(src, &td), "a copy");
    check(bk_img_doc_history_on(td, NULL), "history");
    check(bk_img_doc_set_threads(td, (uint32_t)threads), "threads");
    check(bk_img_doc_record_start(td), "recording");
    BkImgCache *cache = NULL;
    check(bk_img_doc_cache(td, &cache), "the document's cache");
    check(bk_img_view_new(480, 300, 1.5, &tv), "a view");
    check(bk_img_view_set_cache(tv, cache), "sharing the cache");
    check(bk_img_view_set_threads(tv, (uint32_t)threads), "threads");
    check(bk_img_view_fit(tv, td), "fit");
    check(bk_img_tools_new(&tt), "the tools");
    check(bk_img_tools_set_platform(tt, BK_UI_PLATFORM_OTHER), "the platform");
    const char *opts =
        "brightkiln tools 1\nbrush.size = 14\nbrush.smoothing = 6\neraser.size = 10\npen.pressure = 0 0, 0.5 0.2, 1 1\n";
    check(bk_img_tools_set_options(tt, opts, strlen(opts)), "options");
    double zoom = 0;
    check(bk_img_view_zoom(tv, &zoom), "zoom");
    line("tools: view at %.4f, %d options", zoom, 4);

    ttool(BK_IMG_TOOL_MARQUEE, 1);
    tdrag(40, 30, 120, 90);
    BkImgRect b;
    check(bk_img_doc_selection_bounds(td, &b), "bounds");
    char what[256];
    snprintf(what, sizeof what, "marquee %u %u %u %u", b.x, b.y, b.w, b.h);
    tline(what);
    ttool(BK_IMG_TOOL_MOVE, 1);
    tdrag(80, 60, 100, 70);
    tcommand("select.none");
    tline("move");
    ttool(BK_IMG_TOOL_MOVE, 2);
    tcommand("edit.free_transform");
    double q[8];
    if (bk_img_tools_transform_quad(tt, q) != 1) check(BK_ERR_INVALID, "no free transform");
    tdrag(q[4], q[5], q[4] + 16.0, q[5] + 10.0);
    tkey(BK_K_RETURN);
    tline("free transform");

    ttool(BK_IMG_TOOL_BRUSH, 5);
    const float fg1[4] = {0.9f, 0.3f, 0.1f, 1.0f};
    check(bk_img_tools_set_colors(tt, fg1, NULL), "colours");
    double stroke[13 * 3];
    for (int k = 0; k < 13; k++) {
        double f = (double)k;
        stroke[3 * k] = 30.0 + f * 20.0;
        stroke[3 * k + 1] = 150.0 + (double)((k * 7) % 11) * 2.0 - 10.0;
        stroke[3 * k + 2] = (double)(0.2f + 0.06f * (float)k);
    }
    tpen(BK_IMG_DEVICE_PEN, stroke, 13, 4);
    size_t np = 0;
    check(bk_img_tools_last_stroke(tt, NULL, 0, &np), "the stroke");
    float *pts = malloc(np * 3 * sizeof(float));
    check(bk_img_tools_last_stroke(tt, pts, np, &np), "the stroke");
    snprintf(what, sizeof what, "brush %zu points, pressure %.3f to %.3f", np, pts[2], pts[3 * np - 1]);
    free(pts);
    tline(what);
    const double erase[9] = {60, 180, 1, 140, 185, 1, 220, 178, 1};
    tpen(BK_IMG_DEVICE_ERASER, erase, 3, 1);
    uint32_t chosen = 0, active = 0;
    check(bk_img_tools_tool(tt, &chosen, &active), "the tool");
    snprintf(what, sizeof what, "eraser end (%s)", active == BK_IMG_TOOL_ERASER ? "eraser" : "brush");
    tline(what);

    ttool(BK_IMG_TOOL_FILL, 6);
    tdrag(10.5, 190.5, 10.5, 190.5);
    tline("fill");
    ttool(BK_IMG_TOOL_GRADIENT, 1);
    const float fg2[4] = {0.2f, 0.3f, 0.9f, 1.0f}, bg2[4] = {1.0f, 0.8f, 0.4f, 1.0f};
    check(bk_img_tools_set_colors(tt, fg2, bg2), "colours");
    tdrag(160, 0, 160, 80);
    tshot("tools/gradient_open.png");
    tdrag(160, 80, 200, 110);
    tkey(BK_K_RETURN);
    tline("gradient");

    ttool(BK_IMG_TOOL_EYEDROPPER, 1);
    tdrag(150.5, 60.5, 150.5, 60.5);
    tline("eyedropper");
    ttool(BK_IMG_TOOL_TEXT, 7);
    tdrag(20, 20, 20, 20);
    check(bk_img_tools_set_text(tt, td, tv, "brightkiln", 10), "text");
    tdrain();
    tline("text");
    ttool(BK_IMG_TOOL_CROP, 1);
    tdrag(8, 6, 312, 194);
    tkey(BK_K_RETURN);
    uint32_t w = 0, h = 0, depth = 0;
    check(bk_img_doc_info(td, &w, &h, &depth), "size");
    snprintf(what, sizeof what, "crop to %ux%u", w, h);
    tline(what);

    /* the view turned and mirrored, the brush's outline over it */
    check(bk_img_view_fit(tv, td), "fit");
    check(bk_img_view_set_rotation(tv, 30.0), "turn");
    check(bk_img_view_set_flip(tv, 1), "mirror");
    ttool(BK_IMG_TOOL_BRUSH, 5);
    BkImgToolSample s = tsample(150, 90, ttick(), 1.0f);
    tsend(BK_IMG_INPUT_MOVE, BK_IMG_DEVICE_MOUSE, 0, &s, 1);
    tshot("tools/turned.png");
    double rot = 0;
    check(bk_img_view_rotation(tv, &rot), "rotation");
    uint8_t *shapes = NULL;
    size_t len = 0;
    check(bk_img_view_overlay(tv, &shapes, &len), "the overlay");
    int count = 0, level = 0;
    for (size_t i = 0; i < len; i++) {
        if (shapes[i] == '{' && level++ == 0) count++;
        if (shapes[i] == '}') level--;
    }
    bk_buffer_free(shapes, len);
    line("tools: turned %.1f, %s, %d overlay shapes", rot, bk_img_view_flipped(tv) == 1 ? "mirrored" : "not mirrored",
         count);
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(td, &hi), "history");
    char names[1024];
    size_t nl = 0;
    names[0] = 0;
    for (size_t k = 0; k < hi.undo_steps; k++) {
        uint64_t bytes = 0;
        nl += (size_t)snprintf(names + nl, sizeof names - nl, "%s%s", k ? ", " : "", step_name(td, k, &bytes));
    }
    line("tools: %zu steps: %s", hi.undo_steps, names);
    BkImgRaster *r = NULL;
    check(bk_img_doc_flatten(td, ctl, &r), "flatten");
    save("tools/final.png", r);
    BkImgScript *script = NULL;
    check(bk_img_doc_record_take(td, &script), "the script");
    BkImgDoc *played = NULL;
    check(bk_img_doc_clone(src, &played), "a copy");
    check(bk_img_doc_history_on(played, NULL), "history");
    check(bk_img_script_play(script, played, ctl), "playing");
    line("tools: played back: %s", bk_img_doc_equal(played, td) == 1 ? "the same document" : "a different document");
    bk_img_script_free(script);
    bk_img_doc_free(played);
    bk_img_tools_free(tt);
    bk_img_view_free(tv);
    bk_img_cache_free(cache);
    bk_img_doc_free(td);
}

/* The document's guides as "v 160.00, h 100.50, ..." (read from their JSON text). */
static const char *guide_list(BkImgDoc *doc) {
    static char out[1024];
    uint8_t *text = NULL;
    size_t len = 0;
    check(bk_img_doc_guides(doc, &text, &len), "guides");
    char *t = malloc(len + 1);
    if (!t) check(BK_ERR_IO, "memory");
    memcpy(t, text, len);
    t[len] = 0;
    bk_buffer_free(text, len);
    size_t n = 0;
    out[0] = 0;
    for (char *p = strchr(t, '{'); p; p = strchr(p + 1, '{')) {
        int vertical = strncmp(p, "{\"vertical\"", 11) == 0;
        char *colon = strchr(p, ':');
        if (!colon) break;
        double v = strtod(colon + 1, NULL);
        n += (size_t)snprintf(out + n, sizeof out - n, "%s%s %.2f", n ? ", " : "", vertical ? "v" : "h", v);
    }
    free(t);
    return out;
}

/* Guides, rulers, snapping and numbers (5a1): guides kept in the document (saved in a version 4 .bkimage and in a
 * PSD, moved by a crop), the rulers' marks of a view, a guide dragged out of a ruler and snapped to the canvas's
 * centre, a layer moved until its edge snaps to a guide, a free transform set by numbers, a crop box set by numbers
 * with a ratio, and a colour sampled for the app. */
static void editor_guides(BkImgDoc *src, size_t threads) {
    make_dir(at("guides"));
    check(bk_img_doc_clone(src, &td), "a copy");
    check(bk_img_doc_history_on(td, NULL), "history");
    check(bk_img_doc_set_threads(td, (uint32_t)threads), "threads");
    const char *g = "[{\"vertical\": 160}, {\"horizontal\": 100.5}, {\"vertical\": 40.25}]";
    check(bk_img_doc_set_guides(td, g, strlen(g)), "guides");
    line("guides: %s", guide_list(td));
    char path[4096];
    snprintf(path, sizeof path, "%s", at("guides/guides.bkimage"));
    check(bk_img_doc_save(td, path, strlen(path), NULL, 0, ctl), "save");
    BkImgLoaded back;
    check(bk_img_doc_open(path, strlen(path), NULL, 0, ctl, &back), "open");
    line("guides: read back from .bkimage: %s", guide_list(back.doc));
    bk_img_doc_free(back.doc);
    snprintf(path, sizeof path, "%s", at("guides/guides.psd"));
    check(bk_img_doc_save_psd(td, path, strlen(path), NULL, 0, ctl), "save_psd");
    size_t nw = bk_img_warning_count();
    check(bk_img_doc_open(path, strlen(path), NULL, 0, ctl, &back), "open");
    line("guides: read back from PSD: %s (%zu warnings)", guide_list(back.doc), nw);
    bk_img_doc_free(back.doc);
    check(bk_img_doc_crop(td, 10, 20, 300, 180, 0), "crop");
    line("guides: after a crop at 10 20: %s", guide_list(td));
    check(bk_img_doc_undo(td) == 1 ? BK_OK : BK_ERR_INVALID, "undo");

    BkImgCache *cache = NULL;
    check(bk_img_doc_cache(td, &cache), "the document's cache");
    check(bk_img_view_new(480, 300, 1.5, &tv), "a view");
    check(bk_img_view_set_cache(tv, cache), "sharing the cache");
    check(bk_img_view_set_threads(tv, (uint32_t)threads), "threads");
    check(bk_img_view_set_zoom(tv, 1.25, NULL), "zoom");
    check(bk_img_view_update(tv, td), "update");
    check(bk_img_view_set_origin(tv, 30, 45), "origin");
    for (int k = 0; k < 2; k++) {
        uint32_t units = k ? BK_IMG_RULER_MILLIMETERS : BK_IMG_RULER_PIXELS;
        BkImgRulerMark marks[256];
        size_t n = 0;
        check(bk_img_view_ruler_marks(tv, td, (uint8_t)k, units, marks, 256, &n), "ruler marks");
        char labels[2048];
        size_t ll = 0;
        labels[0] = 0;
        for (size_t i = 0; i < n && i < 256; i++) {
            if (!marks[i].major) continue;
            ll += (size_t)snprintf(labels + ll, sizeof labels - ll, "%s%s@%.1f", ll ? " " : "", marks[i].label,
                                   marks[i].at);
        }
        line("rulers: %s in %s, %zu marks: %s", k ? "left" : "top", k ? "millimeters" : "pixels", n, labels);
    }

    check(bk_img_tools_new(&tt), "the tools");
    check(bk_img_tools_set_platform(tt, BK_UI_PLATFORM_OTHER), "the platform");
    const char *opts = "brightkiln tools 1\ngeneral.snap = true\nmove.auto_select = false\ncrop.ratio = 3:2\n";
    check(bk_img_tools_set_options(tt, opts, strlen(opts)), "options");
    tclock = 0;
    tnotes_len = 0;
    /* a vertical guide out of the left ruler, let go near the canvas's centre (x 160) */
    double px = 0, py = 0;
    check(bk_img_view_to_screen(tv, -20, 50, &px, &py), "to the screen");
    check(bk_img_tools_guide_from_ruler(tt, td, tv, 0, 1, px, py), "a guide from the ruler");
    tfollow(-20, 50, 162, 50);
    char what[1200];
    snprintf(what, sizeof what, "ruler: %s", guide_list(td));
    tline(what);
    /* the sun moved left until an edge meets a guide */
    ttool(BK_IMG_TOOL_MOVE, 2);
    int32_t b0[4], b1[4];
    check(bk_img_doc_content_bounds(td, 2, NULL, 0, b0), "bounds");
    tdrag(248, 78, 210, 78);
    check(bk_img_doc_content_bounds(td, 2, NULL, 0, b1), "bounds");
    snprintf(what, sizeof what, "move snapped: the sun's left edge from %d to %d", b0[0], b1[0]);
    tline(what);
    /* a free transform set by numbers */
    tcommand("edit.free_transform");
    BkImgTransformNumbers n;
    check(bk_img_tools_transform_numbers(tt, &n) == 1 ? BK_OK : BK_ERR_INVALID, "numbers");
    line("numbers: centre %.2f %.2f, %.2f x %.2f, %.2f degrees", n.x, n.y, n.width, n.height, n.angle);
    BkImgTransformNumbers set = {n.x + 10, n.y, n.width * 1.5, -n.height, 30, 1};
    check(bk_img_tools_set_transform_numbers(tt, td, tv, &set), "set numbers");
    check(bk_img_tools_transform_numbers(tt, &n) == 1 ? BK_OK : BK_ERR_INVALID, "numbers");
    line("numbers: now %.2f %.2f, %.2f x %.2f, %.2f degrees, a rectangle: %s", n.x, n.y, n.width, n.height, n.angle,
         n.rectangle ? "true" : "false");
    tkey(13);
    tline("free transform");
    /* a colour sampled for the app (the foreground stays) */
    check(bk_img_tools_sample_once(tt, td, tv), "sample once");
    tdrag(150.5, 60.5, 150.5, 60.5);
    tline("sampled");
    /* a crop box: drawn with the ratio, then set by numbers */
    ttool(BK_IMG_TOOL_CROP, 1);
    tdrag(20, 20, 200, 90);
    double box[5];
    check(bk_img_tools_crop_box(tt, box) == 1 ? BK_OK : BK_ERR_INVALID, "crop box");
    line("crop: drawn %d x %d at %.1f %.1f", (int)box[2], (int)box[3], box[0], box[1]);
    const double crop[5] = {160, 100, 240, 160, 0};
    check(bk_img_tools_set_crop_box(tt, td, tv, crop), "a crop box");
    tkey(13);
    uint32_t w = 0, h = 0;
    check(bk_img_doc_info(td, &w, &h, NULL), "info");
    snprintf(what, sizeof what, "crop: %u x %u, guides %s", w, h, guide_list(td));
    tline(what);
    BkImgRaster *r = NULL;
    check(bk_img_doc_flatten(td, ctl, &r), "flatten");
    save("guides/final.png", r);
    BkImgHistoryInfo hi;
    check(bk_img_doc_history_info(td, &hi), "history");
    char names[1024];
    size_t nl = 0;
    names[0] = 0;
    for (size_t k = 0; k < hi.undo_steps; k++) {
        uint64_t bytes = 0;
        nl += (size_t)snprintf(names + nl, sizeof names - nl, "%s%s", k ? ", " : "", step_name(td, k, &bytes));
    }
    line("guides: %zu steps: %s", hi.undo_steps, names);
    bk_img_tools_free(tt);
    bk_img_view_free(tv);
    bk_img_cache_free(cache);
    bk_img_doc_free(td);
}

/* Writes `len` bytes into a file under the output folder. */
static void write_bytes(const char *rel, const uint8_t *data, size_t len) {
    FILE *f = fopen(at(rel), "wb");
    if (!f || fwrite(data, 1, len, f) != len || fclose(f) != 0) check(BK_ERR_IO, rel);
}

/* The name of a profile (into a buffer of `cap` bytes, NUL-ended). */
static const char *profile_name(BkImgProfile *p, char *buf, size_t cap) {
    size_t n = 0;
    check(bk_img_profile_name(p, (uint8_t *)buf, cap - 1, &n), "a profile's name");
    buf[n < cap - 1 ? n : cap - 1] = 0;
    return buf;
}

/* Colour (4a): the working profile, the document converted to Display P3 and drawn in linear light, a view through
 * an sRGB display, an export to sRGB with the profile embedded, and a profile of its own. */
static void editor_color(BkImgDoc *doc, size_t threads) {
    make_dir(at("color"));
    check(bk_img_doc_set_threads(doc, (uint32_t)threads), "threads");
    char name[128];
    BkImgProfile *p = NULL, *srgb = NULL, *p3 = NULL;
    check(bk_img_profile_builtin("srgb", 4, &srgb), "sRGB");
    check(bk_img_profile_builtin("display_p3", 10, &p3), "Display P3");
    check(bk_img_doc_profile(doc, &p), "the working profile");
    line("color: working profile %s", profile_name(p, name, sizeof name));
    bk_img_profile_free(p);
    check(bk_img_doc_convert_profile(doc, p3), "convert");
    check(bk_img_doc_profile(doc, &p), "the working profile");
    profile_name(p, name, sizeof name);
    bk_img_profile_free(p);
    const char *names[2] = {"color/p3.png", "color/linear.png"};
    for (int k = 0; k < 2; k++) {
        if (k == 1) check(bk_img_doc_set_linear_light(doc, 1), "linear light");
        BkImgRaster *r = NULL;
        check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
        uint8_t px[4];
        BkImgRect one = {308, 164, 1, 1};
        check(bk_img_raster_read(r, &one, &RGBA8, px, 4, 0), "a pixel");
        if (k == 0)
            line("color: converted to %s, pixel 308 164 is [%u, %u, %u, %u]", name, px[0], px[1], px[2], px[3]);
        else
            line("color: in linear light, pixel 308 164 is [%u, %u, %u, %u]", px[0], px[1], px[2], px[3]);
        save(names[k], r);
    }
    uint8_t *file = NULL;
    size_t len = 0;
    check(bk_img_doc_to_bkimage(doc, NULL, 0, ctl, &file, &len), "linear.bkimage");
    line("color: linear.bkimage is version %u", len > 21 ? (unsigned)file[20] | (unsigned)file[21] << 8 : 0);
    write_bytes("color/linear.bkimage", file, len);
    bk_buffer_free(file, len);

    BkImgView *v = NULL;
    check(bk_img_view_new(240, 160, 1.0, &v), "a view");
    check(bk_img_view_set_threads(v, (uint32_t)threads), "threads");
    check(bk_img_view_fit(v, doc), "fit");
    check(bk_img_view_set_display_profile(v, srgb), "the display profile");
    BkImgRaster *shown = NULL;
    check(bk_img_view_render(v, doc, &shown), "render");
    save("color/display_srgb.png", shown);
    uint16_t codes[4] = {234, 51, 35, 255};
    uint8_t c[4];
    check(bk_img_view_display_color(v, doc, codes, c), "a swatch");
    line("color: P3 234 51 35 shows as [%u, %u, %u, %u] on an sRGB display", c[0], c[1], c[2], c[3]);
    bk_img_view_free(v);

    const char *eo = "{\"profile\": \"srgb\"}";
    check(bk_img_doc_export(doc, eo, strlen(eo), ctl, &file, &len), "export");
    write_bytes("color/export_srgb.png", file, len);
    BkImgDecoded dec = {0};
    check(bk_img_decode(file, len, NULL, 0, ctl, &dec), "decode");
    bk_buffer_free(file, len);
    size_t nl = 0, dl = 0;
    int has = bk_img_meta_icc(dec.meta, (uint8_t *)name, sizeof name - 1, &nl, NULL, 0, &dl);
    name[nl < sizeof name - 1 ? nl : sizeof name - 1] = 0;
    line("color: export_srgb.png embeds \"%s\"", has == 1 ? name : "none");
    bk_img_raster_free(dec.raster);
    bk_img_meta_free(dec.meta);

    BkImgPrimaries pr = {{0.3127, 0.3290}, {0.64, 0.33}, {0.30, 0.60}, {0.15, 0.06}};
    BkImgCurve gamma = {BK_IMG_CURVE_GAMMA, 0, {1.8, 0, 0, 0, 0, 0, 0}, NULL, 0};
    const char *gname = "sRGB primaries, gamma 1.8";
    BkImgProfile *g18 = NULL;
    check(bk_img_profile_rgb(&pr, &gamma, gname, strlen(gname), &g18), "a profile of its own");
    uint8_t icc[4096];
    size_t n = 0;
    check(bk_img_profile_icc(g18, icc, sizeof icc, &n), "its bytes");
    if (n > sizeof icc) check(BK_ERR_LIMIT, "a profile larger than 4096 bytes");
    write_bytes("color/gamma18.icc", icc, n);
    BkImgIccHeader h;
    check(bk_img_icc_header(icc, n, &h, NULL, 0, NULL), "its header");
    int sl = 4;
    while (sl > 0 && h.space[sl - 1] == ' ') sl--;
    line("color: gamma18.icc, version %u.%u, %.4s %.*s, %zu bytes", h.major, h.minor,
         (const char *)h.device_class, sl, (const char *)h.space, n);
    bk_img_profile_free(g18);
    bk_img_profile_free(p3);
    bk_img_profile_free(srgb);
}

/* The browser's pictures: name, size and a seed for the formula (integer arithmetic, the same bytes everywhere). */
static const struct {
    const char *name;
    int w, h, s;
} BROWSER_PICTURES[4] = {{"a.png", 96, 64, 3}, {"b.png", 48, 48, 5}, {"c.png", 160, 90, 0}, {"d.png", 80, 100, 11}};
#define BROWSER_DATE 1767225600L /* 2026-01-01 00:00 UTC; the files a day apart */

static int browser_seed;
static void browser_pixel(int x, int y, uint8_t *p) {
    int s = browser_seed;
    put4(p, (x * x + y * s) % 256, (x * s + y * y) % 256, ((x ^ y) * s) % 256, 255);
}

static BkImgFolder *bf;

/* An entry's name (NUL-ended, in a buffer of its own). */
static const char *bname(uint64_t key) {
    static char buf[2][256];
    static int which;
    which ^= 1;
    size_t n = 0;
    check(bk_img_folder_name(bf, key, (uint8_t *)buf[which], sizeof buf[which] - 1, &n), "a name");
    buf[which][n < sizeof buf[which] - 1 ? n : sizeof buf[which] - 1] = 0;
    return buf[which];
}

/* The listing's order as one line: folders with a slash; the files' sizes in bytes too when `bytes`. */
static void bshown(const char *how, int bytes, const uint32_t *dims) {
    char text[512] = "", extra[256] = "";
    size_t count = 0;
    check(bk_img_folder_count(bf, &count), "count");
    for (size_t i = 0; i < count; i++) {
        BkImgEntry e;
        check(bk_img_folder_entry(bf, i, &e), "an entry");
        size_t tl = strlen(text), el = strlen(extra);
        snprintf(text + tl, sizeof text - tl, "%s%s%s", i ? ", " : "", bname(e.key),
                 e.kind == BK_IMG_ENTRY_FOLDER ? "/" : "");
        if (e.kind == BK_IMG_ENTRY_FOLDER) continue;
        if (bytes)
            snprintf(extra + el, sizeof extra - el, "%s%llu", el ? ", " : "", (unsigned long long)e.size);
        if (dims)
            for (int k = 0; k < 4; k++)
                if (strcmp(bname(e.key), BROWSER_PICTURES[k].name) == 0)
                    snprintf(extra + el, sizeof extra - el, "%s%ux%u", el ? ", " : "", dims[2 * k], dims[2 * k + 1]);
    }
    if (bytes)
        line("browser: by %s: %s (%s bytes)", how, text, extra);
    else if (dims)
        line("browser: by %s: %s (%s)", how, text, extra);
    else
        line("browser: by %s: %s", how, text);
}

static int cmp_names(const void *a, const void *b) { return strcmp(*(char *const *)a, *(char *const *)b); }

static void bsleep(void) {
    struct timespec t = {0, 5000000L};
    nanosleep(&t, NULL);
}

/* Gives every event to the dialog and updates it until its workers are done: 1 when it gave a result. */
static int bpump(BkUi *u, BkImgFileDialog *d) {
    int got = 0, quiet = 0;
    for (int frame = 0; quiet < 3 && frame < 4000; frame++) {
        bk_ui_layout(u);
        BkUiEvent e;
        while (bk_ui_poll(u, &e) == 1)
            if (bk_img_file_dialog_handle(d, u, &e) == 1) got = 1;
        int changed = bk_img_file_dialog_update(d, u);
        quiet = changed == 1 || bk_img_file_dialog_busy(d, u) == 1 ? 0 : quiet + 1;
        bsleep();
    }
    return got;
}

static void bkey(BkUi *u, int32_t k) {
    bk_ui_key(u, k, 1, 0);
    bk_ui_key(u, k, 0, 0);
}

static const char *btext(BkUi *u, uint32_t id) {
    static char buf[256];
    size_t n = 0;
    check(bk_ui_text(u, id, (uint8_t *)buf, sizeof buf - 1, &n), "a field's text");
    buf[n < sizeof buf - 1 ? n : sizeof buf - 1] = 0;
    return buf;
}

/* The image browser (4b), in OUT_FOLDER/browser, which this section works in (as the current folder, given back at
 * the end) so that every path it uses or prints is relative to it: pictures and a folder with fixed dates, listed
 * and sorted by name, size and dimensions (from file details on worker threads), thumbnails made twice through a
 * disk cache (decoded, then found on disk; the cache's file names are the MD5 of the relative path, a 0 byte and the
 * bucket), and a save dialog driven headless: "b" typed over the offered name, which gives an existing b.png, the
 * replace question answered Yes, the path and format printed. */
static void editor_browser(void) {
    make_dir(at("browser"));
    make_dir(at("browser/pictures"));
    make_dir(at("browser/pictures/old"));
    char old_cwd[4096];
    if (!getcwd(old_cwd, sizeof old_cwd) || chdir(at("browser")) != 0) check(BK_ERR_IO, "the browser folder");
    /* the thumbnails' cache, emptied first (a run into the same folder again starts afresh) */
    BkImgDiskCache *cache = NULL;
    check(bk_img_disk_cache_new("cache", 5, 1 << 20, &cache), "the disk cache");
    check(bk_img_disk_cache_remove(cache, NULL, 0), "emptied");
    char path[512];
    for (int i = 0; i < 4; i++) {
        snprintf(path, sizeof path, "pictures/%s", BROWSER_PICTURES[i].name);
        browser_seed = BROWSER_PICTURES[i].s;
        BkImgRaster *r = picture(BROWSER_PICTURES[i].w, BROWSER_PICTURES[i].h, browser_pixel);
        check(bk_img_save(path, strlen(path), r, NULL, NULL, 0, ctl), path);
        bk_img_raster_free(r);
        struct utimbuf t = {BROWSER_DATE + 86400L * i, BROWSER_DATE + 86400L * i};
        if (utime(path, &t) != 0) check(BK_ERR_IO, path);
    }
    check(bk_img_folder_open("pictures", 8, NULL, 0, 0, &bf), "pictures");
    bshown("name", 0, NULL);
    /* the files, in name order (the folder comes first) */
    uint64_t keys[4];
    char paths[4][64];
    for (int k = 0; k < 4; k++) {
        BkImgEntry e;
        check(bk_img_folder_entry(bf, (size_t)k + 1, &e), "an entry");
        keys[k] = e.key;
        size_t n = 0;
        check(bk_img_folder_path_of(bf, e.key, (uint8_t *)paths[k], sizeof paths[k] - 1, &n), "a path");
        paths[k][n] = 0;
    }
    check(bk_img_folder_sort(bf, 1, 0, 1), "by size");
    bshown("size", 1, NULL);
    /* the dimensions come from each file's details, read on worker threads */
    BkImgInfos *infos = NULL;
    check(bk_img_infos_new(2, &infos), "details");
    for (int k = 0; k < 4; k++)
        check(bk_img_infos_request(infos, keys[k], paths[k], strlen(paths[k]), BK_IMG_PRIORITY_VISIBLE), "details");
    uint32_t dims[8] = {0};
    for (int got = 0, tries = 0; got < 4 && tries < 600; tries++) {
        uint64_t key = 0;
        BkImgFileInfo info;
        int32_t status = 0;
        if (bk_img_infos_poll(infos, &key, &info, &status) != 1) {
            bk_img_infos_wait(infos, 50);
            continue;
        }
        check(status, "a file's details");
        for (int k = 0; k < 4; k++)
            if (keys[k] == key) {
                dims[2 * k] = info.width, dims[2 * k + 1] = info.height;
                check(bk_img_folder_set_dims(bf, key, info.width, info.height), "dimensions");
            }
        got++;
    }
    bk_img_infos_free(infos);
    check(bk_img_folder_sort(bf, 4, 0, 1), "by dimensions");
    bshown("dimensions", 0, dims);
    /* thumbnails through a disk cache, twice: each pass with a thumbnailer of its own (an empty memory cache) */
    const char *topts = "{\"threads\": 2, \"disk\": \"cache\", \"disk_min_file\": 0}";
    for (int pass = 0; pass < 2; pass++) {
        BkImgThumbnailer *t = NULL;
        check(bk_img_thumbnailer_new(topts, strlen(topts), &t), "a thumbnailer");
        for (int k = 0; k < 4; k++)
            check(bk_img_thumbnailer_request(t, keys[k], paths[k], strlen(paths[k]), 64, BK_IMG_PRIORITY_VISIBLE, 0),
                  "a thumbnail");
        uint32_t source[4] = {9, 9, 9, 9};
        for (int got = 0, tries = 0; got < 4 && tries < 600; tries++) {
            uint64_t key = 0;
            BkImgRaster *r = NULL;
            BkImgThumbInfo ti;
            int32_t status = 0;
            if (bk_img_thumbnailer_poll(t, &key, &r, &ti, &status) != 1) {
                bk_img_thumbnailer_wait(t, 50);
                continue;
            }
            check(status, "a thumbnail");
            for (int k = 0; k < 4; k++)
                if (keys[k] == key) source[k] = ti.source;
            bk_img_raster_free(r);
            got++;
        }
        check(bk_img_thumbnailer_free(t), "the thumbnailer");
        static const char *SOURCES[4] = {"memory", "disk", "embedded", "decoded"};
        char says[256] = "";
        for (int k = 0; k < 4; k++) {
            size_t l = strlen(says);
            snprintf(says + l, sizeof says - l, "%s%s %s", k ? ", " : "", BROWSER_PICTURES[k].name,
                     source[k] < 4 ? SOURCES[source[k]] : "?");
        }
        line("browser: thumbnails, %s pass: %s", pass ? "second" : "first", says);
    }
    /* each file is named by the MD5 of the picture's path as given, a 0 byte and the bucket (64 asked: 128) */
    char whose[4][128];
    for (int k = 0; k < 4; k++) {
        char f[600];
        size_t n = 0;
        check(bk_img_disk_cache_file_for(cache, paths[k], strlen(paths[k]), 128, (uint8_t *)f, sizeof f - 1, &n),
              "a cache file's name");
        f[n] = 0;
        const char *slash = strrchr(f, '/');
        snprintf(whose[k], sizeof whose[k], "%.100s", slash ? slash + 1 : f);
    }
    check(bk_img_disk_cache_free(cache), "the disk cache");
    char *cached[64];
    size_t nc = 0;
    DIR *dir = opendir("cache");
    if (!dir) check(BK_ERR_IO, "cache");
    for (struct dirent *de; (de = readdir(dir)) != NULL && nc < 64;)
        if (de->d_name[0] != '.') cached[nc++] = strdup(de->d_name);
    closedir(dir);
    qsort(cached, nc, sizeof cached[0], cmp_names);
    line("browser: cache: %zu files", nc);
    for (size_t i = 0; i < nc; i++) {
        const char *p = "?";
        for (int k = 0; k < 4; k++)
            if (strcmp(cached[i], whose[k]) == 0) p = paths[k];
        line("browser:   %s %s 128", cached[i], p);
        free(cached[i]);
    }
    check(bk_img_folder_free(bf), "the folder");
    /* a save dialog: the name typed over an existing file, the replace question answered Yes (Enter) */
    char here[4096];
    if (!getcwd(here, sizeof here)) check(BK_ERR_IO, "the browser folder");
    BkUi *u = NULL;
    check(bk_ui_new(1000, 680, &u), "a UI");
    check(bk_ui_set_platform(u, BK_UI_PLATFORM_OTHER), "platform");
    char dopts[5000];
    snprintf(dopts, sizeof dopts,
             "{\"mode\": \"save\", \"name\": \"Untitled\", \"formats\": [{\"image\": {\"format\": {\"png\": {}}}}, "
             "{\"image\": {\"format\": {\"jpeg\": {}}}}], \"browser\": {\"folder\": \"%s/pictures\", \"watch_ms\": 0, "
             "\"system_places\": []}}",
             here);
    BkImgFileDialog *d = NULL;
    check(bk_img_file_dialog_new(u, dopts, strlen(dopts), NULL, NULL, &d), "a save dialog");
    check(bk_img_file_dialog_open(d, u), "open");
    bpump(u, d);
    BkImgFileDialogParts parts;
    check(bk_img_file_dialog_parts(d, &parts), "parts");
    line("browser: save dialog offers \"%s\"", btext(u, parts.name));
    bk_ui_type_text(u, "b", 1);
    bkey(u, BK_K_RETURN);
    uint32_t confirm = 0;
    if (bpump(u, d) || bk_img_file_dialog_overlay(d, 1, &confirm) != 1) {
        fprintf(stderr, "editor_lab: the save dialog did not ask before replacing b.png\n");
        exit(1);
    }
    line("browser: \"%s\" exists: asked to replace it", btext(u, parts.name));
    bkey(u, BK_K_RETURN);
    size_t n = 0;
    if (!bpump(u, d) || bk_img_file_dialog_result(d, &n) != BK_IMG_DIALOG_SAVED || n != 1) {
        fprintf(stderr, "editor_lab: the save dialog gave no file to save\n");
        exit(1);
    }
    char saved[4096], fmt[512];
    size_t len = 0;
    check(bk_img_file_dialog_result_path(d, 0, (uint8_t *)saved, sizeof saved - 1, &len), "the path");
    saved[len] = 0;
    check(bk_img_file_dialog_result_format(d, (uint8_t *)fmt, sizeof fmt - 1, &len), "the format");
    fmt[len] = 0;
    size_t hl = strlen(here);
    if (strncmp(saved, here, hl) != 0 || saved[hl] != '/') {
        fprintf(stderr, "editor_lab: %s is outside the folder\n", saved);
        exit(1);
    }
    line("browser: saved %s as %s", saved + hl + 1, fmt);
    bk_img_file_dialog_free(d);
    bk_ui_free(u);
    if (chdir(old_cwd) != 0) check(BK_ERR_IO, "back to the first folder");
}

int main(int argc, char **argv) {
    size_t threads = 0;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--threads") == 0 && i + 1 < argc) {
            threads = (size_t)strtoul(argv[++i], NULL, 10);
        } else if (!out_dir && argv[i][0] != '-') {
            out_dir = argv[i];
        } else {
            fprintf(stderr, "usage: editor_lab OUT_FOLDER [--threads N]\n");
            return 2;
        }
    }
    if (!out_dir) {
        fprintf(stderr, "usage: editor_lab OUT_FOLDER [--threads N]\n");
        return 2;
    }
    check(bk_control_new(&ctl), "the control");
    check(bk_control_set_threads(ctl, threads), "threads");
    make_dir(out_dir);
    make_dir(at("document"));

    BkImgDoc *doc = build();
    size_t count = 0;
    check(bk_img_doc_ids(doc, NULL, 0, &count), "ids");
    line("canvas %dx%d, 8-bit, %zu layers", W, H, count);
    describe(doc, 0, 0);

    BkImgRaster *r = NULL;
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("document/flat.png", r);
    BkImgRect part = {150, 20, 160, 120};
    check(bk_img_doc_render(doc, &part, ctl, &r), "render");
    save("document/part.png", r);

    history(doc);

    BkImgRenderer *view = NULL;
    check(bk_img_renderer_new(&view), "renderer");
    check(bk_img_renderer_render(view, doc, NULL, ctl, &r), "renderer");
    bk_img_raster_free(r);
    uint64_t before = 0, warm = 0;
    check(bk_img_doc_stamp(doc, &before), "stamp");
    check(bk_img_doc_layer_at(doc, 0, 4, &warm), "warm");
    BkImgLayerInfo li;
    check(bk_img_doc_layer_info(doc, warm, &li), "warm");
    li.visible = 0;
    check(bk_img_doc_layer_set_info(doc, warm, &li), "hide warm");
    size_t changed = 0;
    check(bk_img_doc_changed_since(doc, before, NULL, 0, &changed), "changes");
    line("hiding warm changed %zu tiles", changed);
    check(bk_img_renderer_render(view, doc, NULL, ctl, &r), "renderer");
    uint64_t drawn = 0;
    size_t kept = 0;
    check(bk_img_renderer_stats(view, &drawn, &kept), "stats");
    line("renderer: %llu tiles drawn, %zu kept", (unsigned long long)drawn, kept);
    save("document/plain.png", r);

    check(bk_img_doc_set_depth(doc, BK_IMG_DEPTH_U16), "16 bits");
    check(bk_img_doc_flatten(doc, ctl, &r), "flatten");
    save("document/deep.png", r);
    line("deep: 16-bit");

    files(doc);
    archive();
    openraster(doc);
    psd(doc);
    BkImgDoc *fresh = build();
    selections(fresh, threads);
    bk_img_doc_free(fresh);
    fresh = build();
    painting(fresh, threads);
    bk_img_doc_free(fresh);
    fresh = build();
    geometry(fresh, threads);
    bk_img_doc_free(fresh);
    fresh = build();
    transforms(fresh, threads);
    bk_img_doc_free(fresh);
    fresh = build();
    texts(fresh, threads);
    bk_img_doc_free(fresh);
    fresh = build();
    filters(fresh, threads);
    bk_img_doc_free(fresh);
    fresh = build();
    canvas_view(fresh, threads);
    bk_img_doc_free(fresh);
    editor_ui();
    editor_dialogs();
    editor_colours();
    editor_thumbs();
    fresh = build();
    editor_tools(fresh, threads);
    bk_img_doc_free(fresh);
    fresh = build();
    editor_color(fresh, threads);
    bk_img_doc_free(fresh);
    editor_browser();
    fresh = build();
    editor_guides(fresh, threads);
    bk_img_doc_free(fresh);

    FILE *f = fopen(at("document/summary.txt"), "wb");
    if (!f || fwrite(summary, 1, summary_len, f) != summary_len || fclose(f) != 0) {
        fprintf(stderr, "editor_lab: cannot write summary.txt\n");
        return 1;
    }
    fwrite(summary, 1, summary_len, stdout);
    printf("editor_lab: done, files in %s\n", out_dir);
    bk_img_renderer_free(view);
    bk_img_doc_free(doc);
    bk_control_free(ctl);
    return 0;
}
