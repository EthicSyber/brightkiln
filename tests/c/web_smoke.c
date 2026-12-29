/* Web documents' C API smoke test: a page read, searched, changed and written; its report; a stream of it; encodings; CSS as
 * data; selectors read once; URLs and host names, all through the public header. */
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

static char buf[1024];
static size_t n;
#define BUF (uint8_t *)buf, sizeof buf, &n
#define TEXT(s) s, strlen(s)

static int is(const char *want) { return n == strlen(want) && memcmp(buf, want, n) == 0; }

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

int main(void) {
    html();
    encodings();
    css();
    urls();
    EXPECT(bk_data_doc_live_handles() == 0 && bk_data_reader_live_handles() == 0 && bk_url_live_handles() == 0);
    EXPECT(bk_css_selector_live_handles() == 0 && bk_encoding_stream_live_handles() == 0);
    puts("web smoke ok");
    return 0;
}
