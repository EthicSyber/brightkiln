/* image_lab: brightkiln's imaging from C, end to end, with no window.
 *
 *     cc -Iinclude examples/image_lab.c -Ltarget/release -lbrightkiln -o image_lab
 *     LD_LIBRARY_PATH=target/release ./image_lab OUT_FOLDER [--threads N]    (DYLD_LIBRARY_PATH on macOS)
 *
 * It makes two pictures from a formula (a scene and a logo), writes the scene in every format brightkiln writes and
 * reads each file back, makes an animation and writes it as GIF, APNG and WebP, runs operations on the scene, writes
 * a pipeline document and runs it, then runs a batch over the files it wrote, with a progress line per item, and a
 * second batch cancelled after its second item. Everything goes into OUT_FOLDER (made if missing).
 * examples/image_lab.rs (Rust) and python/image_lab.py (Python) do the same work and write the same files, byte for
 * byte (python/tests/test_image_lab.py checks it); only cancelled/ and the printed lines may differ, as a cancelled
 * run's last items depend on timing. POSIX only (mkdir, opendir). */
#include <dirent.h>
#include <errno.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

#define W 96
#define H 64

static const char *out_dir;
static BkImgControl *ctl;
static char summary[8192];
static size_t summary_len;

/* Stops with the library's message when a call fails. */
static void check(int32_t code, const char *what) {
    if (code == BK_OK) return;
    char m[512];
    size_t n = bk_last_error_message((uint8_t *)m, sizeof m - 1);
    m[n < sizeof m - 1 ? n : sizeof m - 1] = 0;
    fprintf(stderr, "image_lab: %s: %s (%d)\n", what, m, code);
    exit(1);
}

/* OUT_FOLDER/rel, in one of two buffers (so two paths can be in use at once). */
static const char *at(const char *rel) {
    static char buf[2][4096];
    static int which;
    which ^= 1;
    snprintf(buf[which], sizeof buf[which], "%s/%s", out_dir, rel);
    return buf[which];
}

static void make_dir(const char *rel) {
    const char *p = rel ? at(rel) : out_dir;
    if (mkdir(p, 0777) != 0 && errno != EEXIST) {
        fprintf(stderr, "image_lab: cannot make %s\n", p);
        exit(1);
    }
}

static void write_file(const char *rel, const uint8_t *data, size_t len) {
    FILE *f = fopen(at(rel), "wb");
    if (!f || fwrite(data, 1, len, f) != len || fclose(f) != 0) {
        fprintf(stderr, "image_lab: cannot write %s\n", at(rel));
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

/* Saves a raster in the format its file name says, with that format's defaults. */
static void save(const char *rel, const BkImgRaster *r, const BkImgMeta *m) {
    const char *p = at(rel);
    check(bk_img_save(p, strlen(p), r, m, NULL, 0, ctl), rel);
}

static BkImgPixelFormat RGBA8 = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};

/* The scene: an RGBA picture from integer arithmetic, so every language makes the same bytes. */
static BkImgRaster *scene(void) {
    static uint8_t px[W * H * 4];
    for (int y = 0; y < H; y++)
        for (int x = 0; x < W; x++) {
            uint8_t *p = px + (y * W + x) * 4;
            int d = (x - 60) * (x - 60) + (y - 28) * (y - 28);
            p[0] = (uint8_t)(x * 255 / (W - 1));
            p[1] = (uint8_t)(d < 300 ? 230 : y * 255 / (H - 1));
            p[2] = (uint8_t)(((x ^ y) & 15) * 16);
            p[3] = 255;
        }
    BkImgRaster *r = NULL;
    check(bk_img_raster_from_bytes(W, H, &RGBA8, px, sizeof px, 0, &r), "the scene");
    return r;
}

/* The logo: a 16 x 16 ring, transparent outside it. */
static BkImgRaster *logo(void) {
    static uint8_t px[16 * 16 * 4];
    for (int y = 0; y < 16; y++)
        for (int x = 0; x < 16; x++) {
            int d = (2 * x - 15) * (2 * x - 15) + (2 * y - 15) * (2 * y - 15);
            if (d >= 100 && d <= 225) memcpy(px + (y * 16 + x) * 4, "\xff\x8c\x00\xff", 4);
        }
    BkImgRaster *r = NULL;
    check(bk_img_raster_from_bytes(16, 16, &RGBA8, px, sizeof px, 0, &r), "the logo");
    return r;
}

static const char *format_name(uint32_t f) {
    static char name[32];
    size_t n = 0;
    check(bk_img_format_name(f, (uint8_t *)name, sizeof name - 1, &n), "a format's name");
    name[n < sizeof name - 1 ? n : sizeof name - 1] = 0;
    return name;
}

static const char *pixel_format(const BkImgRaster *r) {
    static const char *modes[] = {"grey", "grey_alpha", "rgb", "rgba", "indexed", "cmyk"};
    static const char *depths[] = {"u8", "u16", "f32"};
    static char s[32];
    uint32_t w, h;
    BkImgPixelFormat f;
    check(bk_img_raster_info(r, &w, &h, &f), "a raster's format");
    snprintf(s, sizeof s, "%s %s", modes[f.mode], depths[f.depth]);
    return s;
}

/* Every format, with its options as text, into codecs/. */
static const char *CODECS[][2] = {
    {"scene.png", "{\"png\": {}}"},
    {"scene.jpg", "{\"jpeg\": {\"quality\": 85}}"},
    {"scene_progressive.jpg", "{\"jpeg\": {\"quality\": 85, \"progressive\": true}}"},
    {"scene.webp", "{\"webp\": {}}"},
    {"scene_lossy.webp", "{\"webp\": {\"lossy\": {\"quality\": 75}}}"},
    {"scene.tif", "{\"tiff\": {\"compression\": \"lzw\"}}"},
    {"scene.gif", "{\"gif\": {}}"},
    {"scene.bmp", "{\"bmp\": {}}"},
    {"scene.qoi", "\"qoi\""},
};

/* The animation, in each format that animates, into anim/. */
static const char *ANIMATED[][2] = {
    {"moving.gif", "{\"gif\": {}}"},
    {"moving.png", "{\"png\": {}}"},
    {"moving.webp", "{\"webp\": {}}"},
};

/* One step each, into ops/; the overlay's picture is "logo" in a sources handle. */
static const char *OPERATIONS[][2] = {
    {"blur.png", "{\"gaussian_blur\": {\"sigma_x\": 1.5, \"sigma_y\": 1.5}}"},
    {"resize.png", "{\"resize\": {\"long_edge\": 48, \"sampler\": \"lanczos3\"}}"},
    {"levels.png", "{\"auto_levels\": {}}"},
    {"grey.png", "{\"greyscale\": {}}"},
    {"rotate.png", "{\"rotate\": {\"degrees\": 15}}"},
    {"overlay.png", "{\"overlay\": {\"image\": \"logo\", \"anchor\": \"bottom_right\", \"margin\": [4, 4], "
                    "\"opacity\": 0.8}}"},
};

static const char *PIPELINE = "{\n"
                              "  \"format\": \"brightkiln_pipeline\",\n"
                              "  \"version\": 1,\n"
                              "  \"steps\": [\n"
                              "    {\"auto_orient\": {}},\n"
                              "    {\"resize\": {\"long_edge\": 64}},\n"
                              "    {\"unsharp_mask\": {\"sigma\": 1, \"amount\": 0.6}},\n"
                              "    {\"overlay\": {\"image\": \"sources/logo.png\", \"anchor\": \"bottom_right\", "
                              "\"margin\": [2, 2]}}\n"
                              "  ]\n"
                              "}\n";

/* The batch document, with %s for the output folder. */
static const char *BATCH =
    "{\n"
    "  \"format\": \"brightkiln_batch\",\n"
    "  \"version\": 1,\n"
    "  \"inputs\": [{\"folder\": {\"path\": \"codecs\", \"select\": {\"extensions\": [\"png\", \"jpg\", \"webp\", "
    "\"tif\", \"bmp\", \"qoi\"]}}}],\n"
    "  \"steps\": [\n"
    "    {\"resize\": {\"long_edge\": 40}},\n"
    "    {\"overlay\": {\"image\": \"sources/logo.png\", \"anchor\": \"top_left\", \"margin\": [1, 1], \"opacity\": "
    "0.5}}\n"
    "  ],\n"
    "  \"output\": {\"folder\": {\"path\": \"%s\", \"template\": \"{stem}_{src_ext}.{ext}\"}},\n"
    "  \"output_format\": {\"fixed\": {\"png\": {}}},\n"
    "  \"existing\": \"replace\"\n"
    "}\n";

static const char *status_name(uint32_t s) {
    static const char *names[] = {"done", "planned", "processed", "skipped", "failed", "not_run"};
    return s <= BK_IMG_ITEM_NOT_RUN ? names[s] : "?";
}

/* A progress line per item: called in item order, on the thread that runs the batch. */
static int32_t progress(void *user, const BkImgItem *item) {
    (void)user;
    BkImgProgress p;
    check(bk_img_control_progress(ctl, &p), "progress");
    printf("  batch: item %zu of %zu, %.*s: %s\n", item->index + 1, p.total, (int)item->name_len,
           (const char *)item->name, status_name(item->status));
    return 0;
}

/* Cancels the run once item 1 is final. */
static int32_t stop_after_second(void *user, const BkImgItem *item) {
    (void)user;
    return item->index == 1;
}

static BkImgReport *run_batch(const char *doc_name, const char *output, uint32_t in_flight, BkImgOnItem on_item) {
    char doc[2048];
    int n = snprintf(doc, sizeof doc, BATCH, output);
    write_file(doc_name, (const uint8_t *)doc, (size_t)n);
    BkImgBatch *b = NULL;
    const char *p = at(doc_name);
    check(bk_img_batch_load(p, strlen(p), NULL, &b), doc_name);
    char opts[64];
    int k = snprintf(opts, sizeof opts, "{\"in_flight\": %u}", in_flight);
    BkImgReport *rep = NULL;
    check(bk_img_batch_run(b, opts, (size_t)k, ctl, on_item, NULL, &rep), "the batch run");
    bk_img_batch_free(b);
    return rep;
}

static int compare_names(const void *a, const void *b) {
    return strcmp(*(char *const *)a, *(char *const *)b);
}

static void lab(void) {
    make_dir(NULL);
    const char *subs[] = {"sources", "codecs", "anim", "ops", "pipeline"};
    for (size_t i = 0; i < sizeof subs / sizeof *subs; i++) make_dir(subs[i]);

    /* 1. pictures, and their metadata */
    BkImgMeta *meta = NULL;
    check(bk_img_meta_new(&meta), "metadata");
    BkImgText text = {"Software", 8, "brightkiln image_lab", 20, "", 0, "", 0, BK_IMG_TEXT_LATIN1, 0};
    check(bk_img_meta_insert_text(meta, 0, &text), "a text entry");
    BkImgMetaFields f;
    check(bk_img_meta_fields(meta, &f), "metadata fields");
    f.has_density = 1;
    f.density_x = f.density_y = 2835;
    f.density_unit = BK_IMG_DENSITY_METER;
    check(bk_img_meta_set_fields(meta, &f), "the density");
    BkImgRaster *pic = scene(), *mark = logo();
    save("sources/scene.png", pic, meta);
    save("sources/logo.png", mark, NULL);

    /* 2. every format, written and read back */
    for (size_t i = 0; i < sizeof CODECS / sizeof *CODECS; i++) {
        const char *name = CODECS[i][0], *opts = CODECS[i][1];
        uint8_t *data = NULL;
        size_t len = 0;
        check(bk_img_encode(pic, meta, opts, strlen(opts), ctl, &data, &len), name);
        char rel[64];
        snprintf(rel, sizeof rel, "codecs/%s", name);
        write_file(rel, data, len);
        BkImgDecoded back;
        check(bk_img_decode(data, len, NULL, 0, ctl, &back), name);
        BkImgProbe p;
        check(bk_img_probe(data, len, &p), name);
        line("%s: %s %ux%u, %zu bytes, read back as %s", name, format_name(p.format), p.width, p.height, len,
             pixel_format(back.raster));
        bk_img_raster_free(back.raster);
        bk_img_meta_free(back.meta);
        bk_buffer_free(data, len);
    }

    /* 3. an animation: the logo moving across the scene, in the three formats that animate */
    BkImgRaster *frames[6];
    BkImgFrame delays[6];
    for (int i = 0; i < 6; i++) {
        char opts[64];
        int n = snprintf(opts, sizeof opts, "{\"x\": %d, \"y\": 24}", 8 + 14 * i);
        check(bk_img_composite(pic, mark, opts, (size_t)n, NULL, ctl, &frames[i]), "a frame");
        memset(&delays[i], 0, sizeof delays[i]);
        delays[i].delay_num = 1;
        delays[i].delay_den = 10;
    }
    BkImgAnim *anim = NULL;
    check(bk_img_anim_from_canvases((const BkImgRaster *const *)frames, delays, 6, 1, &anim), "the animation");
    for (size_t i = 0; i < sizeof ANIMATED / sizeof *ANIMATED; i++) {
        const char *name = ANIMATED[i][0], *opts = ANIMATED[i][1];
        uint8_t *data = NULL;
        size_t len = 0;
        check(bk_img_encode_animated(anim, opts, strlen(opts), ctl, &data, &len), name);
        char rel[64];
        snprintf(rel, sizeof rel, "anim/%s", name);
        write_file(rel, data, len);
        BkImgDecodedAnim back;
        check(bk_img_decode_animated(data, len, NULL, 0, ctl, &back), name);
        BkImgAnimInfo info;
        check(bk_img_anim_info(back.anim, &info), name);
        BkImgRaster *last = NULL;
        check(bk_img_anim_compose(back.anim, 5, NULL, 0, ctl, &last), name);
        static uint8_t a[W * H * 4], b[W * H * 4];
        BkImgRect all = {0, 0, W, H};
        check(bk_img_raster_read(last, &all, &RGBA8, a, sizeof a, 0), name);
        check(bk_img_raster_read(frames[5], &all, &RGBA8, b, sizeof b, 0), name);
        line("%s: %s, %u frames, %zu bytes, last canvas %s", name, format_name(back.format), info.frames, len,
             memcmp(a, b, sizeof a) == 0 ? "exact" : "close");
        bk_img_raster_free(last);
        bk_img_anim_free(back.anim);
        bk_buffer_free(data, len);
    }
    bk_img_anim_free(anim);
    for (int i = 0; i < 6; i++) bk_img_raster_free(frames[i]);

    /* 4. operations on the scene read back from PNG, one step each */
    BkImgDecoded png;
    const char *png_path = at("codecs/scene.png");
    check(bk_img_open(png_path, strlen(png_path), NULL, 0, ctl, &png), "codecs/scene.png");
    BkImgSources *src = NULL;
    check(bk_img_sources_new(&src), "sources");
    check(bk_img_sources_add_image(src, "logo", 4, mark), "the logo");
    for (size_t i = 0; i < sizeof OPERATIONS / sizeof *OPERATIONS; i++) {
        const char *name = OPERATIONS[i][0], *step = OPERATIONS[i][1];
        BkImgImage r;
        check(bk_img_apply(png.raster, NULL, step, strlen(step), src, ctl, &r), name);
        char rel[64];
        snprintf(rel, sizeof rel, "ops/%s", name);
        save(rel, r.raster, NULL);
        uint32_t w, h;
        BkImgPixelFormat pf;
        check(bk_img_raster_info(r.raster, &w, &h, &pf), name);
        line("%s: %ux%u", name, w, h);
        bk_img_raster_free(r.raster);
        bk_img_meta_free(r.meta);
    }
    bk_img_sources_free(src);

    /* 5. a pipeline document, read (its logo from the file it names), run, and written back */
    write_file("pipeline.json", (const uint8_t *)PIPELINE, strlen(PIPELINE));
    BkImgPipeline *pipeline = NULL;
    const char *pp = at("pipeline.json");
    check(bk_img_pipeline_load(pp, strlen(pp), NULL, &pipeline), "pipeline.json");
    BkImgImage done;
    check(bk_img_pipeline_apply(pipeline, png.raster, png.meta, NULL, 0, ctl, &done), "the pipeline");
    save("pipeline/scene.png", done.raster, done.meta);
    uint8_t *normal = NULL;
    size_t normal_len = 0;
    check(bk_img_pipeline_to_text(pipeline, out_dir, strlen(out_dir), &normal, &normal_len), "the pipeline's text");
    write_file("pipeline_normal.json", normal, normal_len);
    bk_buffer_free(normal, normal_len);
    char names[256] = "";
    size_t steps = 0;
    check(bk_img_pipeline_step_count(pipeline, &steps), "the steps");
    for (size_t i = 0; i < steps; i++) {
        char nm[64];
        size_t n = 0;
        check(bk_img_pipeline_step_name(pipeline, i, (uint8_t *)nm, sizeof nm - 1, &n), "a step's name");
        nm[n] = 0;
        if (i) strcat(names, " > ");
        strcat(names, nm);
    }
    uint32_t w, h;
    BkImgPixelFormat pf;
    check(bk_img_raster_info(done.raster, &w, &h, &pf), "the pipeline's result");
    line("pipeline: %s, %ux%u", names, w, h);
    bk_img_raster_free(done.raster);
    bk_img_meta_free(done.meta);
    bk_img_pipeline_free(pipeline);
    bk_img_raster_free(png.raster);
    bk_img_meta_free(png.meta);

    /* 6. a batch run over the files written, with progress */
    BkImgReport *rep = run_batch("batch.json", "batch", 2, progress);
    const char *rp = at("batch_report.json");
    check(bk_img_report_save(rep, rp, strlen(rp)), "batch_report.json");
    char sum[256];
    size_t sum_len = 0;
    check(bk_img_report_summary(rep, (uint8_t *)sum, sizeof sum, &sum_len), "the summary");
    line("batch: %.*s", (int)sum_len, sum);
    bk_img_report_free(rep);

    /* 7. the same batch cancelled from on_item after its second item: nothing half-written is left */
    rep = run_batch("cancel.json", "cancelled", 1, stop_after_second);
    check(bk_img_control_reset(ctl), "reset"); /* the flag stays set after a cancelled run */
    BkImgTotals t;
    check(bk_img_report_totals(rep, &t), "the totals");
    char *written[64], *expected[64];
    size_t nw = 0, ne = 0;
    DIR *d = opendir(at("cancelled"));
    for (struct dirent *e; d && (e = readdir(d)) != NULL;)
        if (e->d_name[0] != '.' && nw < 64) written[nw++] = strdup(e->d_name);
    if (d) closedir(d);
    size_t items = 0;
    check(bk_img_report_item_count(rep, &items), "the items");
    for (size_t i = 0; i < items; i++) {
        BkImgItem it;
        check(bk_img_report_item(rep, i, &it), "an item");
        for (size_t k = 0; it.status == BK_IMG_ITEM_DONE && k < it.outputs && ne < 64; k++) {
            BkImgOutput o;
            check(bk_img_report_item_output(rep, i, k, &o), "an output");
            expected[ne] = calloc(o.name_len + 1, 1);
            memcpy(expected[ne++], o.name, o.name_len);
        }
    }
    qsort(written, nw, sizeof *written, compare_names);
    qsort(expected, ne, sizeof *expected, compare_names);
    int same = nw == ne;
    for (size_t i = 0; same && i < nw; i++) same = strcmp(written[i], expected[i]) == 0;
    check(bk_img_report_summary(rep, (uint8_t *)sum, sizeof sum, &sum_len), "the summary");
    if (!(t.cancelled && t.done >= 2 && t.not_run >= 1 && same)) {
        fprintf(stderr, "image_lab: the cancelled run is not as expected: %.*s\n", (int)sum_len, sum);
        exit(1);
    }
    printf("  cancelled: %.*s\n", (int)sum_len, sum);
    for (size_t i = 0; i < nw; i++) free(written[i]);
    for (size_t i = 0; i < ne; i++) free(expected[i]);
    bk_img_report_free(rep);

    write_file("summary.txt", (const uint8_t *)summary, summary_len);
    fwrite(summary, 1, summary_len, stdout);
    bk_img_raster_free(mark);
    bk_img_raster_free(pic);
    bk_img_meta_free(meta);
}

int main(int argc, char **argv) {
    uint32_t threads = 0;
    int bad = 0;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--threads") == 0 && i + 1 < argc)
            threads = (uint32_t)strtoul(argv[++i], NULL, 10);
        else if (!out_dir && argv[i][0] != '-')
            out_dir = argv[i];
        else
            bad = 1;
    }
    if (!out_dir || bad) {
        fprintf(stderr, "usage: image_lab OUT_FOLDER [--threads N]\n");
        return 2;
    }
    check(bk_img_control_new(&ctl), "the control");
    check(bk_img_control_set_threads(ctl, threads), "the threads");
    lab();
    bk_img_control_free(ctl);
    printf("image_lab: done, files in %s\n", out_dir);
    return 0;
}
