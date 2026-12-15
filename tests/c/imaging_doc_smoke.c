/* Layered documents C API smoke test (0.34): a document of a pixel layer, a group with a clipped layer
 * and an adjustment, drawn whole and in part (the part is that rectangle of the whole), a renderer keeping its
 * tiles, change records, layer settings in and out, its .bkimage file read back equal, its preview, an export and
 * its layers' files, an image imported, an error with its message, and no handle left behind. */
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

    /* the .bkimage file reads back equal; its preview is a 64-pixel thumbnail */
    uint8_t *file = NULL;
    size_t file_len = 0;
    const char *so = "{\"preview\": 64}";
    CHECK(bk_img_doc_to_bkimage(doc, so, strlen(so), NULL, &file, &file_len));
    BkImgLoaded back;
    CHECK(bk_img_doc_load(file, file_len, NULL, 0, NULL, &back));
    EXPECT(back.kind == BK_IMG_DOC_BKIMAGE && back.image_format == 0);
    EXPECT(bk_img_doc_equal(doc, back.doc) == 1 && bk_img_warning_count() == 0);
    BkImgRaster *prev = NULL;
    CHECK(bk_img_doc_read_preview(file, file_len, NULL, 0, &prev));
    uint32_t pw = 0, ph = 0;
    BkImgPixelFormat pf;
    CHECK(bk_img_raster_info(prev, &pw, &ph, &pf));
    EXPECT(pw == 64 && ph == 21);
    bk_img_raster_free(prev);
    bk_img_doc_free(back.doc);
    bk_buffer_free(file, file_len);

    /* exported as QOI onto white, it imports as a one-layer document */
    const char *eo = "{\"format\": \"qoi\", \"background\": [255, 255, 255]}";
    CHECK(bk_img_doc_export(doc, eo, strlen(eo), NULL, &file, &file_len));
    CHECK(bk_img_doc_load(file, file_len, NULL, 0, NULL, &back));
    EXPECT(back.kind == BK_IMG_DOC_IMAGE && back.image_format == BK_IMG_FORMAT_QOI);
    size_t layers = 0;
    CHECK(bk_img_doc_layer_count(back.doc, 0, &layers));
    EXPECT(layers == 1);
    bk_img_doc_free(back.doc);
    bk_buffer_free(file, file_len);

    /* each layer to its own file: paper, base and clipped (the adjustment draws nothing alone) */
    BkImgLayerFiles *files = NULL;
    const char *lo = "{\"names\": \"{name}\", \"trim\": true}";
    CHECK(bk_img_doc_export_layers(doc, lo, strlen(lo), NULL, &files));
    size_t nf = 0;
    CHECK(bk_img_layer_files_count(files, &nf));
    EXPECT(nf == 3);
    BkImgLayerFile f;
    CHECK(bk_img_layer_files_get(files, 1, &f));
    EXPECT(f.id == base && strcmp(f.name, "base.png") == 0 && f.name_len == 8 && f.len > 0);
    EXPECT(bk_img_layer_files_get(files, 3, &f) == BK_ERR_INVALID);
    bk_img_layer_files_free(files);

    /* as OpenRaster: the clipped run and the adjustment are baked (warnings), and it reads back as OpenRaster */
    const char *oo = "{\"level\": 1}";
    CHECK(bk_img_doc_to_ora(doc, oo, strlen(oo), NULL, &file, &file_len));
    EXPECT(bk_img_warning_count() > 0 && file_len > 54 && memcmp(file + 30, "mimetypeimage/openraster", 24) == 0);
    CHECK(bk_img_doc_load(file, file_len, NULL, 0, NULL, &back));
    EXPECT(back.kind == BK_IMG_DOC_OPENRASTER && back.image_format == 0);
    bk_img_doc_free(back.doc);
    bk_buffer_free(file, file_len);

    /* as PSD: it reads back as PSD, and its flattened image decodes as an image */
    const char *po = "{\"compression\": \"zip\"}";
    CHECK(bk_img_doc_to_psd(doc, po, strlen(po), NULL, &file, &file_len));
    EXPECT(file_len > 26 && memcmp(file, "8BPS\0\1", 6) == 0);
    CHECK(bk_img_doc_load(file, file_len, NULL, 0, NULL, &back));
    EXPECT(back.kind == BK_IMG_DOC_PSD && back.image_format == 0);
    bk_img_doc_free(back.doc);
    BkImgDecoded dec;
    CHECK(bk_img_decode(file, file_len, NULL, 0, NULL, &dec));
    EXPECT(dec.format == BK_IMG_FORMAT_PSD);
    bk_img_raster_free(dec.raster);
    bk_img_meta_free(dec.meta);
    bk_buffer_free(file, file_len);

    /* 1c3: one field set without touching the others; the batch's settings as text */
    BkImgLayerInfo lu, set = {0};
    CHECK(bk_img_doc_layer_info(doc, paper, &lu));
    set.opacity = 0.5f;
    set.blend = 999; /* not named, not read */
    CHECK(bk_img_doc_layer_update(doc, paper, &set, BK_IMG_LAYER_SET_OPACITY));
    BkImgLayerInfo li2;
    CHECK(bk_img_doc_layer_info(doc, paper, &li2));
    EXPECT(li2.opacity == 0.5f && li2.blend == lu.blend && li2.visible == lu.visible);
    set.opacity = lu.opacity;
    CHECK(bk_img_doc_layer_update(doc, paper, &set, BK_IMG_LAYER_SET_OPACITY));
    BkImgBatch *batch = NULL;
    CHECK(bk_img_batch_new(NULL, &batch));
    const char *st = "{\"existing\": \"skip\"}";
    CHECK(bk_img_batch_set_settings(batch, st, strlen(st)));
    char sbuf[512];
    size_t slen = 0;
    CHECK(bk_img_batch_settings(batch, (uint8_t *)sbuf, sizeof sbuf - 1, &slen));
    EXPECT(slen < sizeof sbuf);
    sbuf[slen] = 0;
    EXPECT(strstr(sbuf, "\"existing\": \"skip\"") != NULL);
    bk_img_batch_free(batch);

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
    EXPECT(bk_img_layer_files_live_handles() == 0);
    printf("imaging doc smoke ok\n");
    return 0;
}
