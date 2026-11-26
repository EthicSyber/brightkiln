/* Layered documents C API smoke test (0.34, 1a): a document of a pixel layer, a group with a clipped layer and an
 * adjustment, drawn whole and in part (the part is that rectangle of the whole), a renderer keeping its tiles,
 * change records, layer settings in and out, an error with its message, and no handle left behind. */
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

static const BkImgPixelFormat RGBA8 = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};

static BkImgRaster *solid(uint32_t w, uint32_t h, const uint8_t rgba[4]) {
    uint8_t *px = malloc((size_t)w * h * 4);
    for (size_t i = 0; i < (size_t)w * h; i++) memcpy(px + i * 4, rgba, 4);
    BkImgRaster *r = NULL;
    CHECK(bk_img_raster_from_bytes(w, h, &RGBA8, px, (size_t)w * h * 4, 0, &r));
    free(px);
    return r;
}

static void pixel(const BkImgRaster *r, uint32_t x, uint32_t y, uint8_t out[4]) {
    BkImgRect one = {x, y, 1, 1};
    CHECK(bk_img_raster_read(r, &one, &RGBA8, out, 4, 0));
}

int main(void) {
    BkImgDoc *doc = NULL;
    CHECK(bk_img_doc_new(300, 100, BK_IMG_DEPTH_U8, &doc));
    const uint8_t grey[4] = {100, 100, 100, 255}, blue[4] = {0, 0, 255, 255}, red[4] = {255, 0, 0, 255};
    BkImgRaster *r = solid(300, 100, grey);
    BkImgNewLayer at = {0, 0, "paper", 5};
    uint64_t paper = 0, group = 0, base = 0, clipped = 0, inv = 0;
    CHECK(bk_img_doc_add_pixels(doc, &at, r, 0, 0, &paper));
    bk_img_raster_free(r);
    BkImgNewLayer g = {0, 1, "group", 5};
    CHECK(bk_img_doc_add_group(doc, &g, 0, &group));
    r = solid(20, 20, blue);
    BkImgNewLayer b = {group, 0, "base", 4};
    CHECK(bk_img_doc_add_pixels(doc, &b, r, 250, 10, &base));
    bk_img_raster_free(r);
    r = solid(300, 100, red);
    BkImgNewLayer c = {group, 1, "clipped", 7};
    CHECK(bk_img_doc_add_pixels(doc, &c, r, 0, 0, &clipped));
    bk_img_raster_free(r);
    BkImgLayerInfo li;
    CHECK(bk_img_doc_layer_info(doc, clipped, &li));
    li.clip = 1;
    CHECK(bk_img_doc_layer_set_info(doc, clipped, &li));
    const char *step = "{\"invert\": {}}";
    BkImgNewLayer a = {0, 2, "invert", 6};
    CHECK(bk_img_doc_add_adjustment(doc, &a, step, strlen(step), &inv));

    /* the red shows only over the blue square, and everything is inverted */
    BkImgRaster *flat = NULL;
    CHECK(bk_img_doc_flatten(doc, NULL, &flat));
    uint8_t p[4];
    pixel(flat, 260, 20, p);
    EXPECT(p[0] == 0 && p[1] == 255 && p[2] == 255 && p[3] == 255);
    pixel(flat, 10, 10, p);
    EXPECT(p[0] == 155 && p[3] == 255);

    /* a rectangle across two canvas tiles is that rectangle of the whole */
    BkImgRect part = {240, 0, 40, 40};
    BkImgRaster *piece = NULL;
    CHECK(bk_img_doc_render(doc, &part, NULL, &piece));
    uint8_t q[4];
    pixel(piece, 20, 20, q);
    pixel(flat, 260, 20, p);
    EXPECT(memcmp(p, q, 4) == 0);
    bk_img_raster_free(piece);

    /* a renderer: hiding the adjustment redraws both tiles; nothing else changed */
    BkImgRenderer *view = NULL;
    CHECK(bk_img_renderer_new(&view));
    CHECK(bk_img_renderer_render(view, doc, NULL, NULL, &r));
    bk_img_raster_free(r);
    uint64_t s = 0;
    CHECK(bk_img_doc_stamp(doc, &s));
    CHECK(bk_img_doc_layer_info(doc, inv, &li));
    li.visible = 0;
    CHECK(bk_img_doc_layer_set_info(doc, inv, &li));
    BkImgRect changed[4];
    size_t n = 0;
    CHECK(bk_img_doc_changed_since(doc, s, changed, 4, &n));
    EXPECT(n == 2 && changed[1].x == 256 && changed[1].w == 44);
    CHECK(bk_img_renderer_render(view, doc, NULL, NULL, &r));
    pixel(r, 10, 10, p);
    EXPECT(p[0] == 100);
    bk_img_raster_free(r);
    uint64_t drawn = 0;
    CHECK(bk_img_renderer_stats(view, &drawn, NULL));
    EXPECT(drawn == 4);

    /* an unknown layer is an error with a message */
    EXPECT(bk_img_doc_remove(doc, 999) == BK_ERR_INVALID);
    char m[128];
    size_t len = bk_last_error_message((uint8_t *)m, sizeof m - 1);
    m[len] = 0;
    EXPECT(strstr(m, "no layer 999") != NULL);

    bk_img_raster_free(flat);
    bk_img_renderer_free(view);
    bk_img_doc_free(doc);
    EXPECT(bk_img_doc_live_handles() == 0 && bk_img_renderer_live_handles() == 0 && bk_img_raster_live_handles() == 0);
    printf("imaging doc smoke ok\n");
    return 0;
}
