/* Pipelines and batch runs C API smoke test (5d1): a pipeline read from text with a custom step of C code added, a
 * batch of three pictures in memory run on two threads with a callback per item (in item order), the first
 * output's FNV-1a (the value tests/ffi_imaging_batch.rs checks against Rust), the report's totals, summary and
 * text, the control's progress counts, a run cancelled from the callback, and no handle left behind. It keeps the
 * control's names from before 0.36 (BkImgControl, bk_img_control_*), the header's deprecated #defines, so that
 * they are checked to still build and work. */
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

/* The custom step: inverts through bk_img_apply, counting its calls (it may run on several threads). */
typedef struct {
    int calls;
    int released;
} Counter;

static int32_t invert(void *user, const BkImgRaster *r, const BkImgMeta *m, BkImgImage *out) {
    Counter *c = user;
    __atomic_fetch_add(&c->calls, 1, __ATOMIC_SEQ_CST);
    const char *t = "{\"invert\": {}}";
    return bk_img_apply(r, m, t, strlen(t), NULL, NULL, out);
}

static void release(void *user) {
    ((Counter *)user)->released++;
}

typedef struct {
    size_t order[8];
    size_t n;
    size_t stop_at;
} Seen;

static int32_t on_item(void *user, const BkImgItem *item) {
    Seen *s = user;
    if (s->n < 8) s->order[s->n++] = item->index;
    return item->index == s->stop_at;
}

int main(void) {
    size_t r0 = bk_img_raster_live_handles(), p0 = bk_img_pipeline_live_handles(), b0 = bk_img_batch_live_handles(),
           q0 = bk_img_report_live_handles();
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

    /* the pipeline: a resize from text, then the custom step */
    const char *doc = "{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": [{\"resize\": {\"exact\": [10, 7]}}]}";
    BkImgPipeline *p = NULL;
    CHECK(bk_img_pipeline_from_text(doc, strlen(doc), NULL, 0, NULL, &p));
    Counter counter = {0, 0};
    BkImgCustomStep step = {invert, release, &counter};
    CHECK(bk_img_pipeline_insert_custom(p, 1, "invert_c", 8, &step));
    size_t steps = 0;
    CHECK(bk_img_pipeline_step_count(p, &steps));
    EXPECT(steps == 2);

    /* a batch of three pictures in memory */
    BkImgBatch *b = NULL;
    CHECK(bk_img_batch_new(p, &b));
    CHECK(bk_img_pipeline_free(p));
    EXPECT(counter.released == 0);
    const char *names[3] = {"a.png", "b.png", "c.png"};
    for (int i = 0; i < 3; i++) CHECK(bk_img_batch_add_input_raster(b, names[i], 5, r, NULL));
    BkImgControl *c = NULL;
    CHECK(bk_img_control_new(&c));
    CHECK(bk_img_control_set_threads(c, 2));
    Seen seen = {{0}, 0, 99};
    const char *opts = "{\"in_flight\": 2}";
    BkImgReport *rep = NULL;
    CHECK(bk_img_batch_run(b, opts, strlen(opts), c, on_item, &seen, &rep));
    EXPECT(counter.calls == 3 && seen.n == 3 && seen.order[0] == 0 && seen.order[1] == 1 && seen.order[2] == 2);
    BkImgTotals t;
    CHECK(bk_img_report_totals(rep, &t));
    EXPECT(t.items == 3 && t.done == 3 && t.outputs == 3 && !t.cancelled && !t.has_error);
    char sum[64];
    size_t len = 0;
    CHECK(bk_img_report_summary(rep, (uint8_t *)sum, sizeof sum, &len));
    EXPECT(len == strlen("3 items: 3 done") && memcmp(sum, "3 items: 3 done", len) == 0);
    BkImgItem item;
    CHECK(bk_img_report_item(rep, 0, &item));
    EXPECT(item.status == BK_IMG_ITEM_DONE && item.name_len == 5 && memcmp(item.name, "a.png", 5) == 0);
    BkImgOutput o;
    CHECK(bk_img_report_item_output(rep, 0, 0, &o));
    EXPECT(o.width == 10 && o.height == 7 && o.has_bytes == 1 && o.format == BK_IMG_FORMAT_PNG);
    uint8_t *data = NULL;
    CHECK(bk_img_report_take_output_bytes(rep, 0, 0, &data, &len));
    EXPECT(fnv(data, len) == 0x7e639a2d2d57709full);
    bk_buffer_free(data, len);
    uint8_t *text = NULL;
    CHECK(bk_img_report_to_text(rep, NULL, 0, &text, &len));
    EXPECT(len > 40 && memcmp(text, "{\n  \"format\": \"brightkiln_report\",", 34) == 0);
    bk_buffer_free(text, len);
    BkImgProgress pr;
    CHECK(bk_img_control_progress(c, &pr));
    EXPECT(pr.total == 3 && pr.finished == 3 && pr.done == 3);
    CHECK(bk_img_report_free(rep));

    /* cancelled from the callback at the first item */
    Seen stop = {{0}, 0, 0};
    CHECK(bk_img_batch_run(b, opts, strlen(opts), c, on_item, &stop, &rep));
    CHECK(bk_img_report_totals(rep, &t));
    EXPECT(t.cancelled == 1 && t.done == 1 && t.not_run + t.done + t.failed == 3);
    EXPECT(bk_img_control_cancelled(c) == 1);
    CHECK(bk_img_report_free(rep));

    CHECK(bk_img_control_free(c));
    CHECK(bk_img_batch_free(b));
    EXPECT(counter.released == 1);
    CHECK(bk_img_raster_free(r));
    EXPECT(bk_img_raster_live_handles() == r0 && bk_img_pipeline_live_handles() == p0 &&
           bk_img_batch_live_handles() == b0 && bk_img_report_live_handles() == q0);
    printf("imaging batch smoke test passed\n");
    return 0;
}
