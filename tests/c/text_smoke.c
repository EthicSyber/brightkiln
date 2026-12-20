/* The text engine from C (0.35): font sets, rich text, layouts, drawing from glyph bitmaps, Unicode text, the UI's
 * laid-out lines and a text layer's layout. Exits 0 when every check passes. */
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "brightkiln.h"

#define CHECK(c, code) do { if (!(c)) { fprintf(stderr, "check %d failed: %s\n", code, #c); return code; } } while (0)

static size_t len(const char *s) { return strlen(s); }

/* Draws glyphs from their bitmaps as a renderer of one's own would: coverage times the colour's alpha. */
static int draw_glyphs(BkSurface *dst, const BkTextGlyph *g, size_t n, const BkLayout *layout, const BkUi *ui) {
  for (size_t i = 0; i < n; i++) {
    BkTextGlyphBitmap info;
    int32_t r = layout ? bk_layout_glyph_bitmap(layout, &g[i], NULL, 0, &info) : bk_ui_glyph_bitmap(ui, &g[i], NULL, 0, &info);
    if (r) return r;
    size_t sz = (size_t)info.width * info.height;
    uint8_t *cov = malloc(sz ? sz : 1);
    r = layout ? bk_layout_glyph_bitmap(layout, &g[i], cov, sz, &info) : bk_ui_glyph_bitmap(ui, &g[i], cov, sz, &info);
    if (r) { free(cov); return r; }
    uint32_t c[4];
    for (int k = 0; k < 4; k++) {
      float v = g[i].color[k] < 0 ? 0 : g[i].color[k] > 1 ? 1 : g[i].color[k];
      c[k] = (uint32_t)(v * 255.0f + 0.5f);
    }
    for (uint32_t y = 0; y < info.height; y++) {
      for (uint32_t x = 0; x < info.width; x++) {
        uint32_t v = cov[y * info.width + x];
        if (!v) continue;
        uint32_t t = v * c[3] + 128, a = (t + (t >> 8)) >> 8;
        if (!a) continue;
        uint32_t rgba = (c[0] << 24) | (c[1] << 16) | (c[2] << 8) | a;
        int32_t px = g[i].pen_x + info.left + (int32_t)x, py = g[i].pen_y - info.top + (int32_t)y;
        if (px < 0 || py < 0 || (uint32_t)px >= bk_surface_width(dst) || (uint32_t)py >= bk_surface_height(dst)) continue;
        bk_surface_set_pixel(dst, px, py, rgba);
      }
    }
    free(cov);
  }
  return 0;
}

static int same(const BkSurface *a, const BkSurface *b) {
  size_t n = (size_t)bk_surface_width(a) * bk_surface_height(a) * 4;
  return memcmp(bk_surface_pixels(a), bk_surface_pixels(b), n) == 0;
}

int main(void) {
  /* Styles as CSS text. */
  char buf[256];
  size_t n = 0;
  const char *css = "font-size: 12px; font-weight: bold";
  CHECK(bk_text_css_normalize(css, len(css), (uint8_t *)buf, sizeof buf, &n) == BK_OK, 1);
  CHECK(n < sizeof buf && strstr(buf, "font-weight: 700") != NULL, 2);
  CHECK(bk_text_css_normalize("font-size: big", 14, NULL, 0, &n) == BK_ERR_INVALID, 3);

  /* A font set, rich text and a layout. */
  BkFontSet *set = NULL;
  CHECK(bk_font_set_new(&set) == BK_OK && set, 10);
  CHECK(bk_font_set_family_count(set, &n) == BK_OK && n == 1, 11);
  CHECK(bk_font_set_family(set, 0, (uint8_t *)buf, sizeof buf, &n) == BK_OK && n == 7 && !memcmp(buf, "bk_sans", 7), 12);
  BkRichText *rich = NULL;
  const char *text = "Hello, rich text in C.\nTwo lines at least.";
  const char *root = "font-size: 20px; color: #203040";
  CHECK(bk_rich_text_new(text, len(text), root, len(root), &rich) == BK_OK, 13);
  CHECK(bk_rich_text_push_span(rich, 7, 11, "font-weight: bold; color: #c02020", 33) == BK_OK, 14);
  CHECK(bk_rich_text_push_span(rich, 9, 14, "font-weight: bold", 17) == BK_ERR_INVALID, 15); /* crosses */
  /* A tagged span (0.36): layout ignores the tag, hit testing reports it. */
  CHECK(bk_rich_text_push_span_tagged(rich, 0, 5, "", 0, 77) == BK_OK, 85);
  uint64_t tag = 0;
  CHECK(bk_rich_text_span_tag(rich, 1, &tag) == BK_OK && tag == 77, 84);
  BkLayout *layout = NULL;
  const char *opts = "{\"width\": 150, \"align\": \"center\"}";
  CHECK(bk_font_set_layout(set, rich, opts, len(opts), &layout) == BK_OK && layout, 16);
  bk_rich_text_free(rich); /* the layout keeps its own text */
  bk_font_set_free(set);
  CHECK(bk_rich_text_span_count(rich, &n) == BK_ERR_HANDLE, 17);

  size_t nl = 0;
  CHECK(bk_layout_lines(layout, NULL, 0, &nl) == BK_OK && nl >= 3, 20);
  BkTextLine *lines = calloc(nl, sizeof *lines);
  CHECK(bk_layout_lines(layout, lines, nl, &n) == BK_OK && n == nl, 21);
  CHECK(lines[0].start == 0 && lines[nl - 1].end == len(text) && lines[nl - 1].end_kind == BK_TEXT_LINE_END, 22);
  float w = 0, h = 0, base = 0;
  CHECK(bk_layout_size(layout, &w, &h) == BK_OK && w > 0 && w <= 150 && h > 40, 23);
  CHECK(bk_layout_first_baseline(layout, &base) == BK_OK && base > 10 && base < 25, 24);
  size_t at = 0;
  uint32_t aff = 9;
  CHECK(bk_layout_offset_at(layout, 0, 0, &at, &aff) == BK_OK && aff <= BK_TEXT_UPSTREAM, 25);
  {
    BkTextRect r;
    size_t s0 = 9, s1 = 9;
    CHECK(bk_layout_caret(layout, 2, BK_TEXT_DOWNSTREAM, &r) == BK_OK, 81);
    CHECK(bk_layout_span_at(layout, r.x + 0.5f, r.y + r.h / 2, &tag, &s0, &s1) == 1 && tag == 77 && s0 == 0 && s1 == 5,
          82);
    CHECK(bk_layout_span_at(layout, r.x + 0.5f, -50, NULL, NULL, NULL) == 0, 83);
  }
  BkTextRect caret;
  CHECK(bk_layout_caret(layout, lines[1].start, BK_TEXT_DOWNSTREAM, &caret) == BK_OK && caret.y == lines[1].top, 26);
  CHECK(bk_layout_selection_rects(layout, 0, len(text), NULL, 0, &n) == BK_OK && n == nl, 27);
  CHECK(bk_layout_caret(layout, 999, BK_TEXT_DOWNSTREAM, &caret) == BK_ERR_INVALID, 28);
  free(lines);

  size_t ng = 0;
  CHECK(bk_layout_glyphs(layout, NULL, 0, &ng) == BK_OK && ng > 30, 30);
  BkTextGlyph *glyphs = calloc(ng, sizeof *glyphs);
  CHECK(bk_layout_glyphs(layout, glyphs, ng, &n) == BK_OK && n == ng, 31);
  int bold = 0;
  for (size_t i = 0; i < ng; i++) bold |= glyphs[i].bold == 1;
  CHECK(bold, 32); /* bk_sans synthesizes bold */
  BkSurface *a = NULL, *b = NULL;
  CHECK(bk_surface_new(160, 120, &a) == BK_OK && bk_surface_new(160, 120, &b) == BK_OK, 76);
  bk_surface_fill(a, 0xffffffffu);
  bk_surface_fill(b, 0xffffffffu);
  CHECK(bk_layout_draw(layout, a, 0, 0) == BK_OK, 33);
  CHECK(draw_glyphs(b, glyphs, ng, layout, NULL) == 0, 34);
  CHECK(same(a, b), 35);
  CHECK(bk_layout_set_width(layout, -1) == BK_OK && bk_layout_lines(layout, NULL, 0, &n) == BK_OK && n == 2, 36);
  CHECK(bk_layout_relayout(layout, "{\"align\": \"middle\"}", 19) == BK_ERR_INVALID, 37);
  free(glyphs);
  bk_layout_free(layout);
  printf("layouts ok\n");

  /* Unicode text. */
  const char *u = "e\xcc\x81x \xf0\x9f\x91\x8d\xf0\x9f\x8f\xbd ok"; /* e + U+0301, x, space, thumbs up + skin tone, space, ok */
  size_t bounds[16];
  CHECK(bk_unicode_graphemes(u, len(u), bounds, 16, &n) == BK_OK && n == 8, 40);
  CHECK(bounds[0] == 0 && bounds[1] == 3 && bounds[2] == 4 && bounds[4] == 13 && bounds[7] == len(u), 41);
  BkUnicodeSegment words[8];
  CHECK(bk_unicode_words(u, len(u), words, 8, &n) == BK_OK && words[0].word_like == 1, 42);
  size_t width = 0;
  CHECK(bk_unicode_width(u, len(u), 0, &width) == BK_OK && width == 8, 43);
  CHECK(bk_unicode_script(0x3b1, (uint8_t *)buf, sizeof buf, &n) == BK_OK && n == 4 && !memcmp(buf, "Grek", 4), 44);
  CHECK(bk_unicode_next_grapheme(u, len(u), 2, &n) == BK_ERR_INVALID, 45); /* inside U+0301 */
  uint32_t yes = 9;
  CHECK(bk_unicode_nfc("e\xcc\x81", 3, (uint8_t *)buf, sizeof buf, &n) == BK_OK && n == 2 && !memcmp(buf, "\xc3\xa9", 2), 46);
  CHECK(bk_unicode_nfd("\xc3\xa9", 2, NULL, 0, &n) == BK_OK && n == 3, 47);
  CHECK(bk_unicode_is_nfc("e\xcc\x81", 3, &yes) == BK_OK && yes == 0, 48);
  CHECK(bk_unicode_is_nfd("e\xcc\x81", 3, &yes) == BK_OK && yes == 1, 49);
  CHECK(bk_unicode_combining_class(0x301, &yes) == BK_OK && yes == 230, 49);
  BkFindMatch found[4];
  CHECK(bk_unicode_find("Ma\xc3\x9f, MASS", 10, "mass", 4, 0, found, 4, &n) == BK_OK && n == 2 && found[1].start == 6, 50);
  CHECK(bk_unicode_find("Ma\xc3\x9f, MASS", 10, "mass", 4, BK_FIND_MATCH_CASE, found, 4, &n) == BK_OK && n == 0, 51);
  CHECK(bk_unicode_fold_case("Ma\xc3\x9f", 4, (uint8_t *)buf, sizeof buf, &n) == BK_OK && n == 4 && !memcmp(buf, "mass", 4), 52);
  printf("unicode ok\n");

  /* The UI's laid-out lines, drawn from glyph bitmaps. */
  BkUi *ui = NULL;
  uint32_t col = 0, label = 0;
  CHECK(bk_ui_new(200, 120, &ui) == BK_OK, 50);
  CHECK(bk_ui_add_column(ui, BK_UI_ROOT, &col) == BK_OK, 51);
  const char *lt = "A wrapping label in a C program";
  CHECK(bk_ui_add_label(ui, col, lt, len(lt), &label) == BK_OK && bk_ui_set_wrap_width(ui, label, 80) == BK_OK, 52);
  size_t nc = 0;
  CHECK(bk_ui_draw_list(ui, NULL, 0, &nc) == BK_OK, 53);
  BkUiDrawCmd *cmds = calloc(nc, sizeof *cmds);
  CHECK(bk_ui_last_draw_list(ui, cmds, nc, &n) == BK_OK, 54);
  int drawn = 0;
  for (size_t i = 0; i < nc; i++) {
    if (cmds[i].kind != BK_UI_DRAW_LAYOUT) continue;
    CHECK(bk_ui_draw_layout_glyphs(ui, i, NULL, 0, &ng) == BK_OK && ng > 0, 55);
    glyphs = calloc(ng, sizeof *glyphs);
    CHECK(bk_ui_draw_layout_glyphs(ui, i, glyphs, ng, &n) == BK_OK, 56);
    BkSurface *c = NULL, *d = NULL;
    CHECK(bk_surface_new(200, 120, &c) == BK_OK && bk_surface_new(200, 120, &d) == BK_OK, 77);
    CHECK(bk_ui_draw_layout_to(ui, i, c) == BK_OK, 57);
    CHECK(draw_glyphs(d, glyphs, ng, NULL, ui) == 0, 58);
    CHECK(same(c, d), 59);
    bk_surface_free(c);
    bk_surface_free(d);
    free(glyphs);
    drawn++;
  }
  CHECK(drawn >= 2, 60);
  CHECK(bk_ui_draw_layout_glyphs(ui, nc, NULL, 0, &n) == BK_ERR_INVALID, 61);
  free(cmds);
  BkFontSet *uiset = NULL;
  CHECK(bk_ui_font_set(ui, &uiset) == BK_OK && bk_font_set_family_count(uiset, &n) == BK_OK && n == 1, 62);
  bk_font_set_free(uiset);

  /* A rich text area (0.36): flat runs in, styling a range, the style of a range, undo, read back flat. */
  BkRichText *src = NULL, *back = NULL;
  const char *atext = "plain bold words";
  CHECK(bk_rich_text_new(atext, len(atext), "", 0, &src) == BK_OK, 86);
  CHECK(bk_rich_text_push_span(src, 6, 16, "font-weight: bold", 17) == BK_OK, 87);
  CHECK(bk_rich_text_push_span(src, 11, 16, "font-style: italic", 18) == BK_OK, 88);
  uint32_t area = 0;
  CHECK(bk_ui_add_rich_text_area(ui, col, src, &area) == BK_OK, 89);
  bk_rich_text_free(src);
  char got[512];
  const char *red = "color: #ff0000";
  CHECK(bk_ui_apply_text_style(ui, area, 0, 5, red, len(red)) == BK_OK, 90);
  CHECK(bk_ui_text_style_at(ui, area, 0, 5, (uint8_t *)got, sizeof got, &n) == BK_OK && n < sizeof got, 91);
  got[n] = 0;
  CHECK(strstr(got, "color: #ff0000") != NULL && strstr(got, "font-weight: 400") != NULL, 92);
  CHECK(bk_ui_text_style_at(ui, area, 0, 16, (uint8_t *)got, sizeof got, &n) == BK_OK, 93);
  got[n] = 0;
  CHECK(strstr(got, "font-weight") == NULL && strstr(got, "font-family") != NULL, 94); /* mixed weight */
  CHECK(bk_ui_clear_text_style(ui, area, 0, 16, "font-style, color", 17) == BK_OK, 95);
  CHECK(bk_ui_clear_text_style(ui, area, 0, 16, "colour", 6) == BK_ERR_INVALID, 96);
  CHECK(bk_ui_set_text_link(ui, area, 6, 10, 42) == BK_OK, 97);
  CHECK(bk_ui_rich_text(ui, area, &back) == BK_OK && back != NULL, 98);
  CHECK(bk_rich_text_span_count(back, &n) == BK_OK && n == 3, 99); /* the link, then "bold" and " words" bold */
  CHECK(bk_rich_text_span_tag(back, 0, &tag) == BK_OK && tag == 42, 100);
  bk_rich_text_free(back);
  /* Ctrl+Enter with the caret in the link opens it (0.36 2b2b). */
  BkUiEvent ev;
  while (bk_ui_poll(ui, &ev) == 1) {
  }
  CHECK(bk_ui_focus(ui, area) == BK_OK && bk_ui_set_text_selection(ui, area, 7, 7) == BK_OK, 108);
  CHECK(bk_ui_key(ui, BK_K_RETURN, 1, BK_UI_MOD_CTRL) == 1, 109);
  CHECK(bk_ui_poll(ui, &ev) == 1 && ev.kind == BK_UI_EVENT_LINK && ev.widget == area && ev.data == 42, 110);
  CHECK(bk_ui_undo(ui, area) == 1, 101); /* the link */
  CHECK(bk_ui_undo(ui, area) == 1, 102); /* the clearing */
  CHECK(bk_ui_text_style_at(ui, area, 0, 5, (uint8_t *)got, sizeof got, &n) == BK_OK, 103);
  got[n] = 0;
  CHECK(strstr(got, "color: #ff0000") != NULL, 104);
  CHECK(bk_ui_text_style_at(ui, area, 3, 2, (uint8_t *)got, sizeof got, &n) == BK_ERR_INVALID, 105);
  CHECK(bk_ui_apply_text_style(ui, label, 0, 1, red, len(red)) == BK_ERR_INVALID, 106); /* a label */
  CHECK(bk_ui_apply_text_style(ui, area, 0, 1, "colr: red", 9) == BK_ERR_INVALID, 107);
  bk_ui_free(ui);
  printf("ui text ok\n");

  /* A text layer's layout. */
  BkImgDoc *doc = NULL;
  CHECK(bk_img_doc_new(100, 50, BK_IMG_DEPTH_U8, &doc) == BK_OK, 70);
  BkImgNewLayer place = {0};
  const char *settings = "{\"text\": \"Layer text\", \"style\": \"font-size: 16px\"}";
  uint64_t id = 0;
  CHECK(bk_img_doc_add_text(doc, &place, settings, len(settings), NULL, &id) == BK_OK, 71);
  BkImgTextLayoutInfo where;
  CHECK(bk_img_doc_text_layout_handle(doc, id, &layout, &where) == BK_OK && where.shown == 1, 72);
  CHECK(where.placement[0] == 1 && where.placement[4] == 1, 73);
  CHECK(bk_layout_text(layout, (uint8_t *)buf, sizeof buf, &n) == BK_OK && n == 10 && !memcmp(buf, "Layer text", 10), 74);
  bk_layout_free(layout);
  CHECK(bk_img_doc_text_font_count(doc, id, &n) == BK_OK && n == 0, 75);
  bk_img_doc_free(doc);

  bk_surface_free(a);
  bk_surface_free(b);
  printf("text smoke ok\n");
  return 0;
}
