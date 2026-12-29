/* page_lab: a web page read, searched, checked, changed and written, with no window.
 *
 *     cc -DBK_HTML -Iinclude demos/web/page_lab.c -Ltarget/release -lbrightkiln -o page_lab
 *     LD_LIBRARY_PATH=target/release ./page_lab OUT_FOLDER [PAGE BASE_URL]    (DYLD_LIBRARY_PATH on macOS)
 *
 * It reads page.html beside it, a small page as people write them: in an old encoding, with tags left open, a script and
 * addresses that are wrong. It lists what is wrong with it and its headings (read.txt), its links as whole addresses (links.txt),
 * its style rules with what each matches (styles.txt) and its tags, read as a stream (tags.txt). Then it cleans the page: no
 * scripts, a list of contents, whole links, UTF-8; and writes it as HTML, XML and brightkiln's binary form
 * (clean.html, clean.xml, clean.bin). Last come the page's text in other encodings (encodings.txt) and addresses as browsers read
 * them (addresses.txt). Everything goes into OUT_FOLDER (made if missing), with summary.txt. Give another page and its address to
 * try it on that. page_lab.rs (Rust) and page_lab.py (Python) do the same work and write the same files, byte for byte
 * (python/tests/test_page_lab.py checks it). POSIX only (mkdir). */
#include <errno.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

#define BASE "https://kiln.example/index.html"
#define S(t) (t), strlen(t)

static const char *out_dir;

static void fail(const char *what) {
    fprintf(stderr, "page_lab: %s\n", what);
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

/* The text with every run of spaces and line ends as one space, in place. */
static char *words(Buf *b) {
    size_t to = 0;
    for (size_t i = 0; i < b->len; i++) {
        char c = b->p[i];
        int space = c == ' ' || c == '\n' || c == '\t' || c == '\r';
        if (!space) b->p[to++] = c;
        else if (to > 0 && b->p[to - 1] != ' ') b->p[to++] = ' ';
    }
    if (to > 0 && b->p[to - 1] == ' ') to--;
    b->p[to] = 0;
    b->len = to;
    return b->p;
}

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

/* --- the tree: small helpers over the calls */

static Buf text_of(const BkDataDoc *doc, uint32_t node) {
    Buf b = {0};
    TAKE(b, bk_data_node_text_content(doc, node, buf, cap, &len));
    return b;
}

static Buf name_of(const BkDataDoc *doc, uint32_t node) {
    Buf b = {0};
    TAKE(b, bk_data_node_name(doc, node, buf, cap, &len));
    return b;
}

/* An attribute's value; returns whether it is there. */
static int attr(const BkDataDoc *doc, uint32_t node, const char *name, Buf *value) {
    size_t n = 0;
    value->len = 0;
    if (!check(bk_data_element_attr(doc, node, S(name), NULL, 0, &n))) return 0;
    TAKE(*value, bk_data_element_attr(doc, node, S(name), buf, cap, &len));
    return 1;
}

static uint32_t line_of(const BkDataDoc *doc, uint32_t node) {
    BkDataPos pos;
    check(bk_data_node_pos(doc, node, &pos));
    return pos.line;
}

/* Every element that a selector matches: an array to free, and their number. */
static uint32_t *all(const BkDataDoc *doc, const char *selector, size_t *count) {
    check(bk_data_query_all(doc, 0, S(selector), NULL, 0, count));
    uint32_t *ids = malloc((*count + 1) * sizeof *ids);
    if (!ids) fail("out of memory");
    check(bk_data_query_all(doc, 0, S(selector), ids, *count, count));
    return ids;
}

static uint32_t first(const BkDataDoc *doc, const char *selector) {
    uint32_t found = 0;
    check(bk_data_query(doc, 0, S(selector), &found));
    return found;
}

/* A member of an object, as reports and CSS are made of. */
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

static Buf str_of(const BkDataDoc *doc, uint32_t object, const char *key) {
    return text_of(doc, member(doc, object, key));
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

/* --- URLs */

static Buf url_text(const BkUrl *url) {
    Buf b = {0};
    TAKE(b, bk_url_get(url, BK_URL_HREF, buf, cap, &len));
    return b;
}

static int same_origin(const BkUrl *a, const BkUrl *b) {
    Buf x = {0}, y = {0};
    TAKE(x, bk_url_get(a, BK_URL_ORIGIN, buf, cap, &len));
    TAKE(y, bk_url_get(b, BK_URL_ORIGIN, buf, cap, &len));
    int same = strcmp(x.p, y.p) == 0;
    done(&x);
    done(&y);
    return same;
}

/* --- the sections */

/* Pages that do not say their encoding are in the one most old pages are in. */
static BkHtmlOptions options(void) {
    BkHtmlOptions o;
    check(bk_html_options_default(&o));
    o.fallback = BK_ENCODING_WINDOWS_1252;
    o.max_errors = 100;
    return o;
}

/* The page as a browser reads it, what is wrong with it, and its headings. */
static BkDataDoc *read_page(const Buf *page) {
    BkHtmlOptions opts = options();
    BkDataDoc *doc = NULL, *report = NULL;
    check(bk_html_parse((const uint8_t *)page->p, page->len, NULL, &opts, NULL, &doc, &report));
    Buf t = {0}, title = {0};
    uint32_t node = first(doc, "title"), quirks = 0, root = 0;
    if (node) title = text_of(doc, node);
    check(bk_data_root(report, &root));
    Buf encoding = str_of(report, root, "encoding");
    put(&t, "title: %s\nencoding: %s, %lld bad byte sequences\n", node ? words(&title) : "none", encoding.p,
        int_of(report, root, "decode_errors"));
    check(bk_html_quirks(doc, &quirks));
    put(&t, "quirks: %s\n", quirks == BK_HTML_QUIRKS_NO ? "no" : quirks == BK_HTML_QUIRKS_LIMITED ? "limited" : "full");
    uint32_t errors = member(report, root, "errors");
    size_t error_count = size_of(report, errors), count = 0;
    for (size_t i = 0; i < error_count; i++) {
        uint32_t e = child(report, errors, i);
        Buf code = str_of(report, e, "code");
        put(&t, "line %lld, column %lld: %s\n", int_of(report, e, "line"), int_of(report, e, "column"), code.p);
        done(&code);
    }
    uint32_t *headings = all(doc, "h1, h2, h3", &count);
    for (size_t i = 0; i < count; i++) {
        Buf name = name_of(doc, headings[i]), text = text_of(doc, headings[i]);
        put(&t, "%s on line %u: %s\n", name.p, line_of(doc, headings[i]), words(&text));
        done(&name);
        done(&text);
    }
    write_file("read.txt", &t);
    put(&summary, "read: %s, %zu errors, %zu headings\n", encoding.p, error_count, count);
    free(headings);
    done(&title);
    done(&encoding);
    check(bk_data_doc_free(report));
    return doc;
}

/* Every link as a whole address, for people and for programs. Gives what relative links go by. */
static BkUrl *links(const BkDataDoc *doc, const char *address) {
    BkUrl *page = NULL, *base = NULL;
    Buf t = {0}, href = {0};
    check(bk_url_parse(S(address), NULL, 0, &page));
    uint32_t node = first(doc, "base[href]");
    if (node && attr(doc, node, "href", &href)) check(bk_url_parse(href.p, href.len, page, 0, &base));
    else check(bk_url_clone(page, &base));
    Buf text = url_text(base);
    put(&t, "base: %s\n", text.p);
    done(&text);
    size_t count = 0, bad = 0;
    uint32_t *found = all(doc, "a[href]", &count);
    for (size_t i = 0; i < count; i++) {
        text = text_of(doc, found[i]);
        put(&t, "line %u: %s\n", line_of(doc, found[i]), words(&text));
        done(&text);
        attr(doc, found[i], "href", &href);
        BkUrl *url = NULL;
        if (bk_url_parse(href.p, href.len, base, 0, &url) < 0) {
            Buf code = {0};
            TAKE(code, bk_url_error_code(buf, cap, &len));
            put(&t, "  bad: %s\n", code.p);
            done(&code);
            bad++;
            continue;
        }
        BkUrlInfo info;
        check(bk_url_info(url, &info));
        const char *kind = same_origin(url, page) ? "here" : info.is_special ? "elsewhere" : "no page";
        Buf whole = url_text(url), shown = {0}, query = {0};
        TAKE(shown, bk_url_display(url, buf, cap, &len));
        put(&t, "  %s: %s\n", kind, whole.p);
        if (strcmp(whole.p, shown.p) != 0) put(&t, "  shown as: %s\n", shown.p);
        TAKE(query, bk_url_get(url, BK_URL_SEARCH, buf, cap, &len));
        if (query.len > 0) { /* (without its question mark) */
            BkDataDoc *params = NULL;
            uint32_t root = 0;
            check(bk_url_params_parse(query.p + 1, query.len - 1, &params));
            check(bk_data_root(params, &root));
            for (size_t p = 0, n = size_of(params, root); p < n; p++) {
                uint32_t pair = child(params, root, p);
                Buf name = text_of(params, child(params, pair, 0)), value = text_of(params, child(params, pair, 1));
                put(&t, "  asks %s = %s\n", name.p, value.p);
                done(&name);
                done(&value);
            }
            check(bk_data_doc_free(params));
        }
        done(&whole);
        done(&shown);
        done(&query);
        check(bk_url_free(url));
    }
    write_file("links.txt", &t);
    put(&summary, "links: %zu, %zu bad\n", count, bad);
    free(found);
    done(&href);
    check(bk_url_free(page));
    return base;
}

/* A selector's line: itself, how much it counts for, and how many elements it finds. */
static void selector_line(Buf *t, const BkDataDoc *doc, const char *pad, const Buf *text) {
    BkCssSelector *selector = NULL;
    if (bk_css_selector_new(text->p, text->len, NULL, 0, 0, 0, &selector) < 0) {
        /* Not CSS, or newer than what this version knows: browsers leave such rules out. */
        put(t, "%s%s (no selector)\n", pad, text->p);
        return;
    }
    Buf written = {0};
    TAKE(written, bk_css_selector_text(selector, buf, cap, &len));
    size_t n = 0, count = 0;
    check(bk_css_selector_specificities(selector, NULL, 0, &n));
    BkCssSpecificity *each = calloc(n + 1, sizeof *each), top = {0};
    if (!each) fail("out of memory");
    check(bk_css_selector_specificities(selector, each, n, &n));
    for (size_t i = 0; i < n; i++) {
        BkCssSpecificity s = each[i];
        if (s.ids != top.ids ? s.ids > top.ids : s.classes != top.classes ? s.classes > top.classes : s.types > top.types)
            top = s;
    }
    check(bk_css_selector_query_all(selector, doc, 0, NULL, 0, &count));
    put(t, "%s%s (%u,%u,%u): %zu elements\n", pad, written.p, top.ids, top.classes, top.types, count);
    free(each);
    done(&written);
    check(bk_css_selector_free(selector));
}

typedef struct {
    uint32_t rule;
    int depth;
} Work;

/* Puts the rules in an array on the list of what is still to do, so that the first comes off first. */
static void push_rules(Work **work, size_t *len, size_t *cap, const BkDataDoc *sheet, uint32_t items, int depth) {
    for (size_t i = size_of(sheet, items); i-- > 0;) {
        uint32_t item = child(sheet, items, i);
        Buf type = str_of(sheet, item, "type");
        if (strcmp(type.p, "rule") == 0) {
            if (*len == *cap) {
                *cap = *cap * 2 + 16;
                *work = realloc(*work, *cap * sizeof **work);
                if (!*work) fail("out of memory");
            }
            (*work)[(*len)++] = (Work){item, depth};
        }
        done(&type);
    }
}

/* The rules in the page's style sheets, with what each selector matches. */
static void styles(const BkDataDoc *doc) {
    Buf t = {0};
    size_t count = 0, rules = 0, errors = 0, len = 0, cap = 0;
    Work *work = NULL;
    uint32_t *found = all(doc, "style", &count);
    for (size_t s = 0; s < count; s++) {
        BkCssOptions opts;
        check(bk_css_options_default(&opts));
        opts.encoding = BK_ENCODING_UTF8; /* what the tree's texts are in */
        opts.max_errors = 100;
        Buf css = text_of(doc, found[s]);
        BkDataDoc *sheet = NULL;
        uint32_t root = 0;
        check(bk_css_parse((const uint8_t *)css.p, css.len, NULL, &opts, &sheet));
        check(bk_data_root(sheet, &root));
        /* Rules can hold rules (@media, nesting): a list of what is still to do, the next one last. */
        push_rules(&work, &len, &cap, sheet, member(sheet, root, "rules"), 0);
        while (len > 0) {
            Work w = work[--len];
            Buf pad = {0}, text = str_of(sheet, w.rule, "text");
            for (put(&pad, "%s", ""); pad.len < 2 * (size_t)w.depth;) put(&pad, "  ");
            words(&text);
            rules++;
            uint32_t at_name = member(sheet, w.rule, "at"), items = member(sheet, w.rule, "items"), kind = 0;
            check(bk_data_node_kind(sheet, at_name, &kind));
            if (kind != BK_DATA_K_NULL) {
                Buf name = text_of(sheet, at_name);
                put(&t, "%s@%s %s\n", pad.p, name.p, text.p);
                done(&name);
            } else if (text.p[0] == '&') {
                put(&t, "%s%s (nested)\n", pad.p, text.p);
            } else {
                selector_line(&t, doc, pad.p, &text);
            }
            check(bk_data_node_kind(sheet, items, &kind));
            if (kind == BK_DATA_K_ARRAY) {
                for (size_t i = 0, n = size_of(sheet, items); i < n; i++) {
                    uint32_t item = child(sheet, items, i);
                    Buf type = str_of(sheet, item, "type");
                    if (strcmp(type.p, "declaration") == 0) {
                        Buf name = str_of(sheet, item, "name"), value = str_of(sheet, item, "text");
                        put(&t, "%s  %s: %s\n", pad.p, name.p, value.p);
                        done(&name);
                        done(&value);
                    }
                    done(&type);
                }
                push_rules(&work, &len, &cap, sheet, items, w.depth + 1);
            }
            done(&pad);
            done(&text);
        }
        uint32_t wrong = member(sheet, root, "errors");
        for (size_t i = 0, n = size_of(sheet, wrong); i < n; i++) {
            uint32_t e = child(sheet, wrong, i);
            Buf code = str_of(sheet, e, "code");
            put(&t, "line %lld: %s\n", line_of(doc, found[s]) + int_of(sheet, e, "line") - 1, code.p);
            done(&code);
            errors++;
        }
        done(&css);
        check(bk_data_doc_free(sheet));
    }
    write_file("styles.txt", &t);
    put(&summary, "styles: %zu rules, %zu errors\n", rules, errors);
    free(found);
    free(work);
}

typedef struct {
    char *name;
    size_t count;
} Tag;

static int by_name(const void *a, const void *b) { return strcmp(((const Tag *)a)->name, ((const Tag *)b)->name); }

/* How many of each tag, from a stream: the page is never whole in memory. */
static void tags(const Buf *page) {
    BkHtmlOptions opts = options();
    BkDataReader *r = NULL;
    check(bk_data_reader_new_html(NULL, &opts, &r));
    Tag *tag = NULL;
    size_t kinds = 0, cap = 0, total = 0, texts = 0, fed = 0;
    for (;;) {
        BkDataEvent e;
        int32_t got = check(bk_data_reader_next(r, &e));
        if (got == BK_DATA_END) break;
        if (got == BK_DATA_NEED_MORE) {
            size_t n = page->len - fed < 64 ? page->len - fed : 64;
            if (n == 0) check(bk_data_reader_finish(r));
            else check(bk_data_reader_feed(r, (const uint8_t *)page->p + fed, n));
            fed += n;
        } else if (e.kind == BK_DATA_EV_STRING) {
            texts += e.text_len;
        } else if (e.kind == BK_DATA_EV_START_ELEMENT) {
            Buf name = {0};
            size_t i = 0;
            TAKE(name, bk_data_reader_name(r, buf, cap, &len));
            while (i < kinds && strcmp(tag[i].name, name.p) != 0) i++;
            if (i == cap) {
                cap = cap * 2 + 16;
                tag = realloc(tag, cap * sizeof *tag);
                if (!tag) fail("out of memory");
            }
            if (i == kinds) tag[kinds++] = (Tag){name.p, 0}; /* (which keeps the name) */
            else done(&name);
            tag[i].count++;
            total++;
        }
    }
    check(bk_data_reader_free(r));
    if (kinds) qsort(tag, kinds, sizeof *tag, by_name);
    Buf t = {0};
    for (size_t i = 0; i < kinds; i++) {
        put(&t, "%s %zu\n", tag[i].name, tag[i].count);
        free(tag[i].name);
    }
    free(tag);
    put(&t, "text: %zu bytes\n", texts);
    write_file("tags.txt", &t);
    put(&summary, "tags: %zu of %zu kinds\n", total, kinds);
}

/* A list of contents at the end of the page, a link to every <h2>. */
static void contents(BkDataDoc *doc) {
    size_t count = 0, links_found = 0;
    uint32_t body = first(doc, "body"), nav = 0, added = 0, *headings = all(doc, "h2", &count);
    if (body && count) {
        BkDataValue v = {.kind = BK_DATA_K_HTML_ELEMENT, .i = BK_HTML_NS_HTML, .name = "nav", .name_len = 3};
        check(bk_data_add(doc, body, NULL, 0, &v, &nav));
        check(bk_data_element_set_attr(doc, nav, S("class"), S("contents")));
        Buf list = {0};
        put(&list, "<ol>");
        for (size_t i = 0; i < count; i++) put(&list, "<li><a></a>");
        put(&list, "</ol>");
        check(bk_html_set_inner(doc, nav, list.p, list.len, NULL, NULL));
        done(&list);
        uint32_t *links = all(doc, "nav.contents:last-child a", &links_found);
        for (size_t i = 0; i < count && i < links_found; i++) {
            Buf id = {0}, coded = {0}, text = text_of(doc, headings[i]);
            if (!attr(doc, headings[i], "id", &id)) {
                put(&id, "part-%zu", i + 1);
                check(bk_data_element_set_attr(doc, headings[i], S("id"), id.p, id.len));
            }
            TAKE(coded, bk_url_percent_encode(id.p, id.len, buf, cap, &len));
            id.len = 0;
            put(&id, "#%s", coded.p);
            check(bk_data_element_set_attr(doc, links[i], S("href"), id.p, id.len));
            words(&text); /* it goes in as a text, which is escaped as it is written */
            BkDataValue label = {.kind = BK_DATA_K_STRING, .text = text.p, .text_len = text.len};
            check(bk_data_add(doc, links[i], NULL, 0, &label, &added));
            done(&id);
            done(&coded);
            done(&text);
        }
        free(links);
    }
    free(headings);
}

/* The page without scripts, with a list of contents and whole links, in three formats. (To show pages from people you do not
 * trust, keep a list of what is allowed instead, and leave out everything else.) */
static void clean(BkDataDoc *doc, const BkUrl *base) {
    size_t scripts = 0, handlers = 0, count = 0;
    uint32_t root = 0, *found = all(doc, "script", &scripts);
    for (size_t i = 0; i < scripts; i++) check(bk_data_remove(doc, found[i]));
    free(found);
    found = all(doc, "*", &count);
    for (size_t i = 0; i < count; i++) {
        size_t attrs = 0;
        check(bk_data_element_attr_count(doc, found[i], &attrs));
        for (size_t a = attrs; a-- > 0;) { /* from the last, as taking one away moves those after it */
            Buf name = {0};
            TAKE(name, bk_data_element_attr_name(doc, found[i], a, buf, cap, &len));
            if (strncmp(name.p, "on", 2) == 0) {
                check(bk_data_element_remove_attr(doc, found[i], name.p, name.len));
                handlers++;
            }
            done(&name);
        }
    }
    free(found);
    found = all(doc, "meta[charset]", &count); /* what it will be written in */
    for (size_t i = 0; i < count; i++) check(bk_data_element_set_attr(doc, found[i], S("charset"), S("utf-8")));
    free(found);
    found = all(doc, "a[href], img[src]", &count);
    for (size_t i = 0; i < count; i++) {
        Buf tag = name_of(doc, found[i]), value = {0};
        int is_link = strcmp(tag.p, "a") == 0;
        const char *name = is_link ? "href" : "src";
        BkUrl *url = NULL;
        BkUrlInfo info;
        attr(doc, found[i], name, &value);
        Buf whole = {0};
        if (bk_url_parse(value.p, value.len, base, 0, &url) == BK_OK) whole = url_text(url);
        if (whole.len == 0 || strncmp(whole.p, "javascript:", 11) == 0) {
            check(bk_data_element_remove_attr(doc, found[i], S(name)));
        } else {
            check(bk_data_element_set_attr(doc, found[i], S(name), whole.p, whole.len));
            check(bk_url_info(url, &info));
            if (is_link && info.is_special && !same_origin(url, base))
                check(bk_data_element_set_attr(doc, found[i], S("rel"), S("noopener")));
        }
        check(bk_url_free(url));
        done(&whole);
        done(&tag);
        done(&value);
    }
    free(found);
    found = all(doc, "base", &count); /* the links are whole now, and those to a place in the page must not go by it */
    for (size_t i = 0; i < count; i++) check(bk_data_remove(doc, found[i]));
    free(found);
    contents(doc);
    check(bk_data_root(doc, &root));
    check(bk_data_normalize_text(doc, root)); /* texts side by side become one, as they are when the page is read */
    check(bk_data_save(doc, root, BK_DATA_HTML, S(at("clean.html")), NULL));
    size_t len = 0;
    if (bk_data_write(doc, root, BK_DATA_XML, NULL, NULL, 0, &len) < 0) { /* HTML allows names that XML does not */
        Buf m = {0};
        room(&m, 1000);
        size_t n = bk_last_error_message((uint8_t *)m.p, m.cap - 1);
        m.p[n < m.cap - 1 ? n : m.cap - 1] = 0;
        put(&summary, "no XML: %s\n", m.p);
        done(&m);
    } else {
        Buf xml = {0};
        TAKE(xml, bk_data_write(doc, root, BK_DATA_XML, NULL, buf, cap, &len));
        write_file("clean.xml", &xml);
    }
    Buf binary = {0};
    TAKE(binary, bk_data_write(doc, root, BK_DATA_BINARY, NULL, buf, cap, &len));
    write_file("clean.bin", &binary);
    BkDataDoc *back = NULL;
    uint32_t back_root = 0;
    check(bk_data_load(BK_DATA_HTML, S(at("clean.html")), NULL, &back));
    check(bk_data_root(back, &back_root));
    int same = check(bk_data_same(back, back_root, doc, root));
    check(bk_data_doc_free(back));
    put(&summary, "clean: %zu scripts and %zu handlers out, %s page when read again\n", scripts, handlers,
        same ? "the same" : "another");
}

/* The page's text in other encodings, and back. */
static void encodings(const BkDataDoc *doc) {
    const char *names[] = {"utf-8", "windows-1252", "iso-8859-7", "shift_jis", "gb18030", "koi8-u"};
    uint32_t body = first(doc, "body");
    Buf t = {0}, text = {0};
    if (body) text = text_of(doc, body);
    else put(&text, "%s", "");
    words(&text);
    int exact = 0;
    for (size_t i = 0; i < sizeof names / sizeof *names; i++) {
        uint32_t encoding = 0;
        BkEncodingResult there;
        Buf bytes = {0}, back = {0}, name = {0};
        if (!check(bk_encoding_from_label(S(names[i]), &encoding))) fail(names[i]);
        TAKE(bytes, bk_encoding_encode(encoding, text.p, text.len, buf, cap, &len, &there));
        TAKE(back, bk_encoding_decode(encoding, (const uint8_t *)bytes.p, bytes.len, buf, cap, &len, NULL));
        TAKE(name, bk_encoding_name(there.encoding, buf, cap, &len));
        int same = back.len == text.len && memcmp(back.p, text.p, text.len) == 0;
        exact += same;
        put(&t, "%s: %zu bytes, %llu characters missing, %s when read back\n", name.p, bytes.len,
            (unsigned long long)there.errors, same ? "the same" : "not the same");
        done(&bytes);
        done(&back);
        done(&name);
    }
    write_file("encodings.txt", &t);
    put(&summary, "encodings: %d of 6 hold the page's text\n", exact);
    done(&text);
}

static const char *ADDRESSES[] = {
    "HTTP://Example.COM:80/a/./b/../c", "https://b\303\274cher.example/lesen?q=ton#1", "http://0x7f.1/",
    "https:\\\\user:pw@kiln.example\\x", "http://[2001:DB8:0:0::1]:8080/", "file:///C|/kiln/page.html",
    "https://a b.example/", "https://xn--a.example/", "http://1.2.3.256/", "https://kiln.example:99999/", "kiln.example",
};

/* Addresses as people type them, as browsers read them. */
static void addresses(void) {
    const char *hosts[] = {"no host", "domain", "ipv4", "ipv6", "opaque", "empty"};
    size_t count = sizeof ADDRESSES / sizeof *ADDRESSES, bad = 0;
    Buf t = {0};
    for (size_t i = 0; i < count; i++) {
        BkDataDoc *issues = NULL;
        put(&t, "%s\n", ADDRESSES[i]);
        if (check(bk_url_check(S(ADDRESSES[i]), NULL, 0, 100, &issues))) {
            BkUrl *url = NULL;
            BkUrlInfo info;
            check(bk_url_parse(S(ADDRESSES[i]), NULL, 0, &url));
            check(bk_url_info(url, &info));
            Buf whole = url_text(url);
            put(&t, "  %s (%s, port ", whole.p, hosts[info.host_kind]);
            if (info.port_or_default < 0) put(&t, "none)\n");
            else put(&t, "%d)\n", info.port_or_default);
            done(&whole);
            check(bk_url_free(url));
        } else {
            bad++;
        }
        uint32_t root = 0;
        check(bk_data_root(issues, &root));
        for (size_t k = 0, n = size_of(issues, root); k < n; k++) {
            uint32_t issue = child(issues, root, k);
            Buf code = str_of(issues, issue, "code");
            put(&t, "  byte %lld: %s\n", int_of(issues, issue, "offset"), code.p);
            done(&code);
        }
        check(bk_data_doc_free(issues));
    }
    write_file("addresses.txt", &t);
    put(&summary, "addresses: %zu, %zu bad\n", count, bad);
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

int main(int argc, char **argv) {
    if (argc != 2 && argc != 4) {
        fprintf(stderr, "usage: page_lab OUT_FOLDER [PAGE BASE_URL]\n");
        return 2;
    }
    out_dir = argv[1];
    if (mkdir(out_dir, 0777) != 0 && errno != EEXIST) fail(out_dir);
    char beside[4096];
    const char *slash = strrchr(__FILE__, '/');
    snprintf(beside, sizeof beside, "%.*spage.html", slash ? (int)(slash + 1 - __FILE__) : 0, __FILE__);
    Buf page = read_file(argc == 4 ? argv[2] : beside);
    BkDataDoc *doc = read_page(&page);
    BkUrl *base = links(doc, argc == 4 ? argv[3] : BASE);
    styles(doc);
    tags(&page);
    clean(doc, base);
    encodings(doc);
    addresses();
    fputs(summary.p, stdout);
    printf("page_lab: done, files in %s\n", out_dir);
    write_file("summary.txt", &summary);
    done(&page);
    check(bk_url_free(base));
    check(bk_data_doc_free(doc));
    return bk_data_doc_live_handles() + bk_url_live_handles() + bk_css_selector_live_handles() == 0 ? 0 : 1;
}
