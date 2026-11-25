/* Imaging C API smoke test: a raster made from pixels, encoded to PNG, QOI and JPEG (the bytes' FNV-1a are the
 * values tests/ffi_imaging.rs checks against the Rust encoders), decoded back, probed, converted and read; metadata
 * fields; option text and its errors; a control's threads and cancel flag; an animation built frame by frame,
 * encoded as GIF and APNG (values also checked by tests/ffi_imaging_anim.rs), decoded and composed; a text entry
 * through PNG; and no handle left behind. */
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

static uint64_t encode_fnv(const BkImgRaster *r, const char *opts, uint8_t **keep, size_t *keep_len) {
    uint8_t *data = NULL;
    size_t len = 0;
    CHECK(bk_img_encode(r, NULL, opts, strlen(opts), NULL, &data, &len));
    uint64_t h = fnv(data, len);
    if (keep) {
        *keep = data;
        *keep_len = len;
    } else {
        bk_buffer_free(data, len);
    }
    return h;
}

int main(void) {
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
    BkImgRaster *r = NULL;
    CHECK(bk_img_raster_from_bytes(W, H, &rgba, px, sizeof px, 0, &r));
    uint32_t w = 0, h = 0;
    BkImgPixelFormat f;
    CHECK(bk_img_raster_info(r, &w, &h, &f));
    EXPECT(w == W && h == H && f.mode == BK_IMG_MODE_RGBA);

    /* the same bytes as the Rust encoders */
    uint8_t *png = NULL;
    size_t png_len = 0;
    EXPECT(encode_fnv(r, "{\"png\": {}}", &png, &png_len) == 0x056eca1e326a5127ull);
    EXPECT(encode_fnv(r, "\"qoi\"", NULL, NULL) == 0xeb143a4415957f6full);
    EXPECT(encode_fnv(r, "{\"jpeg\": {\"quality\": 80}}", NULL, NULL) == 0x9142ec6754f94477ull);

    /* probe and decode the PNG back */
    BkImgProbe pr;
    CHECK(bk_img_probe(png, png_len, &pr));
    EXPECT(pr.format == BK_IMG_FORMAT_PNG && pr.width == W && pr.height == H && !pr.animated);
    BkImgDecoded d;
    CHECK(bk_img_decode(png, png_len, NULL, 0, NULL, &d));
    EXPECT(d.format == BK_IMG_FORMAT_PNG);
    EXPECT(bk_img_raster_equal(r, d.raster) == 1);
    EXPECT(bk_img_warning_count() == 0);

    /* read a rectangle as linear float RGBA, and convert to grey */
    BkImgPixelFormat lin = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_F32, BK_IMG_SPACE_LINEAR};
    BkImgRect rect = {2, 3, 4, 5};
    float fl[4 * 5 * 4];
    CHECK(bk_img_raster_read(d.raster, &rect, &lin, (uint8_t *)fl, sizeof fl, 0));
    float pix[4];
    CHECK(bk_img_raster_get_pixel(r, 2, 3, pix));
    EXPECT(pix[3] == px[(3 * W + 2) * 4 + 3] / 255.0f && fl[3] == pix[3]);
    BkImgPixelFormat grey = {BK_IMG_MODE_GREY, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *g = NULL;
    const char *conv = "{\"luma_linear\": true}";
    CHECK(bk_img_raster_convert(r, &grey, conv, strlen(conv), NULL, &g));
    uint64_t size = 0;
    CHECK(bk_img_raster_byte_size(g, &size));
    EXPECT(size == W * H);

    /* metadata fields */
    BkImgMetaFields mf;
    CHECK(bk_img_meta_fields(d.meta, &mf));
    EXPECT(mf.orientation == 1);
    mf.has_density = 1;
    mf.density_x = mf.density_y = 72;
    mf.density_unit = BK_IMG_DENSITY_INCH;
    CHECK(bk_img_meta_set_fields(d.meta, &mf));
    mf.orientation = 0;
    EXPECT(bk_img_meta_set_fields(d.meta, &mf) == BK_ERR_INVALID);
    CHECK(bk_img_meta_fields(d.meta, &mf));
    EXPECT(mf.orientation == 1 && mf.density_x == 72);

    /* option text: defaults, normal form, and an error with its place */
    char buf[256];
    size_t n = 0;
    CHECK(bk_img_options_default(BK_IMG_OPTIONS_ENCODE, BK_IMG_FORMAT_PNG, (uint8_t *)buf, sizeof buf, &n));
    EXPECT(n == strlen("{\"png\": {}}") && memcmp(buf, "{\"png\": {}}", n) == 0);
    const char *bad = "{\"jpeg\": {\"quality\": 200}}";
    uint8_t *out = NULL;
    size_t out_len = 0;
    EXPECT(bk_img_encode(r, NULL, bad, strlen(bad), NULL, &out, &out_len) == BK_ERR_INVALID);
    uint32_t kind = 0, line = 0, col = 0;
    EXPECT(bk_img_error(&kind, NULL, NULL) == 1 && kind == BK_IMG_E_TEXT);
    /* the JPEG options are checked together: the error sits at their object */
    EXPECT(bk_data_error_position(&line, &col, NULL) == 1 && line == 1 && col == 10);
    CHECK(bk_data_error_path((uint8_t *)buf, sizeof buf, &n));
    EXPECT(n == strlen("jpeg") && memcmp(buf, "jpeg", n) == 0);
    const char *typo = "{\"png\": {\"filter\": \"best\"}}";
    EXPECT(bk_img_encode(r, NULL, typo, strlen(typo), NULL, &out, &out_len) == BK_ERR_INVALID);
    EXPECT(bk_data_error_position(&line, &col, NULL) == 1 && line == 1 && col == 20);
    CHECK(bk_data_error_path((uint8_t *)buf, sizeof buf, &n));
    EXPECT(n == strlen("png.filter") && memcmp(buf, "png.filter", n) == 0);

    /* a damaged file: a format error at a byte */
    png[40] ^= 0xff;
    BkImgDecoded e;
    EXPECT(bk_img_decode(png, png_len, NULL, 0, NULL, &e) == BK_ERR_DECODE);
    uint8_t has = 0;
    uint64_t at = 0;
    EXPECT(bk_img_error(&kind, &has, &at) == 1 && kind == BK_IMG_E_FORMAT && has == 1);
    bk_buffer_free(png, png_len);

    /* a control: threads, then cancelled */
    BkImgControl *c = NULL;
    CHECK(bk_img_control_new(&c));
    CHECK(bk_img_control_set_threads(c, 1));
    uint8_t *one = NULL;
    size_t one_len = 0;
    const char *webp = "{\"webp\": {\"lossy\": {}}}";
    CHECK(bk_img_encode(r, NULL, webp, strlen(webp), c, &one, &one_len));
    EXPECT(encode_fnv(r, webp, NULL, NULL) == fnv(one, one_len));
    bk_buffer_free(one, one_len);
    CHECK(bk_img_control_cancel(c));
    EXPECT(bk_img_encode(r, NULL, webp, strlen(webp), c, &one, &one_len) == BK_ERR_CANCELLED);
    CHECK(bk_img_control_free(c));
    EXPECT(bk_img_raster_info(r, &w, &h, &f) == BK_OK);
    EXPECT(bk_img_control_set_threads(c, 1) == BK_ERR_HANDLE);

    /* an animation: a red canvas, then a blue 2 x 2 frame at (2, 1) */
    {
        BkImgRaster *red = NULL, *blue = NULL;
        CHECK(bk_img_raster_new(6, 4, &rgba, &red));
        CHECK(bk_img_raster_new(2, 2, &rgba, &blue));
        float rc[4] = {1, 0, 0, 1}, bc[4] = {0, 0, 1, 1};
        CHECK(bk_img_raster_fill(red, rc));
        CHECK(bk_img_raster_fill(blue, bc));
        BkImgAnim *a = NULL;
        CHECK(bk_img_anim_new(6, 4, &a));
        BkImgFrame f0 = {0, 0, 1, 10, BK_IMG_DISPOSE_NONE, BK_IMG_BLEND_SOURCE};
        BkImgFrame f1 = {2, 1, 1, 10, BK_IMG_DISPOSE_BACKGROUND, BK_IMG_BLEND_SOURCE};
        CHECK(bk_img_anim_insert_frame(a, 0, &f0, red));
        CHECK(bk_img_anim_insert_frame(a, 1, &f1, blue));
        CHECK(bk_img_anim_validate(a));
        uint8_t *gif = NULL;
        size_t gif_len = 0;
        const char *go = "{\"gif\": {}}", *po = "{\"png\": {}}";
        CHECK(bk_img_encode_animated(a, go, strlen(go), NULL, &gif, &gif_len));
        EXPECT(fnv(gif, gif_len) == 0x3704839e312d54ebull);
        uint8_t *apng = NULL;
        size_t apng_len = 0;
        CHECK(bk_img_encode_animated(a, po, strlen(po), NULL, &apng, &apng_len));
        EXPECT(fnv(apng, apng_len) == 0x2777cfb47ecaf3b1ull);
        bk_buffer_free(apng, apng_len);
        BkImgDecodedAnim da;
        CHECK(bk_img_decode_animated(gif, gif_len, NULL, 0, NULL, &da));
        bk_buffer_free(gif, gif_len);
        BkImgAnimInfo ai;
        CHECK(bk_img_anim_info(da.anim, &ai));
        EXPECT(da.format == BK_IMG_FORMAT_GIF && ai.frames == 2 && ai.width == 6);
        BkImgRaster *canv[2] = {NULL, NULL};
        size_t nc = 0;
        CHECK(bk_img_anim_canvases(da.anim, NULL, 0, NULL, canv, 2, &nc));
        EXPECT(nc == 2);
        float px2[4];
        CHECK(bk_img_raster_get_pixel(canv[1], 2, 1, px2));
        EXPECT(px2[2] == 1.0f && px2[0] == 0.0f);
        CHECK(bk_img_raster_get_pixel(canv[1], 0, 0, px2));
        EXPECT(px2[0] == 1.0f);
        CHECK(bk_img_raster_free(canv[0]));
        CHECK(bk_img_raster_free(canv[1]));
        CHECK(bk_img_anim_free(da.anim));
        CHECK(bk_img_anim_free(a));
        CHECK(bk_img_raster_free(red));
        CHECK(bk_img_raster_free(blue));
    }

    /* a text entry through PNG */
    {
        BkImgMeta *m = NULL;
        CHECK(bk_img_meta_new(&m));
        BkImgText t = {"Title", 5, "smoke", 5, NULL, 0, NULL, 0, BK_IMG_TEXT_LATIN1, 0};
        CHECK(bk_img_meta_insert_text(m, 0, &t));
        uint8_t *p2 = NULL;
        size_t p2_len = 0;
        const char *po = "{\"png\": {}}";
        CHECK(bk_img_encode(r, m, po, strlen(po), NULL, &p2, &p2_len));
        BkImgDecoded d2;
        CHECK(bk_img_decode(p2, p2_len, NULL, 0, NULL, &d2));
        bk_buffer_free(p2, p2_len);
        size_t at = 9, tl = 0;
        EXPECT(bk_img_meta_find_text(d2.meta, "Title", 5, &at) == 1 && at == 0);
        char tv[16];
        CHECK(bk_img_meta_text(d2.meta, 0, BK_IMG_TEXT_VALUE, (uint8_t *)tv, sizeof tv, &tl));
        EXPECT(tl == 5 && memcmp(tv, "smoke", 5) == 0);
        CHECK(bk_img_raster_free(d2.raster));
        CHECK(bk_img_meta_free(d2.meta));
        CHECK(bk_img_meta_free(m));
    }

    CHECK(bk_img_raster_free(g));
    CHECK(bk_img_raster_free(d.raster));
    CHECK(bk_img_meta_free(d.meta));
    CHECK(bk_img_raster_free(r));
    EXPECT(bk_img_raster_live_handles() == 0 && bk_img_meta_live_handles() == 0);
    EXPECT(bk_img_control_live_handles() == 0 && bk_img_anim_live_handles() == 0);
    printf("imaging smoke ok\n");
    return 0;
}
