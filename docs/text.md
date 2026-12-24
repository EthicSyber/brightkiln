# Text

brightkiln lays text out and draws it with its own text engine: its own TrueType and OpenType reader and
rasterizer, fonts matched as CSS matches them, synthesized bold and oblique, kerning, fallback by grapheme cluster,
wrapping by Unicode's line breaking, alignment, decorations, and hit testing for carets and selections. Styles are
CSS properties, one to one, and are written as CSS declarations wherever they are text. The same engine draws the
UI's labels and text fields and the image editor's text layers, on the software renderer and the GPU alike, and
its Unicode rules (grapheme clusters, words, line breaks, terminal cell widths) are there to use on their own. It is
the same library from every language: Rust (`brightkiln::text`, `brightkiln::unicode`), C (`bk_font_set_*`,
`bk_rich_text_*`, `bk_layout_*`, `bk_unicode_*`: [C API](c-api.md#laid-out-text-font-sets-rich-text-and-layouts-035))
and Python (`brightkiln.text`, `brightkiln.unicode`: [reference](reference.md#text)). The C and Python calls run the
Rust code, so the same text and styles give the same lines, glyphs and pixels from any of them.

This guide explains how the parts fit together, with each idea shown from Rust, C and Python. Every type and option
is in the Rust documentation of `brightkiln::text` (`cargo doc --open`), which also gives the exact rules (how faces
are matched, how lines are built); [the C API's section](c-api.md#laid-out-text-font-sets-rich-text-and-layouts-035)
names every call and struct, and the [Python reference](reference.md#text) every Python name. The text_lab demo is a
complete program in each language ([Rust](../demos/text/text_lab.rs), [C](../demos/text/text_lab.c),
[Python](../demos/text/text_lab.py)): styles, wrapping and alignment, hit testing, its own glyph renderer, Unicode's
rules, UI labels and text layers, and the three write the same files byte for byte.

Every example below is run by the test suite: the Rust ones as doctests, the C ones compiled against the built
library, the Python ones in a temporary folder.

## The shape of it

| Idea | Rust | C | Python |
|---|---|---|---|
| fonts to match styles in | `FontSet` | `BkFontSet *` | `text.FontSet` |
| a style | `Style` (a field per CSS property) | CSS declaration text | `text.Style` (keywords or CSS text) |
| text with styled spans | `RichText`, `Span` | `BkRichText *` | `text.RichText`, `text.Span` |
| how to lay it out | `LayoutOptions` | option text, `{"width": 200, "align": "center"}` | keyword arguments |
| text laid out | `Layout` (`FontSet::layout`) | `BkLayout *` (`bk_font_set_layout`) | `text.Layout` (`FontSet.layout`) |
| its lines, glyphs, decorations | `Line`, `PositionedGlyph`, `DecorationRect` | `BkTextLine`, `BkTextGlyph`, `BkTextDecoration` | `text.Line`, `text.Glyph`, `text.Decoration` |
| hit testing | `offset_at`, `caret`, `selection_rects` | `bk_layout_offset_at`, `_caret`, `_selection_rects` | `Layout.offset_at`, `caret`, `selection_rects` |
| drawing | `Layout::draw`, `Canvas::draw_layout` | `bk_layout_draw`, `bk_gpu_draw_layout` | `Layout.draw` |
| a glyph's pixels | `FontSet::glyph_bitmap` | `bk_layout_glyph_bitmap` | `Layout.glyph_bitmap` |
| rich text in a UI text area (0.36) | `Ui::add_rich_text_area`, `apply_text_style` | `bk_ui_add_rich_text_area`, `bk_ui_apply_text_style` | `Ui.add_rich_text_area`, `apply_text_style` |
| positions in the text | byte offsets (`usize`) | byte offsets (`size_t`) | `str` indices |
| Unicode's rules | `brightkiln::unicode` | `bk_unicode_*` | `brightkiln.unicode` |
| errors | `TextError` | a negative code, `bk_last_error_message` | `text.TextError` (a `ValueError`) |

Rust and C count positions in UTF-8 bytes; Python counts `str` indices (code points) and converts them on the way
in and out, so `"naïve"[3:]` is `"ve"` in every Python call. A position inside a character, or past the end, is an
error in every language.

## A first example

Text with a root style and one span, laid out at a width, its lines read and drawn:

```rust
use brightkiln::text::{FontSet, LayoutOptions, RichText, Style};
use brightkiln::{Color, Surface};

let fonts = FontSet::new(); // bk_sans, built in
let mut rich = RichText::new("Hello, bold world", Style::from_css("font-size: 20px; color: #203040").unwrap());
rich.push_span(7..11, Style::from_css("font-weight: bold; text-decoration: underline").unwrap()).unwrap();
let layout = fonts.layout(&rich, &LayoutOptions::new().width(110.0));

let lines: Vec<_> = layout.lines().iter().map(|l| l.range.clone()).collect();
assert_eq!(lines, [0..12, 12..17]); // "Hello, bold " (its space hanging) and "world"
let (w, h) = layout.size();
assert!(w <= 110.0 && h > 40.0);

let mut s = Surface::new(120, 60);
s.fill(Color::new(255, 255, 255, 255));
layout.draw(&fonts, &mut s, 4, 4);
```

```python
from brightkiln import image, text
import brightkiln as bk

fonts = text.FontSet()
rich = text.RichText("Hello, bold world", "font-size: 20px; color: #203040")
rich.push_span(7, 11, text.Style(font_weight="bold", text_decoration_line="underline"))
layout = fonts.layout(rich, width=110)
assert [(l.start, l.end) for l in layout.lines()] == [(0, 12), (12, 17)]
w, h = layout.size
assert w <= 110 and h > 40

s = bk.Surface((120, 60))
s.fill((255, 255, 255))
layout.draw(s, 4, 4)
image.save(s, "hello.png")
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkFontSet *fonts = NULL;
  BkRichText *rich = NULL;
  BkLayout *layout = NULL;
  const char *text = "Hello, bold world", *root = "font-size: 20px; color: #203040";
  const char *bold = "font-weight: bold; text-decoration: underline", *options = "{\"width\": 110}";
  if (bk_font_set_new(&fonts) || bk_rich_text_new(text, strlen(text), root, strlen(root), &rich)) return 1;
  if (bk_rich_text_push_span(rich, 7, 11, bold, strlen(bold))) return 2;
  if (bk_font_set_layout(fonts, rich, options, strlen(options), &layout)) return 3;
  bk_rich_text_free(rich); /* the layout owns copies of the text and the set */
  bk_font_set_free(fonts);

  BkTextLine lines[4];
  size_t n = 0;
  if (bk_layout_lines(layout, lines, 4, &n) || n != 2 || lines[0].end != 12) return 4;
  BkSurface *s = NULL;
  bk_surface_new(120, 60, &s);
  bk_surface_fill(s, 0xffffffffu);
  if (bk_layout_draw(layout, s, 4, 4)) return 5;
  bk_surface_free(s);
  bk_layout_free(layout);
  return 0;
}
```

A layout is a snapshot: it owns its text and (from C and Python) a copy of the set, so changing the rich text
afterwards changes nothing until it is laid out again. Laying out again at another width or alignment without
shaping again is `relayout` (and `set_width`, the quick way to rewrap).

## Font sets

A font set holds the fonts styles can name, grouped in families. A new set holds bk_sans (family `bk_sans`), which
`sans-serif` names. Fonts come in as a file's bytes (every face of a `.ttf`, `.otf` or collection), each face under
the family its `name` table gives or a family name of yours; several faces of one family (regular, bold, italic,
condensed) are told apart by their weight, style and width, as CSS tells them apart.

- **Families in a style** are tried in order: named families as the set names them (ASCII case-insensitively),
  generic ones (`serif`, `monospace`, `cursive`, `system-ui`, ...) as the set maps them (`set_generic`; unmapped
  ones give the default family, bk_sans until `set_default_family` says otherwise), then the set's fallback families
  (`push_fallback`), then bk_sans.
- **A face per family** is matched by CSS Fonts 4's rules: the nearest width, then the style (italic tries italic,
  then oblique, then normal), then the nearest weight.
- **A face per grapheme cluster**: each cluster takes the first face that has every character of it, so text in a
  font without Greek falls back to the next family for its Greek words alone. A cluster no face has draws the
  first family's `.notdef` glyph.
- **Synthesized styles**: italic or oblique asked of a family with only upright faces shears the outlines by 14°
  (or the oblique angle asked); a weight of 600 or more asked of a family whose nearest face is 500 or lighter
  emboldens them, as FreeType does. bk_sans has one face, so its bold and italic are always synthesized.

```rust
use brightkiln::text::{FontSet, Generic, LayoutOptions, RichText, Style};
use brightkiln::Font;

let mut fonts = FontSet::new();
// Any TrueType or OpenType file's bytes; here bk_sans's own, under a family name of our choosing.
let ids = fonts.add_bytes(Font::builtin_bytes()).unwrap();
assert_eq!(ids.len(), 1); // one face, named by its file: "bk_sans" again
assert_eq!(fonts.families(), ["bk_sans"]);
let face = fonts.face(ids[0]).unwrap().clone();
fonts.add_as(face, "Brand").unwrap();
assert!(fonts.set_generic(Generic::Serif, "Brand"));
assert!(!fonts.push_fallback("Missing")); // false: no such family

let rich = RichText::new("Kiln", Style::from_css("font-family: Missing, serif; font-weight: bold").unwrap());
let layout = fonts.layout(&rich, &LayoutOptions::new());
let g = &layout.glyphs()[0];
assert_eq!(fonts.family_of(g.face_id), "Brand"); // Missing is skipped, serif gives Brand
assert!(g.synthesis.bold); // bk_sans has no bold face
```

```python
from brightkiln import text
import brightkiln as bk

fonts = text.FontSet()
fonts.add(bk.Font.builtin_data(), family="Brand")   # bytes, or a path to a .ttf, .otf or .ttc
fonts.add("DejaVuSans.ttf")                          # under its own family name
assert fonts.families == ["bk_sans", "Brand", "DejaVu Sans"]
fonts.set_generic("serif", "DejaVu Sans")
fonts.push_fallback("DejaVu Sans")                   # for what bk_sans and Brand lack

layout = fonts.layout(text.RichText("Kiln ℵ", "font-family: Brand"))
faces = [g.face for g in layout.glyphs()]
assert faces[0] == 1 and faces[-1] == 2              # ℵ (U+2135) from DejaVu Sans, the rest from Brand
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkFontSet *fonts = NULL;
  if (bk_font_set_new(&fonts)) return 1;
  size_t len = 0;
  const uint8_t *data = bk_font_builtin_data(&len);   /* any font file's bytes */
  uint32_t first = 0, count = 0;
  if (bk_font_set_add_bytes(fonts, data, len, "Brand", 5, &first, &count) || first != 1 || count != 1) return 2;
  if (bk_font_set_set_generic(fonts, "serif", 5, "Brand", 5)) return 3;
  size_t families = 0;
  char name[64];
  size_t name_len = 0;
  if (bk_font_set_family_count(fonts, &families) || families != 2) return 4;
  if (bk_font_set_family(fonts, 1, (uint8_t *)name, sizeof name, &name_len) || name_len != 5) return 5;
  if (bk_font_set_push_fallback(fonts, "Missing", 7) == 0) return 6;   /* no such family: an error */
  bk_font_set_free(fonts);
  return 0;
}
```

Copies of a set (`clone` in Rust and C, `copy` in Python) share its cache of glyph bitmaps, so a program can keep
one set per window or per thread without rasterizing every glyph again.

## Styles as CSS

A style has one field per CSS property, each set or left to inherit, and computes as CSS computes it inside its
parent:

| Property | Values | Initial | Inherited |
|---|---|---|---|
| `font-family` | names (quoted or not) and generic families, in order | `sans-serif` (bk_sans) | yes |
| `font-size` | `px`, `em` | 16px | yes |
| `font-weight` | 1 to 1000, `normal`, `bold`, `bolder`, `lighter` | 400 | yes |
| `font-style` | `normal`, `italic`, `oblique` with an angle | `normal` | yes |
| `font-stretch` | 50% to 200% and the keywords | 100% | yes |
| `color` | `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `color(srgb …)`, the 148 named colours, `transparent` | black | yes |
| `line-height` | `normal`, a number (a factor), `px`, `em` | `normal` | yes |
| `letter-spacing` | `normal`, `px`, `em` | 0 | yes (as pixels) |
| `text-decoration-line` | `none`, `underline`, `overline`, `line-through` (any of the three) | `none` | no |
| `text-decoration-color` | a colour, `currentcolor` | `currentcolor` | no |
| `text-decoration-style` | `solid`, `double`, `dotted`, `dashed`, `wavy` | `solid` | no |
| `text-decoration-thickness` | `auto`, `from-font`, `px`, `em` | `auto` | no |

`text-decoration` is the shorthand of the four. As in CSS, decorations are not inherited but drawn across the whole
span that sets them, nested spans included, each in its own colour and style.

Styles are read strictly: an unknown property, a value out of range or a missing `;` between declarations is an
error with its byte offset, not a declaration dropped. (Web pages' lenient CSS comes with Web Kiln.) Every style
writes back as its **normal form**: longhands in a fixed order, numbers as the shortest decimals that read back,
colours as `#rrggbb` or `#rrggbbaa` when each channel is a whole number of 255ths, else `color(srgb r g b / a)`. Two
styles that mean the same have the same normal form.

```rust
use brightkiln::text::{FontWeight, Style};

let s = Style::from_css("color: rgb(255 0 0); text-decoration: underline wavy; font-weight: bold").unwrap();
assert_eq!(s.font_weight, Some(FontWeight::bold()));
let normal = "font-weight: 700; color: #ff0000; text-decoration-line: underline; text-decoration-style: wavy; \
              text-decoration-thickness: auto"; // the shorthand sets every longhand it has
assert_eq!(s.to_css(), normal);
let built = Style::new().size_px(24.0).weight(FontWeight::bold());
assert_eq!(built.to_css(), "font-size: 24px; font-weight: 700");
let err = Style::from_css("font-size: 24px; colour: red").unwrap_err();
assert!(err.message().contains("colour"));
```

```python
from brightkiln import text

s = text.Style(color=(1, 0, 0), text_decoration="underline wavy", font_weight="bold")
assert s.to_css() == ("font-weight: 700; color: #ff0000; text-decoration-line: underline; "
                      "text-decoration-style: wavy; text-decoration-thickness: auto")
assert s.weight == 700 and s.color == (1.0, 0.0, 0.0, 1.0)
assert text.Style.from_css("font-size: 1.5em").font_size == "1.5em"
assert text.Style(font_size=24).size_px == 24.0
try:
    text.Style.from_css("font-size: 24px; colour: red")
except text.TextError as e:
    assert "colour" in str(e)
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const char *css = "color: rgb(255 0 0); text-decoration: underline wavy; font-weight: bold";
  char out[256];
  size_t len = 0;
  if (bk_text_css_normalize(css, strlen(css), (uint8_t *)out, sizeof out, &len)) return 1;
  const char *want = "font-weight: 700; color: #ff0000; text-decoration-line: underline; "
                     "text-decoration-style: wavy; text-decoration-thickness: auto";
  if (len != strlen(want) || memcmp(out, want, len) != 0) return 2;
  const char *bad = "font-size: 24px; colour: red";
  if (bk_text_css_normalize(bad, strlen(bad), (uint8_t *)out, sizeof out, &len) != BK_ERR_INVALID) return 3;
  return 0;
}
```

## Rich text

Rich text is text, a root style and spans: byte ranges (`str` ranges in Python) with styles, nesting as elements
nest in HTML. A span is apart from, inside or around each span already there; one crossing another is an error,
and one with the same range as another is inside it, overriding it. Each piece of text takes the styles of the
spans around it, innermost last, over the root.

Editing keeps the spans where an editor would keep them: `replace_range` moves span edges after the edit by its
change in length, an edge inside the replaced text goes to the new text's end (so typing at a span's end extends
it), and a span left empty is removed.

```rust
use brightkiln::text::{RichText, Style};

let mut rich = RichText::new("one two three", Style::from_css("font-size: 18px").unwrap());
rich.push_span(4..13, Style::from_css("color: navy").unwrap()).unwrap(); // "two three"
rich.push_span(4..7, Style::from_css("font-style: italic").unwrap()).unwrap(); // "two", inside it
assert!(rich.push_span(0..6, Style::new()).is_err()); // crosses the navy span

rich.replace_range(7..7, "-ish").unwrap(); // typed at the italic span's end: both spans take it
rich.replace_range(0..4, "").unwrap(); // "one " deleted: the spans move back
assert_eq!(rich.text(), "two-ish three");
let spans: Vec<_> = rich.spans().iter().map(|s| s.range.clone()).collect();
assert_eq!(spans, [0..13, 0..7]);
let runs = rich.style_runs(); // the text cut where its computed style changes
assert_eq!(runs.len(), 2); // "two-ish" (navy, italic) and " three" (navy)
```

```python
from brightkiln import text

rich = text.RichText("one two three", "font-size: 18px")
rich.push_span(4, 13, "color: navy")
rich.push_span(4, 7, text.Style(font_style="italic"))
rich.replace_range(7, 7, "-ish")      # typed at the italic span's end: both spans take it
rich.replace_range(0, 4, "")          # "one " deleted: the spans move back
assert rich.text == "two-ish three"
assert [(s.start, s.end) for s in rich.spans] == [(0, 13), (0, 7)]
assert rich.spans[0].style.to_css() == "color: #000080"   # named colours read back as hex
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(text) (text), strlen(text)

int main(void) {
  BkRichText *rich = NULL;
  if (bk_rich_text_new(S("one two three"), S("font-size: 18px"), &rich)) return 1;
  if (bk_rich_text_push_span(rich, 4, 13, S("color: navy"))) return 2;            /* "two three" */
  if (bk_rich_text_push_span(rich, 4, 7, S("font-style: italic"))) return 3;      /* "two", inside it */
  if (bk_rich_text_push_span(rich, 0, 6, S("")) != BK_ERR_INVALID) return 4;      /* crosses the navy span */

  if (bk_rich_text_replace_range(rich, 7, 7, S("-ish"))) return 5;                /* typed at the italic span's end */
  if (bk_rich_text_replace_range(rich, 0, 4, S(""))) return 6;                    /* "one " deleted: the spans move back */
  uint8_t text[32], css[64];
  size_t n = 0, start = 0, end = 0;
  bk_rich_text_text(rich, text, sizeof text, &n);
  if (n != 13 || memcmp(text, "two-ish three", 13)) return 7;
  if (bk_rich_text_span(rich, 1, &start, &end, css, sizeof css, &n) || start != 0 || end != 7) return 8;
  bk_rich_text_free(rich);
  return 0;
}
```

### Tags and links

A span can carry a tag (0.36): a number of your own, 0 for none, that layout ignores and hit testing reports.
`Layout::span_at` (`bk_layout_span_at`, `Layout.span_at`) gives the innermost tagged span under a point, with its
whole range: the grapheme cluster whose box holds the point, then the tagged spans holding that cluster. Keep what a
tag stands for (a URL, an action) in a table of your own. In a UI label a tagged span is a link (see "UI labels and
text fields"); web documents map `<a href>` onto tags the same way.

```rust
use brightkiln::text::{Affinity, FontSet, LayoutOptions, RichText, Style};

let mut rich = RichText::new("Read the guide or the FAQ.", Style::from_css("font-size: 16px").unwrap());
rich.push_tagged_span(9..14, Style::from_css("text-decoration: underline").unwrap(), 1).unwrap(); // "guide"
rich.push_tagged_span(22..25, Style::new(), 2).unwrap(); // "FAQ", untouched by its tag
let layout = FontSet::new().layout(&rich, &LayoutOptions::new());
let c = layout.caret(23, Affinity::Downstream); // just inside "FAQ"
let hit = layout.span_at(c.x + 1.0, c.y + c.h / 2.0).unwrap();
assert_eq!((hit.tag, hit.range), (2, 22..25));
assert!(layout.span_at(1.0, c.y + c.h / 2.0).is_none()); // "Read": no tag
```

```python
from brightkiln import text

rich = text.RichText("Read the guide or the FAQ.", "font-size: 16px")
rich.push_span(9, 14, "text-decoration: underline", tag=1)  # "guide"
rich.push_span(22, 25, "", tag=2)  # "FAQ", untouched by its tag
layout = text.FontSet().layout(rich)
c = layout.caret(23)
assert layout.span_at(c.x + 1, c.y + c.h / 2) == text.TaggedSpan(2, 22, 25)
assert layout.span_at(1, c.y + c.h / 2) is None
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkFontSet *set = NULL;
  BkRichText *rich = NULL;
  BkLayout *layout = NULL;
  const char *t = "Read the guide or the FAQ.", *css = "font-size: 16px";
  if (bk_font_set_new(&set) || bk_rich_text_new(t, strlen(t), css, strlen(css), &rich)) return 1;
  if (bk_rich_text_push_span_tagged(rich, 9, 14, "text-decoration: underline", 26, 1)) return 2;
  if (bk_rich_text_push_span_tagged(rich, 22, 25, NULL, 0, 2)) return 3;
  if (bk_font_set_layout(set, rich, NULL, 0, &layout)) return 4;
  BkTextRect c;
  bk_layout_caret(layout, 23, BK_TEXT_DOWNSTREAM, &c);
  uint64_t tag = 0;
  size_t start = 0, end = 0;
  if (bk_layout_span_at(layout, c.x + 1, c.y + c.h / 2, &tag, &start, &end) != 1) return 5;
  if (tag != 2 || start != 22 || end != 25) return 6;
  if (bk_layout_span_at(layout, 1, c.y + c.h / 2, NULL, NULL, NULL) != 0) return 7;
  bk_layout_free(layout);
  bk_rich_text_free(rich);
  bk_font_set_free(set);
  return 0;
}
```

## Layouts

A layout is rich text broken into lines as CSS lays out a block of inline text with `white-space: pre-wrap` and
`overflow-wrap: anywhere`:

- **Width**: lines wrap at Unicode's line break opportunities (UAX #14) to fit the width; a word too long for a line
  is cut between grapheme clusters. Without a width, lines end only at line breaks.
- **White space** is kept. `\n` (and CR, CR LF, U+2028 and the other mandatory breaks) ends a line; text ending in
  one has an empty last line, as an editor shows it. Spaces at the end of a wrapped line hang past its width and are
  not counted when it is aligned. Tabs go to stops every `tab_size` spaces (8 unless set).
- **Alignment**: start, end, center or justify (the room left on each wrapped line spread over its spaces, or
  between its grapheme clusters when it has none; the last line, and lines ending in a line break, stay at the
  start). Without a width, lines align in the widest one.
- **Line boxes** follow CSS's inline model: each piece of text adds its font's ascent and descent and half its
  leading above and below, with `line-height: normal` taking each face's own line gap; the root style's strut is on
  every line, so a line of small text keeps the root's height.
- **Kerning** from the font's GPOS or `kern` table, for the script of each run, and taken back at line ends.
- **Letter spacing** goes between grapheme clusters, not after a line's last.

A layout's positions are pixels from the top-left corner of its first line box, y down. Each `Line` has its byte
range (hanging white space and its line break included), its box (`top`, `height`), its `baseline`, where its text
starts (`x`) and its `width` (without the hanging white space, given as `hanging`), and how it ends (a wrap, a line
break, or the end of the text).

```rust
use brightkiln::text::{Align, FontSet, LayoutOptions, LineEnd, RichText, Style};

let fonts = FontSet::new();
let rich = RichText::new("Kilns fire clay into\nstoneware.", Style::from_css("font-size: 16px").unwrap());
let mut layout = fonts.layout(&rich, &LayoutOptions::new().width(100.0).align(Align::Justify));
let ends: Vec<LineEnd> = layout.lines().iter().map(|l| l.end).collect();
assert_eq!(ends, [LineEnd::Wrap, LineEnd::Break, LineEnd::End]);
let first = &layout.lines()[0];
assert!((first.x + first.width - 100.0).abs() < 1e-3); // a justified line reaches the edge
assert!(first.hanging > 0.0); // its last space hangs

layout.relayout(&fonts, &LayoutOptions::new().align(Align::Center)); // no width: lines break at "\n" only
assert_eq!(layout.lines().len(), 2);
let (w, _) = layout.size();
let l = &layout.lines()[1];
assert!((l.x - (w - l.width) / 2.0).abs() < 1e-3);
```

```python
from brightkiln import text

fonts = text.FontSet()
rich = text.RichText("Kilns fire clay into\nstoneware.", "font-size: 16px")
layout = fonts.layout(rich, width=100, align="justify")
assert [l.ends for l in layout.lines()] == ["wrap", "break", "end"]
first = layout.lines()[0]
assert abs(first.x + first.width - 100) < 1e-3 and first.hanging > 0
layout.relayout(width=None, align=text.Align.CENTER)
assert len(layout.lines()) == 2
layout.set_width(60)                      # rewrap only
assert len(layout.lines()) > 2
```

```c
#include <math.h>
#include <string.h>
#include "brightkiln.h"

#define S(text) (text), strlen(text)

int main(void) {
  BkFontSet *fonts = NULL;
  BkRichText *rich = NULL;
  BkLayout *layout = NULL;
  if (bk_font_set_new(&fonts) || bk_rich_text_new(S("Kilns fire clay into\nstoneware."), S("font-size: 16px"), &rich)) return 1;
  if (bk_font_set_layout(fonts, rich, S("{\"width\": 100, \"align\": \"justify\"}"), &layout)) return 2;
  BkTextLine l[8];
  size_t n = 0;
  if (bk_layout_lines(layout, l, 8, &n) || n != 3) return 3;
  if (l[0].end_kind != BK_TEXT_LINE_WRAP || l[1].end_kind != BK_TEXT_LINE_BREAK || l[2].end_kind != BK_TEXT_LINE_END) return 4;
  if (fabsf(l[0].x + l[0].width - 100) >= 1e-3f || l[0].hanging <= 0) return 5;   /* justified; its last space hangs */

  /* no width (below 0): lines break at "\n" only */
  if (bk_layout_relayout(layout, S("{\"align\": \"center\"}")) || bk_layout_set_width(layout, -1)) return 6;
  if (bk_layout_lines(layout, l, 8, &n) || n != 2) return 7;
  if (bk_layout_set_width(layout, 60) || bk_layout_lines(layout, l, 8, &n) || n <= 2) return 8;   /* rewrap only */
  bk_layout_free(layout);
  bk_rich_text_free(rich);
  bk_font_set_free(fonts);
  return 0;
}
```

## Hit testing: carets and selections

Hit testing goes by grapheme cluster, the unit a reader sees as one character: `e` with a combining accent, a flag,
a family emoji, a Hangul syllable. `offset_at(x, y)` gives the nearest cluster boundary to a point (the line by y,
then the boundary by x); `caret(offset, affinity)` the rectangle of a caret there, one pixel wide and as tall as the
line box; `selection_rects(range)` a rectangle per line (a selection going on past a line's end covers its
hanging white space and its line break).

At a wrap point one offset is both the end of a line and the start of the next. The **affinity** says which:
downstream (the default) is the next line's start, upstream the line before's end. `offset_at` past the end of a
wrapped line gives upstream, so a caret placed by a click there stays on the line clicked.

```rust
use brightkiln::text::{Affinity, FontSet, LayoutOptions, RichText, Style};

let fonts = FontSet::new();
let text = "naïve café\u{301} 🇳🇴 flags";
let layout = fonts.layout(&RichText::new(text, Style::new().size_px(20.0)), &LayoutOptions::new().width(120.0));
let wrap = layout.lines()[0].range.end;
assert!(layout.lines().len() > 1);

let (at, affinity) = layout.offset_at(1000.0, 5.0); // far right of the first line
assert_eq!((at, affinity), (wrap, Affinity::Upstream));
let end_of_first = layout.caret(wrap, Affinity::Upstream);
let start_of_next = layout.caret(wrap, Affinity::Downstream);
assert!(end_of_first.y < start_of_next.y);

let flag = text.find('🇳').unwrap();
let (hit, _) = layout.offset_at(layout.caret(flag, Affinity::Downstream).x + 2.0, 30.0);
assert!(hit == flag || hit == flag + 8); // a flag is one cluster of 8 bytes: never inside it
assert_eq!(layout.selection_rects(0..text.len()).len(), layout.lines().len());
```

```python
from brightkiln import text

s = "naïve café́ 🇳🇴 flags"
layout = text.FontSet().layout(text.RichText(s, "font-size: 20px"), width=120)
wrap = layout.lines()[0].end
assert layout.offset_at(1000, 5) == (wrap, text.Affinity.UPSTREAM)
flag = s.index("🇳")
hit, _ = layout.offset_at(layout.caret(flag).x + 2, 30)
assert hit in (flag, flag + 2)                     # str indices: the flag is two code points
assert len(layout.selection_rects(0, len(s))) == len(layout.lines())
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkFontSet *fonts = NULL;
  BkRichText *rich = NULL;
  BkLayout *layout = NULL;
  const char *text = "Carets sit between grapheme clusters", *root = "font-size: 20px", *opt = "{\"width\": 120}";
  if (bk_font_set_new(&fonts) || bk_rich_text_new(text, strlen(text), root, strlen(root), &rich)) return 1;
  if (bk_font_set_layout(fonts, rich, opt, strlen(opt), &layout)) return 2;
  BkTextLine lines[8];
  size_t n = 0;
  if (bk_layout_lines(layout, lines, 8, &n) || n < 2) return 3;
  size_t at = 0;
  uint32_t affinity = 0;
  if (bk_layout_offset_at(layout, 1000.0f, 5.0f, &at, &affinity)) return 4;
  if (at != lines[0].end || affinity != BK_TEXT_UPSTREAM) return 5;
  BkTextRect up, down, rects[8];
  bk_layout_caret(layout, at, BK_TEXT_UPSTREAM, &up);
  bk_layout_caret(layout, at, BK_TEXT_DOWNSTREAM, &down);
  if (!(up.y < down.y)) return 6;
  if (bk_layout_selection_rects(layout, 0, strlen(text), rects, 8, &n) || n < 2) return 7;
  bk_layout_free(layout);
  bk_rich_text_free(rich);
  bk_font_set_free(fonts);
  return 0;
}
```

## Drawing

`draw` puts a layout onto a `Surface` with its top-left corner at a pixel: underlines and overlines first, then the
glyphs, then line-throughs, each blended in its colour. Glyph pens go to the nearest quarter pixel and baselines to
whole pixels, as the UI's text goes, so text drawn through a layout and text drawn by `Font::draw` in bk_sans are the
same pixels. On the GPU, `Canvas::draw_layout` (`bk_gpu_draw_layout`, `Layout.draw` given a `gpu.Canvas`) draws the
same pixels from an atlas of the same bitmaps.

Decorations' places come from the font of the span that sets them: the underline at the `post` table's position
and thickness, the line-through at `OS/2`'s strikeout, the overline at the ascent. Solid, double and dashed lines
are snapped to whole pixels; dotted and wavy ones are antialiased. Lines and glyphs that cannot reach the target are
skipped before they are looked at, so drawing a few visible lines of a long layout costs only those lines.

![Decoration styles in bk_sans: solid, double, dotted, dashed and wavy underlines, an overline and a line-through](images/text/decorations.png)

## Drawing your own glyphs

A renderer of your own (a game's sprite batcher, a different GPU API) can draw exactly what brightkiln draws from
the layout's glyphs and their bitmaps. Each glyph gives its face, glyph id, size, synthesis and colour, and its pen
rounded as brightkiln rounds it (a whole pixel and a quarter, and the baseline's row). Its bitmap is coverage, 0 to
255, placed `left` pixels right of the pen and `top` pixels above the baseline: blend the glyph's colour with its
alpha times the coverage, and you draw what `draw` draws. Bitmaps come from the set's cache; key a cache of your own
(textures in an atlas) by the face's uid, the glyph, the size, the quarter and the synthesis. Decorations are
rectangles (`DecorationRect`: a line, its kind, style, colour, x span, top and thickness); the module documentation
gives the shapes of dotted, dashed, double and wavy ones.

```rust
use brightkiln::text::{FontSet, LayoutOptions, RichText, Style};
use brightkiln::{Color, Surface};

let fonts = FontSet::new();
let rich = RichText::new("Own glyphs", Style::from_css("font-size: 22px; color: #a03010").unwrap());
let layout = fonts.layout(&rich, &LayoutOptions::new());
let (x, y) = (3, 2);

let mut mine = Surface::new(120, 32);
for g in layout.glyphs() {
    let pen = g.pen_at(x as f32, y as f32);
    let b = fonts.glyph_bitmap(g, pen.quarter);
    let c = g.color.map(|v| (v * 255.0).round() as u32);
    for row in 0..b.height() {
        for col in 0..b.width() {
            let cov = u32::from(b.coverage()[row * b.width() + col]);
            if cov > 0 {
                let t = c[3] * cov + 128;
                let a = ((t + (t >> 8)) >> 8) as u8; // alpha times coverage, rounded
                let px = (pen.x + i64::from(b.left()) + col as i64) as i32;
                let py = (pen.baseline - i64::from(b.top()) + row as i64) as i32;
                mine.set(px, py, Color::new(c[0] as u8, c[1] as u8, c[2] as u8, a));
            }
        }
    }
}
let mut theirs = Surface::new(120, 32);
layout.draw(&fonts, &mut theirs, x, y);
assert_eq!(mine.as_bytes(), theirs.as_bytes());
```

```python
from brightkiln import text
import brightkiln as bk

layout = text.FontSet().layout(text.RichText("Own glyphs", "font-size: 22px; color: #a03010"))
mine, theirs = bk.Surface((120, 32)), bk.Surface((120, 32))


def mul255(a, b):
    t = a * b + 128
    return (t + (t >> 8)) >> 8


for g in layout.glyphs():                       # pens for a layout drawn at (0, 0)
    b = layout.glyph_bitmap(g)
    r, gr, bl, a = (round(v * 255) for v in g.color)
    for row in range(b.height):
        for col in range(b.width):
            cov = b.coverage[row * b.width + col]
            if cov:
                mine.set_at((g.pen_x + b.left + col, g.pen_y - b.top + row), (r, gr, bl, mul255(a, cov)))
layout.draw(theirs)
assert mine.to_bytes() == theirs.to_bytes()
```

```c
#include <math.h>
#include <string.h>
#include "brightkiln.h"

#define S(text) (text), strlen(text)

int main(void) {
  BkFontSet *fonts = NULL;
  BkRichText *rich = NULL;
  BkLayout *layout = NULL;
  BkSurface *mine = NULL, *theirs = NULL;
  if (bk_font_set_new(&fonts) || bk_rich_text_new(S("Own glyphs"), S("font-size: 22px; color: #a03010"), &rich)) return 1;
  if (bk_font_set_layout(fonts, rich, NULL, 0, &layout)) return 2;
  if (bk_surface_new(120, 32, &mine) || bk_surface_new(120, 32, &theirs)) return 3;

  BkTextGlyph glyphs[32];
  size_t count = 0;
  static uint8_t coverage[64 * 64];
  if (bk_layout_glyphs(layout, glyphs, 32, &count) || count > 32) return 4;
  for (size_t i = 0; i < count; i++) {                 /* pens for a layout drawn at (0, 0) */
    const BkTextGlyph *g = &glyphs[i];
    BkTextGlyphBitmap b;
    if (bk_layout_glyph_bitmap(layout, g, coverage, sizeof coverage, &b)) return 5;
    uint32_t c[4];
    for (int k = 0; k < 4; k++) c[k] = (uint32_t)roundf(g->color[k] * 255);
    for (uint32_t row = 0; row < b.height; row++)
      for (uint32_t col = 0; col < b.width; col++) {
        uint32_t t = c[3] * coverage[row * b.width + col] + 128;
        uint32_t a = (t + (t >> 8)) >> 8;              /* alpha times coverage, rounded */
        if (a) bk_surface_set_pixel(mine, g->pen_x + b.left + (int32_t)col, g->pen_y - b.top + (int32_t)row,
                                    c[0] << 24 | c[1] << 16 | c[2] << 8 | a);
      }
  }
  if (bk_layout_draw(layout, theirs, 0, 0)) return 6;
  int same = memcmp(bk_surface_pixels(mine), bk_surface_pixels(theirs), 120 * 32 * 4) == 0;
  bk_surface_free(theirs);
  bk_surface_free(mine);
  bk_layout_free(layout);
  bk_rich_text_free(rich);
  bk_font_set_free(fonts);
  return same ? 0 : 7;
}
```

The UI's laid-out lines give their glyphs the same way (`bk_ui_draw_layout_glyphs`,
`Ui.draw_layout_glyphs`), already placed where the UI draws them.

## Unicode text

The rules the engine uses are there for any text, from Unicode 17.0's tables built into brightkiln:

- **Grapheme clusters** (UAX #29): what a reader sees as one character, for carets, deleting and cutting text.
- **Words** (UAX #29's default rules): word segments and boundaries, for moving and selecting by word; `don't`,
  `3.14` and `foo_bar` are one word, runs of spaces one segment, each ideograph its own word.
- **Line breaks** (UAX #14): where a line may end, and where it must.
- **Cell widths** for terminals: 0, 1 or 2 cells per cluster (East Asian wide characters, emoji presentation), with
  ambiguous characters narrow or wide as asked, and one character as `wcwidth` counts it.
- **Normalization** (UAX #15, 0.36): one spelling for text that can be written in several. `é` is one character or
  `e` and a combining accent; they look the same and compare as different. NFC puts letters and marks together where
  Unicode has the whole character, NFD takes them apart, and both put marks in one order: compare two texts (or use
  one as a key) in the same form. Text already in the form comes back as it was. The compatibility forms (`ﬁ` to `fi`)
  are not here.
- **Finding text** (0.36): where one text is in another, whatever the case (Unicode's full case folding: `ß` and `SS`
  match) and however accents were typed. A match starts and ends between grapheme clusters (`e` does not find `é`,
  `ss` finds `ß`, `s` does not), and with *whole word* at word boundaries too: `can` is not in `can't`, nor `foo` in
  `foo.bar` or `foo_bar`, as each is one word. Matches do not overlap, and the time taken is in proportion to the text.
  Folding alone (`fold_case`) makes keys to compare or look up text by.
- **Properties**: a character's script (ISO 15924), general category, East Asian width and combining class.

```rust
use brightkiln::unicode::{self, AmbiguousWidth, BreakKind, FindOptions};

let s = "e\u{301}👍🏽 日本 don't";
let clusters: Vec<&str> = unicode::graphemes(s).collect();
assert_eq!(clusters[..2], ["e\u{301}", "👍🏽"]);
let words: Vec<&str> = unicode::word_segments(s).filter(|w| unicode::is_word_like(w)).collect();
assert_eq!(words, ["e\u{301}", "日", "本", "don't"]);
let breaks: Vec<_> = unicode::line_breaks("a b\nc").map(|b| (b.offset, b.kind)).collect();
assert_eq!(breaks, [(2, BreakKind::Allowed), (4, BreakKind::Mandatory), (5, BreakKind::Mandatory)]);
assert_eq!(unicode::str_width("日本 ok", AmbiguousWidth::Narrow), 7);
assert_eq!(unicode::nfc("e\u{301}"), "é");
assert!(unicode::nfd("é") == "e\u{301}" && unicode::is_nfc("café"));
let t = "Straße, STRASSE, can't";
let found: Vec<&str> = unicode::find(t, "strasse", FindOptions::default()).map(|r| &t[r]).collect();
assert_eq!(found, ["Straße", "STRASSE"]);
assert_eq!(unicode::find(t, "can", FindOptions { whole_word: true, ..Default::default() }).next(), None);
assert_eq!(unicode::fold_case("ΣΊΣΥΦΟΣ"), "σίσυφοσ");
assert_eq!(unicode::script('Ж').code(), "Cyrl");
assert_eq!(unicode::general_category('5').abbr(), "Nd");
```

```python
from brightkiln import unicode

s = "é👍🏽 日本 don't"
assert unicode.graphemes(s)[:2] == ["é", "👍🏽"]
assert [w for w, word_like in unicode.words(s) if word_like] == ["é", "日", "本", "don't"]
assert unicode.line_breaks("a b\nc") == [(2, False), (4, True), (5, True)]
assert unicode.width("日本 ok") == 7 and unicode.char_width("é") == 1
assert (unicode.script("Ж"), unicode.general_category("5"), unicode.east_asian_width("日")) == ("Cyrl", "Nd", "W")
assert unicode.nfc("e\u0301") == "é" and unicode.nfd("é") == "e\u0301" and unicode.is_nfc("café")
t = "Straße, STRASSE, can't"
assert [t[a:b] for a, b in unicode.find_all(t, "strasse")] == ["Straße", "STRASSE"]
assert unicode.find_all(t, "can", whole_word=True) == [] and unicode.fold_case("ΣΊΣΥΦΟΣ") == "σίσυφοσ"
assert unicode.next_grapheme_boundary("e\u0301x", 0) == 2      # str indices
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const char *s = "e\xcc\x81 \xe6\x97\xa5\xe6\x9c\xac ok"; /* "é 日本 ok", the é decomposed */
  size_t len = strlen(s), bounds[16], n = 0, width = 0;
  if (bk_unicode_graphemes(s, len, bounds, 16, &n) || bounds[1] != 3) return 1;   /* e + U+0301 is one */
  if (bk_unicode_width(s, len, 0, &width) || width != 9) return 2;
  BkUnicodeBreak breaks[8];
  if (bk_unicode_line_breaks(s, len, breaks, 8, &n) || !breaks[n - 1].mandatory) return 3;
  char script[8];
  size_t script_len = 0;
  if (bk_unicode_script(0x416, (uint8_t *)script, sizeof script, &script_len) || memcmp(script, "Cyrl", 4)) return 4;
  uint8_t nfc[8];
  if (bk_unicode_nfc(s, 3, nfc, sizeof nfc, &n) || n != 2 || memcmp(nfc, "\xc3\xa9", 2)) return 5;   /* é as one */
  BkFindMatch found[4];
  if (bk_unicode_find(s, len, "OK", 2, 0, found, 4, &n) || n != 1 || found[0].end != len) return 6;
  return 0;
}
```

## UI labels and text fields

The UI lays its text out with the same engine. Each `Ui` has a font set holding bk_sans and the fonts registered
with it (each a family of its own; `font_set` gives a copy for laying text out as the UI does). A label draws as
plain text until it needs more:

- **Wrapping**: `set_wrap_width` wraps at a fixed width (the label asks for that width), or `set_wrap` wraps at the
  width the UI's layout gives the label (measured again after arranging).
- **Alignment**: `set_text_align` (start, end, center, justify), also for text inputs and text areas.
- **Too much text**: `set_text_overflow` clips (the default) or cuts with an ellipsis at a grapheme cluster
  boundary; `set_max_lines` limits the lines shown; `is_truncated` says whether all of the text showed, for a
  tooltip.
- **Rich labels**: `add_rich_label` and `set_rich_text` show rich text's spans over the label's font, size and line
  height; text without a colour of its own takes the theme's.
- **Links** (0.36): a rich label's tagged spans are links, in the theme's `link` colour (`link_hover` under the
  pointer) where their style sets no colour. Over one the cursor is the hand and `hovered_link` gives the label and
  the tag; a click on it, or Enter (Space, accept) while it has the keyboard focus, queues
  `UiEventKind::LinkActivated { tag }` (`BK_UI_EVENT_LINK`, Python's `"link"` with `tag`). A label with links
  takes the focus, and Tab walks its links before moving on.
- **Text fields** edit by grapheme cluster and move by Unicode's words, wrap (`set_wrap` on a text area), align,
  show a placeholder while empty (`set_placeholder`), and lay out an IME composition inline.
  A line of more than 8 KiB is laid out in chunks of about 4 KiB, cut where its rows start (wrapping) or at line
  break opportunities (not wrapping), so typing into a megabyte-long line shapes a few kilobytes of it, and a new
  width cuts it again from the text its chunks have shaped; it looks and acts as the line laid out whole (0.36).

```rust
use brightkiln::text::{Align, FontWeight, RichText, Style};
use brightkiln::ui::{TextOverflow, Ui};
use brightkiln::Surface;

let mut ui = Ui::new(240, 200);
let col = ui.add_column(ui.root()).unwrap();
let note = ui.add_label(col, "A label long enough to wrap onto several lines").unwrap();
ui.set_wrap_width(note, Some(110.0)).unwrap();
ui.set_text_align(note, Align::Center).unwrap();
let cut = ui.add_label(col, "A cut label that is far too long").unwrap();
ui.set_wrap_width(cut, Some(60.0)).unwrap();
ui.set_max_lines(cut, Some(1)).unwrap();
ui.set_text_overflow(cut, TextOverflow::Ellipsis).unwrap();
let mut rich = RichText::plain("Save changes?");
rich.push_span(0..4, Style::new().weight(FontWeight::bold())).unwrap();
ui.add_rich_label(col, &rich).unwrap();
let name = ui.add_text_input(col, "").unwrap();
ui.set_placeholder(name, "Your name").unwrap();

let mut s = Surface::new(240, 200);
ui.draw(&mut s);
assert!(ui.is_truncated(cut) && !ui.is_truncated(note));
```

```python
from brightkiln import text, ui
import brightkiln as bk

u = ui.Ui(240, 200)
col = u.add_column(u.root)
note = u.add_label(col, "A label long enough to wrap onto several lines")
u.set_wrap_width(note, 110)
u.set_text_align(note, "center")
cut = u.add_label(col, "A cut label that is far too long")
u.set_wrap_width(cut, 60)
u.set_max_lines(cut, 1)
u.set_text_overflow(cut, "ellipsis")
rich = text.RichText("Save changes?")
rich.push_span(0, 4, text.Style(font_weight="bold"))
u.add_rich_label(col, rich)
name = u.add_text_input(col, "")
u.set_placeholder(name, "Your name")

s = bk.Surface((240, 200))
u.draw(s)
assert u.is_truncated(cut) and not u.is_truncated(note)
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkUi *ui = NULL;
  uint32_t col = 0, note = 0, cut = 0, rich_label = 0;
  if (bk_ui_new(240, 200, &ui) || bk_ui_add_column(ui, BK_UI_ROOT, &col)) return 1;
  const char *long_text = "A label long enough to wrap onto several lines";
  bk_ui_add_label(ui, col, long_text, strlen(long_text), &note);
  bk_ui_set_wrap_width(ui, note, 110.0f);
  bk_ui_set_text_align(ui, note, BK_TEXT_ALIGN_CENTER);
  const char *cut_text = "A cut label that is far too long";
  bk_ui_add_label(ui, col, cut_text, strlen(cut_text), &cut);
  bk_ui_set_wrap_width(ui, cut, 60.0f);
  bk_ui_set_max_lines(ui, cut, 1);
  bk_ui_set_text_overflow(ui, cut, BK_UI_TEXT_OVERFLOW_ELLIPSIS);
  BkRichText *rich = NULL;
  if (bk_rich_text_new("Save changes?", 13, NULL, 0, &rich)) return 2;
  bk_rich_text_push_span(rich, 0, 4, "font-weight: bold", 17);
  if (bk_ui_add_rich_label(ui, col, rich, &rich_label)) return 3;
  bk_rich_text_free(rich);

  BkSurface *s = NULL;
  bk_surface_new(240, 200, &s);
  if (bk_ui_draw(ui, s)) return 4;
  if (bk_ui_is_truncated(ui, cut) != 1 || bk_ui_is_truncated(ui, note) != 0) return 5;
  bk_surface_free(s);
  bk_ui_free(ui);
  return 0;
}
```

Labels that need none of this still draw as plain text (a `DrawCmd::Text`); the others draw as laid-out lines
(`DrawCmd::Layout`, `BK_UI_DRAW_LAYOUT`, Python's `"layout"`), whose glyphs a renderer of your own can draw as above.

### Rich text areas (0.36)

A text area can hold rich text: `add_rich_text_area`, or `set_rich_text` on any text area. Inside, each line keeps
**flat runs**, pieces of one style and one tag each: the spans you give are folded into them, as if each piece were
a span directly under the root style (which sits over the area's font, size and colour). Folding keeps the look:
sizes stay relative to the root where your spans made them relative (an `em` inside an `em` becomes one `em` of the
root's size), `bolder` and `lighter` become weights, and lengths in `em` move to the piece's own size. The one thing
it does not keep is nesting: `rich_text` reads the area back flat, one span per run, a link as a tagged span around
its runs. Decorations of nested spans join into one (their lines together, the innermost's colour and style), placed
by each piece's own font.

- **Typing** takes the style of the character before the caret; at a line's start, the one after it; on an empty
  line, the end of the line before. A link's tag goes on only inside the link, never at its edges, so text typed
  just after a link is not part of it. `replace_range` and pastes follow the same rule.
- **Styling** a range (`apply_text_style`, or `style_selection` for the selection) works property by property:
  what the style sets replaces what the text had, what it leaves unset stays (an `em` size is of the root's size,
  `bolder` from the root's weight). `clear_text_style` takes properties off again (`font` and `text-decoration`
  name all of theirs; none, every one); `set_text_link` makes a range a link (tag 0: no link). With nothing
  selected, a style applied at the caret waits for the next typed text, as a word processor's Bold does.
- **Undo** covers styling: each call that changes something is one step, keeping the selection, and undoing an
  edit brings back the styles of the text it removed.
- **A toolbar** asks `text_style_at` for a range's style: every property resolved to its value there (the root's
  and the UI's included, `font-weight: 400`, the size in pixels), left unset where the range's text differs in it.
  For an empty range it is the style text typed there would take.
- **Links** show in the theme's `link` colour where their style sets none. Clicking in a link edits it as any text;
  Ctrl+click (Command+click on a Mac) opens it, and so does Ctrl+Enter (Command+Enter) with the caret in it and
  nothing selected, queuing `LinkActivated` (`BK_UI_EVENT_LINK`, Python's `"link"`) with the area as its widget.
  `hovered_link` reports a link under the pointer either way; the hand cursor and the `link_hover` colour show only
  while the modifier is held.
- **Copy and paste**: the clipboard carries plain text, but the `Ui` keeps the styles and links of what a rich area
  last copied or cut, and pasting that same text into a rich area brings them along (text pasted into a plain field,
  or text copied elsewhere, goes in plain, styled as typed text there). Ctrl+Shift+V (Command+Shift+V) pastes plain.

There are no built-in shortcuts for styling: bind your own (Ctrl+B and so on) to commands that call these. Rows
take their heights from their text (0.36): a row with larger text is taller, the rows below move down, and clicks,
the caret, the selection and scrolling follow. A rich area's root line height is a factor of the font size (the
theme's line height over its size) unless the rich text's root sets one, so text of the area's own size keeps the
plain area's rows. Lines far from the view count as rows of the line height until they are laid out; a line
above the view that turns out taller moves the scrolling with it, so what shows stays put.

```rust
use brightkiln::text::{FontWeight, RichText, Style};
use brightkiln::ui::Ui;

let mut ui = Ui::new(300, 200);
let mut rich = RichText::plain("Notes with a bold word");
rich.push_span(13..17, Style::new().weight(FontWeight::bold())).unwrap();
let notes = ui.add_rich_text_area(ui.root(), &rich).unwrap();
// Colour "Notes" and make "word" a link of the program's own (tag 1).
ui.apply_text_style(notes, 0, 5, &Style::from_css("color: #c02020").unwrap()).unwrap();
ui.set_text_link(notes, 18, 22, 1).unwrap();
let st = ui.text_style_at(notes, 13, 17).unwrap();
assert_eq!(st.font_weight, Some(FontWeight::Absolute(700.0)));
assert_eq!(ui.text_style_at(notes, 0, 17).unwrap().color, None); // mixed
// Typing after "bold" stays bold; the read back text is flat.
ui.focus(notes).unwrap();
ui.set_text_selection(notes, 17, 17).unwrap();
ui.type_text("est");
let back = ui.rich_text(notes).unwrap();
assert_eq!(back.text(), "Notes with a boldest word");
assert_eq!(back.tagged_spans()[0].range, 21..25);
ui.undo(notes).unwrap();
assert_eq!(ui.text(notes), Some("Notes with a bold word"));
```

```python
from brightkiln import text, ui

u = ui.Ui(300, 200)
rich = text.RichText("Notes with a bold word")
rich.push_span(13, 17, text.Style(font_weight="bold"))
notes = u.add_rich_text_area(u.root, rich)
u.apply_text_style(notes, 0, 5, text.Style(color="#c02020"))
u.set_text_link(notes, 18, 22, 1)
assert u.text_style_at(notes, 13, 17).weight == 700
assert u.text_style_at(notes, 0, 17).color is None  # mixed
u.focus(notes)
u.set_text_selection(notes, 17, 17)
u.type_text("est")
back = u.rich_text(notes)
assert back.text == "Notes with a boldest word"
assert [(s.start, s.end) for s in back.spans if s.tag] == [(21, 25)]
u.undo(notes)
assert u.text(notes) == "Notes with a bold word"
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkUi *ui = NULL;
  BkRichText *rich = NULL;
  uint32_t notes = 0;
  const char *t = "Notes with a bold word";
  if (bk_ui_new(300, 200, &ui) || bk_rich_text_new(t, strlen(t), NULL, 0, &rich)) return 1;
  bk_rich_text_push_span(rich, 13, 17, "font-weight: bold", 17);
  if (bk_ui_add_rich_text_area(ui, BK_UI_ROOT, rich, &notes)) return 2;
  bk_rich_text_free(rich);
  const char *red = "color: #c02020";
  if (bk_ui_apply_text_style(ui, notes, 0, 5, red, strlen(red))) return 3;
  if (bk_ui_set_text_link(ui, notes, 18, 22, 1)) return 4;
  char css[512];
  size_t n = 0;
  if (bk_ui_text_style_at(ui, notes, 13, 17, (uint8_t *)css, sizeof css - 1, &n)) return 5;
  css[n < sizeof css ? n : sizeof css - 1] = 0;
  if (!strstr(css, "font-weight: 700")) return 6;
  if (bk_ui_clear_text_style(ui, notes, 0, 22, "color", 5)) return 7;
  if (bk_ui_undo(ui, notes) != 1) return 8; /* the colour is back */
  bk_ui_free(ui);
  return 0;
}
```

### Finding and replacing (0.36)

A text input or text area can look for text in itself. `set_find` takes the query, *match case* and *whole word*
(text matches as [Unicode text](#unicode-text) says: whatever the case, however accents were typed); from then on every
match is underlaid with the theme's `find_match` colour, following the text as it is edited, until the query is
set empty. The rest is a few calls, for a find field and buttons of your own:

- `find_next` selects the next match (or the one before it) and scrolls to it, round the text's ends. The one
  selected shows in `find_current`, whether or not the field has the focus. Called after the query grew by a letter it
  stays on the match it has while that still matches, so searching as the user types is `set_find`, `find_next`.
- `find_status` says which match is selected and how many there are ("3 of 12"). Counting searches the whole text
  once; after an edit, only the lines that changed.
- `replace_match` replaces the match selected and goes on to the next; `replace_all` replaces every one, or those in
  the selection, as one undo step, and leaves the selection and the view where they were. A replacement is never
  searched again and never cut short by `set_max_chars`: one that does not fit is not made. In a rich text area it
  takes the style and link of the first character it replaces.

```rust
use brightkiln::ui::{FindOptions, Ui};

let mut ui = Ui::new(300, 200);
let notes = ui.add_text_area(ui.root(), "Fire the kiln. Kilns cool slowly.").unwrap();
ui.set_text_selection(notes, 0, 0).unwrap();
ui.set_find(notes, "kiln", FindOptions::default()).unwrap();
ui.find_next(notes, true).unwrap();
let s = ui.find_status(notes).unwrap();
assert_eq!((s.current, s.count), (1, 2));
assert!(ui.replace_match(notes, "oven").unwrap()); // now on "Kiln"
assert_eq!(ui.replace_all(notes, "Oven", false).unwrap(), 1);
assert_eq!(ui.text(notes), Some("Fire the oven. Ovens cool slowly."));
```

```python
from brightkiln import ui

u = ui.Ui(300, 200)
notes = u.add_text_area(u.root, "Fire the kiln. Kilns cool slowly.")
u.set_text_selection(notes, 0, 0)
u.set_find(notes, "kiln")
u.find_next(notes)
assert u.find_status(notes) == (1, 2)
assert u.replace_match(notes, "oven")
assert u.replace_all(notes, "Oven") == 1
assert u.text(notes) == "Fire the oven. Ovens cool slowly."
```

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkUi *ui = NULL;
  uint32_t notes = 0, replaced = 0;
  size_t current = 0, count = 0;
  const char *text = "Fire the kiln. Kilns cool slowly.";
  if (bk_ui_new(300, 200, &ui) || bk_ui_add_text_area(ui, BK_UI_ROOT, text, strlen(text), &notes)) return 1;
  bk_ui_set_text_selection(ui, notes, 0, 0);
  if (bk_ui_set_find(ui, notes, "kiln", 4, 0) || bk_ui_find_next(ui, notes, 1, NULL)) return 2;
  if (bk_ui_find_status(ui, notes, &current, &count) || current != 1 || count != 2) return 3;
  if (bk_ui_replace_match(ui, notes, "oven", 4, &replaced) || !replaced) return 4;
  if (bk_ui_replace_all(ui, notes, "Oven", 4, 0, &count) || count != 1) return 5;
  bk_ui_free(ui);
  return 0;
}
```

#### A ready-made find bar

`add_find_bar` gives a field a bar with all of this: a field for the query, "3 / 12", buttons to the next match and the
one before, *Match case*, *Whole word*, and for replacing a second field with *Replace*, *Replace all* and *In selection*.
Put it where it should show, above or under the field, with the width of its place; it is hidden and takes no room until
it is opened, by `open_find_bar` (an Edit menu's Find...) or by a key in the field:

| Key (Ctrl, or Command on a Mac) | In the field | In the bar |
|---|---|---|
| Ctrl+F | opens the bar, looking for the text selected | selects the query |
| Ctrl+H, Command+Alt+F | opens it for replacing | shows the replacing part, then goes to the new text |
| Ctrl+G, Ctrl+Shift+G | the next match, the one before (the bar closed too) | the same |
| Enter, Shift+Enter | | the next match, the one before; in the new text, Enter replaces |
| Escape | | closes it, back to the field |

Text selected over several lines when the bar opens (or selected while it is open) is what *In selection* keeps
*Replace all* to, until the text changes otherwise. The bar's own events do not reach your queue; what it replaces
queues `Changed` on the field, as typing there does. Its keys come before shortcuts of the same keys, only while the
focus is in the field or the bar. `find_bar_part` gives the widgets it is made of, to style them or give their texts in
another language.

```rust
use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_F, BK_K_RETURN};
use brightkiln::ui::{FindBarPart, Size, Ui};

let mut ui = Ui::new(400, 300);
let col = ui.add_column(ui.root()).unwrap();
let notes = ui.add_text_area(col, "Fire the kiln. Kilns cool slowly.").unwrap();
let bar = ui.add_find_bar(col, notes).unwrap();
ui.set_size(bar, Size::Fixed(380.0), Size::Fit).unwrap();
let case = ui.find_bar_part(bar, FindBarPart::MatchCase).unwrap();
ui.set_text(case, "Respecter la casse").unwrap();

ui.set_text_selection(notes, 9, 13).unwrap(); // "kiln"
ui.focus(notes).unwrap();
ui.key(BK_K_F, true, Mods::CTRL);
ui.key(BK_K_RETURN, true, Mods::NONE);
assert_eq!(ui.selected_text(notes).as_deref(), Some("Kiln"));
```

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(400, 300)
col = u.add_column(u.root)
notes = u.add_text_area(col, "Fire the kiln. Kilns cool slowly.")
bar = u.add_find_bar(col, notes)
u.set_text(u.find_bar_part(bar, "match_case"), "Respecter la casse")

u.set_text_selection(notes, 9, 13)  # "kiln"
u.focus(notes)
u.key(bk.K_f, True, bk.KMOD_CTRL)
u.key(bk.K_RETURN, True)
assert u.selected_text(notes) == "Kiln"
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(text) (text), strlen(text)

int main(void) {
  BkUi *ui = NULL;
  uint32_t col = 0, notes = 0, bar = 0, match_case = 0;
  if (bk_ui_new(400, 300, &ui) || bk_ui_add_column(ui, BK_UI_ROOT, &col)) return 1;
  if (bk_ui_add_text_area(ui, col, S("Fire the kiln. Kilns cool slowly."), &notes)) return 2;
  if (bk_ui_add_find_bar(ui, col, notes, &bar)) return 3;
  if (bk_ui_find_bar_part(ui, bar, BK_UI_FIND_MATCH_CASE, &match_case)) return 4;
  bk_ui_set_text(ui, match_case, S("Respecter la casse"));

  bk_ui_set_text_selection(ui, notes, 9, 13);          /* "kiln" */
  bk_ui_focus(ui, notes);
  bk_ui_key(ui, BK_K_F, 1, BK_UI_MOD_CTRL);
  bk_ui_key(ui, BK_K_RETURN, 1, 0);
  uint8_t text[16];
  size_t n = 0;
  bk_ui_selected_text(ui, notes, text, sizeof text, &n);
  bk_ui_free(ui);
  return n == 4 && memcmp(text, "Kiln", 4) == 0 ? 0 : 5;
}
```

In C, `bk_ui_open_find_bar(ui, bar, replace)` and `bk_ui_close_find_bar` open and close it, and
`bk_ui_is_find_bar_open` tells.

## Text layers

The image editor's text layers hold rich text and are drawn by the same engine, through the layer's placement
(sharp at any turn or scale). A layer has its `fonts` (font files under family names its styles name; bk_sans is
always there), a `frame` (point text, breaking lines only at `\n`, or an area of a width, and a height or none,
wrapping in it), an alignment and a placement. `.bkimage` files keep all of it (the fonts once each); 0.34's files
and scripts read as rich text layers drawn where 0.34 drew them. [The image editor guide](editor.md#text-layers) has
what else a document does with them (moving, turning, rasterizing, the history, other file formats).

```rust
use brightkiln::imaging::doc::{Content, Document, Layer, TextAlign, TextFont, TextFrame, TextLayer, TextLayerFont};
use brightkiln::imaging::Depth;
use brightkiln::text::Style;
use brightkiln::Font;

let mut doc = Document::new(200, 80, Depth::U8).unwrap();
let mut t = TextLayer::new("A caption that wraps in its frame");
t.text.set_root(Style::from_css("font-family: Brand; font-size: 18px; color: #1d3557").unwrap());
t.text.push_span(2..9, Style::from_css("font-weight: bold").unwrap()).unwrap();
t.fonts.push(TextLayerFont::new("Brand", TextFont::from_bytes(Font::builtin_bytes(), 0).unwrap()));
t.frame = TextFrame::Area { width: 120.0, height: None };
t.align = TextAlign::Justify;
let id = doc.push(Layer::text("caption", t)).unwrap();

let Content::Text(t) = &doc.layer(id).unwrap().content else { unreachable!() };
let laid = t.layout().unwrap();
assert!(laid.layout.lines().len() > 1);
assert_eq!(t.text.spans()[0].range, 2..9);
```

```python
from brightkiln import imaging
import brightkiln as bk

doc = imaging.Document.new(200, 80)
caption = doc.add_text("A caption that wraps in its frame", style="font-family: Brand; font-size: 18px; color: #1d3557",
                       spans=[(2, 9, "font-weight: bold")], frame=(120, None), align="justify")
doc.add_text_font(caption, "Brand", bk.Font.builtin_data())
info = doc.text_layout_object(caption)
assert len(info.layout.lines()) > 1
assert doc.text_settings(caption)["spans"][0]["start"] == 2
assert [f.family for f in doc.text_fonts(caption)] == ["Brand"]
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkImgDoc *doc = NULL;
  if (bk_img_doc_new(200, 80, BK_IMG_DEPTH_U8, &doc)) return 1;
  BkImgNewLayer place = {0, 0, "caption", 7};
  const char *s = "{\"text\": \"A caption that wraps in its frame\", "
                  "\"style\": \"font-family: Brand; font-size: 18px; color: #1d3557\", "
                  "\"spans\": [{\"start\": 2, \"end\": 9, \"style\": \"font-weight: bold\"}], "
                  "\"frame\": {\"area\": {\"width\": 120}}, \"align\": \"justify\"}";
  uint64_t id = 0;
  if (bk_img_doc_add_text(doc, &place, s, strlen(s), NULL, &id)) return 2;
  size_t len = 0;
  const uint8_t *data = bk_font_builtin_data(&len);
  BkImgTextFont font = {data, len, 0};
  if (bk_img_doc_add_text_font(doc, id, "Brand", 5, &font)) return 3;
  BkLayout *layout = NULL;
  BkImgTextLayoutInfo info;
  if (bk_img_doc_text_layout_handle(doc, id, &layout, &info)) return 4;
  BkTextLine lines[8];
  size_t n = 0;
  if (bk_layout_lines(layout, lines, 8, &n) || n < 2) return 5;
  bk_layout_free(layout);
  bk_img_doc_free(doc);
  return 0;
}
```

## bk_sans

bk_sans is brightkiln's built-in font, made in-house with `fontgen` from glyph text in the repository and
licensed with brightkiln. It is a monoline sans serif in one weight (bold and italic are synthesized) with no
kerning yet. Beside ASCII it covers Latin-1, Latin Extended-A, monotonic Greek, Cyrillic with the letters of
Russian, Ukrainian, Belarusian, Serbian, Macedonian, Bulgarian and the living languages from Kazakh to Mongolian,
and common punctuation, arrows and symbols, so the 8-bit code pages Windows-1250 to 1254 and 1257, Mac Roman,
Mac Cyrillic, Mac Greek, ISO 8859-1, 8859-2, 8859-5 and 8859-7 are covered whole. Accented letters are composite
glyphs, a base and a mark placed by anchors.

![bk_sans: weights, italics, Latin, Greek, Cyrillic and symbols](images/text/specimen.png)

Its characters, by Unicode block (a test checks this table against the font):

<!-- bk_sans coverage: written by tests/text_guide.rs (BK_BLESS=1) -->
| Block | Range | Characters |
|---|---|---|
| Basic Latin | U+0000 to U+007F | 95 of 95 |
| Latin-1 Supplement | U+0080 to U+00FF | 96 of 96 |
| Latin Extended-A | U+0100 to U+017F | 128 of 128 |
| Latin Extended-B | U+0180 to U+024F | 6 of 208 |
| Spacing Modifier Letters | U+02B0 to U+02FF | 9 of 80 |
| Combining Diacritical Marks | U+0300 to U+036F | 14 of 112 |
| Greek and Coptic | U+0370 to U+03FF | 74 of 135 |
| Cyrillic | U+0400 to U+04FF | 146 of 256 |
| General Punctuation | U+2000 to U+206F | 28 of 111 |
| Superscripts and Subscripts | U+2070 to U+209F | 1 of 42 |
| Currency Symbols | U+20A0 to U+20CF | 5 of 34 |
| Letterlike Symbols | U+2100 to U+214F | 3 of 80 |
| Arrows | U+2190 to U+21FF | 6 of 112 |
| Mathematical Operators | U+2200 to U+22FF | 12 of 256 |
| Geometric Shapes | U+25A0 to U+25FF | 10 of 96 |
| Dingbats | U+2700 to U+27BF | 4 of 192 |
| Alphabetic Presentation Forms | U+FB00 to U+FB4F | 2 of 58 |
| Specials | U+FFF0 to U+FFFF | 1 of 5 |

640 characters in all.
<!-- end of bk_sans coverage -->

Characters bk_sans lacks come from the set's other families when they have them, and draw as its `.notdef` box
otherwise. Box drawing and block elements come with bk_mono, the terminal's font.

## Errors and limits

- Styles that do not read are errors with their reason and byte offset (`TextError`, `BK_ERR_INVALID` with
  `bk_last_error_message`, `text.TextError`); so are spans crossing others or past the text's end, positions inside a
  character, and families a set lacks where one is named (`set_generic`, `push_fallback`).
- Font files are read by brightkiln's own reader, which refuses damaged tables with an error (nothing is added to
  the set) and never panics or reads past a file. A glyph whose outline is damaged draws nothing.
- Sizes are clamped to 0 to 4096 pixels, weights to 1 to 1000, oblique angles to ±90°; a set holds at most 65 536
  faces. Glyphs above 512 pixels are drawn without caching, only where they show.
- What the engine does not do yet: right-to-left text is laid out left to right in stored order (bidi comes with
  complex shaping, in Type III); there is no GSUB (ligatures, localized forms, Arabic and Indic shaping) and no mark
  attachment (combining marks are drawn by their own outlines); no vertical text; no hyphenation (a soft hyphen is
  ignored); and Thai, Lao, Khmer and Myanmar break only at spaces (their breaks need a dictionary).
- A rich text area keeps flat runs: rich text read back from it has the look it was given but not its nesting, and
  decorations of nested spans join into one, placed by each piece's own font.
- A text field's line of more than 8 KiB is laid out in chunks (0.36): kerning between the last glyph of one chunk
  and the first of the next is not applied (bk_sans has none), and a line that does not wrap and holds a line or
  paragraph separator (U+2028, U+2029) is not cut. The first layout of such a line still shapes all of it.

## Where the numbers come from

- Unicode 17.0.0: the tables are written from the Unicode Character Database by `scripts/gen_unicode.py` and
  checked against every case of `GraphemeBreakTest.txt`, `WordBreakTest.txt`, `LineBreakTest.txt` and (for NFC and NFD)
  `NormalizationTest.txt`.
- CSS: the style model follows CSS Fonts 4 (matching, synthesis, weights), CSS Inline 3 and CSS 2's inline
  formatting (line boxes, leading), CSS Text 3 (white space, wrapping, letter spacing, justification) and CSS Text
  Decoration 3.
- Fonts: outlines are read as FreeType reads them unhinted, checked against stored readings of an outside reader on
  every glyph of the test fonts; kerning against fontTools' reading of the same tables.
