/* Web documents' C API smoke test: a page read, searched, changed and written; its report; a stream of it; encodings; CSS as
 * data; selectors read once; URLs and host names; pages, style sheets and templates made; HTML cleaned; Markdown; a site with its
 * callbacks; pictures for pages; what each element of a page looks like. All through the public header. */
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
#define EXPECT(c)                                                     \
    do {                                                              \
        if (!(c)) {                                                   \
            fprintf(stderr, "%s:%d: expected %s\n", __FILE__, __LINE__, #c); \
            exit(1);                                                  \
        }                                                             \
    } while (0)

static char buf[4096];
static size_t n;
#define BUF (uint8_t *)buf, sizeof buf, &n
#define TEXT(s) s, strlen(s)

static int is(const char *want) {
    int same = n == strlen(want) && memcmp(buf, want, n) == 0;
    if (!same) fprintf(stderr, "got: %.*s\n", (int)(n < sizeof buf ? n : sizeof buf), buf);
    return same;
}

static void html(void) {
    const char *page = "<!DOCTYPE html><meta charset=latin1><p id=a>caf\xE9<a href=b.html>B</a><a class=external href=//x.example>X</a>";
    BkHtmlOptions opts;
    CHECK(bk_html_options_default(&opts));
    opts.max_errors = 10;
    BkDataDoc *doc = NULL, *report = NULL;
    CHECK(bk_html_parse((const uint8_t *)page, strlen(page), NULL, &opts, NULL, &doc, &report));
    uint32_t root = 0, name = 0, p = 0, links[4], quirks = 9;
    CHECK(bk_data_root(report, &root));
    EXPECT(bk_data_object_find(report, root, TEXT("encoding"), &name) == 1);
    CHECK(bk_data_node_text(report, name, BUF));
    EXPECT(is("windows-1252"));
    CHECK(bk_data_doc_free(report));
    CHECK(bk_html_quirks(doc, &quirks));
    EXPECT(quirks == BK_HTML_QUIRKS_NO);

    size_t count = 0;
    CHECK(bk_data_query_all(doc, 0, TEXT("p a[href]:not(.external)"), links, 4, &count));
    EXPECT(count == 1);
    EXPECT(bk_data_query(doc, 0, TEXT("#a"), &p) == 1);
    EXPECT(bk_data_matches(doc, links[0], TEXT("p > a")) == 1);
    BkDataValue v;
    CHECK(bk_data_node_get(doc, p, &v));
    EXPECT(v.kind == BK_DATA_K_ELEMENT && v.i == BK_HTML_NS_HTML);
    CHECK(bk_html_set_inner(doc, p, TEXT("1 &lt; 2<br>"), NULL, NULL));
    CHECK(bk_html_inner(doc, p, BUF));
    EXPECT(is("1 &lt; 2<br>"));
    CHECK(bk_html_write(doc, p, NULL, NULL, BUF));
    EXPECT(is("<p id=\"a\">1 &lt; 2<br></p>"));
    EXPECT(bk_data_query(doc, 0, TEXT("p:nope"), &p) == BK_ERR_DECODE);
    CHECK(bk_data_doc_free(doc));

    BkDataReader *r = NULL;
    BkDataEvent e;
    CHECK(bk_data_reader_new_html(NULL, &opts, &r));
    EXPECT(bk_data_reader_next(r, &e) == BK_DATA_NEED_MORE);
    CHECK(bk_data_reader_feed(r, (const uint8_t *)"<b>x", 4));
    CHECK(bk_data_reader_finish(r));
    EXPECT(bk_data_reader_next(r, &e) == BK_DATA_EVENT && e.kind == BK_DATA_EV_START_ELEMENT && e.name_len == 1);
    EXPECT(bk_data_reader_next(r, &e) == BK_DATA_EVENT && e.kind == BK_DATA_EV_STRING && e.text_len == 1);
    CHECK(bk_data_reader_text(r, BUF));
    EXPECT(is("x"));
    EXPECT(bk_data_reader_next(r, &e) == BK_DATA_END);
    CHECK(bk_data_reader_free(r));
}

static void encodings(void) {
    uint32_t e = 0;
    BkEncodingResult result;
    EXPECT(bk_encoding_from_label(TEXT("sjis"), &e) == 1 && e == BK_ENCODING_SHIFT_JIS);
    CHECK(bk_encoding_decode(e, (const uint8_t *)"\x93\xFA\xFF", 3, BUF, &result));
    EXPECT(is("\xE6\x97\xA5\xEF\xBF\xBD") && result.errors == 1 && result.encoding == e);
    CHECK(bk_encoding_encode(e, TEXT("\xE6\x97\xA5"), BUF, NULL));
    EXPECT(is("\x93\xFA"));
    BkEncodingStream *s = NULL;
    CHECK(bk_encoding_stream_new(e, BK_ENCODING_DECODE, &s));
    CHECK(bk_encoding_stream_feed(s, (const uint8_t *)"\x93", 1));
    CHECK(bk_encoding_stream_take(s, BUF));
    EXPECT(n == 0);
    CHECK(bk_encoding_stream_feed(s, (const uint8_t *)"\xFA", 1));
    CHECK(bk_encoding_stream_finish(s));
    CHECK(bk_encoding_stream_take(s, BUF));
    EXPECT(is("\xE6\x97\xA5"));
    CHECK(bk_encoding_stream_free(s));
}

static void css(void) {
    const char *sheet = "a { color: red }";
    BkDataDoc *doc = NULL;
    CHECK(bk_css_parse((const uint8_t *)sheet, strlen(sheet), NULL, NULL, &doc));
    uint32_t node = 0;
    CHECK(bk_data_root(doc, &node));
    EXPECT(bk_data_object_find(doc, node, TEXT("rules"), &node) == 1);
    CHECK(bk_data_node_child(doc, node, 0, &node));
    EXPECT(bk_data_object_find(doc, node, TEXT("items"), &node) == 1);
    CHECK(bk_data_node_child(doc, node, 0, &node));
    EXPECT(bk_data_object_find(doc, node, TEXT("text"), &node) == 1);
    CHECK(bk_data_node_text(doc, node, BUF));
    EXPECT(is("red"));
    CHECK(bk_data_doc_free(doc));
    CHECK(bk_css_quote_ident(TEXT("2nd"), BUF));
    EXPECT(is("\\32 nd"));

    BkCssSelector *s = NULL;
    BkCssSpecificity weight;
    size_t count = 0;
    CHECK(bk_css_selector_new(TEXT("ul>li.a"), NULL, 0, 0, 0, &s));
    CHECK(bk_css_selector_text(s, BUF));
    EXPECT(is("ul > li.a"));
    CHECK(bk_css_selector_specificities(s, &weight, 1, &count));
    EXPECT(count == 1 && weight.ids == 0 && weight.classes == 1 && weight.types == 2);
    CHECK(bk_css_selector_free(s));
    EXPECT(bk_css_selector_text(s, BUF) == BK_ERR_HANDLE);
}

static void urls(void) {
    BkUrl *base = NULL, *url = NULL;
    BkUrlInfo info;
    CHECK(bk_url_parse(TEXT("https://b\xC3\xBC" "cher.example/a/b"), NULL, 0, &base));
    CHECK(bk_url_parse(TEXT("../c?q=1"), base, 0, &url));
    CHECK(bk_url_get(url, BK_URL_HREF, BUF));
    EXPECT(is("https://xn--bcher-kva.example/c?q=1"));
    CHECK(bk_url_set(url, BK_URL_PORT, TEXT("8080")));
    CHECK(bk_url_info(url, &info));
    EXPECT(info.port == 8080 && info.host_kind == BK_URL_HOST_DOMAIN && info.is_special == 1);
    BkDataAttr pair = {"a b", 3, "c&d", 3};
    CHECK(bk_url_params_write(&pair, 1, 0, BUF));
    EXPECT(is("a+b=c%26d"));
    CHECK(bk_url_free(url));
    EXPECT(bk_url_parse(TEXT("nothing"), NULL, 0, &url) == BK_ERR_DECODE);
    CHECK(bk_url_error_code(BUF));
    EXPECT(is("missing-scheme-non-relative-URL"));
    CHECK(bk_url_free(base));
    CHECK(bk_idna_to_ascii(TEXT("fa\xC3\x9F.de"), BK_IDNA_DEFAULT, BUF));
    EXPECT(is("xn--fa-hia.de"));
    EXPECT(bk_idna_to_ascii(TEXT("a_b"), BK_IDNA_STRICT, BUF) == BK_ERR_DECODE);
}

/* ------------------------------------------------ pages made in code */

/* What is at the top of a document, or in one element of it. */
static void inner(BkDataDoc *doc, uint32_t node) {
    uint32_t root = 0;
    CHECK(bk_data_root(doc, &root));
    CHECK(node ? bk_html_inner(doc, node, BUF) : bk_html_write(doc, root, NULL, NULL, BUF));
}

static void making(void) {
    BkDataDoc *doc = NULL, *part = NULL;
    uint32_t head = 0, body = 0, p = 0, node = 0, important = 9;
    CHECK(bk_html_page(TEXT("Clay & fire"), TEXT("de"), &doc, &head, &body));
    BkDataAttr attrs[2] = { { TEXT("id"), TEXT("a") }, { TEXT("title"), TEXT("\"5\" > 4") } };
    CHECK(bk_html_add(doc, body, TEXT("p"), attrs, 2, TEXT("1 < 2 "), &p));
    CHECK(bk_html_add(doc, p, TEXT("b"), NULL, 0, TEXT("bold"), NULL));
    CHECK(bk_html_add_text(doc, p, TEXT("<i>"), &node));
    EXPECT(node != 0);
    CHECK(bk_html_add_comment(doc, body, TEXT(" end "), NULL));
    CHECK(bk_html_add_trusted(doc, body, TEXT("<hr><p>done"), &node));
    inner(doc, body);
    EXPECT(is("<p id=\"a\" title=\"&quot;5&quot; &gt; 4\">1 &lt; 2 <b>bold</b>&lt;i&gt;</p><!-- end --><hr><p>done</p>"));
    EXPECT(bk_data_query(doc, 0, TEXT("html[lang=de] title"), &node) == 1);
    inner(doc, node);
    EXPECT(is("Clay &amp; fire"));

    /* What cannot be written changes nothing. */
    EXPECT(bk_html_add(doc, body, TEXT("br"), NULL, 0, TEXT("x"), NULL) == BK_ERR_INVALID);
    EXPECT(bk_html_add(doc, body, TEXT("a b"), NULL, 0, NULL, 0, NULL) == BK_ERR_INVALID);
    EXPECT(bk_html_add(doc, 12345, TEXT("p"), NULL, 0, NULL, 0, NULL) < 0);
    size_t count = 0;
    CHECK(bk_data_query_all(doc, body, TEXT("*"), NULL, 0, &count));
    EXPECT(count == 4);

    CHECK(bk_html_add_class(doc, p, TEXT("wide red")));
    CHECK(bk_html_remove_class(doc, p, TEXT("wide")));
    EXPECT(bk_html_has_class(doc, p, TEXT("red")) == 1 && bk_html_has_class(doc, p, TEXT("wide")) == 0);
    CHECK(bk_html_set_style(doc, p, TEXT("color"), TEXT("red !important")));
    EXPECT(bk_html_set_style(doc, p, TEXT("color"), TEXT("red; top: 0")) == BK_ERR_INVALID);
    EXPECT(bk_html_style(doc, p, TEXT("color"), BUF, &important) == 1 && is("red") && important == 1);
    EXPECT(bk_html_remove_style(doc, p, TEXT("color")) == 1 && bk_html_remove_style(doc, p, TEXT("color")) == 0);
    EXPECT(bk_html_style(doc, p, TEXT("color"), BUF, NULL) == 0 && n == 0);
    EXPECT(bk_html_check(doc, 0, BUF) == 1 && n == 0);
    CHECK(bk_html_add(doc, p, TEXT("div"), NULL, 0, NULL, 0, NULL));
    EXPECT(bk_html_check(doc, 0, BUF) == 0 && n > 0);

    /* A part of a page, put into another. */
    CHECK(bk_data_doc_new(&part));
    CHECK(bk_html_add(part, 0, TEXT("svg svg"), NULL, 0, NULL, 0, &node));
    CHECK(bk_html_add(part, node, TEXT("svg circle"), NULL, 0, NULL, 0, NULL));
    CHECK(bk_html_add_text(part, 0, TEXT("&"), NULL));
    inner(part, 0);
    EXPECT(is("<svg><circle></circle></svg>&amp;"));
    CHECK(bk_html_add_document(part, 0, part, NULL)); /* (its own copy) */
    inner(part, 0);
    EXPECT(is("<svg><circle></circle></svg>&amp;<svg><circle></circle></svg>&amp;"));
    CHECK(bk_data_doc_free(part));
    CHECK(bk_data_doc_free(doc));

    BkDataAttr props[2] = { { TEXT("color"), TEXT("red") }, { TEXT("top"), TEXT("0") } };
    CHECK(bk_css_rule(TEXT("p, a:hover"), props, 2, NULL, 0, BUF));
    EXPECT(is("p, a:hover {\n  color: red;\n  top: 0;\n}\n"));
    char inside[256];
    memcpy(inside, buf, n);
    CHECK(bk_css_at_rule(TEXT("media"), TEXT("(width > 40em)"), NULL, 0, inside, n, BUF));
    EXPECT(n > 40 && memcmp(buf, "@media (width > 40em) {\n  p, a:hover {\n", 39) == 0);
    CHECK(bk_css_at_rule(TEXT("import"), TEXT("\"a.css\""), NULL, 0, NULL, 0, BUF));
    EXPECT(is("@import \"a.css\";\n"));
    EXPECT(bk_css_rule(TEXT("p {} a"), props, 2, NULL, 0, BUF) == BK_ERR_INVALID);
    EXPECT(bk_css_rule(TEXT("p"), props, 2, TEXT("} a {"), BUF) == BK_ERR_INVALID);
    CHECK(bk_css_style_text(TEXT("a { content: \"</style>\" }"), BUF));
    buf[n < sizeof buf ? n : sizeof buf - 1] = 0;
    EXPECT(strstr(buf, "</style") == NULL && strstr(buf, "content") != NULL);
}

static void templates(void) {
    BkTemplates *set = NULL;
    BkDataDoc *data = NULL, *page = NULL;
    CHECK(bk_templates_new(&set));
    CHECK(bk_templates_add(set, TEXT("row"), TEXT("<tr><td>{{name}}</td></tr>"), TEXT("tbody")));
    CHECK(bk_templates_add(set, TEXT("list"), TEXT("<p bk-each=\"p in pots\">{{p}}</p>"), NULL, 0));
    CHECK(bk_templates_names(set, BUF));
    EXPECT(is("list\nrow\n"));
    CHECK(bk_templates_check(set));
    EXPECT(bk_templates_add(set, TEXT("bad"), TEXT("<p>{{a"), NULL, 0) == BK_ERR_DECODE);
    CHECK(bk_data_parse(BK_DATA_JSON, (const uint8_t *)"{\"pots\": [\"a<b\", \"c\"]}", 22, NULL, &data));
    CHECK(bk_templates_render(set, TEXT("list"), data, &page));
    inner(page, 0);
    EXPECT(is("<p>a&lt;b</p><p>c</p>"));
    CHECK(bk_data_doc_free(page));
    page = NULL;
    EXPECT(bk_templates_render(set, TEXT("row"), data, &page) == BK_ERR_INVALID && page == NULL);
    CHECK(bk_templates_set_options(set, TEXT("https"), 1, NULL));
    CHECK(bk_data_doc_free(data));
    CHECK(bk_templates_free(set));
    EXPECT(bk_templates_live_handles() == 0);
}

static void sanitizer(void) {
    BkSanitizer *s = NULL;
    BkDataDoc *report = NULL;
    CHECK(bk_sanitizer_new(0, &s));
    CHECK(bk_sanitizer_clean(s, TEXT("<p onclick=x()>Hi<script>x()</script> <a href=javascript:x()>a</a>"), NULL, 0, BUF, &report));
    EXPECT(is("<p>Hi <a>a</a></p>"));
    uint32_t root = 0;
    size_t taken = 0;
    CHECK(bk_data_root(report, &root));
    CHECK(bk_data_node_len(report, root, &taken));
    EXPECT(taken == 3);
    CHECK(bk_data_doc_free(report));
    EXPECT(bk_sanitizer_allow_element(s, TEXT("script"), NULL, 0) == BK_ERR_INVALID);
    EXPECT(bk_sanitizer_allow_attributes(s, TEXT("onclick")) == BK_ERR_INVALID);
    EXPECT(bk_sanitizer_allows(s, TEXT("img")) == 0);
    CHECK(bk_sanitizer_allow_element(s, TEXT("img"), TEXT("src alt")));
    EXPECT(bk_sanitizer_allows(s, TEXT("img")) == 1);
    CHECK(bk_sanitizer_allow_styles(s, TEXT("color")));
    CHECK(bk_sanitizer_allow_scheme(s, TEXT("tel")));
    CHECK(bk_sanitizer_remove_scheme(s, TEXT("http")));
    CHECK(bk_sanitizer_link_rel(s, TEXT("nofollow")));
    CHECK(bk_sanitizer_remove_element(s, TEXT("b"), 1));
    CHECK(bk_sanitizer_remove_attributes(s, TEXT("title")));
    CHECK(bk_sanitizer_set_flags(s, BK_SANITIZE_COMMENTS));
    EXPECT(bk_sanitizer_set_flags(s, 16) == BK_ERR_INVALID);
    CHECK(bk_sanitizer_set_limits(s, NULL));
    CHECK(bk_sanitizer_clean(s, TEXT("<!--c--><b title=t style='color:red;top:0'>B</b><a href=tel:1>t</a><a href=/x>x</a><img src=https://a/ alt=A>"),
                             NULL, 0, BUF, NULL));
    EXPECT(is("<!--c-->B<a href=\"tel:1\" rel=\"nofollow\">t</a><a>x</a><img src=\"https://a/\" alt=\"A\">"));
    BkDataDoc *doc = NULL;
    uint32_t body = 0;
    CHECK(bk_html_page(TEXT("t"), NULL, 0, &doc, NULL, &body));
    CHECK(bk_html_add_trusted(doc, body, TEXT("<script>x()</script><i>y</i>"), NULL));
    CHECK(bk_sanitizer_clean_node(s, doc, body));
    inner(doc, body);
    EXPECT(is("<i>y</i>"));
    CHECK(bk_data_doc_free(doc));
    CHECK(bk_sanitizer_free(s));
    EXPECT(bk_sanitizer_live_handles() == 0);
}

static int released = 0;
static void release(void *user) { released += *(int *)user; }

static int32_t color_code(void *user, const char *info, size_t info_len, const char *code, size_t code_len, BkDataDoc **out) {
    (void)user;
    if (info_len == 3 && memcmp(info, "bad", 3) == 0) return -7;
    if (info_len != 1 || *info != 'c') return 0;
    if (bk_data_doc_new(out) < 0) return -1;
    return bk_html_add(*out, 0, TEXT("code"), NULL, 0, code, code_len, NULL) < 0 ? -1 : 1;
}

static void markdown(void) {
    BkMarkdown *m = NULL;
    BkDataDoc *doc = NULL;
    int one = 1;
    CHECK(bk_markdown_new(BK_MARKDOWN_DEFAULT | BK_MARKDOWN_HEADING_IDS, &m));
    CHECK(bk_markdown_to_html(m, TEXT("# Red clay\n~~a~~ <b>b</b>"), BUF));
    EXPECT(is("<h1 id=\"red-clay\">Red clay</h1>\n<p><del>a</del> <b>b</b></p>\n"));
    BkMarkdownCode code = { &one, color_code, release };
    CHECK(bk_markdown_set_code_blocks(m, &code));
    CHECK(bk_markdown_to_html(m, TEXT("```c\na<b\n```\n```\nplain\n```"), BUF));
    EXPECT(is("<code>a&lt;b\n</code>\n<pre><code>plain\n</code></pre>\n"));
    EXPECT(bk_markdown_to_html(m, TEXT("```bad\n```"), BUF) < 0);
    BkSanitizer *s = NULL;
    CHECK(bk_sanitizer_new(0, &s));
    CHECK(bk_sanitizer_remove_element(s, TEXT("b"), 0));
    CHECK(bk_markdown_set_sanitizer(m, s));
    CHECK(bk_sanitizer_free(s));
    CHECK(bk_markdown_to_document(m, TEXT("a <b>b</b>"), &doc));
    inner(doc, 0);
    EXPECT(is("<p>a </p>\n"));
    CHECK(bk_data_doc_free(doc));
    EXPECT(released == 0);
    CHECK(bk_markdown_set_code_blocks(m, NULL));
    EXPECT(released == 1);
    BkMarkdownCode none = { &one, NULL, release };
    EXPECT(bk_markdown_set_code_blocks(m, &none) == BK_ERR_INVALID && released == 1);
    CHECK(bk_markdown_set_limits(m, NULL));
    CHECK(bk_markdown_free(m));
    CHECK(bk_markdown_new(BK_MARKDOWN_FORMULAS, &m));
    CHECK(bk_markdown_to_html(m, TEXT("$x$ for $5"), BUF));
    EXPECT(is("<p><math><mi>x</mi></math> for $5</p>\n"));
    CHECK(bk_markdown_free(m));
    CHECK(bk_formula_to_mathml(TEXT("\\sqrt2"), 1, BUF));
    EXPECT(is("<math display=\"block\"><msqrt><mn>2</mn></msqrt></math>"));
    uint32_t line = 0, column = 0;
    EXPECT(bk_formula_to_mathml(TEXT("1 + }"), 0, BUF) == BK_ERR_DECODE);
    EXPECT(bk_data_error_position(&line, &column, NULL) > 0 && line == 1 && column == 5);
    EXPECT(bk_markdown_new(64, &m) == BK_ERR_INVALID);
    EXPECT(bk_markdown_live_handles() == 0);
}

/* A layout: the page's title and its text in a <main>. */
static int32_t lay_out(void *user, const BkDataDoc *view, BkDataDoc **out) {
    (void)user;
    char html[256];
    size_t len = 0;
    uint32_t root = 0, body = 0, main_ = 0, text = 0;
    if (bk_data_root(view, &root) < 0 || bk_data_object_find(view, root, TEXT("body"), &text) != 1) return -1;
    if (bk_data_node_text(view, text, (uint8_t *)html, sizeof html, &len) < 0) return -1;
    if (bk_html_page(TEXT("T"), NULL, 0, out, NULL, &body) < 0) return -1;
    if (bk_html_add(*out, body, TEXT("main"), NULL, 0, NULL, 0, &main_) < 0) return -1;
    return bk_html_add_trusted(*out, main_, html, len, NULL) < 0 ? -1 : 1;
}

static int calls = 0;
static int32_t elsewhere(void *user, const char *file, size_t file_len, const char *place, size_t place_len, char *to, size_t cap,
                         size_t *len) {
    (void)user, (void)place, (void)place_len;
    calls++;
    if (file_len < 2 || memcmp(file + file_len - 2, ".c", 2) != 0) return 0;
    *len = 2000; /* (so long that it has to come again) */
    if (cap >= 2000) {
        memset(to, 'x', 2000);
        memcpy(to, "https://git.example/", 20);
    }
    return 1;
}

static void sites(void) {
    BkSite *site = NULL;
    BkDataDoc *home = NULL, *link = NULL, *report = NULL;
    int one = 1;
    released = 0;
    CHECK(bk_site_new(TEXT("https://example.com/kiln/"), TEXT("Kiln"), &site));
    BkSite *none = NULL;
    EXPECT(bk_site_new(TEXT("https://example.com/kiln"), TEXT("Kiln"), &none) == BK_ERR_INVALID && none == NULL);
    CHECK(bk_data_doc_new(&home));
    CHECK(bk_html_add_trusted(home, 0, TEXT("<h1>Clay</h1><p>Red <a href=pots.md>pots</a></p>"), NULL));
    BkSitePage page;
    CHECK(bk_site_page_default(&page));
    page.source = "docs/home.md", page.source_len = 12;
    page.changed = "2026-12-30", page.changed_len = 10;
    CHECK(bk_site_add_page(site, NULL, 0, NULL, 0, home, &page));
    EXPECT(bk_site_check(site, &report) == 0);
    uint32_t found = 0, root = 0, first = 0, kind = 0;
    CHECK(bk_data_root(report, &root));
    EXPECT(bk_data_object_find(report, root, TEXT("problems"), &found) == 1);
    CHECK(bk_data_node_child(report, found, 0, &first));
    EXPECT(bk_data_object_find(report, first, TEXT("kind"), &kind) == 1);
    CHECK(bk_data_node_text(report, kind, BUF));
    EXPECT(is("no-source"));
    CHECK(bk_data_doc_free(report));
    EXPECT(bk_site_build(site, TEXT("never-made"), NULL) == BK_ERR_INVALID);

    CHECK(bk_data_doc_new(&link));
    CHECK(bk_html_add_trusted(link, 0, TEXT("<p>All of <a href='site:'>it</a></p>"), NULL));
    page.source = "docs/pots.md";
    page.changed = NULL, page.changed_len = 0;
    page.data = link;
    page.in_search = 0;
    CHECK(bk_site_add_page(site, TEXT("pots/"), TEXT("Pots"), link, &page));
    page.in_menu = 7;
    EXPECT(bk_site_add_page(site, TEXT("x/"), TEXT("X"), link, &page) == BK_ERR_INVALID);
    EXPECT(bk_site_check(site, NULL) == 1);

    BkSiteLayout layout = { &one, lay_out, release };
    CHECK(bk_site_set_layout(site, &layout));
    CHECK(bk_site_page_html(site, NULL, 0, BUF));
    buf[n] = 0;
    EXPECT(strstr(buf, "<main><h1 id=\"clay\">Clay</h1><p>Red <a href=\"pots/\">pots</a></p></main></body></html>") != NULL);
    CHECK(bk_site_set_layout(site, NULL));
    EXPECT(released == 1);

    BkSiteElsewhere where = { &one, elsewhere, release };
    CHECK(bk_site_set_elsewhere(site, &where));
    CHECK(bk_data_doc_free(link));
    CHECK(bk_data_doc_new(&link));
    CHECK(bk_html_add_trusted(link, 0, TEXT("<a href=../src/kiln.c>c</a>"), NULL));
    CHECK(bk_site_page_default(&page));
    page.source = "docs/c.md", page.source_len = 9;
    CHECK(bk_site_add_page(site, TEXT("c/"), TEXT("C"), link, &page));
    CHECK(bk_site_page_html(site, TEXT("c/"), BUF));
    EXPECT(n > 2000 && calls == 2);

    CHECK(bk_site_add_file(site, TEXT("a.css"), (const uint8_t *)"p { top: 0 }", 12));
    CHECK(bk_site_stylesheet(site, TEXT("a.css")));
    CHECK(bk_site_add_head(site, link));
    CHECK(bk_site_set_lang(site, TEXT("de")));
    CHECK(bk_site_allow(site, TEXT("/shop/")));
    CHECK(bk_site_set_search_index(site, NULL, 0));
    CHECK(bk_site_set_sitemap(site, TEXT("map.xml")));
    CHECK(bk_site_set_folder(site, TEXT(".")));
    EXPECT(bk_site_copy(site, TEXT("no such file"), TEXT("x")) == BK_ERR_IO);
    EXPECT(bk_site_copy_folder(site, TEXT("no such folder"), NULL, 0) == BK_ERR_IO);

    BkTemplates *set = NULL;
    CHECK(bk_templates_new(&set));
    CHECK(bk_templates_add(set, TEXT("page"), TEXT("<!DOCTYPE html><html><head><title>{{page.title}}</title></head><body bk-html=\"body\"></body></html>"), NULL, 0));
    CHECK(bk_site_set_templates(site, set, TEXT("page")));
    CHECK(bk_templates_free(set));
    CHECK(bk_site_page_html(site, TEXT("pots/"), BUF));
    buf[n < sizeof buf ? n : sizeof buf - 1] = 0;
    EXPECT(strstr(buf, "<title>Pots</title>") != NULL && strstr(buf, "href=\"../a.css\"") != NULL);
    CHECK(bk_data_doc_free(link));
    CHECK(bk_data_doc_free(home));
    CHECK(bk_site_free(site));
    EXPECT(released == 2 && bk_site_live_handles() == 0);
}

static void pictures(void) {
    BkImgRaster *big = NULL, *small = NULL;
    BkWebFiles *files = NULL;
    BkDataDoc *doc = NULL;
    size_t count = 0;
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    CHECK(bk_img_raster_new(600, 600, &rgba, &big));
    CHECK(bk_img_raster_new(16, 8, &rgba, &small));
    BkWebPicture options;
    CHECK(bk_web_picture_default(&options));
    uint32_t widths[1] = { 100 };
    options.widths = widths, options.width_count = 1;
    CHECK(bk_web_picture_make(big, TEXT("images/pot"), TEXT("A pot"), &options, &files));
    CHECK(bk_web_files_count(files, &count));
    EXPECT(count == 2 || count == 1);
    CHECK(bk_web_files_address(files, 0, BUF));
    EXPECT(n > 14 && memcmp(buf, "images/pot-100.", 15) == 0);
    CHECK(bk_web_files_bytes(files, 0, NULL, 0, &n));
    EXPECT(n > 20);
    EXPECT(bk_web_files_bytes(files, count, NULL, 0, &n) == BK_ERR_INVALID);
    CHECK(bk_web_files_element(files, TEXT("site:"), &doc));
    uint32_t img = 0;
    EXPECT(bk_data_query(doc, 0, TEXT("img[alt='A pot'][width='100']"), &img) == 1);
    CHECK(bk_data_doc_free(doc));
    EXPECT(bk_web_sprite_element(files, TEXT("a"), NULL, 0, &doc) == BK_ERR_INVALID);
    CHECK(bk_web_files_free(files));
    options.quality = 0;
    EXPECT(bk_web_picture_make(big, TEXT("x"), NULL, 0, &options, &files) == BK_ERR_INVALID);

    BkWebSprite list[2] = { { TEXT("save"), small }, { TEXT("open"), small } };
    CHECK(bk_web_sprites_make(TEXT("images/icons"), list, 2, 1, 0, &files));
    CHECK(bk_web_sprite_element(files, TEXT("open"), TEXT("Open"), &doc));
    inner(doc, 0);
    EXPECT(is("<span class=\"icons icons-open\" role=\"img\" aria-label=\"Open\"></span>"));
    CHECK(bk_data_doc_free(doc));
    uint32_t w = 0, h = 0, sheet_w = 0;
    CHECK(bk_web_sprite_place(files, 1, NULL, NULL, &w, &h, &sheet_w, NULL));
    EXPECT(w == 16 && h == 8 && sheet_w >= 16);
    CHECK(bk_web_files_free(files));

    BkWebIcons icons;
    CHECK(bk_web_icons_default(&icons));
    icons.theme = 0x102030;
    CHECK(bk_web_icons_make(big, TEXT("Kiln"), &icons, &files));
    CHECK(bk_web_files_element(files, TEXT("/"), &doc));
    EXPECT(bk_data_query(doc, 0, TEXT("link[href='/favicon.ico']"), &img) == 1);
    CHECK(bk_data_doc_free(doc));
    BkSite *site = NULL;
    CHECK(bk_site_new(TEXT("https://example.com/"), TEXT("Kiln"), &site));
    CHECK(bk_site_add_files(site, files));
    CHECK(bk_data_doc_new(&doc));
    CHECK(bk_html_add_text(doc, 0, TEXT("Hi"), NULL));
    CHECK(bk_site_add_page(site, NULL, 0, TEXT("Home"), doc, NULL));
    EXPECT(bk_site_check(site, NULL) == 1);
    CHECK(bk_data_doc_free(doc));
    CHECK(bk_site_free(site));
    CHECK(bk_web_files_free(files));
    CHECK(bk_img_raster_free(big));
    CHECK(bk_img_raster_free(small));
    big = NULL;
    EXPECT(bk_web_picture_open(TEXT("no such picture"), &big) == BK_ERR_IO);
    EXPECT(bk_web_files_live_handles() == 0);
}

static int32_t read_sheet(void *user, const char *address, size_t len, const uint8_t **out_css, size_t *out_len) {
    const char *sheet = "p { top: 2px; left: 2px }";
    ++*(int *)user;
    if (len != 5 || memcmp(address, "b.css", 5) != 0) return 0;
    *out_css = (const uint8_t *)sheet, *out_len = strlen(sheet);
    return 1;
}

static void cascade(void) {
    const char *page = "<style>p { color: #ff8000; margin: 1em 5% } @media (width < 700px) { p { opacity: .5 } }</style>"
                       "<p>See <a href=/guide><b>the guide</b></a>";
    BkDataDoc *doc = NULL, *made = NULL;
    CHECK(bk_html_parse((const uint8_t *)page, strlen(page), NULL, NULL, NULL, &doc, NULL));
    uint32_t p = 0, node = 0;
    EXPECT(bk_data_query(doc, 0, TEXT("p"), &p) == 1);

    BkCssMedia media;
    CHECK(bk_css_media_default(&media));
    BkDataAttr dark = { TEXT("prefers-color-scheme"), TEXT("dark") };
    media.width = 390, media.height = 844, media.scale = 3;
    media.features = &dark, media.feature_count = 1;
    EXPECT(bk_css_media_matches(&media, TEXT("(width < 600px) and (prefers-color-scheme: dark)")) == 1);
    EXPECT(bk_css_media_matches(NULL, TEXT("(width < 600px)")) == 0);

    BkCssCascade *sheets = NULL;
    BkCssStyles *styles = NULL;
    int asked = 0;
    BkCssFiles files = { &asked, read_sheet };
    const char *own = "@import 'b.css'; p { top: 1px }";
    CHECK(bk_css_cascade_new(&media, 1, &sheets));
    CHECK(bk_css_cascade_add_page(sheets, doc, NULL, 0, NULL));
    CHECK(bk_css_cascade_add(sheets, (const uint8_t *)own, strlen(own), BK_CSS_ORIGIN_AUTHOR, NULL, 0, NULL, 0, &files));
    EXPECT(asked == 1);
    CHECK(bk_css_cascade_styles(sheets, doc, &styles));
    CHECK(bk_css_cascade_free(sheets));

    size_t count = 0;
    CHECK(bk_css_styles_count(styles, &count));
    EXPECT(count == 7 && bk_css_styles_has(styles, p) == 1);
    EXPECT(bk_css_styles_get(styles, p, TEXT("color"), BUF) == 1);
    EXPECT(is("rgb(255, 128, 0)"));
    EXPECT(bk_css_styles_get(styles, p, TEXT("left"), BUF) == 1);
    EXPECT(is("2px"));
    EXPECT(bk_css_styles_get(styles, p, TEXT("colour"), BUF) == 0);
    double number = 0, whole = 390;
    float rgba[4];
    EXPECT(bk_css_styles_px(styles, p, TEXT("margin-left"), NULL, &number) == 0);
    EXPECT(bk_css_styles_px(styles, p, TEXT("margin-left"), &whole, &number) == 1 && number == 19.5);
    EXPECT(bk_css_styles_number(styles, p, TEXT("opacity"), &number) == 1 && number == 0.5);
    EXPECT(bk_css_styles_color(styles, p, TEXT("color"), rgba) == 1 && rgba[0] == 1 && rgba[2] == 0);
    CHECK(bk_css_styles_text_style(styles, p, BUF));
    EXPECT(n > 20 && n < sizeof buf);
    CHECK(bk_css_styles_values(styles, p, &made));
    CHECK(bk_data_root(made, &node));
    EXPECT(bk_data_object_find(made, node, TEXT("display"), &node) == 1);
    CHECK(bk_data_doc_free(made));
    CHECK(bk_css_styles_declarations(styles, p, TEXT("top"), &made));
    CHECK(bk_data_root(made, &node));
    CHECK(bk_data_node_len(made, node, &count));
    EXPECT(count == 2);
    CHECK(bk_data_doc_free(made));

    BkRichText *rich = NULL;
    CHECK(bk_css_styles_rich_text(styles, doc, 0, &rich, &made));
    CHECK(bk_rich_text_text(rich, BUF));
    EXPECT(is("See the guide"));
    CHECK(bk_data_root(made, &node));
    CHECK(bk_data_node_child(made, node, 0, &node));
    EXPECT(bk_data_object_find(made, node, TEXT("href"), &node) == 1);
    CHECK(bk_data_node_text(made, node, BUF));
    EXPECT(is("/guide"));
    CHECK(bk_rich_text_free(rich));
    CHECK(bk_data_doc_free(made));
    CHECK(bk_css_styles_free(styles));
    CHECK(bk_data_doc_free(doc));
    EXPECT(bk_css_styles_live_handles() == 0 && bk_css_cascade_live_handles() == 0);
}

int main(void) {
    html();
    encodings();
    css();
    urls();
    making();
    templates();
    sanitizer();
    markdown();
    sites();
    pictures();
    cascade();
    EXPECT(bk_data_doc_live_handles() == 0 && bk_data_reader_live_handles() == 0 && bk_url_live_handles() == 0);
    EXPECT(bk_css_selector_live_handles() == 0 && bk_encoding_stream_live_handles() == 0);
    puts("web smoke ok");
    return 0;
}
