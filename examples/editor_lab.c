/* editor_lab: the image editor's library from C, with no window (0.34, growing piece by piece).
 *
 *     cc -Iinclude examples/editor_lab.c -Ltarget/release -lbrightkiln -o editor_lab
 *     LD_LIBRARY_PATH=target/release ./editor_lab OUT_FOLDER [--threads N]    (DYLD_LIBRARY_PATH on macOS)
 *
 * It builds a layered document from formulas: a sky, a sun with stripes clipped to it, a group of two hills (the far
 * one through a mask) and a warming adjustment over everything. Then it flattens the document, draws a rectangle of
 * it, hides the adjustment (and counts the canvas tiles that changed), draws it with a renderer that keeps its
 * tiles, and turns it to 16 bits. Everything goes into OUT_FOLDER/document (made if missing), with a summary of the
 * layers. examples/editor_lab.rs (Rust) and python/editor_lab.py (Python) do the same work and write the same files,
 * byte for byte (python/tests/test_editor_lab.py checks it). POSIX only (mkdir). */
#include <errno.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

#define W 320
#define H 200

static const char *out_dir;
static BkImgControl *ctl;
static char summary[8192];
static size_t summary_len;

static const char *BLEND_NAMES[19] = {"normal",     "multiply",   "screen",     "overlay",  "darken",
                                      "lighten",    "color_dodge", "color_burn", "hard_light", "soft_light",
                                      "difference", "exclusion",  "add",        "subtract", "divide",
                                      "hue",        "saturation", "color",      "luminosity"};
static const char *KINDS[4] = {"other", "pixels", "group", "adjustment"};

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
    check(bk_img_control_new(&ctl), "the control");
    check(bk_img_control_set_threads(ctl, threads), "threads");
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

    FILE *f = fopen(at("document/summary.txt"), "wb");
    if (!f || fwrite(summary, 1, summary_len, f) != summary_len || fclose(f) != 0) {
        fprintf(stderr, "editor_lab: cannot write summary.txt\n");
        return 1;
    }
    fwrite(summary, 1, summary_len, stdout);
    printf("editor_lab: done, files in %s\n", out_dir);
    bk_img_renderer_free(view);
    bk_img_doc_free(doc);
    bk_img_control_free(ctl);
    return 0;
}
