/* site_lab: a small website built from its sources, and looked at the way a browser would, with no window.
 *
 *     cc -DBK_HTML -Iinclude demos/web/site_lab.c -Ltarget/release -lbrightkiln -lm -o site_lab
 *     LD_LIBRARY_PATH=target/release ./site_lab OUT_FOLDER    (DYLD_LIBRARY_PATH on macOS)
 *
 * The site of a café is in cafe/ beside it: two pages in Markdown, a menu and a guest book as JSON, templates and a style sheet.
 * site_lab paints a picture, an icon and two small signs, cleans what guests wrote, puts each page into its template and writes the whole
 * site to OUT_FOLDER/site, ready for any web server, after every link in it was followed.
 *
 * Then it reads the pages back as a browser does and works out what they look like on a screen, a phone in the dark and on paper
 * (look.txt): sizes, colours, and which text is too pale to read, with the line of the style sheet that made it so. text.txt has the words
 * of each page as they are shown, with their links. summary.txt says what was done. site_lab.rs (Rust) and site_lab.py (Python) do the
 * same work and write the same files, byte for byte (python/tests/test_site_lab.py checks it). POSIX only (mkdir). */
#include <errno.h>
#include <math.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

#define ADDRESS "https://kiln.example/cafe/"
#define NAME "The Kiln Caf\303\251"
#define S(t) (t), strlen(t)

static const char *PAGES[] = {"", "menu/", "guests/", "visit/"};

static const char *out_dir;

static void fail(const char *what) {
    fprintf(stderr, "site_lab: %s\n", what);
    exit(1);
}

/* Stops with the library's message when a call fails; gives back what it answered. */
static int32_t check(int32_t code) {
    if (code >= 0) return code;
    char m[512];
    size_t n = bk_last_error_message((uint8_t *)m, sizeof m - 1);
    m[n < sizeof m - 1 ? n : sizeof m - 1] = 0;
    fail(m);
    return code;
}

/* A growing text: always with a 0 at its end, which `len` leaves out. */
typedef struct {
    char *p;
    size_t len, cap;
} Buf;

static void room(Buf *b, size_t more) {
    if (b->p && b->len + more < b->cap) return;
    b->cap = (b->len + more + 1) * 2;
    b->p = realloc(b->p, b->cap);
    if (!b->p) fail("out of memory");
    b->p[b->len] = 0;
}

static void put(Buf *b, const char *fmt, ...) __attribute__((format(printf, 2, 3)));
static void put(Buf *b, const char *fmt, ...) {
    va_list a;
    va_start(a, fmt);
    int n = vsnprintf(NULL, 0, fmt, a);
    va_end(a);
    if (n < 0) fail("formatting");
    room(b, (size_t)n);
    va_start(a, fmt);
    vsnprintf(b->p + b->len, b->cap - b->len, fmt, a);
    va_end(a);
    b->len += (size_t)n;
}

static void done(Buf *b) {
    free(b->p);
    *b = (Buf){0};
}

/* A new text from a call that writes into (buf, cap) and gives the whole length: asked again with more room if it was short.
 * Free it. */
#define TAKE(b, call)                                          \
    do {                                                       \
        size_t len = 0;                                        \
        room(&(b), 200);                                       \
        for (;;) {                                             \
            uint8_t *buf = (uint8_t *)(b).p;                   \
            size_t cap = (b).cap - 1;                          \
            check(call);                                       \
            if (len <= cap) break;                             \
            room(&(b), len);                                   \
        }                                                      \
        (b).len = len;                                         \
        (b).p[len] = 0;                                        \
    } while (0)

static Buf summary;

static const char *at(const char *name) {
    static char path[4096];
    snprintf(path, sizeof path, "%s/%s", out_dir, name);
    return path;
}

static void write_file(const char *name, Buf *b) {
    FILE *f = fopen(at(name), "wb");
    if (!f || fwrite(b->p ? b->p : "", 1, b->len, f) != b->len || fclose(f) != 0) fail(at(name));
    done(b);
}

static Buf read_file(const char *path) {
    Buf b = {0};
    FILE *f = fopen(path, "rb");
    if (!f) fail(path);
    for (;;) {
        room(&b, 65536);
        size_t n = fread(b.p + b.len, 1, 65536, f);
        b.len += n;
        if (n == 0) break;
    }
    if (ferror(f)) fail(path);
    fclose(f);
    return b;
}

/* The folder with the site's sources, which is beside this file. */
static const char *cafe(const char *name) {
    static char path[4096];
    const char *slash = strrchr(__FILE__, '/');
    snprintf(path, sizeof path, "%.*scafe%s%s", slash ? (int)(slash + 1 - __FILE__) : 0, __FILE__, *name ? "/" : "", name);
    return path;
}

/* --- documents: small helpers over the calls */

static uint32_t member(const BkDataDoc *doc, uint32_t object, const char *key) {
    uint32_t node = 0;
    if (!check(bk_data_object_find(doc, object, S(key), &node))) fail(key);
    return node;
}

static long long int_of(const BkDataDoc *doc, uint32_t object, const char *key) {
    BkDataValue v;
    check(bk_data_node_get(doc, member(doc, object, key), &v));
    return (long long)v.i;
}

static uint32_t root_of(const BkDataDoc *doc) {
    uint32_t root = 0;
    check(bk_data_root(doc, &root));
    return root;
}

static size_t size_of(const BkDataDoc *doc, uint32_t node) {
    size_t n = 0;
    check(bk_data_node_len(doc, node, &n));
    return n;
}

static uint32_t child(const BkDataDoc *doc, uint32_t node, size_t i) {
    uint32_t c = 0;
    check(bk_data_node_child(doc, node, i, &c));
    return c;
}

static Buf text_of(const BkDataDoc *doc, uint32_t node) {
    Buf b = {0};
    TAKE(b, bk_data_node_text(doc, node, buf, cap, &len));
    return b;
}

static BkDataDoc *json(const char *name) {
    BkDataDoc *doc = NULL;
    Buf t = read_file(cafe(name));
    check(bk_data_parse(BK_DATA_JSON, (const uint8_t *)t.p, t.len, NULL, &doc));
    done(&t);
    return doc;
}

/* --- pictures */

/* A blue pot on a table, painted pixel by pixel. */
static BkImgRaster *pot(int w, int h) {
    int cx = w / 2, cy = h * 9 / 16, r = h * 5 / 16;
    uint8_t *pixels = malloc((size_t)w * (size_t)h * 3), *p = pixels;
    if (!pixels) fail("out of memory");
    for (int y = 0; y < h; y++) {
        int shade = y * 40 / h, table = y > h * 13 / 16, band = y * 16 / h % 3 == 0;
        int neck = y >= cy - r * 5 / 4 ? r / 2 : y >= cy - r * 11 / 8 ? r * 2 / 3 : 0; /* half as wide as the pot; the rim */
        for (int x = 0; x < w; x++) {
            int dx = x - cx, dy = y - cy, red = 245 - shade, green = 232 - shade, blue = 214 - shade;
            if (dx * dx + dy * dy < r * r || (y < cy && abs(dx) < neck)) {
                int light = (dx + r) * 70 / (2 * r);
                red = (band ? 120 : 40) + light, green = (band ? 150 : 80) + light, blue = (band ? 180 : 130) + light;
            } else if (table) {
                red = 176, green = 132, blue = 96;
            }
            *p++ = (uint8_t)red, *p++ = (uint8_t)green, *p++ = (uint8_t)blue;
        }
    }
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *raster = NULL;
    check(bk_img_raster_from_bytes((uint32_t)w, (uint32_t)h, &rgb, pixels, (size_t)(p - pixels), 0, &raster));
    free(pixels);
    return raster;
}

/* A sign of 16 by 16 pixels: a diamond, or a flame. */
static BkImgRaster *sign(uint8_t red, uint8_t green, uint8_t blue, int flame) {
    uint8_t pixels[16 * 16 * 4] = {0}, *p = pixels;
    for (int y = 0; y < 16; y++) {
        for (int x = 0; x < 16; x++, p += 4) {
            int side = abs(2 * x - 15);
            if (flame ? side <= y : side + abs(2 * y - 15) < 16) p[0] = red, p[1] = green, p[2] = blue, p[3] = 255;
        }
    }
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *raster = NULL;
    check(bk_img_raster_from_bytes(16, 16, &rgba, pixels, sizeof pixels, 0, &raster));
    return raster;
}

/* Adds the pictures to the site, and gives the element that shows the pot. */
static BkDataDoc *pictures(BkSite *site) {
    BkImgRaster *photo = pot(640, 400), *icon = pot(512, 512), *new_sign = sign(47, 125, 80, 0), *hot = sign(196, 62, 28, 1);
    BkWebFiles *files = NULL;
    BkDataDoc *shown = NULL;

    BkWebPicture options;
    uint32_t widths[] = {320, 640};
    check(bk_web_picture_default(&options));
    options.widths = widths, options.width_count = 2;
    options.sizes = "(max-width: 44rem) 100vw, 44rem", options.sizes_len = strlen(options.sizes);
    check(bk_web_picture_make(photo, S("images/pot"), S("A blue pot on a table"), &options, &files));
    check(bk_web_files_element(files, S("site:"), &shown));
    check(bk_site_add_files(site, files));
    check(bk_web_files_free(files));

    BkWebSprite signs[] = {{S("new"), new_sign}, {S("hot"), hot}};
    check(bk_web_sprites_make(S("images/tags"), signs, 2, 1, 0, &files));
    check(bk_site_add_files(site, files));
    check(bk_web_files_free(files));

    BkWebIcons icons;
    check(bk_web_icons_default(&icons));
    icons.short_name = "Kiln", icons.short_name_len = 4;
    icons.theme = 163 << 16 | 68 << 8 | 31;
    check(bk_web_icons_make(icon, S(NAME), &icons, &files));
    check(bk_site_add_files(site, files));
    check(bk_web_files_free(files));

    check(bk_img_raster_free(photo));
    check(bk_img_raster_free(icon));
    check(bk_img_raster_free(new_sign));
    check(bk_img_raster_free(hot));
    return shown;
}

/* --- the site */

/* Adds a page whose title is its heading, and frees what is in it. */
static void add_page(BkSite *site, const char *address, BkDataDoc *content, const char *menu_title, const char *source) {
    BkSitePage page;
    check(bk_site_page_default(&page));
    page.source = source, page.source_len = strlen(source);
    if (menu_title) page.menu_title = menu_title, page.menu_title_len = strlen(menu_title);
    check(bk_site_add_page(site, S(address), NULL, 0, content, &page));
    check(bk_data_doc_free(content));
}

static BkDataDoc *markdown_page(const BkMarkdown *markdown, const char *name) {
    BkDataDoc *doc = NULL;
    Buf t = read_file(cafe(name));
    check(bk_markdown_to_document(markdown, t.p, t.len, &doc));
    done(&t);
    return doc;
}

/* What is in data, filled into a template. */
static BkDataDoc *render(const BkTemplates *templates, const char *name, BkDataDoc *data) {
    BkDataDoc *page = NULL;
    check(bk_templates_render(templates, S(name), data, &page));
    check(bk_data_doc_free(data));
    return page;
}

/* Makes the site and writes it. */
static void build(void) {
    BkSite *site = NULL;
    BkTemplates *templates = NULL;
    check(bk_site_new(S(ADDRESS), S(NAME), &site));
    check(bk_templates_new(&templates));
    check(bk_templates_load(templates, S(cafe("")))); /* page.html, menu.html, guests.html */
    check(bk_templates_check(templates));
    check(bk_site_set_templates(site, templates, S("page")));
    BkDataDoc *shown = pictures(site);
    Buf css = read_file(cafe("cafe.css"));
    check(bk_site_add_file(site, S("cafe.css"), (const uint8_t *)css.p, css.len));
    check(bk_site_stylesheet(site, S("cafe.css")));
    check(bk_site_stylesheet(site, S("images/tags.css")));
    done(&css);

    BkMarkdown *markdown = NULL;
    check(bk_markdown_new(BK_MARKDOWN_DEFAULT | BK_MARKDOWN_HEADING_IDS, &markdown));
    BkDataDoc *home = markdown_page(markdown, "home.md");
    Buf html = {0};
    TAKE(html, bk_html_write(shown, root_of(shown), NULL, NULL, buf, cap, &len));
    check(bk_html_add_trusted(home, root_of(home), html.p, html.len, NULL));
    check(bk_data_doc_free(shown));
    done(&html);
    add_page(site, "", home, "Home", "home.md");
    add_page(site, "menu/", render(templates, "menu", json("menu.json")), NULL, "menu.json");

    /* What guests write is Markdown too, but it is theirs: only what is on the sanitizer's list stays. */
    BkMarkdown *strangers = NULL;
    BkSanitizer *sanitizer = NULL;
    check(bk_markdown_new(BK_MARKDOWN_DEFAULT, &strangers));
    check(bk_sanitizer_new(0, &sanitizer));
    check(bk_markdown_set_sanitizer(strangers, sanitizer));
    BkDataDoc *guests = json("comments.json");
    uint32_t entries = member(guests, root_of(guests), "entries");
    for (size_t i = 0, n = size_of(guests, entries); i < n; i++) {
        uint32_t entry = child(guests, entries, i);
        Buf words = text_of(guests, member(guests, entry, "text"));
        TAKE(html, bk_markdown_to_html(strangers, words.p, words.len, buf, cap, &len));
        BkDataValue value = {.kind = BK_DATA_K_STRING, .text = html.p, .text_len = html.len};
        check(bk_data_add(guests, entry, S("html"), &value, NULL));
        done(&words);
        done(&html);
    }
    add_page(site, "guests/", render(templates, "guests", guests), NULL, "comments.json");
    add_page(site, "visit/", markdown_page(markdown, "visit.md"), NULL, "visit.md");

    BkDataDoc *built = NULL;
    check(bk_site_build(site, S(at("site")), &built)); /* an error, and nothing written, if a link leads nowhere */
    uint32_t root = root_of(built);
    put(&summary, "site: %lld pages, %lld files, %lld links followed, %zu to other sites\n", int_of(built, root, "pages"),
        int_of(built, root, "files"), int_of(built, root, "links"), size_of(built, member(built, root, "outside")));
    check(bk_data_doc_free(built));
    check(bk_site_build(site, S(at("site")), &built));
    put(&summary, "built again: %lld files written\n", int_of(built, root_of(built), "written"));
    check(bk_data_doc_free(built));

    check(bk_sanitizer_free(sanitizer));
    check(bk_markdown_free(strangers));
    check(bk_markdown_free(markdown));
    check(bk_templates_free(templates));
    check(bk_site_free(site));
}

/* --- what it looks like */

/* A property as CSS. The text is this function's: it stays until 8 more were asked for. */
static const char *get(const BkCssStyles *styles, uint32_t node, const char *name) {
    static char texts[8][200];
    static int next;
    char *text = texts[next++ % 8];
    size_t len = 0;
    check(bk_css_styles_get(styles, node, S(name), (uint8_t *)text, sizeof texts[0] - 1, &len));
    text[len < sizeof texts[0] ? len : sizeof texts[0] - 1] = 0;
    return text;
}

/* How much light a colour gives. */
static double light(const float *color) {
    double part[3];
    for (int i = 0; i < 3; i++) {
        double c = color[i];
        part[i] = c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
    }
    return 0.2126 * part[0] + 0.7152 * part[1] + 0.0722 * part[2];
}

/* How well an element's text stands out from what is behind it, 1 to 21, as the accessibility guidelines count it. Below 4.5 is too
 * little. 0 for what is not shown. */
static double contrast(const BkDataDoc *page, const BkCssStyles *styles, uint32_t node) {
    float color[4];
    if (check(bk_css_styles_color(styles, node, S("color"), color)) != 1) return 0;
    double words = light(color), behind = -1;
    while (node != 0 && check(bk_css_styles_has(styles, node))) {
        if (strcmp(get(styles, node, "display"), "none") == 0) return 0;
        check(bk_css_styles_color(styles, node, S("background-color"), color));
        if (behind < 0 && color[3] > 0) behind = light(color); /* (this site has no half-clear ones) */
        check(bk_data_node_parent(page, node, &node));
    }
    if (behind < 0) behind = 1; /* a window is white */
    return ((words > behind ? words : behind) + 0.05) / ((words < behind ? words : behind) + 0.05);
}

/* The style sheet at an address of the site, from its folder: `user` is a Buf that holds it. */
static int32_t sheet(void *user, const char *address, size_t address_len, const uint8_t **out_css, size_t *out_len) {
    Buf *held = user;
    size_t before = strlen(ADDRESS);
    char path[4096];
    if (address_len < before || memcmp(address, ADDRESS, before) != 0) return 0;
    snprintf(path, sizeof path, "%s/site/%.*s", out_dir, (int)(address_len - before), address + before);
    done(held);
    *held = read_file(path);
    *out_css = (const uint8_t *)held->p, *out_len = held->len;
    return 1;
}

/* One page on one screen. Gives how many texts are too pale. */
static int look_at(const BkDataDoc *page, const char *address, const char *name, const BkCssMedia *media, Buf *t, Buf *words) {
    static const char *SELECTORS[] = {"body", "nav", "h1", "h2", "td + td", "article", "footer p"};
    char whole[200];
    Buf held = {0};
    BkCssFiles files = {&held, sheet};
    BkCssCascade *cascade = NULL;
    BkCssStyles *styles = NULL;
    int pale = 0;
    snprintf(whole, sizeof whole, ADDRESS "%s", address);
    check(bk_css_cascade_new(media, 1, &cascade));
    check(bk_css_cascade_add_page(cascade, page, S(whole), &files));
    check(bk_css_cascade_styles(cascade, page, &styles));
    check(bk_css_cascade_free(cascade));
    done(&held);

    put(t, "/%s on %s\n", address, name);
    for (size_t i = 0; i < sizeof SELECTORS / sizeof *SELECTORS; i++) {
        uint32_t node = 0;
        double size = 0;
        if (check(bk_data_query(page, 0, S(SELECTORS[i]), &node)) != 1) continue;
        check(bk_css_styles_px(styles, node, S("font-size"), NULL, &size));
        put(t, "  %s: %s, %.2fpx/%s, %s, ", SELECTORS[i], get(styles, node, "display"), size, get(styles, node, "line-height"),
            get(styles, node, "color"));
        put(t, "%s, %s\n", get(styles, node, "text-align"), get(styles, node, "background-color"));
    }

    uint32_t nodes[200];
    size_t count = 0;
    check(bk_data_query_all(page, 0, S("h1, h2, p, li, a, td, th"), nodes, 200, &count));
    if (count > 200) fail("a page too long for this demo");
    for (size_t i = 0; i < count; i++) {
        double ratio = contrast(page, styles, nodes[i]);
        if (ratio == 0 || ratio >= 4.5) continue;
        pale++;
        BkDataDoc *all = NULL;
        Buf tag = {0};
        TAKE(tag, bk_data_node_name(page, nodes[i], buf, cap, &len));
        check(bk_css_styles_declarations(styles, nodes[i], S("color"), &all));
        uint32_t why = child(all, root_of(all), 0);
        Buf rule = text_of(all, member(all, why, "selector"));
        put(t, "  too pale: %s, %.2f, from %s on line %lld\n", tag.p, ratio, rule.p, int_of(all, why, "line"));
        done(&tag);
        done(&rule);
        check(bk_data_doc_free(all));
    }

    if (!media->print && media->width <= 600) {
        uint32_t part = 0;
        BkRichText *rich = NULL;
        BkDataDoc *links = NULL;
        Buf text = {0};
        if (check(bk_data_query(page, 0, S("main"), &part)) != 1) fail("a page with no main part");
        check(bk_css_styles_rich_text(styles, page, part, &rich, &links));
        TAKE(text, bk_rich_text_text(rich, buf, cap, &len));
        put(words, "/%s\n%s\n", address, text.p);
        for (size_t i = 0, n = size_of(links, root_of(links)); i < n; i++) {
            Buf href = text_of(links, member(links, child(links, root_of(links), i), "href"));
            put(words, "  %zu: %s\n", i + 1, href.p);
            done(&href);
        }
        done(&text);
        check(bk_rich_text_free(rich));
        check(bk_data_doc_free(links));
    }
    check(bk_css_styles_free(styles));
    return pale;
}

/* What the pages look like, worked out from the files as they were written. */
static void look(void) {
    const char *names[] = {"a screen", "a phone in the dark", "paper"};
    BkDataAttr dark[] = {{S("hover"), S("none")}, {S("pointer"), S("coarse")}, {S("prefers-color-scheme"), S("dark")}};
    BkCssMedia media[3];
    for (int i = 0; i < 3; i++) check(bk_css_media_default(&media[i]));
    media[1].width = 390, media[1].height = 844, media[1].scale = 3;
    media[1].features = dark, media[1].feature_count = 3;
    media[2].width = 794, media[2].height = 1123, media[2].print = 1;

    Buf t = {0}, words = {0};
    int pale = 0;
    size_t count = sizeof PAGES / sizeof *PAGES;
    for (size_t i = 0; i < count; i++) {
        char name[100];
        BkDataDoc *page = NULL;
        snprintf(name, sizeof name, "site/%sindex.html", PAGES[i]);
        check(bk_html_load(S(at(name)), NULL, NULL, NULL, &page, NULL));
        for (int m = 0; m < 3; m++) pale += look_at(page, PAGES[i], names[m], &media[m], &t, &words);
        check(bk_data_doc_free(page));
    }
    write_file("look.txt", &t);
    write_file("text.txt", &words);
    put(&summary, "look: %zu pages on 3 screens, %d texts too pale\n", count, pale);
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "usage: site_lab OUT_FOLDER\n");
        return 2;
    }
    out_dir = argv[1];
    if (mkdir(out_dir, 0777) != 0 && errno != EEXIST) fail(out_dir);
    build();
    look();
    fputs(summary.p, stdout);
    printf("site_lab: done, files in %s\n", out_dir);
    write_file("summary.txt", &summary);
    size_t left = bk_data_doc_live_handles() + bk_site_live_handles() + bk_templates_live_handles() + bk_markdown_live_handles();
    left += bk_sanitizer_live_handles() + bk_web_files_live_handles() + bk_css_cascade_live_handles() + bk_css_styles_live_handles();
    return left + bk_rich_text_live_handles() == 0 ? 0 : 1;
}
