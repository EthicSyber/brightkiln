/* text_lab: brightkiln's text engine from C, end to end, with no window.
 *
 *     cc -Iinclude examples/text_lab.c -Ltarget/release -lbrightkiln -o text_lab
 *     LD_LIBRARY_PATH=target/release ./text_lab OUT_FOLDER [--font FONT_FILE]    (DYLD_LIBRARY_PATH on macOS)
 *
 * It lays rich text out and draws it: styles as CSS on one paragraph (styles.png, with each span's normal CSS), a
 * paragraph wrapped at two widths in four alignments (wrap/, with every line's box), hit testing (hit/: the nearest
 * caret to points, a selection), glyphs drawn by a renderer of its own from their bitmaps, the same pixels as the
 * engine's (glyphs/), Unicode's rules on a mixed sample (unicode.txt), UI labels that wrap, align, cut with an
 * ellipsis and show rich text (ui/), and a document with a point and an area text layer, saved, opened again and
 * flattened (layers/). With --font, the font file's faces join the font set under their own family (the serif family
 * and the fallback) and the text layers use it as Brand (bk_sans otherwise). Everything goes into OUT_FOLDER (made if
 * missing), with summary.txt. examples/text_lab.rs (Rust) and python/text_lab.py (Python) do the same work and write
 * the same files, byte for byte (python/tests/test_text_lab.py checks it). Positions are byte offsets in the text's
 * UTF-8, and lengths are printed as thousandths of a pixel rounded the same way in all three. POSIX only (mkdir). */
#include <errno.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

#define WHITE 0xffffffffu

static const char *out_dir;

/* Stops with the library's message when a call fails. */
static void check(int32_t code, const char *what) {
    if (code == BK_OK) return;
    char m[512];
    size_t n = bk_last_error_message((uint8_t *)m, sizeof m - 1);
    m[n < sizeof m - 1 ? n : sizeof m - 1] = 0;
    fprintf(stderr, "text_lab: %s: %s (%d)\n", what, m, code);
    exit(1);
}

static void fail(const char *what) {
    fprintf(stderr, "text_lab: %s\n", what);
    exit(1);
}

/* A growing text buffer, written to with printf. */
typedef struct {
    char *p;
    size_t len, cap;
} Buf;

static void put(Buf *b, const char *fmt, ...) __attribute__((format(printf, 2, 3)));
static void put(Buf *b, const char *fmt, ...) {
    for (;;) {
        va_list a;
        va_start(a, fmt);
        int n = vsnprintf(b->p ? b->p + b->len : NULL, b->p ? b->cap - b->len : 0, fmt, a);
        va_end(a);
        if (n < 0) fail("formatting");
        if (b->p && b->len + (size_t)n < b->cap) {
            b->len += (size_t)n;
            return;
        }
        b->cap = (b->cap + (size_t)n + 1) * 2;
        b->p = realloc(b->p, b->cap);
        if (!b->p) fail("out of memory");
    }
}

static Buf summary;

/* floor() without the maths library. */
static double floor_of(double v) {
    double f = (double)(long long)v;
    return f > v ? f - 1.0 : f;
}

/* A length in pixels as thousandths, rounded half up, so every language prints the same digits (two buffers). */
static const char *milli(double v) {
    static char buf[8][32];
    static int which;
    which = (which + 1) % 8;
    long long m = (long long)floor_of(v * 1000.0 + 0.5);
    long long a = m < 0 ? -m : m;
    snprintf(buf[which], sizeof buf[which], "%s%lld.%03lld", m < 0 ? "-" : "", a / 1000, a % 1000);
    return buf[which];
}

/* A pixel coordinate: rounded half up. */
static int px(float v) { return (int)floor_of((double)v + 0.5); }

static int ceil_of(float v) {
    int i = (int)floor_of((double)v);
    return (float)i < v ? i + 1 : i;
}

/* OUT_FOLDER/rel. */
static const char *at(const char *rel) {
    static char buf[2][4096];
    static int which;
    which ^= 1;
    snprintf(buf[which], sizeof buf[which], "%s/%s", out_dir, rel);
    return buf[which];
}

static void make_dir(const char *p) {
    if (mkdir(p, 0777) != 0 && errno != EEXIST) {
        fprintf(stderr, "text_lab: cannot make %s\n", p);
        exit(1);
    }
}

static void write_file(const char *rel, const void *data, size_t len) {
    FILE *f = fopen(at(rel), "wb");
    if (!f || fwrite(data, 1, len, f) != len || fclose(f) != 0) {
        fprintf(stderr, "text_lab: cannot write %s\n", at(rel));
        exit(1);
    }
}

static void write_text(const char *rel, Buf *b) {
    write_file(rel, b->p ? b->p : "", b->len);
    free(b->p);
    *b = (Buf){0};
}

static void write_png(const char *rel, const BkSurface *s) {
    uint8_t *png = NULL;
    size_t len = 0;
    check(bk_surface_encode_png(s, &png, &len), rel);
    write_file(rel, png, len);
    bk_buffer_free(png, len);
}

/* Rich text with a root style and spans over the first place each piece of text is found ({piece, css} pairs,
 * ending with a null piece). */
static BkRichText *rich(const char *text, const char *root, const char *const spans[][2]) {
    BkRichText *r = NULL;
    check(bk_rich_text_new(text, strlen(text), root, strlen(root), &r), "rich text");
    for (size_t i = 0; spans && spans[i][0]; i++) {
        const char *found = strstr(text, spans[i][0]);
        if (!found) fail("a span's text is not in the text");
        size_t start = (size_t)(found - text);
        check(bk_rich_text_push_span(r, start, start + strlen(spans[i][0]), spans[i][1], strlen(spans[i][1])), "span");
    }
    return r;
}

static BkLayout *lay_out(const BkFontSet *set, const BkRichText *r, const char *options) {
    BkLayout *l = NULL;
    check(bk_font_set_layout(set, r, options, strlen(options), &l), "layout");
    return l;
}

static size_t line_count(const BkLayout *l) {
    BkTextLine lines[64];
    size_t n = 0;
    check(bk_layout_lines(l, lines, 64, &n), "lines");
    return n;
}

/* A white surface `pad` pixels larger than the layout on each side, the layout drawn in it. */
static BkSurface *drawn(const BkLayout *l, int pad) {
    float w = 0, h = 0;
    check(bk_layout_size(l, &w, &h), "size");
    BkSurface *s = NULL;
    bk_surface_new((uint32_t)(ceil_of(w) + 2 * pad), (uint32_t)(ceil_of(h) + 2 * pad), &s);
    bk_surface_fill(s, WHITE);
    check(bk_layout_draw(l, s, pad, pad), "draw");
    return s;
}

/* The font set: bk_sans, and the font file's faces (the serif family and the fallback) when given. */
static BkFontSet *fonts(const uint8_t *font, size_t font_len) {
    BkFontSet *set = NULL;
    check(bk_font_set_new(&set), "font set");
    if (!font) {
        put(&summary, "fonts: bk_sans\n");
        return set;
    }
    uint32_t first = 0, count = 0;
    check(bk_font_set_add_bytes(set, font, font_len, NULL, 0, &first, &count), "the font");
    size_t families = 0, len = 0;
    char family[256];
    check(bk_font_set_family_count(set, &families), "families");
    check(bk_font_set_family(set, families - 1, (uint8_t *)family, sizeof family, &len), "family"); /* added last */
    if (len >= sizeof family) fail("a long family name");
    check(bk_font_set_set_generic(set, "serif", 5, family, len), "serif");
    check(bk_font_set_push_fallback(set, family, len), "fallback");
    put(&summary, "fonts: bk_sans, and %.*s (faces: %u) as serif and the fallback\n", (int)len, family, count);
    return set;
}

static const char *const STYLED =
    "Styles are CSS: bold, italic, synthesized bold italic, coloured, spaced out, a larger size, a serif family, "
    "and underlined, overlined, struck through, dotted, dashed and wavy text.";
static const char *const STYLE_SPANS[][2] = {
    {"bold", "font-weight: bold"},
    {"italic", "font-style: italic"},
    {"synthesized bold italic", "font-weight: 800; font-style: oblique 20deg"},
    {"coloured", "color: rgb(176 58 46)"},
    {"spaced out", "letter-spacing: 3px"},
    {"a larger size", "font-size: 1.4em"},
    {"a serif family", "font-family: serif"},
    {"underlined", "text-decoration: underline"},
    {"overlined", "text-decoration: overline steelblue"},
    {"struck through", "text-decoration: line-through"},
    {"dotted", "text-decoration: underline dotted"},
    {"dashed", "text-decoration: underline dashed #1e8449"},
    {"wavy", "text-decoration: underline wavy #b03a2e"},
    {NULL, NULL},
};

/* One paragraph showing every property, and each style's normal CSS. */
static void styles(const BkFontSet *set) {
    BkRichText *r = rich(STYLED, "font-size: 18px; color: #202020; line-height: 1.4", STYLE_SPANS);
    BkLayout *l = lay_out(set, r, "{\"width\": 360}");
    BkSurface *s = drawn(l, 8);
    write_png("styles.png", s);
    bk_surface_free(s);
    Buf t = {0};
    char css[1024];
    size_t len = 0, n = 0;
    check(bk_rich_text_root(r, (uint8_t *)css, sizeof css, &len), "root");
    put(&t, "root: %.*s\n", (int)len, css);
    check(bk_rich_text_span_count(r, &n), "spans");
    for (size_t i = 0; i < n; i++) {
        size_t start = 0, end = 0;
        check(bk_rich_text_span(r, i, &start, &end, (uint8_t *)css, sizeof css, &len), "span");
        put(&t, "%zu %zu: %.*s\n", start, end, (int)len, css);
    }
    write_text("styles.txt", &t);
    put(&summary, "styles: %zu spans, %zu lines\n", n, line_count(l));
    bk_layout_free(l);
    bk_rich_text_free(r);
}

static const char *const PARAGRAPH =
    "A kiln turns raw clay into stoneware. Lines wrap where Unicode allows, and justified lines stretch to both "
    "edges.\nA line break ends a paragraph.";
static const char *const ALIGNS[] = {"start", "end", "center", "justify"};
static const int WIDTHS[] = {140, 220};

static const char *line_end(uint32_t e) {
    return e == BK_TEXT_LINE_WRAP ? "wrap" : e == BK_TEXT_LINE_BREAK ? "break" : "end";
}

/* One paragraph at two widths in four alignments, the width marked, and every line's box. */
static void wrap(const BkFontSet *set) {
    BkRichText *r = rich(PARAGRAPH, "font-size: 16px; color: #202020", NULL);
    Buf t = {0};
    put(&summary, "wrap: lines");
    for (int wi = 0; wi < 2; wi++) {
        for (int ai = 0; ai < 4; ai++) {
            int w = WIDTHS[wi];
            char options[128], name[64];
            snprintf(options, sizeof options, "{\"width\": %d, \"align\": \"%s\"}", w, ALIGNS[ai]);
            BkLayout *l = lay_out(set, r, options);
            float lw = 0, lh = 0;
            check(bk_layout_size(l, &lw, &lh), "size");
            int h = ceil_of(lh) + 16;
            BkSurface *s = NULL;
            bk_surface_new((uint32_t)(w + 16), (uint32_t)h, &s);
            bk_surface_fill(s, WHITE);
            bk_draw_rect(s, 7, 0, 1, h, 0xc8d2e6ffu);
            bk_draw_rect(s, 8 + w, 0, 1, h, 0xc8d2e6ffu);
            check(bk_layout_draw(l, s, 8, 8), "draw");
            snprintf(name, sizeof name, "wrap/%s_%d.png", ALIGNS[ai], w);
            write_png(name, s);
            bk_surface_free(s);
            put(&t, "%s %d:\n", ALIGNS[ai], w);
            BkTextLine lines[64];
            size_t n = 0;
            check(bk_layout_lines(l, lines, 64, &n), "lines");
            for (size_t i = 0; i < n; i++) {
                const BkTextLine *ln = &lines[i];
                put(&t, "  %zu-%zu %s top %s baseline %s height %s x %s width %s hanging %s\n", ln->start, ln->end,
                    line_end(ln->end_kind), milli(ln->top), milli(ln->baseline), milli(ln->height), milli(ln->x),
                    milli(ln->width), milli(ln->hanging));
            }
            put(&summary, " %zu", n);
            bk_layout_free(l);
        }
    }
    put(&summary, "\n");
    write_text("wrap/lines.txt", &t);
    bk_rich_text_free(r);
}

static const char *const CARETS = "Carets: na\xc3\xafve caf\xc3\xa9, e\xcc\x81, "
                                  "\xce\x95\xce\xbb\xce\xbb\xce\xb7\xce\xbd\xce\xb9\xce\xba\xce\xac, "
                                  "\xd0\x81\xd0\xbb\xd0\xba\xd0\xb0; done."; /* naïve café, é, Ελληνικά, Ёлка */
static const float POINTS[][2] = {{-5, 5}, {40, 5}, {400, 5}, {0, 40}, {61, 40}, {100, 70}};

/* The nearest caret to points, carets at each, and a selection. */
static void hit(const BkFontSet *set) {
    BkRichText *r = rich(CARETS, "font-size: 20px; color: #202020", NULL);
    BkLayout *l = lay_out(set, r, "{\"width\": 170}");
    float w = 0, h = 0;
    check(bk_layout_size(l, &w, &h), "size");
    BkSurface *s = NULL;
    bk_surface_new((uint32_t)(ceil_of(w) + 16), (uint32_t)(ceil_of(h) + 16), &s);
    bk_surface_fill(s, WHITE);
    size_t start = (size_t)(strstr(CARETS, "caf") - CARETS);
    size_t end = (size_t)(strstr(CARETS, "\xce\xb7\xce\xbd\xce\xb9\xce\xba\xce\xac") - CARETS); /* ηνικά */
    BkTextRect rects[16];
    size_t n = 0;
    check(bk_layout_selection_rects(l, start, end, rects, 16, &n), "selection");
    Buf t = {0};
    for (size_t i = 0; i < n; i++) {
        const BkTextRect *rc = &rects[i];
        bk_draw_rect(s, 8 + px(rc->x), 8 + px(rc->y), px(rc->w), px(rc->h), 0xcfe2f3ffu);
        put(&t, "selection %zu-%zu: x %s y %s w %s h %s\n", start, end, milli(rc->x), milli(rc->y), milli(rc->w),
            milli(rc->h));
    }
    check(bk_layout_draw(l, s, 8, 8), "draw");
    for (size_t i = 0; i < sizeof POINTS / sizeof POINTS[0]; i++) {
        size_t offset = 0;
        uint32_t affinity = 0;
        check(bk_layout_offset_at(l, POINTS[i][0], POINTS[i][1], &offset, &affinity), "offset_at");
        BkTextRect c;
        check(bk_layout_caret(l, offset, affinity, &c), "caret");
        bk_draw_rect(s, 8 + px(c.x), 8 + px(c.y), 1, px(c.h), 0xc81e1effu);
        put(&t, "point %s %s: byte %zu %s, caret x %s y %s h %s\n", milli(POINTS[i][0]), milli(POINTS[i][1]), offset,
            affinity == BK_TEXT_UPSTREAM ? "upstream" : "downstream", milli(c.x), milli(c.y), milli(c.h));
    }
    write_png("hit/hit.png", s);
    write_text("hit/hits.txt", &t);
    put(&summary, "hit: %zu lines, %zu points\n", line_count(l), sizeof POINTS / sizeof POINTS[0]);
    bk_surface_free(s);
    bk_layout_free(l);
    bk_rich_text_free(r);
}

/* Alpha times coverage, rounded as the library rounds it. */
static uint32_t mul255(uint32_t a, uint32_t b) {
    uint32_t t = a * b + 128;
    return (t + (t >> 8)) >> 8;
}

static uint32_t channel(float v) {
    double d = v < 0 ? 0 : v > 1 ? 1 : (double)v;
    return (uint32_t)floor_of(d * 255.0 + 0.5);
}

/* The glyphs drawn from their bitmaps by this program, and by the engine: the same pixels. */
static void glyphs(const BkFontSet *set) {
    static const char *const bold[][2] = {{"Kiln", "font-weight: bold"}, {NULL, NULL}};
    BkRichText *r = rich("Own renderer: Kiln \xce\xa9\xd0\x96", "font-size: 24px; color: #7a2e12", bold); /* ΩЖ */
    BkLayout *l = lay_out(set, r, "");
    BkSurface *engine = drawn(l, 0);
    BkSurface *own = NULL;
    bk_surface_new(bk_surface_width(engine), bk_surface_height(engine), &own);
    bk_surface_fill(own, WHITE);
    BkTextGlyph gs[64];
    size_t n = 0;
    check(bk_layout_glyphs(l, gs, 64, &n), "glyphs");
    Buf t = {0};
    for (size_t i = 0; i < n; i++) { /* pens for the layout drawn at (0, 0) */
        const BkTextGlyph *g = &gs[i];
        BkTextGlyphBitmap b;
        check(bk_layout_glyph_bitmap(l, g, NULL, 0, &b), "bitmap size");
        size_t size = (size_t)b.width * b.height;
        uint8_t *cov = malloc(size ? size : 1);
        check(bk_layout_glyph_bitmap(l, g, cov, size, &b), "bitmap");
        uint32_t cr = channel(g->color[0]), cg = channel(g->color[1]), cb = channel(g->color[2]);
        uint32_t ca = channel(g->color[3]);
        for (uint32_t row = 0; row < b.height; row++) {
            for (uint32_t col = 0; col < b.width; col++) {
                uint32_t c = cov[row * b.width + col];
                if (c) {
                    uint32_t rgba = cr << 24 | cg << 16 | cb << 8 | mul255(ca, c);
                    bk_surface_set_pixel(own, g->pen_x + b.left + (int32_t)col, g->pen_y - b.top + (int32_t)row, rgba);
                }
            }
        }
        free(cov);
        put(&t, "glyph %u face %u cluster %zu pen %d+%u/4 %d bitmap %ux%u at %d %d\n", g->glyph, g->face, g->cluster,
            g->pen_x, g->quarter, g->pen_y, b.width, b.height, b.left, b.top);
    }
    uint8_t *a = NULL, *b = NULL;
    size_t alen = 0, blen = 0;
    check(bk_surface_encode_png(own, &a, &alen), "own.png");
    check(bk_surface_encode_png(engine, &b, &blen), "engine.png");
    if (alen != blen || memcmp(a, b, alen) != 0) fail("the glyphs drawn from their bitmaps differ from the engine's");
    write_file("glyphs/own.png", a, alen);
    write_file("glyphs/engine.png", b, blen);
    bk_buffer_free(a, alen);
    bk_buffer_free(b, blen);
    write_text("glyphs/glyphs.txt", &t);
    put(&summary, "glyphs: %zu drawn from their bitmaps, the same pixels as the engine's\n", n);
    bk_surface_free(own);
    bk_surface_free(engine);
    bk_layout_free(l);
    bk_rich_text_free(r);
}

/* "é👍🏽 日本語 don't 3.14 Ж\tend", the é decomposed */
static const char *const SAMPLE = "e\xcc\x81\xf0\x9f\x91\x8d\xf0\x9f\x8f\xbd \xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e "
                                  "don't 3.14 \xd0\x96\tend";

/* The code point at s[*i], moving *i past it (the text is valid UTF-8). */
static uint32_t next_cp(const char *s, size_t *i) {
    const uint8_t *p = (const uint8_t *)s + *i;
    if (p[0] < 0x80) return (*i += 1, p[0]);
    if (p[0] < 0xe0) return (*i += 2, (uint32_t)(p[0] & 0x1f) << 6 | (p[1] & 0x3f));
    if (p[0] < 0xf0) return (*i += 3, (uint32_t)(p[0] & 0x0f) << 12 | (uint32_t)(p[1] & 0x3f) << 6 | (p[2] & 0x3f));
    *i += 4;
    return (uint32_t)(p[0] & 0x07) << 18 | (uint32_t)(p[1] & 0x3f) << 12 | (uint32_t)(p[2] & 0x3f) << 6 | (p[3] & 0x3f);
}

/* Unicode's rules on a mixed sample: clusters, words, breaks, widths and each character's properties. */
static void unicode_rules(void) {
    size_t len = strlen(SAMPLE), count = 0;
    for (size_t i = 0; i < len; count++) next_cp(SAMPLE, &i);
    Buf t = {0};
    put(&t, "sample: %zu bytes, %zu code points (listed below)\n", len, count);
    size_t bounds[64], n = 0;
    check(bk_unicode_graphemes(SAMPLE, len, bounds, 64, &n), "graphemes");
    put(&t, "grapheme clusters at:");
    for (size_t i = 0; i + 1 < n; i++) put(&t, " %zu", bounds[i]);
    put(&t, "\n");
    size_t clusters = n - 1;
    BkUnicodeSegment words[64];
    check(bk_unicode_words(SAMPLE, len, words, 64, &n), "words");
    for (size_t i = 0; i < n; i++)
        put(&t, "word %zu-%zu%s\n", words[i].start, words[i].end, words[i].word_like ? " word-like" : "");
    BkUnicodeBreak breaks[64];
    check(bk_unicode_line_breaks(SAMPLE, len, breaks, 64, &n), "line breaks");
    for (size_t i = 0; i < n; i++)
        put(&t, "break %zu %s\n", breaks[i].offset, breaks[i].mandatory ? "mandatory" : "allowed");
    size_t narrow = 0, wide = 0;
    check(bk_unicode_width(SAMPLE, len, 0, &narrow), "width");
    check(bk_unicode_width(SAMPLE, len, 1, &wide), "width");
    put(&t, "width: %zu cells (%zu with ambiguous characters wide)\n", narrow, wide);
    for (size_t i = 0; i < len;) {
        uint32_t cp = next_cp(SAMPLE, &i), w = 0;
        char script[8], gc[8], eaw[8];
        size_t sl = 0, gl = 0, el = 0;
        check(bk_unicode_script(cp, (uint8_t *)script, sizeof script, &sl), "script");
        check(bk_unicode_general_category(cp, (uint8_t *)gc, sizeof gc, &gl), "category");
        check(bk_unicode_east_asian_width(cp, (uint8_t *)eaw, sizeof eaw, &el), "east asian width");
        check(bk_unicode_char_width(cp, 0, &w), "char width");
        put(&t, "U+%04X %.*s %.*s %.*s %u\n", cp, (int)sl, script, (int)gl, gc, (int)el, eaw, w);
    }
    write_text("unicode.txt", &t);
    put(&summary, "unicode: %zu clusters, %zu cells\n", clusters, narrow);
}

static uint32_t label(BkUi *ui, uint32_t parent, const char *s) {
    uint32_t id = 0;
    check(bk_ui_add_label(ui, parent, s, strlen(s), &id), "label");
    return id;
}

static const char *flag(int32_t truncated) { return truncated == 1 ? "truncated" : "all shown"; }

/* UI labels on the text engine: wrapping, alignment, an ellipsis, a rich label, a placeholder, a wrapped text
 * area. */
static void ui_labels(void) {
    BkUi *ui = NULL;
    uint32_t col = 0, rich_label = 0, name = 0, area = 0;
    check(bk_ui_new(300, 260, &ui), "ui");
    check(bk_ui_add_column(ui, BK_UI_ROOT, &col), "column");
    uint32_t note = label(ui, col, "A label long enough to wrap onto several lines, centred");
    check(bk_ui_set_wrap_width(ui, note, 150.0f), "wrap width");
    check(bk_ui_set_text_align(ui, note, BK_TEXT_ALIGN_CENTER), "align");
    uint32_t cut = label(ui, col, "A label cut with an ellipsis where it stops fitting");
    check(bk_ui_set_wrap_width(ui, cut, 170.0f), "wrap width");
    check(bk_ui_set_max_lines(ui, cut, 1), "max lines");
    check(bk_ui_set_text_overflow(ui, cut, BK_UI_TEXT_OVERFLOW_ELLIPSIS), "overflow");
    static const char *const spans[][2] = {
        {"bold", "font-weight: bold"}, {"red", "color: #e05040"}, {"underlined", "text-decoration: underline"},
        {NULL, NULL}};
    BkRichText *r = rich("Rich labels: bold, red and underlined", "", spans);
    check(bk_ui_add_rich_label(ui, col, r, &rich_label), "rich label");
    bk_rich_text_free(r);
    check(bk_ui_add_text_input(ui, col, "", 0, &name), "text input");
    check(bk_ui_set_placeholder(ui, name, "A placeholder", 13), "placeholder");
    const char *a = "A text area wraps its lines at its width, and edits by grapheme cluster.";
    check(bk_ui_add_text_area(ui, col, a, strlen(a), &area), "text area");
    check(bk_ui_set_wrap(ui, area, 1), "wrap");
    BkSurface *s = NULL;
    bk_surface_new(300, 260, &s);
    bk_surface_fill(s, 0x202228ffu);
    check(bk_ui_draw(ui, s), "draw");
    write_png("ui/ui.png", s);
    bk_surface_free(s);
    Buf t = {0};
    put(&t, "wrapped label: %s\nellipsis label: %s\nrich label: %s\n", flag(bk_ui_is_truncated(ui, note)),
        flag(bk_ui_is_truncated(ui, cut)), flag(bk_ui_is_truncated(ui, rich_label)));
    write_text("ui/labels.txt", &t);
    put(&summary, "ui: the ellipsis label %s\n", flag(bk_ui_is_truncated(ui, cut)));
    bk_ui_free(ui);
}

/* Adds a text layer from its settings text, at the top, with the Brand font. */
static uint64_t add_text(BkImgDoc *doc, const char *name, const char *settings, const BkImgTextFont *brand) {
    size_t count = 0;
    uint64_t id = 0;
    check(bk_img_doc_layer_count(doc, 0, &count), "layer count");
    BkImgNewLayer place = {0, count, name, strlen(name)};
    check(bk_img_doc_add_text(doc, &place, settings, strlen(settings), NULL, &id), name);
    check(bk_img_doc_add_text_font(doc, id, "Brand", 5, brand), "Brand");
    return id;
}

/* A document with a point and an area text layer, saved, opened again and flattened. */
static void layers(const uint8_t *font, size_t font_len) {
    BkImgDoc *doc = NULL;
    check(bk_img_doc_new(320, 130, BK_IMG_DEPTH_U8, &doc), "document");
    BkImgTextFont brand = {font, font_len, 0};
    add_text(doc, "title",
             "{\"text\": \"Text layers\", \"style\": \"font-family: Brand; font-size: 30px; color: #7a2e12\", "
             "\"spans\": [{\"start\": 5, \"end\": 11, \"style\": \"font-weight: bold\"}], \"align\": \"centre\", "
             "\"placement\": [1, 0, 160, 0, 1, 8]}",
             &brand);
    add_text(doc, "body",
             "{\"text\": \"Area text wraps at its frame's width and justifies its lines; the lines below the frame's "
             "height are not drawn, and the layout says how many show.\", \"style\": \"font-family: Brand; "
             "font-size: 15px; color: #202020; line-height: 1.3\", \"spans\": [{\"start\": 41, \"end\": 50, "
             "\"style\": \"font-style: italic\"}], \"frame\": {\"area\": {\"width\": 280, \"height\": 60}}, "
             "\"align\": \"justify\", \"placement\": [1, 0, 20, 0, 1, 56]}",
             &brand);
    make_dir(at("layers"));
    const char *path = at("layers/text.bkimage");
    check(bk_img_doc_save(doc, path, strlen(path), NULL, 0, NULL), "save");
    BkImgLoaded back;
    check(bk_img_doc_open(path, strlen(path), NULL, 0, NULL, &back), "open");
    BkImgRaster *flat = NULL, *again = NULL;
    check(bk_img_doc_flatten(doc, NULL, &flat), "flatten");
    check(bk_img_doc_flatten(back.doc, NULL, &again), "flatten");
    if (bk_img_raster_equal(flat, again) != 1) fail("the document read back draws differently");
    const char *png = at("layers/flat.png");
    check(bk_img_save(png, strlen(png), flat, NULL, NULL, 0, NULL), "flat.png");
    Buf t = {0};
    size_t count = 0;
    check(bk_img_doc_layer_count(back.doc, 0, &count), "layer count");
    for (size_t i = 0; i < count; i++) {
        uint64_t id = 0;
        char name[64];
        size_t len = 0;
        check(bk_img_doc_layer_at(back.doc, 0, i, &id), "layer");
        check(bk_img_doc_layer_name(back.doc, id, (uint8_t *)name, sizeof name, &len), "name");
        BkLayout *l = NULL;
        BkImgTextLayoutInfo info;
        check(bk_img_doc_text_layout_handle(back.doc, id, &l, &info), "text layout");
        put(&t, "%.*s: %zu lines, %zu shown, offset %s %s\n", (int)len, name, line_count(l), info.shown,
            milli(info.offset_x), milli(info.offset_y));
        bk_layout_free(l);
    }
    write_text("layers/layers.txt", &t);
    put(&summary, "layers: %zu text layers saved, read back and flattened\n", count);
    bk_img_raster_free(flat);
    bk_img_raster_free(again);
    bk_img_doc_free(back.doc);
    bk_img_doc_free(doc);
}

static uint8_t *read_file(const char *path, size_t *len) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    uint8_t *data = NULL;
    size_t cap = 0;
    *len = 0;
    for (;;) {
        if (*len == cap) {
            cap = cap ? cap * 2 : 1 << 16;
            data = realloc(data, cap);
            if (!data) fail("out of memory");
        }
        size_t got = fread(data + *len, 1, cap - *len, f);
        if (got == 0) break;
        *len += got;
    }
    fclose(f);
    return data;
}

static int usage(void) {
    fprintf(stderr, "usage: text_lab OUT_FOLDER [--font FONT_FILE]\n");
    return 2;
}

int main(int argc, char **argv) {
    const char *font_path = NULL;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--font") == 0 && i + 1 < argc) {
            font_path = argv[++i];
        } else if (!out_dir && argv[i][0] != '-') {
            out_dir = argv[i];
        } else {
            return usage();
        }
    }
    if (!out_dir) return usage();
    uint8_t *font = NULL;
    size_t font_len = 0;
    if (font_path && !(font = read_file(font_path, &font_len))) {
        fprintf(stderr, "text_lab: cannot read %s\n", font_path);
        return 1;
    }
    make_dir(out_dir);
    make_dir(at("wrap"));
    make_dir(at("hit"));
    make_dir(at("glyphs"));
    make_dir(at("ui"));
    BkFontSet *set = fonts(font, font_len);
    styles(set);
    wrap(set);
    hit(set);
    glyphs(set);
    unicode_rules();
    ui_labels();
    if (font) {
        layers(font, font_len);
    } else {
        size_t len = 0;
        const uint8_t *builtin = bk_font_builtin_data(&len);
        layers(builtin, len);
    }
    bk_font_set_free(set);
    free(font);
    printf("%.*s", (int)summary.len, summary.p);
    write_text("summary.txt", &summary);
    printf("text_lab: done, files in %s\n", out_dir);
    return 0;
}
