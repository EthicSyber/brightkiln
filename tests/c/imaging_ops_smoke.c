/* Imaging operations C API smoke test (5c): steps as text applied with bk_img_apply to a 37 x 23 picture, with a
 * logo and a grey image given through a sources handle; the FNV-1a of each result's bytes is the value
 * tests/ffi_imaging_ops.rs checks against the Rust steps. Then orient and auto_orient, an option text error with
 * its place, a cancelled control; blending, compositing, edges, a histogram, auto levels settings and a palette
 * (values checked by tests/ffi_imaging_data.rs); and no handle left behind. */
#include "brightkiln.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x)                                                                     \
    do {                                                                             \
        int32_t r_ = (x);                                                            \
        if (r_ < 0) {                                                                \
            char m_[256];                                                            \
            size_t n_ = bk_last_error_message((uint8_t *)m_, sizeof m_ - 1);        \
            m_[n_ < sizeof m_ ? n_ : sizeof m_ - 1] = 0;                             \
            fprintf(stderr, "%s:%d: %s -> %d (%s)\n", __FILE__, __LINE__, #x, r_, m_); \
            exit(1);                                                                 \
        }                                                                            \
    } while (0)
#define EXPECT(c)                                                            \
    do {                                                                     \
        if (!(c)) {                                                          \
            fprintf(stderr, "%s:%d: expected %s\n", __FILE__, __LINE__, #c); \
            exit(1);                                                         \
        }                                                                    \
    } while (0)

#define W 37
#define H 23

static uint64_t fnv(const uint8_t *b, size_t n) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (size_t i = 0; i < n; i++) h = (h ^ b[i]) * 0x100000001b3ull;
    return h;
}

/* The FNV-1a of a raster's bytes in its own format. */
static uint64_t raster_fnv(const BkImgRaster *r) {
    uint32_t w = 0, h = 0;
    BkImgPixelFormat f;
    CHECK(bk_img_raster_info(r, &w, &h, &f));
    uint64_t size = 0;
    CHECK(bk_img_raster_byte_size(r, &size));
    uint8_t *b = malloc(size ? size : 1);
    CHECK(bk_img_raster_read(r, NULL, &f, b, size, 0));
    uint64_t v = fnv(b, size);
    free(b);
    return v;
}

static uint64_t apply_fnv(const BkImgRaster *r, const BkImgSources *src, const char *step) {
    BkImgImage out = {NULL, NULL};
    CHECK(bk_img_apply(r, NULL, step, strlen(step), src, NULL, &out));
    uint64_t v = raster_fnv(out.raster);
    CHECK(bk_img_raster_free(out.raster));
    CHECK(bk_img_meta_free(out.meta));
    return v;
}

int main(void) {
    size_t r0 = bk_img_raster_live_handles(), m0 = bk_img_meta_live_handles(), s0 = bk_img_sources_live_handles();
    static uint8_t px[W * H * 4];
    for (uint32_t y = 0; y < H; y++)
        for (uint32_t x = 0; x < W; x++) {
            uint8_t *p = px + (y * W + x) * 4;
            p[0] = (uint8_t)(x * 7 + y);
            p[1] = (uint8_t)(y * 11);
            p[2] = (uint8_t)(x * y);
            p[3] = (uint8_t)(255 - x * 3);
        }
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgPixelFormat grey8 = {BK_IMG_MODE_GREY, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    CHECK(bk_img_raster_from_bytes(W, H, &rgba, px, sizeof px, 0, &r));

    /* the pictures: a red 4 x 4 logo and a grey image of the picture's size, by name */
    BkImgRaster *logo = NULL, *grey = NULL;
    CHECK(bk_img_raster_new(4, 4, &rgba, &logo));
    float red[4] = {1, 0, 0, 1};
    CHECK(bk_img_raster_fill(logo, red));
    static uint8_t g[W * H];
    for (uint32_t y = 0; y < H; y++)
        for (uint32_t x = 0; x < W; x++) g[y * W + x] = (uint8_t)(((x + y) % 3) * 85);
    CHECK(bk_img_raster_from_bytes(W, H, &grey8, g, sizeof g, 0, &grey));
    BkImgSources *src = NULL;
    CHECK(bk_img_sources_new(&src));
    CHECK(bk_img_sources_add_image(src, "logo", 4, logo));
    CHECK(bk_img_sources_add_image(src, "grey", 4, grey));
    size_t count = 0;
    CHECK(bk_img_sources_count(src, &count));
    EXPECT(count == 2);

    /* the same bytes as the Rust steps */
    EXPECT(apply_fnv(r, src, "{\"gaussian_blur\": {\"sigma_x\": 1.5}}") == 0x5255f06c4629801cull);
    EXPECT(apply_fnv(r, src, "{\"resize_by\": {\"sx\": 0.5, \"sy\": 0.5}}") == 0x7cdaa7431cf300c6ull);
    EXPECT(apply_fnv(r, src, "{\"transform\": {\"moves\": [{\"rotate\": 30}], \"sampler\": \"bilinear\"}}") ==
           0xeb89a6dcb83cdafcull);
    EXPECT(apply_fnv(r, src, "{\"overlay\": {\"image\": \"logo\", \"anchor\": \"bottom_right\", \"margin\": [2, 1]}}") ==
           0x874c1a3fbe62dfd8ull);
    EXPECT(apply_fnv(r, src, "{\"alpha_from_grey\": {\"grey\": \"grey\"}}") == 0x92e4f3fc3f7698f3ull);
    EXPECT(apply_fnv(r, src, "{\"quantize\": {\"colors\": 16}}") == 0xe98a0ddd2e3bf427ull);

    /* the step names, and a step's normal form */
    EXPECT(bk_img_step_count() >= 44);
    char name[32];
    size_t len = 0;
    CHECK(bk_img_step_name(0, (uint8_t *)name, sizeof name, &len));
    EXPECT(len == 11 && memcmp(name, "auto_orient", 11) == 0);
    const char *t = "{\"resize\": {\"long_edge\": 20, \"sampler\": \"lanczos3\"}}";
    char norm[128];
    CHECK(bk_img_step_normalize(t, strlen(t), NULL, (uint8_t *)norm, sizeof norm, &len));
    EXPECT(len == strlen("{\"resize\": {\"long_edge\": 20}}") && memcmp(norm, "{\"resize\": {\"long_edge\": 20}}", len) == 0);

    /* a quarter turn, and auto_orient with metadata saying "turn 90" */
    BkImgRaster *turned = NULL;
    CHECK(bk_img_orient(r, 6, &turned));
    uint32_t w = 0, h = 0;
    BkImgPixelFormat f;
    CHECK(bk_img_raster_info(turned, &w, &h, &f));
    EXPECT(w == H && h == W);
    BkImgMeta *m = NULL;
    CHECK(bk_img_meta_new(&m));
    BkImgMetaFields mf;
    CHECK(bk_img_meta_fields(m, &mf));
    mf.orientation = 6;
    CHECK(bk_img_meta_set_fields(m, &mf));
    BkImgImage up = {NULL, NULL};
    CHECK(bk_img_auto_orient(r, m, &up));
    EXPECT(raster_fnv(up.raster) == raster_fnv(turned));
    CHECK(bk_img_meta_fields(up.meta, &mf));
    EXPECT(mf.orientation == 1);

    /* a typo in the step: BK_ERR_INVALID of kind text, with its place */
    const char *bad = "{\"gaussian_blur\": {\"sigma\": 2}}";
    BkImgImage out = {NULL, NULL};
    EXPECT(bk_img_apply(r, NULL, bad, strlen(bad), NULL, NULL, &out) == BK_ERR_INVALID && out.raster == NULL);
    uint32_t kind = 0, line = 0, column = 0;
    uint8_t has = 0;
    uint64_t off = 0;
    bk_img_error(&kind, &has, &off);
    bk_data_error_position(&line, &column, &off);
    EXPECT(kind == BK_IMG_E_TEXT && line == 1 && column == 29);
    /* a picture not in the sources */
    const char *missing = "{\"alpha_from_grey\": {\"grey\": \"nope\"}}";
    EXPECT(bk_img_apply(r, NULL, missing, strlen(missing), src, NULL, &out) == BK_ERR_INVALID);

    /* a cancelled control stops the step */
    BkImgControl *c = NULL;
    CHECK(bk_img_control_new(&c));
    CHECK(bk_img_control_cancel(c));
    const char *inv = "{\"invert\": {}}";
    EXPECT(bk_img_apply(r, NULL, inv, strlen(inv), NULL, c, &out) == BK_ERR_CANCELLED);
    CHECK(bk_img_control_free(c));

    /* two images and data out (5c2) */
    BkImgRaster *o2 = NULL;
    const char *mul = "{\"mode\": \"multiply\"}";
    CHECK(bk_img_blend(r, r, mul, strlen(mul), NULL, &o2));
    EXPECT(raster_fnv(o2) == 0x7bfda9621f2269ccull);
    CHECK(bk_img_raster_free(o2));
    const char *atop = "{\"x\": 3, \"y\": 2, \"op\": \"atop\"}";
    CHECK(bk_img_composite(r, logo, atop, strlen(atop), NULL, NULL, &o2));
    EXPECT(raster_fnv(o2) == 0x3b97ec4058c11d58ull);
    CHECK(bk_img_raster_free(o2));
    BkImgRaster *dir = NULL;
    CHECK(bk_img_edges(r, NULL, 0, NULL, &o2, &dir));
    EXPECT(raster_fnv(o2) == 0x5e144d092ab5ca4eull && dir == NULL);
    CHECK(bk_img_raster_free(o2));
    uint8_t pal[1024];
    size_t pal_n = 0;
    const BkImgRaster *one[1] = {r};
    const char *eight = "{\"colors\": 8}";
    CHECK(bk_img_quantize(one, 1, eight, strlen(eight), NULL, pal, &pal_n));
    EXPECT(pal_n <= 8 && fnv(pal, pal_n * 4) == 0x313337349abf332dull);
    BkImgHistogram *hist = NULL;
    CHECK(bk_img_histogram(r, NULL, 0, NULL, &hist));
    BkImgHistogramInfo hi;
    CHECK(bk_img_histogram_info(hist, &hi));
    EXPECT(hi.depth == BK_IMG_DEPTH_U8 && hi.bins == 256 && hi.channels == 4 && hi.pixels == W * H && !hi.has_luma);
    uint64_t bins[256];
    size_t nb = 0;
    CHECK(bk_img_histogram_bins(hist, 0, bins, 256, &nb));
    EXPECT(nb == 256 && bins[0] == 4);
    CHECK(bk_img_histogram_free(hist));
    uint8_t *lv = NULL;
    size_t lv_len = 0;
    CHECK(bk_img_auto_levels_settings(r, NULL, 0, NULL, &lv, &lv_len));
    EXPECT(lv_len > 12 && memcmp(lv, "{\"levels\": {", 12) == 0);
    CHECK(bk_img_apply(r, NULL, (const char *)lv, lv_len, NULL, NULL, &out));
    bk_buffer_free(lv, lv_len);
    CHECK(bk_img_raster_free(out.raster));
    CHECK(bk_img_meta_free(out.meta));
    EXPECT(bk_img_histogram_live_handles() == 0);

    CHECK(bk_img_raster_free(up.raster));
    CHECK(bk_img_meta_free(up.meta));
    CHECK(bk_img_meta_free(m));
    CHECK(bk_img_raster_free(turned));
    CHECK(bk_img_sources_free(src));
    CHECK(bk_img_raster_free(grey));
    CHECK(bk_img_raster_free(logo));
    CHECK(bk_img_raster_free(r));
    EXPECT(bk_img_raster_live_handles() == r0 && bk_img_meta_live_handles() == m0 &&
           bk_img_sources_live_handles() == s0);
    printf("imaging ops smoke test passed\n");
    return 0;
}
