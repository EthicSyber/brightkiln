# Changelog
## 0.41.0 (unreleased)

### Terminals

- `term::Terminal`: programs that run in a terminal (Rust; C and Python follow in this version). It gives them keys as they are pressed, a screen of their own and the terminal's
  size, and puts the terminal back as it was however they end: at the end of `main` or by `exit`, a panic (whose message is then readable), Ctrl+C, a request to end, or a crash. Ctrl+Z and `fg`
  work as in any other program, also while it is busy. `run` hands the terminal to another program, such as an editor, and `outside` to ordinary output. It is found also
  when input and output are files or pipes. `term::size` tells a program that only prints how wide its lines may be. macOS and Linux for now.

## 0.40.0 (2027-01-02)

Numerics II: solvers, geometry and signals. brightkiln solves large sparse equations and differential ones, works out exact slopes, fits curves to
measured values and finds the best within limits. It joins points to triangles, combines and grows shapes, lays surfaces through scattered values, and filters
and tracks signals. All of that is there from Rust, C and Python, with the same bits on every system, and still with nothing to install. Markdown learns formulas,
and the numerics guide uses them. Nothing has to be changed in programs that used 0.39.

### Moving from 0.39

- Rust, C, Python: nothing to change. Formulas in Markdown are off unless asked for.

### Numerics

- `num::sparse`: matrices that are nearly all 0, of which only the other numbers are kept (`bk_sparse_*` in C, `num.sparse` in Python). They are
  made from triplets, diagonals, blocks or full matrices, added, scaled and multiplied, with each other and with arrays, and read from and written to SciPy's `.npz`
  files. `conjugate_gradients`, `gmres` and `bicgstab` solve equations with them step by step, and `least_squares` those with more or fewer equations than unknowns,
  with the diagonal or incomplete factors as a help. 90,000 equations of a grid take about half a second, where a full matrix would take 65 GB. What a solver says it reached is
  worked out anew from the equations, and an answer that is not near enough is an error.
- `sparse::solve` solves equations with sparse matrices at once, and `sparse::cholesky` and `sparse::lu` keep what it took, for one right side after another. Rows and columns are put in an order that
  keeps the triangles sparse: 360,000 equations of a grid take 1.5 to 3 seconds. Units that differ by many powers of ten are evened out first, and a matrix so nearly singular that its solution means nothing is
  an error.
- `num::autodiff`: exact slopes of functions written as ordinary code for any `Scalar`. `slope`, `gradient`, `jacobian` and `hessian` are right to about as many digits as the function is, and a gradient takes the time of a few
  calls, for a few unknowns or thousands. `optimize::minimize_exact` and `root_system_exact` search with them. In Python, `num.autodiff` does it for whole arrays too, and in C a `BkTape`.
- `optimize::fit` finds the parameters of any curve that come nearest to measured values, within limits if there are some, and says how sure each of them is. Values that went wrong can count less or not at all
  (`Outliers`), and values with unlike noise by how good they are. `least_squares` does the same for what is not a curve, such as a camera or the joints of an arm. The American standards institute's 27 test problems come out
  right, all but one of them from both of its starts, the far one too.
- `optimize::minimize_within` finds the least value of a function within `Limits`: the least and the most that each unknown may be, and conditions, linear or of any kind. Limits that leave no place at all are an error that says
  which ones are against each other. `fit_exact`, `least_squares_exact` and `minimize_within_exact` use exact slopes. In C these are `bk_fit`, `bk_least_squares` and `bk_minimize_within`; in Python `num.optimize` has them,
  and `exact=True` there works out the slopes.
- `num::ode`: differential equations. `solve` follows values whose change is known, as exactly as asked, and notices by itself when equations are stiff and need another method (`Method`). A solution has the values at any
  time between its steps, and `Event`s find the moments when something happens, such as a ball reaching the ground, and can end it there. `solve_exact` uses exact slopes. `motion` is for planets, pendulums and whatever else
  moves without friction: it keeps the energy over millions of rounds. In C they are `bk_ode_solve` and `bk_motion`, in Python `num.ode`.
- `num::geometry`: points on a plane and in space. `turn`, `side` and `in_circle` say which way three points turn, on which side of a plane a point is and whether it is in a circle, without a mistake for any numbers. `hull` and
  `hull_3` find the outline of points and the sheet around them, with whole faces where many points are in one plane. `Neighbours` finds the points nearest to a place, all within a distance and all pairs that are close: a million
  points are sorted in 0.6 s, and then the nearest one takes 2 µs. `scatter` makes random points that keep their distance, for trees, stars or places to measure at.
- `geometry::triangulate` joins points to triangles that are as even as can be (Delaunay's), a million in under a second, `triangulate_with` keeps edges that have to be there, and `triangulate_outlines` cuts any shape with
  holes into triangles for drawing. `voronoi` gives each point the part of a field that is nearest to it. `interpolate::Surface` lays a surface through values at scattered points, flat or smooth, and `geometry::contours` finds
  the lines of one height. Charts show those with `Series::contours`, by themselves or over a heat map.
- `geometry::combine` joins, subtracts and overlaps shapes, `untangle` takes the crossings out of outlines, and `grow` makes shapes larger or smaller by a distance, with round, sharp or cut corners. What comes out never
  crosses itself, whatever goes in. Two shapes with 200,000 corners each take 1.5 s, and two with a thousand 4 ms. `inside` says whether a place is in a shape, and `area` how large that is.
- `num::signal`: numbers taken at regular times. `Filter` lets some frequencies through and holds back others: Butterworth's, both of Chebyshev's, a notch, and plain weights, on a whole signal, forwards and backwards so that nothing is
  late, or number by number as they come. `power_spectrum` and `spectrogram` say which frequencies there are and when, `stft` and `istft` take a signal apart and put it together again. `Peaks` finds peaks by height, prominence, width
  and distance, `smooth` and `smooth_derivative` smooth without flattening them (Savitzky and Golay's way), and `Kalman` follows something by noisy measurements, live or looking back. A million numbers through a filter of order 4 take
  17 ms, and their spectrogram 32 ms.
- In C, points and shapes are `bk_geometry_*`, `bk_neighbours_*`, `bk_triangulation_*` and `bk_scattered_*`, and signals `bk_filter_*`, `bk_running_filter_*`, `bk_signal_*` and `bk_kalman_*`; `BK_CHART_CONTOURS` is the new kind of a
  chart's series. In Python they are `num.geometry`, `num.interpolate.Surface`, `num.signal` and `Chart.contours`.
- The [numerics guide](docs/numerics.md) explains all of this with its formulas, chapter 25 of the tutorials, "Curves, motion and shapes", begins with it, and a demo, `demos/num/kiln_design`, plans a kiln: its wall as shapes, the heat through it,
  a firing and its log, and the cheapest wall that is good enough. Each is there in Rust, C and Python.

### Web

- Formulas in Markdown: with `Markdown::formulas(true)` (`BK_MARKDOWN_FORMULAS` in C, `web.Markdown(formulas=True)` in Python), `$x^2$` and `$$x^2$$` are read in TeX's notation and written as MathML, which browsers show without a
  script. Fractions, roots, sums, matrices, equations under each other and some 300 signs can be written; prices stay prices. One that cannot be read is shown as it is written and says what is wrong. They come through a
  `Sanitizer` whole. `web::formula::mathml` (`bk_formula_to_mathml`, `web.formula`) does it for a single one.

### Project

- Roadmap: a third numerics version, Numerics III (0.54: linear programming, global search, clustering, principal components and small models that
  learn), before the gameplay systems; every later version moves up by one. 3D physics (0.52) gains tetrahedra and solvers for heat, waves and fluids.

## 0.39.0 (2027-01-01)

Numerics I: arrays and statistics. brightkiln has a numerical library of its own, from the sine up: arrays in any number of dimensions,
linear algebra, Fourier transforms, random numbers, statistics, roots and integrals, curves, NumPy's files, and charts. It gives the
same bits on every system and needs nothing installed, and it is the same from Rust, C and Python, where it goes by NumPy's names. Bodies and characters
no longer stick, glide or sink where they touch a floor or a wall. Nothing has to be changed in programs that used 0.38.

### Moving from 0.38

- Rust, C, Python: nothing to change. `collide::Vec2` now lives in `num`, and has both names.
- Results that differ a little: positions in the last hundredths of a unit where characters and bodies touch something, and the last digits of audio's
  `spectrum` and `dominant_frequency`.

### Numerics

- `num`, brightkiln's own numerical library, begins (from Rust, C and Python). `num::math` has `sin`, `exp`, `ln`, `pow` and their
  relatives, 27 functions, and `num::special` the error, gamma and beta functions with the incomplete ones that statistics needs. The same
  call gives the same bits on macOS, Windows and Linux and on every processor, which the standard library's do not promise, and the basic ones
  are within 0.51 units in the last place of the exact value. They take about three times as long as the system's.
- `num::Array` holds numbers in any number of dimensions: booleans, whole numbers of 8 to 64 bits, `f32`, `f64` and complex numbers. It has
  slices, new shapes, broadcasting, arithmetic, comparisons, masks, the functions above, sums, means and extremes of the whole or along an axis, sorting and
  searching, by NumPy's rules, with two differences. Arrays are values: slices share memory until one of the two is changed, so a
  change never shows in another array. And a whole number that overflows is an error, never a wrong result; `wrapping_add` and its like wrap.
  Nothing panics, and sums do not depend on how an array lies in memory.
- NumPy's files: `num::npy` reads and writes `.npy` and `.npz` files of every type that arrays hold, in either byte order, with the bytes
  NumPy writes; nothing in a file is ever run. `num::AnyArray` is an array whose type is known only at run time.
- Linear algebra: `Array::matmul`, and in `num::linalg` equations solved, least squares, inverses, determinants, the LU, Cholesky, QR and
  singular value decompositions, eigenvalues of symmetric and other matrices, rank, pseudo-inverse, condition number and norms, for real and complex numbers.
  A matrix too nearly singular for a solution to mean anything is an error. Large products use AVX2 where the processor has it, and all its cores; results are the same bits
  with and without. `Vec3`, `Vec4` and `Mat2` to `Mat4` are small vectors and matrices for geometry, beside `Vec2`, which moved to `num` and keeps its name in `collide`.
- Fourier transforms, in `num::fft` with NumPy's names: of any length, large primes too, of real and complex numbers, along one
  axis or several. `convolve` and `correlate`, in any number of dimensions, take the quicker of two ways, and are exact for whole numbers. Audio's `spectrum` and
  `dominant_frequency` use them; their results may differ in the last digits.
- Random numbers and statistics. `num::random` has NumPy's generator, PCG64, with the same raw draws for a seed;
  numbers of ten distributions; shuffles and samples. `num::stats` has those distributions' densities, chances and quantiles to about 14 digits; summaries,
  quantiles and histograms; correlation and regression; the t, chi-squared, Mann-Whitney, Wilcoxon and Kolmogorov-Smirnov tests and the analysis of variance; and
  `Running` and `RunningQuantiles`, for numbers that come one at a time. `num::noise` is seeded gradient noise in one to three dimensions, in layers too. All
  of it gives the same bits on every system.
- Numerical methods. `num::optimize`: the roots of functions, of all polynomials and of several equations at once, and the
  least values of functions of one number or many, with or without their slopes. `num::integrate`: integrals of functions, over infinite ranges and up to places
  where they are infinite, and of measured values. `num::interpolate`: straight lines, cubic splines, splines that never go beyond their points, and Bézier curves and paths:
  their length, nearest place, bounds, and equal steps along them. A search that finds nothing is an error with the reason.
- Charts, in `num::chart`: lines, scatter plots, bars, histograms and heat maps, on linear or logarithmic axes, with error bars, a
  legend, and a light or dark theme with colours that stay apart for colour-blind readers. A chart is saved as SVG or PNG, drawn on a surface or a GPU
  canvas, or shown in a UI by a new widget, which also says what numbers are under the pointer. `Surface::fill_path` and `Canvas::fill_path`
  (`draw.smooth_line` and others in Python) draw shapes with smooth edges.
- All of this is in C (about 240 calls) and Python (`brightkiln.num`, with NumPy's names; `numpy.asarray` and
  `num.array` go from one to the other, and NumPy is not needed). Searches and integrals take
  a C or Python function; an exception in one ends the search and comes out as it is.
- The [numerics guide](docs/numerics.md) shows each part from Rust, C and Python, and the tutorials have a chapter on it, 24, "Numbers and
  charts" (what to do when something goes wrong is now 25). The firing_lab demo, the same in three languages, works through a kiln's log and
  draws five charts. `scripts/report.py bench` shows times as charts, made with `num.Chart`.

### Collisions

- Fast round bodies in a `World` no longer freeze where they are, or glide over a floor without friction, while they keep their speed.
- `move_and_slide`: round characters no longer stop, for a frame or for good, while they walk on a floor, and boxes no longer catch on the edge between two
  floor tiles. A shape that meets a surface at a shallow angle now keeps at least half the `skin` above it, so results differ in the last hundredths there.
- A light body in a `World` that a fast, heavy one squeezes against a wall or floor is no longer driven into it, where it could stay stuck in the seam
  between two tiles.
- Particles that bounce no longer get out through a wall when they hit the very corner where it meets another, most often a sharp one. Ones that
  bounce take about a fifth longer to update.

## 0.38.0 (2026-12-31)

Web Kiln II: pages and sites from code. Elements, templates, Markdown and a sanitizer make pages; a site builder follows every link and
writes them with their menus, pictures, sprites and icons; and the cascade says what each element of a page looks like, as browsers do.
All of it is the same from Rust, C and Python, and brightkiln's own site is made with it. There is still no layout, no scripts
and nothing is fetched. Shapes that all but touch collide as they should. Only C programs that used the names announced as going in 0.37
have to change.

### Moving from 0.37

- C: `BK_UI_MOD_CTRL`, `_SHIFT`, `_ALT` and `_SUPER` are gone, as announced in 0.37: use `BK_MOD_CTRL`, `_SHIFT`, `_ALT` and
  `_SUPER`, which have the same values. The header has no deprecated names now.
- Rust, Python: nothing to change.

### Web documents

- Pages made in code: `web::html` has elements (`el`, `svg`) and whole pages (`Page`),
  and `Document` has `check_html`, which says whether browsers read a page as the tree it was made as, `add_class`, `remove_class`,
  `set_style` and `remove_style`; `web::css` makes and changes rules and declarations, whose values cannot end the rule they are in.
  `web::template` has templates: values, `bk-each`, `bk-if`, components with slots. A value stays a value: it is escaped, cannot be a
  `javascript:` address or lead a script to another site (a `<link rel="canonical">`, or another that loads nothing, can lead anywhere), and is refused in scripts and `on...` attributes.
- `web::sanitize` cleans HTML from people you do not trust: it keeps what is on a list, the HTML Standard's at first,
  which can be made longer and shorter, by element, attribute, URL scheme and CSS property. Scripts, frames, `on...` attributes and
  `javascript:` cannot be put on it. What it gives is read again as browsers read it until nothing changes, and it can say what it
  took out.
- `web::markdown` turns Markdown into HTML or a `Document`: CommonMark 0.31.2, all of whose examples it passes, and
  GitHub's tables, strikethrough, task lists and bare links. Headings can have the ids that GitHub gives them, blocks of code
  can be coloured by a function of yours, and `sanitize` cleans what others wrote. Time grows in step with the text, whatever is in it.
- `web::site` builds whole sites: pages with menus, pages before and after and a list of headings, laid out plainly, by your
  templates or by a function; a sitemap and a search index. Every link and `#` place is followed first, in pages and style sheets, and
  nothing is written if one leads nowhere. Links can name source files, as on GitHub. `web::pictures` makes the files that pages need: a
  picture at several sizes in WebP and JPEG or PNG with its `<picture>`, sprite sheets with their CSS, and icons with `favicon.ico` and a
  manifest.
- C and Python have all of it. C: `bk_html_page` and `bk_html_add` make pages, `bk_css_rule` rules, and `BkTemplates`, `BkSanitizer`,
  `BkMarkdown`, `BkSite` and `BkWebFiles` are the rest, with callbacks for blocks of code, layouts and links to files that are no
  pages. Python: `web.el`, `web.page`, `web.css_rule`, `web.Templates`, `web.Sanitizer`, `web.Markdown`, `web.Site`, `web.make_picture`,
  `web.make_sprites` and `web.make_icons`, and `data.Node` has `add_class`, `style`, `set_style`, `check_html` and more. A site made from
  Python is the same as one from Rust, byte for byte.
- `web::css::Cascade` says what each element of a page looks like, as browsers do: sheets from the browser, the user and the
  author, `<style>`, `style` attributes and the old attributes such as `bgcolor`, in the order of CSS Cascade 5 (`!important`,
  layers, specificity), with `@import`, `@supports`, nested rules, inheritance, custom properties with `var()`, `calc()` and its
  functions, and `@media` against a `Media` you describe: a screen, paper, dark or light. `ComputedStyle` gives the values of text,
  colours, boxes, borders, `display`, `position` and flex boxes, as CSS or as numbers and colours, and as the text engine's
  `Style`. `Styles::declarations` lists every declaration for a property, the one that won first, with its rule and place. It is
  checked with 50,000 values that Chrome gives for web-platform-tests and random pages. Left out: `@container`, `@scope`,
  `@property`, animations, pseudo-elements, colours made from other colours, and layout, so sizes in `%` stay as they are.
- `Styles::rich_text` makes the text of a page into rich text, with each `<a href>` a tag on its spans and a list of where
  the links lead.
- The cascade in C and Python: `BkCssMedia`, `BkCssCascade` and `BkCssStyles`, `web.Media`, `web.Cascade` and `web.Styles`, with a callback for the
  sheets that `@import` and `<link>` ask for. `web.ComputedStyle` is a mapping of names to values. This adds about 0.9 MB to the library.
- The [web guide](docs/web.md) covers all of it, with examples in Rust, C and Python, and the tutorials have a new chapter,
  "Making a website" (20; those after it moved up by one). The site_lab demo builds a small café's site and works out how its
  pages look on a screen, a phone in the dark and paper; its three versions write the same files, byte for byte.
- brightkiln's own site is made with it: `scripts/build_site.py` keeps the lists of pages and what is special to them, and the
  Markdown, templates, links, sitemap and search index are the library's, in place of the script's own. Its pages, addresses and look
  are the same. The script needs the library built first, has no `--check` any more, as every link is always followed, and takes
  about 5 seconds.
- `scripts/report.py` makes web pages of what tests, fuzz runs and benches found: pictures beside those expected, with the
  difference and an enlarged part; each fuzz target's result, with the place and the input that failed; two runs of benches side by
  side. Each is one file that loads nothing. CI runs that fail have the first two attached, to open in the browser.

### Collisions

- `Shape::contains_point`, and `query_point` and `raycast` with it, no longer find a point in a rectangle or polygon that is only beside
  it, when the shape is thinner than about 1e-37. All other results are the same, bit for bit.
- Sweeps, rays and contacts of shapes that all but touch (closer than about a millionth of their coordinates), or that are all but a
  line, are right: a move could go through a wall that it started next to, as the direction to the wall was read from rounding errors.
  They are worked out in `f64` now, so times, points and normals of other sweeps and rays can differ from 0.37's in their last digits.

### Project

- The README has badges for CI and PyPI and a button to the website, and the website has links to PyPI.
- Roadmap: numerics is two versions, 0.39 (arrays, linear algebra, the FFT, statistics, charts, and now NumPy's files) and 0.40
  (sparse matrices, differential equations, fitting, geometry, signal tools, automatic differentiation), so every later version
  moves up by one. Markdown joins 0.38, data tables the data stores (0.59), and formulas in Markdown 0.40.

## 0.37.0 (2026-12-29)

Web Kiln I: web documents as data. HTML is a data format beside JSON and XML, read as browsers read it, so that the tree of any
page, however broken, is the one they make. CSS selectors find things in it, and `brightkiln::web` has CSS as data, the web's 40
text encodings, URLs and international host names. All of it follows the standards, is checked with their own test suites, and is
the same from Rust, C and Python. There is no layout, no scripts and nothing is fetched. Before that, one set of modifier bits
everywhere, and windows on a newer winit. A C program has to be built again with the new header, and may have to change what is
listed first here; Python programs need no change.

### Moving from 0.36

- C: rebuild with the new header. A program built with 0.36's header and run on this library has its Ctrl taken for Shift in
  `bk_ui_key`, `bk_ui_set_modifiers` and `BkImgToolInput`.
- C: `BK_UI_MOD_*` still compile, as `#define`s of `BK_MOD_*`, and go in 0.38. Where the numbers 1 and 2 were written by hand
  for those calls, swap them: Shift is 1 and Ctrl 2.
- C: the names from before 0.36 are gone. `bk_particleset_*` is `bk_particle_set_*`, `bk_tilelayer_*` `bk_tile_layer_*`,
  `bk_tilecollider_*` `bk_tile_collider_*`, `bk_soundboard_*` `bk_sound_board_*`, `bk_surface_draw_particleset` and
  `bk_gpu_canvas_draw_particleset` end in `_particle_set`, and `BkImgControl` with `bk_img_control_*` is `BkControl` with
  `bk_control_*`.
- Rust: `Mods::bits` and `Mods::from_bits` are `u32`, no longer `u8`, and `CTRL` is 2 and `SHIFT` 1, no longer 1 and 2: check
  numbers written by hand. The constants `BK_UI_MOD_*` are `BK_MOD_*`.
- Rust: `data::Value`, `data::Event` and `data::Format` have a new variant for HTML and `WriteOptions` a new field: a `match`
  or a literal that lists them all needs one more line.
- Python: nothing to change.

### Input

- One set of modifier bits: Shift 1, Ctrl 2, Alt 4, Super 8, as window events and Python's `KMOD_*` had them. The UI's keys, the
  image tools and the actions' chords had Ctrl 1 and Shift 2, so an event's `mods` passed to `bk_ui_key` compiled and turned
  Ctrl+C into Shift+C; now it can be passed as it is. C's `BK_MOD_*` no longer need `BK_WINDOW`. Rust gains
  `InputEvent::modifiers` and `PointerState::modifiers`, which give a `Mods`. Bindings, shortcuts and scripts are saved with
  names (`ctrl+s`), so files read as before.
- C: the 94 `#define`s of names from before 0.36 are gone, as announced there.

### Web documents

- `brightkiln::web::encoding`: the 40 character encodings of the WHATWG Encoding
  Standard, found by any of their 228 labels, decoded and encoded exactly as browsers do it. `Encoding::decode` never fails and
  minds byte order marks, `decode_strict` and `encode_strict` say where the first problem is, `Encoding::encode` writes missing
  characters as `&#1234;` as forms do, and `Decoder` and `Encoder` take input a piece at a time. The new `html` feature holds
  the web modules and is on by default.
- `data::HtmlReader` reads HTML a piece at a time, as browsers do: every state of the HTML Standard's tokenizer (its new
  processing instructions included), all 2,231 named character references, and the page's encoding found from its byte order
  mark, `HtmlOptions::encoding` or its own `<meta>`. Bad markup never fails, only limits do; the errors the standard names are
  listed with their places if asked for (`HtmlOptions::max_errors`). `Encoding::from_html` finds the encoding alone.
- `Document::read_html`, `parse_html`, `load_html` and `Format::Html`: HTML as a tree beside XML and JSON, built by the HTML
  Standard's rules, so the tree of any page, however broken, is the one browsers make. `read_html_fragment` and
  `set_inner_html` read a piece as in its place, `to_html`, `inner_html` and `save_html` write as browsers do,
  `read_html_report` lists the encoding and the errors with their places, and `html_quirks` tells how a browser would show the
  page. Scripts are kept, not run. Elements hold whether they are HTML's, SVG's or MathML's (`HtmlNamespace`,
  `Value::HtmlElement`, `Event::StartHtmlElement`); the binary form keeps that with three new tags, which brightkiln before
  0.37 refuses with an error, and XML is written as XHTML with its namespaces. Without `Limits::max_nodes`, a page has a limit
  that grows with its size, against small pages that would make huge trees.
- `brightkiln::web::css`: CSS as data, read as CSS Syntax 3 says. `StyleSheet` holds
  rules, nested ones too, declarations and their values, each with its place in the text; all can be changed or made in code,
  and `to_string()` writes them back. Bad CSS never fails: what a browser leaves out is left out, and listed if asked for
  (`CssOptions::max_errors`). What properties mean comes with 0.38.
- Selectors: `query`, `query_all`, `matches` and `closest` on every `Document` and `Node`, HTML and XML alike, with Selectors
  4: `:is()`, `:not()`, `:has()`, `:nth-child(2n of ...)`, `:lang()`, `:dir()`, forms and links, case and quirks mode as in
  browsers. `Selector` is one read once (with namespaces and its own limits on length and nesting, and `specificities`), and
  `Matcher` asks one about many elements. Searches take time in step with the document, whatever the selector. What needs a
  live page (`:hover`, `:visited`, `:valid`, pseudo-elements) is read and matches nothing, and what a `<template>` holds is
  found only from inside it.
- `brightkiln::web::url`: URLs exactly as browsers read them. `Url::parse`, `join`
  against a base, every part read and changed, `UrlParams` for a query's names and values, `to_display` for showing one, and
  `Url::get` and `set` as a page's scripts have them (`UrlPart::Pathname`). A query can be in the encoding of the page that the
  link is in, and `parse_report` lists what the standard would rather have otherwise, with its place.
- `brightkiln::web::idna`: international host names (UTS #46, Unicode 17) to ASCII and back, as lenient as browsers or as strict
  as the DNS, and Punycode by itself. `Url` uses it by itself.
- C and Python have all of it. Python's `data` reads and writes `"html"` (`Document.parse(page, "html")`, `loads_html`, `inner_html`,
  `parse_html_report`, a `Reader` of tags), every `Document` and `Node` has `query`, `query_all`, `matches` and `closest`, and the
  new module `brightkiln.web` has `Url`, `Selector`, `parse_css` (a sheet as a `data.Document`), `decode` and `encode` in the
  web's encodings, and host names. C has `BK_DATA_HTML` in every `bk_data_*` call that takes a format, but for the streaming
  writer, and `bk_html_*`, `bk_data_query`, `bk_css_*`, `bk_url_*`, `bk_idna_*` and `bk_encoding_*` with `-DBK_HTML`. No struct of
  0.36 changed; an element's `BkDataValue.i`, 0 before, now tells HTML's elements from XML's.
- All the text inside a node, as a page's `textContent`: `Node::text_content`, C's `bk_data_node_text_content` and Python's
  `Node.text_content`, for XML too.
- HTML pages may be 4,096 levels deep by default (`max_depth`; JSON and XML stay at 256), as each tag that a page leaves open can
  make it deeper. Selectors take no longer in deep pages, `:lang()`, `:dir()` and `:disabled` included.
- A guide, [docs/web.md](docs/web.md), a chapter on web pages in the three tutorials (19; those after it move up by one), and
  the page_lab demo in the three languages (`demos/web/`), which write the same files.
- The license line gains `BSD-3-Clause`, for the standards' tables of encodings and references; the notice is in the wheel too.

### Windows

- Windows are on winit 0.30.13 (from 0.29.15); nothing changes in how brightkiln is called. Debug builds on macOS 26 no longer
  stop when the screens are asked about, also in a program that depends on brightkiln, which had to turn a check off for it.
  A size or focus that changes between two polls on macOS, which winit now drops, is still told, once. A change of scale that
  comes with a size, as every new window's does on a Retina screen, gives one `BK_EV_RESIZED` where it gave two that said the
  same. A window with a frame callback that was covered just before `run()` started is left undrawn from the start, as
  documented (that was missed before on X11). While macOS switches a GPU window into or out of its fullscreen, the picture
  stands still and frames go on at 60 a second in `run()`. Exclusive fullscreen asked for by a polled window after a `run()` has
  ended finishes now on macOS, and a fullscreen entry that macOS refuses no longer hangs the program. A new test (`tests/window_loop.rs`) opens windows on Linux, macOS
  and Windows and holds polling and `run()` to what they promise of each other.

## 0.36.1 (2026-12-27)

Installing and polish. `pip install brightkiln` installs a ready-made wheel on macOS, Windows and Linux, the GPU renderer
included, and the documentation has a website, <https://ethicsyber.github.io/brightkiln/>. Sound output drops far fewer
blocks, a hidden GPU window no longer keeps the computer busy, and C and Python reach some calls that only Rust had: measuring
sound, saving as a save dialog says, and names for cursor grab modes and controller buttons. CI runs the tests on Linux,
macOS and Windows, and what it found is fixed. Nothing breaks: programs written for 0.36.0 need no change.

### Installing from PyPI

- Python: wheels for macOS (arm64 and x86_64), Windows (x86_64) and Linux (x86_64 and aarch64, glibc 2.28 and later), built by
  the `release` workflow when a version's tag is pushed. Each is tested installed, away from the repository
  (`scripts/check_wheel.py`), on Python 3.9 and 3.15, then goes to TestPyPI and, once approved, to PyPI.
- Python: `pip install .` in a clone builds the library, GPU renderer included, and installs the package.
  `scripts/build_wheel.py` makes the wheel, with Python's standard library alone: named for the platform it reads from the
  library (the oldest macOS, the newest glibc it asks for), with the licences of every crate in it.
- Linux: the library loads on a system without X11 (it needed `libX11` and `libX11-xcb` even to draw into memory); X11's
  libraries are looked for when a window opens. One that is missing is named, with the package it comes in, where
  `libxkbcommon-x11` was "brightkiln panicked" and the others "could not connect to the display server".
- Docs: the README, the Python tutorial and the website start from `pip install brightkiln`.

### The website, the docs and the roadmap

- A website for the documentation, built by `scripts/build_site.py` from `docs/*.md`, the roadmap and this file with Python's
  standard library alone, into `target/site` (`--serve` shows it on this computer). A home page; the tutorials by chapter, in
  Rust, C and Python with a switch that keeps your place; the guides; the Python and C references by area; the Rust reference
  from `cargo doc` in the site's colours (`--rust`); search, dark and light, phones. `--check` follows every link, as the tests
  do, and the `pages` workflow publishes it to GitHub Pages. It stands in until Web Kiln builds the site in 0.38. The commit
  IDs quoted here and in `dev/` are those of the repository's rewritten history.
- Fixed in the docs, found by building them: a line in the image editor's guide that Markdown read as a quotation, formulas in
  the C guide that it broke into lists, and powers (`2**32`) in the Python reference that it read as bold.
- Roadmap: a terminal app (0.44, Terminal III), with colour emoji moved to it from Type III and the system's own fonts; the
  system clipboard in 0.40; speed and safety spelled out for 0.41's terminal; Type II's ligatures applied by the text
  engine. 3D and everything after it move up by one version.

### Sound

- Sound output drops far fewer blocks. A call that held the mixer just as a block was due made it silent, a click of about 5
  ms; the audio thread now waits for it for up to a quarter of the block, and never more than 2 ms. In a test that changes
  something every 200 microseconds, 11 blocks of 750 were lost and now none; a hold of 10 ms still costs blocks.
- Soundboards: reading and converting sounds no longer holds the mixer. From C and Python that is so for `add_pad`,
  `set_pad_sound`, loading a board and saving one; in Rust there are `Soundboard::prepare` (with `PreparedBoard::build`),
  `add_prepared_pad` and `set_prepared_pad_sound`. An output frees unloaded sounds after it has let go of the mixer.
- Measuring sound from C and Python, which was Rust only: `bk_audio_spectrum`, `bk_audio_goertzel` and
  `bk_audio_buffer_dominant_frequency`; `audio.spectrum`, `audio.goertzel` and `AudioBuffer.dominant_frequency()`. The
  audio guide shows them in the three languages, and says what interleaved stereo samples do to the first two. Fixed:
  `goertzel` of a single sample, or at a frequency near the largest a number holds, and `dominant_frequency` of samples near the
  largest a float holds could give a value that is not a number.

### Windows and controllers

- Fixed: `run()` without an `fps` drew thousands of frames a second while a GPU window was hidden, as macOS says it is behind
  another one or on another desktop: nothing was shown, so nothing paced it. It keeps to 60 a second then.
- C: `BK_GRAB_NONE`, `BK_GRAB_CONFINED` and `BK_GRAB_LOCKED` for a window's cursor grab, which took bare numbers; and
  `bk_gamepad_button_name` and `bk_gamepad_axis_name`, the standard controls' names as bindings write them. Rust has
  `gamepad::button_name` and `axis_name` beside its tables. The demos use them, and the C demos draw a particle set or an
  emitter with the one call there is for it, without copying the particles out first.

### Images, documents and files

- One call to save a document as a save dialog's result says, from C and Python too: `bk_img_doc_save_as` and
  `Document.save_as` (Rust's `SaveFormat::write`). Given no format, they go by the path's extension, as
  `SaveFormat::for_path` does in Rust.
- Fixed: a whole name typed in the save dialog over the stem it selects (`sun.jpg` over `Untitled` in `Untitled.bkimage`) was
  saved as `sun.jpg.bkimage`. It is `sun.jpg` now, a JPEG, as when it is typed over everything; `sun.v2` still gets
  the extension of the format chosen.
- Fixed: a document view (`View`, `bk_img_view_*`) could go on saying that it was still drawing, with its last chunks missing,
  until something made it draw again, when the drawing ended at the very moment the program looked; and a wait on it from
  C or Python could then never return. The image editor's canvas could stay stale that way.
- Fixed (from fuzzing `stroke_outline`): a stroke with round joins (`Path::stroked`, and shapes the editor outlines with it)
  could have holes, or draw nothing in places, where a line turned straight back over itself, most often on a diagonal.
  Other strokes come out as before, byte for byte.
- Windows, whose tests CI ran for the first time: a pipeline, batch or report saved there writes its relative paths with `/`,
  so that it opens on every system (it wrote `\`, which only Windows reads); and opening a folder as a sound says that it is
  not a file, where it said "Access is denied".

### Python and time zones

- Python: objects still alive when the interpreter exits are freed quietly. 25 classes (`Surface`, `Font`, `Control`, `ui.Ui`,
  most of `imaging` and `browse`) could print "Exception ignored in ... `__del__`" then, their module's names being gone.
- Fixed: time zones read from the files of some older systems (AlmaLinux 8) had summer time before their first change, so
  `EST5EDT` was an hour off before 1918. They have standard time there now, as glibc and Python read them.

### Tests and CI

- CI: what its first run showed. The tests run after a lint that fails, one job installs what the image reference tests
  compare with, and `test_paths.py` no longer tries a name Windows cannot have,
  and the case folding test holds when Rust's own Unicode version is newer than the library's 17.0.
- CI: all 30 C smoke tests run (`scripts/c_smoke.sh`; 11 did), and the weekly fuzzing takes every target of `fuzz/Cargo.toml`
  (72; it named 13, and one that is gone). The actions are the versions that run on Node 24.
- CI: the browse, editor and batch tests run on Windows as well as on Linux and the Mac.
- CI: the weekly fuzz jobs have the packages their targets need to build, and the sanitizer and coverage jobs time to end.
  Miri runs the quick tests, all but the 125 that `scripts/miri_slow.txt` names (`scripts/miri.sh`): it never got through them all.
- `.gitattributes`: a checkout has the files' own bytes on every system (Git for Windows would change their line ends).

## 0.36.0 (2026-12-24)

Consolidation. A pass over the whole library, so that its areas, written over thirty versions, follow one set of rules:
every C object is a checked handle and every C call that can fail returns a status; errors have a kind and a message;
long calls everywhere take one control that can cancel them; paths are the system's own bytes; modes are enums in Rust and
words in Python; settings are changed in one call that cannot lose another thread's change. The UI's text areas hold rich
text with links, count as the text engine counts, stay quick in lines of any length, and gain find and replace, which
matches by Unicode's case folding and normalization; the image editor's Text dialog styles any part of a text layer. A new
area, `platform`, makes its own calls to macOS, Linux and Windows: time zones, watched folders, monitors' colour profiles
and files dragged out to other programs. The documentation is whole in the three languages: a tutorial each for Rust, C
and Python with the same 22 chapters, every guide's section in all three, and every demo written in all three, each trio
writing the same files byte for byte, all of it run by the tests and by CI.

### Moving from 0.35

Each change is described where it is listed below, most with a "Migration" of their own.

- The old C names still compile for this version, as `#define`s of the new ones, and go in 0.37 (`BK_NO_DEPRECATED` leaves
  them out): the calls that joined words (`bk_particleset_*` is `bk_particle_set_*`, also `bk_tilelayer_*`,
  `bk_tilecollider_*`, `bk_soundboard_*`) and `BkImgControl` with `bk_img_control_*` (`BkControl`, `bk_control_*`).
- C: the game layer's constructors return a status and give the object through a last `out_*` pointer; handles are
  numbers, no longer pointers; `BkUiTheme` and `BkEditorOptions` start with `struct_size`.
- C and Rust: positions in the UI's text fields are bytes, not characters. Python's stay `str` indices.
- Rust: errors that were a `String` are types with a `kind` and a `message`; window modes, cursors and vsync are enums;
  `BrowserEvent` has a new value; `utc_offset` is an `Option`, and left out it means the system's time
  zone (in C and Python too), where it was UTC.
- Python: `Document.export_layers_to` returns the paths written, not how many; the areas' errors are all
  `BrightkilnError`s.

### Conventions: handles, results, errors, paths, options

- Paths, names, errors and Rust's missing calls, for imaging, documents, the browser, data and zip. Paths
  through the C API are the system's bytes in and out (`src/ffi_path.rs`): on Unix any bytes but NUL, so a file
  name that is not UTF-8 opens, saves and comes back from a report as it is (where the file system takes one:
  Linux's do, macOS's refuse it as "Illegal byte sequence"); on Windows UTF-8 with WTF-8's form for
  unpaired surrogates; an empty path, a NUL inside and a null pointer are refused with their own messages. Python
  takes `str`, `bytes` or any path-like for every such path and gives paths back as `str` (`os.fsencode` /
  `os.fsdecode`), where some calls encoded `str` as UTF-8 and failed on names `os.listdir` gives. The 97 handle
  out-parameters of the C API are named `out_*` (the header only). Python's `CompressError`, `DataError`,
  `TextError` and `ecs.WorldTextError` are `BrightkilnError`s too (still `ValueError`s). Rust gains what only C
  reached: `Raster::convert_on`, `Runner::with_threads`, `EncodeOptions::with_threads` (image_lab uses it),
  `data::Document::graft`, `TextLayer::layout_and_fonts`, `imaging::browse::places_to_text`,
  `imaging::write_atomic` and `EastAsianWidth::abbr` (text_lab uses it). Fixed: `bk_editor_run` with a path count
  whose array size overflows gave `BK_ERR_PANIC`, now `BK_ERR_INVALID`.
- Fixed (from fuzzing): the browser's rename and new-folder dialogs made the change in the folder shown when OK
  was pressed, not the one they were asked in: a rename asked for, then the browser moved (`..`, the path bar, a
  crumb), then OK, moved the entry into the new folder under its new name. Both now act in the folder they were
  asked in (a rename in its entry's own folder). Found when `browse_ffi_calls`, run on random seeds, wandered out
  of its folder and renamed and made folders across the sandbox's `/home`.
- A root for the file dialogs and the browser panel: `BrowserOptions::root` (`"root"` in the options'
  text, so C and Python too) keeps a browser inside one folder: it starts there, going above it and places, typed
  paths, links and states outside it are refused with a message, and the save dialog refuses a typed path whose
  folder is outside. `AppOptions::files_root` gives the editor app's dialogs one. The `browse_ffi_calls` and
  `editor_app` fuzz targets keep their browsers to their own temporary folders with it, `browse_ffi_calls`
  checking after every step that they stayed there; both empty their folders for every input, and `editor_app`
  starts the New dialog at 64 by 48 pixels and types numbers of at most 3 digits into dialogs (a 1920 by 1080
  picture took 25 s under the fuzzer's instrumentation, and typed 8000-pixel pictures ran out of its 2 GB), so
  30-minute runs no longer do little but replay slow inputs. Python option text takes path-like values as their `str`.
- One control for long calls. C's `BkImgControl` is `BkControl` (`bk_control_new`, `_free`,
  `_cancel`, `_reset`, `_cancelled`, `_threads`, `_set_threads`, `_progress`, `_live_handles`), and the long calls
  outside imaging take one through `_ctl` forms for its cancel flag: `bk_data_parse_ctl`, `bk_data_load_ctl`,
  `bk_deflate_ctl`, `bk_inflate_ctl`, `bk_zip_reader_open_ctl`, `bk_zip_reader_read_ctl`, `bk_zip_writer_add_ctl`,
  `bk_zip_writer_save_ctl` and `bk_ecs_world_load_ctl` (a cancel is `BK_ERR_CANCELLED`, `BK_COMPRESS_E_CANCELLED`
  for compress and zip). Rust has `brightkiln::Runner` (the imaging runner) and `_on` forms taking one:
  `compress::deflate_on`, `inflate_on`, `ZipReader::open_on`, `new_on`, `read_on`, `ZipWriter::add_on`,
  `finish_on`, `data::Document::read_on` and `load_on` (any `data::Format`) and `ecs::World::load_on`. Python's
  `Control` is `brightkiln.Control` (`imaging.Control` the same class), with `brightkiln.Cancelled`
  (`imaging.Cancelled` one too), and `control=` on `compress.deflate`, `inflate`, `ZipReader` from a path,
  `ZipReader.read`, `ZipWriter.add`, `save`, the `data.loads_*` calls, `data.load`, `Document.parse`, `Document.load`
  and `ecs.World.load`. The flag is checked as the work goes (every 64 KiB of data input or deflate output, 256 KiB
  of inflate output, 1024 central directory entries or world text lines, 256 entities); a cancelled call leaves
  nothing half made (no entry added, the world as it was), and with the flag not set the results are the plain
  calls' byte for byte. Migration: `BkImgControl` and `bk_img_control_*` are `#define`s of the new names until 0.37
  (`BK_NO_DEPRECATED` leaves them out); `compress::ErrorKind` gains `Cancelled`; `data::DataError` and
  `ecs::WorldTextError` gain a `kind` (`data::ErrorKind`, `ecs::WorldTextErrorKind`: `Invalid`, `Io`, `Cancelled`)
  and are `#[non_exhaustive]`, so they are made with `DataError::new` and `WorldTextError::new` (new), not
  struct literals.
- The game layer's C objects as checked handles, results through `out_*` pointers, one naming rule and
  paths as the system's bytes. Surfaces, fonts, the text engine's font sets, rich texts and layouts, animations,
  timers, windows, GPU contexts, canvases and images are numbers in a table, never reused, as the other areas'
  handles have been: a freed, made-up or wrong-kind handle is `BK_ERR_HANDLE` instead of undefined behaviour, every
  `_free` returns a status (a second free is `BK_ERR_HANDLE`), and each kind has `*_live_handles` (new:
  `bk_surface_`, `bk_font_`, `bk_font_set_`, `bk_rich_text_`, `bk_layout_`, `bk_animation_`, `bk_timers_`,
  `bk_display_`, `bk_gpu_window_`, `bk_gpu_context_`, `bk_gpu_canvas_`, `bk_gpu_image_live_handles`,
  `bk_buffer_live_handles`). Objects are locked for each call, so any thread may use them (windows stay on the main
  thread); a free racing a draw on another thread is safe; two threads drawing two surfaces onto each other do not
  deadlock. A window's surface and canvas are handles the window owns (`bk_surface_free` / `bk_gpu_canvas_free`
  refuse them; they go when the window closes). `bk_buffer_free` checks what it is given: a pointer the library did
  not hand out, or one freed already, is `BK_ERR_HANDLE`, a wrong length `BK_ERR_INVALID`. The cost, measured
  before and after (`tests/ffi_handles_bench.rs`): blits and text within noise; about 12 ns more for the tiniest
  calls (`bk_surface_set_pixel`, `bk_surface_width`), which `bk_surface_pixels` avoids for per-pixel work. Paths
  are the system's bytes (C) and `str`, `bytes` or path-like (Python) for UI themes and dock layouts, tile layers,
  emitter configs, world files, audio files (`bk_audio_decode_file`, `bk_audio_save_wav`, `bk_audio_stream_open`),
  soundboard layouts and their folders, and files dropped on windows (given back as the system's bytes; Python
  gives `str`). Migration: the constructors that returned a handle or `NULL` (`bk_surface_new`, `_from_rgba`,
  `_load`; `bk_font_load`, `bk_font_builtin`; `bk_display_open`, `_open_ex`, `bk_display_surface`;
  `bk_gpu_context_new`, `bk_gpu_canvas_new`, `_read`, `_to_image`, `bk_gpu_image_new`, `bk_gpu_window_open`,
  `_open_ex`, `_open_shared`, `_canvas`, `_context`, `_image_new`; `bk_timers_new`; `bk_animation_new`) and the
  animation getters (`bk_animation_frame`, `_step`, `_time`) return a status and give their result through a last
  `out_*` pointer, with the reason in `bk_last_error_message` (same names: a signature cannot have an alias); the
  calls giving text or lists by length (`bk_display_monitor_name`, `_drop_path`, `_video_modes`, `_pressed_keys`,
  the `bk_gpu_window_` twins, `bk_gpu_window_vsync_modes`, `bk_gpu_window_adapter_name`,
  `bk_gpu_context_adapter_name`) return a status with an `out_len` / `out_count`; the 11 `_free` calls that returned
  `void` return a status; `BkSurface *` and the other handles are numbers, not pointers to read. The 84 calls that
  joined words are split (`bk_particleset_*` is `bk_particle_set_*`, `bk_tilelayer_*` `bk_tile_layer_*`,
  `bk_tilecollider_*` `bk_tile_collider_*`, `bk_soundboard_*` `bk_sound_board_*`, `bk_surface_draw_particleset`
  and `bk_gpu_canvas_draw_particleset` `_particle_set`), the old names `#define`s of the new until 0.37
  (`BK_NO_DEPRECATED` leaves them out). Rust: `Display::drop_path` and `GpuDisplay::drop_path` give a `PathBuf`
  (was a `String`, lossy for names that are not UTF-8); `audio::decode_file`, `FileSource::open` and
  `StreamDecoder::open` take `impl AsRef<Path>` (old calls still compile); the GPU, window and timer C calls are
  re-exported from the crate root like the other areas'.
- Fixed: a soundboard layout in a folder whose name is not UTF-8 loaded without its sounds (each pad's file was read
  through a lossy text form of its path).
- Typed errors and audio's control. The calls that gave `Result<_, String>` give an error with a kind
  and a message: `audio::AudioError` (every audio call: buffers, decoding, synthesis, the mixer, streams, the
  soundboard, outputs), `window_size::WindowError` (`Display`, `GpuDisplay`'s window calls, `WindowOptions`,
  `cursor`), `actions::ActionsError`, `gamepad::GamepadError` and `timers::TimersError`, each `#[non_exhaustive]`
  (made with `new`) with a `kind` of the new `brightkiln::ErrorKind` (`Invalid`, `Io`, `Decode`, `Unsupported`,
  `Limit`, `Device`, `Display`, `Cancelled`) and the same message as before (what `Display` shows). `imageio::decode`
  and `encode_png` give an `imaging::ImagingError`, `text::Font::from_bytes` a `TextError` and `ui::Chord::parse` a
  `UiError::Shortcut`. C statuses come from the kind: decoding MP4, Matroska, Opus or MP3 Layer I/II is
  `BK_ERR_UNSUPPORTED` (was `BK_ERR_DECODE`), more audio than a buffer holds or an audio file over 1 GiB
  `BK_ERR_LIMIT`, a bad rate to `bk_audio_output_start_silent` `BK_ERR_INVALID` (was `BK_ERR_DEVICE`), too many
  timers `BK_ERR_LIMIT` (was `BK_ERR_INVALID`), a cursor grab mode that is not 0, 1 or 2 `BK_ERR_INVALID` (was
  `BK_ERR_DISPLAY`). Python: `audio.AudioError`, `brightkiln.WindowError` and `brightkiln.InputError` (actions and
  gamepads) are `BrightkilnError`s with `kind` and `code`, raised where `BrightkilnError` itself was; invalid input to
  actions and gamepads raises `InvalidInputError`, an `InputError` that is a `ValueError` as before. Long audio calls
  can be cancelled: Rust `audio::decode::decode_on`, `decode_file_on`, `StreamDecoder::open_on`, `from_bytes_on` and
  `seek_on` take a `brightkiln::Runner`; C `bk_audio_decode_ctl`, `bk_audio_decode_file_ctl`,
  `bk_audio_stream_open_ctl`, `bk_audio_stream_open_memory_ctl` and `bk_audio_stream_seek_ctl` a `BkControl`;
  Python `control=` on `audio.load`, `audio.loads`, `AudioStream.open`, `AudioStream.from_bytes` and
  `AudioStream.seek`, raising `audio.Cancelled` (an `AudioError` and a `brightkiln.Cancelled`). The decoders check
  the flag between frames, packets, ADPCM blocks and every megabyte of PCM, an MP3's search for its first frame
  every 64 KiB and a seek's walk frame by frame; with the flag not set the samples are the plain calls' (tested for
  every format). A seek cancelled under way leaves the stream at frame 0. Migration: code using an audio, window,
  actions, gamepad or timers error as a `String` uses `.message` or `.to_string()` (no `From<_> for String`);
  `Soundboard::press_key` gives an `Option<AudioError>`; `?` from these calls into a `String` error needs
  `.map_err(|e| e.to_string())`.
- Modes as enums, option structs as text, Rust's C-only calls public, the editor's dialog options and
  a check of the C API's conventions. Rust's windows take and give `SurfaceMode`, `WindowMode`, `VsyncMode`,
  `CursorGrab` and `cursor::CursorShape` (`#[repr(u32)]` with the C numbers, `u32::from` and `try_from` between
  them), and so do the UI's and the image tools' cursors (`Ui::cursor`, `ToolCursor::shape`, `editor::App::cursor`);
  C and Python keep their numbers. The blit, tile body and window options read and write one JSON object, defaults
  left out, for settings files: Rust `BlitOptions::from_text` / `to_text` (and `str::parse`), `TileBodyOptions`'s,
  `WindowOptions`'s (checked as `validate` checks); C `bk_blit_options_from_text` / `_to_text`,
  `bk_tile_body_options_from_text` / `_to_text`, `bk_window_options_from_text` / `_to_text`; Python
  `bk.BlitOptions`, `bk.WindowOptions` and `tiles.TileBodyOptions`, objects passed with `**options` to `blit`,
  `display.set_mode`, `Window`, `gpu.Window` and `TileCollider.sync`, whose keyword defaults now come from C
  (`bk_window_options`, `bk_tile_body_options_default`; the values are unchanged), and Python's window options are
  checked by C's `bk_window_options_check` (its messages). `display.set_mode` and `bk.Window` take `vsync=` too
  (checked; the software window ignores it). Python's ECS has the built-in components typed, as `transform` was:
  `World.velocity`, `sprite`, `collider`, `camera_follow`, `name`, `body` and their setters, with
  `ecs.VelocityValue`, `SpriteValue`, `ColliderValue` (`.rect`, `.circle`) and `CameraFollowValue` (defaults from
  C's `_init` calls). Rust gains `Ui::last_draw_list`, `ui::layout_font`, `ecs::inspector_count` and
  `imaging::browse::places_from_text` (and a doc example for `GeneralCategory::abbr`). `BkEditorOptions` gains
  `files_root`, `thumbnail_cache`, `utc_offset` and `places` (the dialogs' folder root, disk cache, dates' UTC
  offset and places, as JSON), with Python keywords on `editor.run` and `run_script`, and starts with
  `struct_size`, so later versions can add fields without breaking options made with this header.
  `scripts/audit_api.py --check` (run by `tests/api_conventions.rs`) fails on a C call that can fail without a
  status, a `_new` without a `_free`, a handle out-parameter not named `out_*` or a C call Python never names; a new
  fuzz target, `option_text`, checks the texts' round trips and that C reads them as Rust does. Migration (Rust):
  `set_surface_mode(SurfaceMode::Follow, ..)`, `set_window_mode(WindowMode::Borderless, ..)`,
  `set_vsync(VsyncMode::Mailbox)` (gives the mode, no longer a `Result`), `vsync_modes()` gives `Vec<VsyncMode>`,
  `set_cursor_grab(CursorGrab::Confined)`, `set_cursor(CursorShape::Hand)` (no longer a `Result`),
  `Ui::set_widget_cursor(id, Some(shape))` (`None` for `BK_CURSOR_AUTO`), `widget_cursor` gives an `Option`, and
  `pick_vsync` takes and gives `VsyncMode` (no error); `WindowOptions` keeps its `u32` fields
  (`SurfaceMode::Follow.into()`). Migration (C): `BkEditorOptions` begins with `struct_size` and has new fields at
  the end: options filled by `bk_editor_options_defaults` need only a rebuild, options made by hand set them.
- Setters that cannot lose a change, C and Python parity with Rust, a fuzz target for the game layer and
  mode words in Python. Settings read, changed and written back in two calls lost another thread's change made in
  between (Python's `imaging.Layer`, `Meta` and `Animation` properties and `collide.World`'s settings did so): new C
  calls write only the fields a mask names, in one locked call, `bk_img_doc_layer_update` (`BK_IMG_LAYER_SET_*`),
  `bk_img_meta_update_fields` (`BK_IMG_META_SET_*`), `bk_img_anim_update_info` (`BK_IMG_ANIM_SET_*`) and
  `bk_physics_world_update_settings` (`BK_PHYSICS_SET_*`); every named field is checked before any is set, an
  unknown bit is refused, and the `_set_info` / `_set_fields` / `_set_settings` calls are the same with every bit.
  `bk_img_meta_set_texts`, `_set_chunks` and `_set_segments` (new `BkImgChunk`, `BkImgSegment`) replace a whole
  list in one call, all or nothing. Python's properties use them, so threads setting different properties keep
  every change, and setting `Meta.text`, `png_chunks` or `jpeg_segments` with a bad entry now leaves the old list
  (it was half replaced). Batch settings from C and Python (they were batch documents only):
  `bk_img_batch_set_settings` takes an object of any of `output_format`, `existing`, `animation_in`,
  `animation_out` and `open`, as the batch document writes them (keys left out keep their values; nothing changes
  when one is refused), and `bk_img_batch_settings` gives all five; Python's `Batch.settings`, `set_settings(**keys)`
  and a property for each key. `bk_img_doc_export_layers_to_files` writes the layer files as
  `bk_img_doc_export_layers_to` does and gives their ids, names and paths (`bk_img_layer_files_path`, the system's
  bytes; the bytes are not kept); Python's `Document.export_layers_to` returns the paths, as Rust's does. Rust
  gains `imaging::quantize_on`, `quantize_all` and `quantize_all_on` (one palette for several rasters, as
  `bk_img_quantize` chooses one) and a public `Raster::to_indexed_on`; `imaging_ffi_calls` compares quantizing up
  to three rasters together. Python takes modes as words beside the numbers, as the option text writes them:
  `window_mode="borderless"` (`display.set_mode`, `Window`, `gpu.Window`, `set_window_mode`, `WindowOptions`) and
  `vsync="mailbox"` (`gpu.Window`, `set_vsync`, `WindowOptions`), and the getters give `bk.WindowMode` /
  `bk.VsyncMode` members (`IntEnum`s: equal to the numbers and to the old constants, which are now those members,
  with the word as their `str` and `.word`); blits already took `blend="add"`. A new fuzz target, `game_ffi_calls`,
  drives surfaces (checked pixel for pixel against Rust), the built-in font, font sets, rich texts and layouts,
  timers, sprite animations, tile layers and colliders, particle sets and buffers through the C API, and gives every
  kind's calls freed, made-up, null and other kinds' handles, displays included (never opened: headless), checking
  each is refused and that every kind's live count is back where it started after each input (the fuzz crate builds
  brightkiln with `window` for the display calls). Migration (Python): `Document.export_layers_to` returns a list of
  paths, not a count (`len()` of it is the count).

### The UI: rich text areas, links, finding

- One text unit for the UI. Text inputs' and text areas' positions are byte offsets into the text's
  UTF-8 on character boundaries, as the text engine's layouts and rich text count, in Rust and C: `Ui::caret`,
  `text_selection`, `set_text_selection`, `replace_range` and `text_len` (`bk_ui_caret`, `bk_ui_text_selection`,
  `_set_text_selection`, `_replace_range`, `_text_len`), and the IME composition's cursor (`Ui::ime_preedit`,
  `bk_ui_ime_preedit`'s `BkUiRange`: bytes of the composition, as winit and the platforms give it). An offset past
  the end or inside a character is refused (`UiError::InvalidValue`, `BK_ERR_INVALID`) rather than moved. The
  editor counts bytes inside too (no more converting characters to bytes for every layout call) and keeps each
  line's start in characters beside its start in bytes, so `Ui::text_bytes_to_chars` / `text_chars_to_bytes`
  (`bk_ui_text_bytes_to_chars`, `_chars_to_bytes`) convert within one line, and `Ui::text_chars` /
  `bk_ui_text_chars` give the length in characters; `max_chars` stays a count of characters (the one count not in
  bytes). Python keeps `str` indices everywhere (`caret`, `text_selection`, `set_text_selection`, `replace_range`,
  `ime_preedit`'s cursor; `text_len` is `len()` of the text), converting through those calls. The theme gains
  `selection_inactive` (`Theme`, theme text, `BkUiTheme`, Python's `Theme`), the selection's colour while the window
  is unfocused (`Ui::set_window_focus`), a grey by default. `BkUiTheme` starts with `size_t struct_size`, which the
  caller sets before any call that reads or fills a theme (`BkUiTheme t = {.struct_size = sizeof(BkUiTheme)};`):
  every call reads and writes only the fields that size covers (later versions add fields at the end), and refuses
  a size this library does not read. The file dialogs, which select a name's stem and put the caret after a completed path,
  count bytes too.
  Migration: C and Rust code that counted characters in the UI's text API counts bytes (ASCII text is unchanged;
  for other text an offset inside a character is now an error, so most such code fails loudly); C code fills a
  `BkUiTheme` only after setting `struct_size` (`bk_ui_theme_default` and `bk_ui_theme` no longer take a zeroed or
  uninitialised struct).
- Span tags and links. A `RichText` span carries a tag (`Span::tag`, a `u64` of the program's own, 0 for
  none): `RichText::push_tagged_span` (`push_span` is it with 0), carried by `replace_range` as the span is;
  `RichText::tagged_span_at` and `tagged_spans`. Layout ignores tags (glyphs and lines as without them), and
  `Layout::span_at(x, y)` gives the innermost tagged span under a point (`TaggedSpan`: the tag and the span's whole
  range): the grapheme cluster whose box holds the point, `None` past a line's end, above or below the lines and over
  a line break; `Layout::tagged_spans`. C: `bk_rich_text_push_span_tagged`, `bk_rich_text_span_tag`,
  `bk_layout_span_at`; Python: `RichText.push_span(..., tag=)`, `Span.tag`, `text.TaggedSpan`, `Layout.span_at`.
  In the UI a rich label's tagged spans are links: drawn in the theme's new `link` colour where their own style
  sets none and in `link_hover` under the pointer; the hand cursor over them; `Ui::hovered_link` (the label and the
  tag; C `bk_ui_hovered_link`, Python `Ui.hovered_link`); a click (pressed and released on the same link) queues
  `UiEventKind::LinkActivated { tag }` (C `BK_UI_EVENT_LINK` with the tag in `data`, Python `"link"` with
  `UiEvent.tag`). A label with links takes the keyboard focus (`Ui::focus`, a click on a link, Tab): Tab and
  Shift+Tab walk its links one by one before moving on, the focus outline goes around the focused link, and Enter,
  Space or accept opens it. Links are hit tested where the label was last drawn; a label changed since, disabled,
  hidden or removed has none under the pointer. Links survive wrapping and an ellipsis (a link cut off by one takes
  no focus). The `text_ffi_calls` fuzz target pushes tagged spans and hit tests them, `ui_events` gives its rich
  label links (set again over fuzzed ranges) and checks that the hovered link and every link event name a link the
  label has. Migration: `BkUiTheme` gains `link` and `link_hover` at its end, and `BK_UI_EVENT_LINK` is a new event
  kind (a `match` on `UiEventKind` outside the crate already needs a `_` arm).
- Rich text areas. A text area holds rich text (`Ui::add_rich_text_area`, `set_rich_text` on a text
  area; C `bk_ui_add_rich_text_area`, Python `Ui.add_rich_text_area`): each line keeps flat runs of one style and
  one tag, the given spans folded into them under the root style (sizes stay relative to the root's where the spans
  made them relative, `bolder` and `lighter` become weights, `em` lengths move to each piece's own size;
  decorations of nested spans join into one), and `rich_text` (C `bk_ui_rich_text`) reads the area back flat, one
  span per run, links as tagged spans around them. Typed text, `replace_range` and pastes take the style of the
  character before (at a line's start the one after, on an empty line the end of the line before) and a link's tag
  only inside the link. `Ui::apply_text_style` applies a style property by property to a range (`style_selection`
  to the selection; with nothing selected, to the next typed text), `clear_text_style` takes properties off by CSS
  name, `set_text_link` sets or takes off a link, and `text_style_at` gives a range's style for a toolbar, every
  property resolved and those that differ left unset; C takes and gives CSS declaration text
  (`bk_ui_apply_text_style`, `bk_ui_style_selection`, `bk_ui_clear_text_style`, `bk_ui_set_text_link`,
  `bk_ui_text_style_at`), Python `text.Style`. Each styling call that changes something is one undo step keeping the
  selection, and undoing an edit brings back the styles of the text it removed. `set_text` keeps a rich area rich
  (unstyled). A new differential fuzz target, `rich_area`, checks an area against a model with one style per byte
  (fuzzed rich text in, styles, clearing, links and replacements on fuzzed ranges, undoing and redoing it all) and
  rich text read back against rich text given (`text::check_same_look`); `ui_events` styles its text area and
  `text_ffi_calls` drives the new C calls beside a Rust `Ui`.
- Rows of their own heights in rich text areas. A rich area's rows take their heights from their
  layouts (a line with larger text is taller, wrapped rows each as tall as their own text), and the rows below move
  down; drawing, clicks, the caret (as tall as its row), the selection, the IME composition, revealing the caret and
  the scrollbar all go by each row's top and height. Each line's height is kept in a Fenwick tree, known once it is
  laid out and guessed (its rows times the line height) until then, so finding a row's top or the row at a height
  costs a logarithm of the lines; a line above the view whose height becomes known moves the scrolling by what it
  gained or lost, so what shows stays put (as estimated rows already did). A rich area's root line height is a
  factor of the font size (the theme's line height over its size) unless its rich text's root sets one, so larger
  text gets room. Plain areas keep every row at the line height, as before. `rich_area` fuzzes keys, clicks,
  wrapping, sizes and scales over rows of mixed heights, checking the heights and that the caret shows.
- Links in text areas and the clipboard. A rich text area's tagged runs are links: drawn in the theme's
  `link` colour where their style sets none, reported by `Ui::hovered_link` (C `bk_ui_hovered_link`, Python
  `Ui.hovered_link`) and opened by Ctrl+click (Command+click on a Mac) or Ctrl+Enter (Command+Enter) with the caret
  in one and nothing selected, queuing `UiEventKind::LinkActivated` with the area as its widget; a plain click
  edits the link as any text. The hand cursor and the `link_hover` colour show over a link only while the modifier
  is held (a key going down or up with it redraws). Ctrl+Enter elsewhere still queues `Submitted`. The clipboard
  still carries plain text, but the `Ui` keeps the styles and links of what a rich area last copied or cut beside
  it, and a paste of that same text into a rich area brings them along (cut to the character limit like the text);
  other text, and pastes into plain fields, go in plain, and Ctrl+Shift+V (Command+Shift+V) pastes plain into a rich
  area. `ui_events` accepts link events from its text area too.
- Long lines in chunks. A text field's line of more than 8 KiB is laid out in chunks of about 4 KiB, so
  an edit shapes the chunk it falls in (and one or two after it) instead of the whole line: typing into a 1 MB line
  shaped all of it on every keystroke. Wrapping, a chunk starts where one of the line's rows starts, its layout runs
  on to a cut at a line break opportunity (a grapheme boundary when there is none within 16 KiB), and it keeps every
  row but its layout's last, where the next chunk starts; the break opportunities are the whole line's (the line
  breaker restarts before the chunk at a point where its rules hold no state), so the rows are the whole line's.
  After an edit the chunks it touched are laid out again, cut where the old ones were, until a chunk ends where a
  kept one starts. Not wrapping, the chunks sit side by side, each drawn at a whole pixel with its pen starting at
  the fraction left over (at its whole place where it holds a tab, so tab stops fall as for the whole line); an
  edit moves the chunks after it. A
  chunk keeps its rows, tops, heights and widths apart from its layout, which is cached and dropped one chunk at a
  time and laid out again alone when it shows; only the chunks that show are drawn. An IME composition, a rich
  area's runs and heights, links, styling and undo go through the same chunks. Lines that do not wrap and hold a
  line or paragraph separator stay whole; kerning across a cut is not applied. `Ui::check_text_field` compares
  each chunked line's rows, tops, height and width with the line laid out whole, and `ui::set_text_chunks` (hidden;
  tests and fuzzing) sets smaller chunks for the areas a thread makes. New fuzz target `text_chunks` (two areas,
  chunked and whole, driven by the same steps and drawn alike); `ui_events` and `rich_area` can chunk their fields.
- Fixed: composing in a text field's line that does not wrap left the line's width unmeasured (the composed layout
  never set it), so the field could not scroll to a caret past its width while composing.
- A new width cuts a long line again without shaping it. A wrapping line's chunks are cut where its rows
  start, so a new width needs new chunks: they are built from the shaped text the old chunks hold (each over its own
  bytes, where its shaping had the text after it, so kerning across the old cuts is the whole line's), joined where
  a new chunk crosses an old cut (a run or a style going on is joined, as shaping the two as one would have made it),
  and only an old chunk whose layout was dropped is shaped again, as it was. A text area holding a 1 MB line takes a
  new width at the cost of laying the line out again, as before chunks. The text engine gains crate-private
  `Shaped::slice` and `Shaped::append` and `Layout::new_shaped`.
- Fixed (from fuzzing `text_chunks`): a long line that does not wrap could come out a tab stop wider in chunks than
  whole. A tab's width jumps where the pen passes a stop's threshold, and the chunks' pens were summed in `f64` (and
  drawn at whole pixels with the fraction left in the pen), a last bit away from the whole line's `f32` pen. Each
  chunk now keeps its clusters' advances and starts its pen where the whole line's would be, summed in `f32` cluster
  by cluster, so chunks lay out (and draw) where the whole line does to the bit; a chunk without a tab that moved is
  laid out again (without shaping) only when it shows.
- Fixed (from fuzzing `text_chunks`, in lines laid out whole as in chunks): an undo while composing could leave a
  wrapped line with rows found with the composition in it, after the composition had moved to another line. Undo
  applies its edits and then restores the selection, and the line the caret left was found from the caret's old
  offset in the new text, so the composition's own line was missed (a line emptied, the caret moved to a later
  line, a composition begun there, then the emptying undone). The editor now remembers which line's rows were
  found with the composition and finds them again once it is elsewhere, whatever moved the caret.
  `Ui::check_text_field` checks every wrapped line's rows whose layout is cached (texts up to 64 KiB), not only
  the caret's.
- Chunks shaped from where the script restarts. A chunk is shaped from the last character of an
  explicit script at or before its start (where the script Common characters take, and so the shaping runs, start
  over), then cut at its start, so every shaping of a chunk (made, laid out again, or cut from others) is the
  whole line's.
- Colour pickers painted by rows. A picker's square, strips and swatches are painted into one buffer a
  row at a time (each strip's and swatch's colours worked out once a row), not pixel by pixel through
  `Surface::set`; the images are the same to the byte. A picker at a large UI scale paints faster, the more so
  in debug and fuzzing builds (`tests/ui_bench.rs`, ignored, run by hand).
- Fixed: a thumbnail grid that is not laid out (hidden, or in a tab that does not show) kept the copies made for
  its old box side after a new UI scale, so `Ui::thumbnail_image` could give a copy larger than the box. A new
  scale or thumbnail size now drops every grid's stale copies at once, not at the grid's next layout.
- Find and replace in text inputs and text areas. `Ui::set_find` looks for a query in a field (as
  `unicode::find` matches, with its `FindOptions`): every match is underlaid with the theme's new `find_match` colour,
  the one selected with `find_current`, focused or not, and they follow the text as it is edited. `Ui::find_next` goes
  to the next match or the one before, round the ends; `Ui::find_status` gives which one it is and how many there are;
  `Ui::replace_match` replaces it and goes on; `Ui::replace_all` replaces every one (or those inside the selection)
  as one undo step, the selection staying on its text. New text takes the style and link of the match's first
  character in a rich text area, and is never cut short by `set_max_chars`. From C `bk_ui_set_find`,
  `_find_query`, `_find_next`, `_find_status`, `_replace_match`, `_replace_all` and the two colours at
  `BkUiTheme`'s end; from Python the same as `Ui` methods. Lines are searched when they first show or are counted,
  and again only after they change. The text guide has a chapter on it.
- A ready-made find bar. `Ui::add_find_bar` makes one for a text input or text area, placed where the app wants
  it and hidden until opened: the query, "3 / 12", next and previous, Match case, Whole word, and for replacing a
  second field, Replace, Replace all and In selection. Ctrl+F (Command+F) in the field opens it with the text selected
  as the query, Ctrl+H (Command+Alt+F) for replacing; Ctrl+G and Ctrl+Shift+G step through the matches from the field
  too; Enter, Shift+Enter and Escape work in the bar. These keys come before the app's shortcuts only there. Replacing
  from it queues `Changed` on the field. `Ui::open_find_bar`, `close_find_bar`, `is_find_bar_open` and
  `find_bar_part` (to style its widgets or give their texts in another language), `WidgetKind::FindBar`; the same from
  C (`bk_ui_add_find_bar`, ..., `BK_UI_FIND_*`) and Python (`ui.FIND_BAR_PARTS`).
- Fixed (from fuzzing `text_chunks`): while composing in a line, the mark a selected or found line break
  has after the line's last row was missing, or taken from the wrong part of a long line: the line's end was looked
  for without the composed text.

### Unicode text

- Unicode normalization. `unicode::nfc` and `nfd` give text in UAX #15's canonical forms (`é` as one
  character, or `e` and U+0301, and marks in one order), borrowing text that is in the form already; `is_nfc`,
  `is_nfd` and `combining_class` with them. From C `bk_unicode_nfc`, `_nfd`, `_is_nfc`, `_is_nfd` and
  `_combining_class`, from Python `unicode.nfc`, `nfd`, `is_nfc`, `is_nfd` and `combining_class`. The tables
  (`src/unicode/norm_tables.rs`, 60 KB) are written by `scripts/gen_unicode.py` from `UnicodeData.txt`,
  `CompositionExclusions.txt` and `DerivedNormalizationProps.txt`, and every case of `NormalizationTest.txt` runs
  from Rust and Python. For finding in text fields and Web Kiln's host names (0.37).
- Case folding and finding text. `unicode::find(text, query, FindOptions { match_case, whole_word })` gives
  the byte ranges of a query's matches, compared by full case folding (`ß` and `SS`) unless the case matters and
  by canonical equivalence always (`é`, or `e` and U+0301), between grapheme boundaries, whole words by UAX #29's
  boundaries, in time linear in the text; `unicode::fold_case` folds case away. From C `bk_unicode_find` (with
  `BK_FIND_MATCH_CASE`, `BK_FIND_WHOLE_WORD`, `BkFindMatch`) and `bk_unicode_fold_case`, from Python
  `unicode.find_all` and `fold_case`. The folding table (7 KB) is written by `scripts/gen_unicode.py` from
  `CaseFolding.txt`. A new fuzz target, `text_find`, compares the search with its definition tried plainly.
- Type-ahead in lists, trees and grids and Tab's completion in the file dialogs' path field compare as
  finding does: `strass` finds `Straße`, and an accent typed as one character finds a file name that macOS keeps
  as letter and mark. `ui::starts_with_folded` takes its prefix in any case (it had to come lowercased). Typing
  `stras` alone no longer gets at `Straße`: its `s` would be half of the `ß`.

### The image editor

- Rich text through the editor's tools. The text tool takes styled text as well as plain:
  `Tools::wanted_rich_text` gives the rich text of what the last `ToolEvent::TextWanted` asked for (the text layer's as
  it is, or for a new layer no text under the root style the text options and the foreground colour give), and
  `Tools::set_rich_text` gives it back changed, root style, spans and tags as they are, as one step (`"add text"` or
  `"edit text"`; none when nothing changed). A family the styles name that the layer has no font for is taken from the
  document's other text layers. From C `bk_img_tools_wanted_rich_text` and `bk_img_tools_set_rich_text`, from Python
  `imaging.Tools.wanted_rich_text` and `set_rich_text`. `tool_events` and `tools_ffi_calls` drive them.
- Fixed: a new text layer in a family (the text tool's `text.family` option) took only the first
  of the faces the document has for it, so bold text was emboldened from the regular face though the document held the
  bold one. It takes every face of the family now.
- The editor app's Text dialog styles any part of a text layer. The dialog shows the layer's text in its own
  styles, with a row of controls for the selected text (family, size, bold, italic, underline, strikethrough, colour,
  clear; blank where it differs), Ctrl+B, Ctrl+I and Ctrl+U (Command on a Mac), and a find bar (Ctrl+F, Ctrl+H). With
  nothing selected a change is for the text typed next. Sizes show in proportion to the root style's at the size of the
  app's text, from 9 to 72 pixels, on a light or dark ground by the root's colour, and what is not touched goes back to
  the layer exactly; OK is one `"add text"` or `"edit text"` step, none when nothing changed. The family menu offers
  the fonts of the document's text layers, lent to the `Ui` while the dialog is open. An underline the root style has
  can be taken off a part of the text (it moves from the root to the rest). `App::text_dialog_text` gives the text the
  dialog would give; app scripts reach its parts by name (`dialog.bold`, `dialog.size`, `dialog.find.query`, ...) and
  its commands (`text.bold`, `text.italic`, `text.underline`). The editor guide has a chapter on it, and `editor_app`
  fuzzes it. Text typed over everything in the dialog takes the root style (before, the old spans stayed where they
  fitted).

### Platform services

- Time zones, and the file browser's dates in local time. The new area `platform` (Rust
  `brightkiln::platform`, C `bk_time_zone_*`, Python `brightkiln.platform`) begins with `TimeZone`: the system's
  (`local`), one by name (`Europe/Paris`), a POSIX rule (`CET-1CEST,M3.5.0,M10.5.0/3`), the bytes of a TZif file, or a
  fixed offset; `at` gives the date, time, offset, daylight saving and abbreviation at any second since 1970. The
  readers are written here: TZif versions 1 to 4 with their footer rules (RFC 9636) on macOS and Linux, Windows' own
  yearly rules there. The browser and the file dialogs show each date at the offset in force on that date. Migration:
  `BrowserOptions::utc_offset` and `AppOptions::utc_offset` are `Option<i32>` (Rust), and left out they mean the
  system's time zone, where the default was UTC: give `Some(0)` (C `utc_offset` 0, Python `utc_offset=0`) for UTC.
  `BkEditorOptions.utc_offset` starts as `BK_UTC_LOCAL`, which `bk_img_format_time` takes too. App scripts stay in UTC
  unless given an offset, so their screenshots are the same everywhere.
- Fixed: a `utc_offset` of -2147483648 in option text overflowed.
- Folders watched by the system. `platform::FolderWatch` (C `bk_folder_watch_*`, Python
  `platform.FolderWatch`) tells when something in a folder has changed, from inotify, macOS's kqueue or Windows' `ReadDirectoryChangesW`, each called by brightkiln itself: `changed()` between frames, or
  `wait` with a time limit. The file dialogs and the browser use it: a change shows after about 40 ms of quiet (250 ms
  at most while changes keep coming) instead of at the next look, and a folder at rest is read again only every 10
  seconds. Where the system cannot watch (a network share, no watches left), they look every `watch_ms` as before;
  `watch_ms` 0 still turns watching off. A watch does not say what changed, and does not look into subfolders.
- The monitor's colour profile. `Display::monitor_profile(i)` and `GpuDisplay`'s (C
  `bk_display_monitor_profile`, `bk_gpu_window_monitor_profile`, Python `get_monitor_profile`) give a monitor's ICC
  profile from the system: Core Graphics, X11's `_ICC_PROFILE`, Windows' `GetICMProfileW`. `pixel_profile()` gives the
  one the window's pixels are shown in, the one to convert to: the monitor's, but sRGB for a software window on macOS,
  which the system converts itself. The editor app shows its canvas, layer thumbnails, navigator, file thumbnails,
  swatches and colour pickers through it, following the window to another monitor and a profile changed under it; the
  `display_profile` setting still wins, and `App::set_monitor_profile` does the same for an app with a window of its
  own. A profile made of tables (LUT) is not used yet: sRGB stands in, with a note. Not on Wayland.
- Fixed: the C header listed the system calls the folder watchers declare (`poll`, `read`,
  `FSEventStreamCreate`, ...) as if they were brightkiln's. `scripts/audit_api.py --check` now refuses any name in the
  header that does not begin as brightkiln's do.
- Files dragged out of a window to other programs. `Display::drag_files` and `GpuDisplay::drag_files` (C
  `bk_display_drag_files`, `bk_gpu_window_drag_files`, Python `drag_files`), called while the primary button is held,
  give files to the system's own drag: `NSDraggingSession` on macOS, XDND on X11, OLE's `DoDragDrop` on Windows, each
  written here. The other program is offered a copy, never to move the files. The button's release and a new event,
  `BK_EV_DRAGEND` (Python `DRAGEND`, with `taken`), end it; `Input::drag_ends` in Rust. On Windows the call returns
  when the drag is over, elsewhere at once. Refused with the button up, without files, for a file that is not there,
  and on Wayland.
- Files dragged out of the file dialogs and the browser. Dragging a row by its name, or a thumbnail, drags
  the selected files to other programs, as copies; a drag from empty space, or from a row past its text, still draws a
  rubber band, and one of several selected files can be pressed without losing the others (letting go without a drag
  selects it alone). The editor app does it in its dialogs; an app of its own gives the paths to its window's
  `drag_files`: `BrowserEvent::DragOut` from the browser and `FileDialog::take_drag` from a dialog (C
  `BK_IMG_BROWSER_DRAG_OUT`, `bk_img_file_dialog_take_drag` and `_drag_path`, Python `"drag_out"` and
  `FileDialog.take_drag`), `App::take_drag` for the editor. Any list, tree, table or grid can do the same:
  `Ui::set_rows_drag_out` and the event `UiEventKind::DragOut` (C `bk_ui_set_rows_drag_out`, `BK_UI_EVENT_DRAG_OUT`,
  Python `Ui.set_rows_drag_out`, `"drag_out"`). Migration (Rust): `BrowserEvent` has a new value for a `match` that
  lists them all.
- macOS folders are watched through kqueue, not FSEvents. FSEvents asks the system's
  fseventsd for each watch, and on the Mac that answered late or not at all after many watches (`FSEventStreamStart`
  waiting minutes, then refusing, with the tests made to fail rather than hang in between); kqueue is the kernel's own
  word, with no one to wait for. A watch covers the folder (entries added, removed, renamed) and each entry in it for
  being written, up to 64 entries a watch and 160 in all, one file descriptor each, opened for events only; past that
  a file written in place is found by the browser's reading again every 10 seconds. Nothing else changes.

### The guides, the tutorials and the demos

- The audio guide in Rust, C and Python. It starts with "Playing a sound or a song": open the speakers, load,
  play, a song played while it is read, the few things most programs want next, and what to look at when nothing is
  heard. Every section with an example has it in all three languages, except the analysis calls, which only Rust has,
  and the MP3 notes. The examples that play through the speakers are run by the tests too, on a silent output, the
  tutorial's first two included.
- The other guides, the C guide, the Python reference and the Rust docs. Every section of the imaging, text,
  editor and compression guides with an example has it in Rust, C and Python (17 had one or two). The C guide has
  examples for Unicode text, input, timers, watching a folder, run loops, several windows and streamed data, and the
  tests now run its GPU and window ones; the Python reference gained ones for drawing, pictures, Unicode, input,
  clocks, timers, sound buffers, the mixer and the soundboard; the Rust docs for `gpu`, `text`, `platform`, `Surface::new`
  and `Display::open`. Fixed: 16 calls in the C guide still had the arguments of before 0.36 (the GPU's `_new` calls said to
  return null, lists and names their count), and the text guide named a `bk_error_message` that does not exist; the doc
  tests now compare every C call written in the docs with the header. Fixed on the way: `mac_scan_check.sh` says so
  when its program did not run, rather than taking that for a fast one.
- The tutorial in Rust (`docs/tutorial-rust.md`) and in C (`docs/tutorial-c.md`), chapters 1 to 12: from a
  first picture through windows, input, a small game, timers, the GPU and sprites to input actions, with the Python
  tutorial's chapters and sections, written for each language (a Rust game as a struct with a step and a frame, timers
  as ids to look up, C state behind the callbacks' pointer). Every example is a complete program: Rust's are doc tests
  (those that open windows compiled only), C's are built and run, windows, GPU and all. The doc tests check that the
  three tutorials have the same headings in the same order as far as they are written, with examples in the same
  sections. `test_all.sh` and CI now run the doc tests with the `gpu` feature: the `gpu` module's examples were in no
  full run before. Fixed on the way: the Python tutorial's text example drew its label and its two lines over the
  heading, and the C examples' frame budget ended only one of an example's two polled windows.
- Chapters 13 to 15 of the Rust and C tutorials: collision (shapes, rays, the grid, move-and-slide, casts,
  layers, the physics world), the camera and tile maps, and particles, with 31 more examples in each, written for
  the language: Rust slides through a world's grid with a `QueryFilter` and borrows a set's emitters by id, C takes
  lists into arrays of its own and compares a yes or no with 1. All are built and run, but for Rust's one windowed
  example (compiled only).
- Chapter 16 of the Rust and C tutorials, the user interface: menus, layout, controls, focus and pads,
  themes and their files, viewports, scale, the GPU, the draw list, immediate panels, docks, views, menus and
  shortcuts, dialogs, colour pickers, thumbnail grids, property inspectors and animation, with 24 more examples in
  each. Rust implements the row and property sources as traits and shares its data through an `Arc<Mutex>`; C gives
  them as structs of callbacks. All are built and run, but for Rust's two windowed examples (compiled only).
- Chapters 17 to 22 of the Rust and C tutorials, which completes them: entities and systems, data formats,
  sound and music, images and photos, the image editor and what to do when something goes wrong, with 29 more
  examples in each. Rust's components and mapped types come from macros, C's from field lists and small functions of
  the program's own. The tests now hold all three tutorials to the same sections, and the editor chapter's scripts
  and pictures in each to the demo's. The README names the three tutorials.
- Fixed: the Python tutorial and the imaging guide gave `brightness_contrast` a contrast of 0.1
  and 0.2, which makes a picture almost flat grey (1 is unchanged); they now raise it (1.1 and 1.2).
- "File dialogs" in the three tutorials (chapter 21): a **Save As...** command opening the library's save
  dialog, the events pumped each frame, the document written in the format chosen there and the dialog's state kept
  between runs, each a whole program the tests run. The demos moved into `demos/`, a folder for each area with the Rust,
  C and Python versions side by side and the files they read beside them (`tilemap_level.txt`, `presets/`, `themes/`,
  `image_editor.txt`), and `demos/README.md` lists them with how to run each language's; `examples/` keeps the bench and
  the programs that write reference files. `cargo run --example <name>` works as before (`gpu_bounce` is now
  `bounce_gpu`, as in Python). `python/tests/test_demo_files.py` holds the folders, the list and Cargo.toml together, and
  names the demos still to be written in a language. Removed: `python/demo.py`, a check of the first drawing calls from
  before the test suite. No library code changed.
- The window and input demos in Rust, C and Python: `bounce`, `bounce_gpu`, `sprite_demo`, `window_demo`,
  `input_demo`, `gamepad_demo` and `actions_demo`, each whole in each language (both loops, both window kinds, every
  option). `--out FOLDER` runs a demo without a window, on a fixed step, and writes its pictures and a log; the three
  versions write the same files, byte for byte. Where a demo is played, all three play one script beside it
  (`actions_demo.txt`, `window_demo.txt`). `demos/common/` holds what they share in each language: options, the frame
  counter, one set of drawing calls for a surface and a GPU canvas, the two loops and the script player.
  `python/tests/test_demo_versions.py` compares the files and runs the Rust and C versions in windows. In Python,
  `actions_demo` places its gems with brightkiln's own `Rng`, and `input_demo`, `gamepad_demo` and the ball are classes
  that run without a window. No library code changed.
- Fixed: Esc did nothing in `window_demo` while its list of video modes had the focus (the UI takes
  the key and gives a `back` event, which the demo ignored); in `gamepad_demo` the line listing a fifth pad was drawn over
  the panels' edge.
- Fixed: on macOS 26 a debug build panicked as soon as it asked about a monitor (`monitor_info`, the
  current monitor, a mode change): winit's bindings check each message against the system's declaration in debug builds
  only, and one of them now differs in sign. `Cargo.toml` turns that check off for the one crate (objc2 0.4.1); a program
  that depends on brightkiln needs the same two lines for its own debug builds on a Mac (in the Rust tutorial).
- `collide_demo`, `tilemap_demo` and `particles_demo` in Rust, C and Python, each whole in each language, with a
  script beside each (`collide_demo.txt`, `tilemap_demo.txt`, `particles_demo.txt`) that the three play for `--out FOLDER`;
  their pictures and logs match byte for byte, the particles down to a fingerprint of every one. `demos/common/` draws
  tile layers and particles on either renderer. In Python, `particles_demo`'s fingerprint is a 64-bit FNV-1a, the same
  number in the three languages. No library code changed.
- Fixed: `particles_demo` drew what it last said over the list of keys, unreadable; it now stands
  under the bar.
- `ui_demo`, `editor_demo` and `ecs_demo` in Rust, C and Python, each whole in each language, with a script beside
  each (`ui_demo.txt`, `editor_demo.txt`, `ecs_demo.txt`) that the three play for `--out FOLDER`; their pictures, logs and
  saved worlds match byte for byte. `demos/common/` shows a UI's scene in its viewport, and a demo can ask a script to draw
  after every step (the UI's immediate style answers from what was drawn last). No library code changed.
- Fixed: in `ui_demo`'s light theme dialogs, menus, lists, thumbnails, scroll bars, selected text and
  placeholders had no colours of their own (a dialog's text could not be read), nor had the debug overlay's label and
  checkbox; its greeting lay over the key hints, and in a small window the overlay lay over the HUD. `editor_demo`'s
  properties panel cut off its inputs and component names. `ecs_demo`'s ship started, and came back, drawn pointing right
  while it fired up.
- `audio_demo`, `data_demo` and `sound_demo` in Rust, C and Python, so every demo is now whole in each language.
  `audio_demo.txt` and `data_demo.txt` are the scripts the three play for `--out FOLDER`; the audio demos also write what
  would have been heard (`heard.wav`, `sound.wav`), rendered from the mixer by hand, and the data demo every file it made,
  all the same byte for byte. `sound_demo` takes `--silent` (no sound card needed). The Rust and C tutorials send readers
  to the demos of their own language. No library code changed.
- Fixed: in `data_demo` a node opened in one document's tree opened the node with the same number in
  the others (each document now keeps its own), an edited node claimed to be read from "line 0, column 0", and the
  inspector cut off "attributes"; `audio_demo` drew its last line partly below the window.

### Tests, tools, licence and release

- The library audit. `scripts/audit_api.py` reports where the C API, the Rust sources and the Python
  bindings stray from the conventions set since the first game layer (calls that can fail but return no status,
  `_free` calls without one, out-parameters not named `out_*`, paths, options, controls, C calls Python never makes
  and crate-private Rust the C API reaches); the inventory it began, checked by hand, is what this version's changes
  of conventions carry out.
- The MIT license and the README name the copyright holder and author: `Copyright (c) 2026 EthicSyber`.
- Fixed: `editor_bench` (ignored, run by hand) set the caret of its 1 MB line and 10 MB area at the text's middle
  byte, which can fall inside a character: refused since offsets count bytes, so the 10 MB rows did not run.
- A faster `scripts/test_all.sh`, the same tests. The doc tests of a run are built into one program
  (`scripts/rustdoc_merged.sh`, a `RUSTDOC` wrapper: rustdoc's `--merge-doctests`, each example still in a process of
  its own) instead of about 690 programs one after another; everything built for testing is optimized a little
  (`opt-level` 1, with debug assertions and overflow checks as before), so the test programs finish in a quarter of
  the time; the run ends with a list of its longest steps. `BK_DOC_TESTS=single` builds the doc tests one by one, as a
  rustdoc without the option does. `scripts/test_quick.sh` builds its doc tests together too. No library changes.
- Fixed: three C smoke tests of `scripts/test_all.sh` (data and the two windows) found the
  library on macOS only.
- Tooling for the documentation. `scripts/test_all.sh` and `test_quick.sh` warn at the start when macOS is
  scanning every newly built program (`scripts/mac_scan_check.sh`), and say which setting turns it off: with the scan
  a run took 408 minutes, without it 52. The doc tests also check that a guide's section with an example shows it in
  Rust, C and Python (the sections still lacking one are listed), that links to headings resolve, and that the C names
  0.36 replaced are gone from the docs; C examples can open windows. Python: `bk.CursorShape` and `bk.CursorGrab`, so
  `set_cursor`, `Ui.set_widget_cursor` and `mouse.set_grab` take words (`"hand"`, `"confined"`) as well as the
  constants, which are now their members: equal to the same numbers, but printed as the word.
- GitHub's CI reviews the documentation: a `docs` job on Linux, macOS and Windows builds the Rust reference with
  no warning allowed, compiles and runs every Rust example (headless, then with every feature), and runs `test_docs.py` and
  `test_demo_files.py` against a library with every feature (the Python and C examples, links, headings, names and calls).
  On Linux a missing GPU, display or C compiler fails it instead of skipping (`BRIGHTKILN_REQUIRE_CC` is new). The other jobs
  leave the documentation to it, and its doc tests are built into one program, as `scripts/test_all.sh` builds them, the
  weekly sanitizer run's too. No library code changed.
- Fixed: the README's Rust examples were never compiled by the tests; they are doc tests now. Links are
  checked in `demos/README.md`, `ROADMAP.md`, `CLAUDE.md` and `dev/plan.md` too.
- The release: version 0.36.0 (`bk_version()` 0x002400); README (platform services, finding in text fields, limits that no
  longer hold taken out); ROADMAP (0.36.0 done); the user-facing docs, API docs, demos and comments without the development
  plan's labels.

## 0.35.0 (2026-12-11)

Type I. brightkiln gains its own text engine, in place of the outside font library it used: a TrueType and
OpenType reader (`glyf` and CFF outlines, collections, kerning from GPOS and `kern`) and a rasterizer drawing glyphs
at quarter-pixel positions; Unicode 17.0's grapheme clusters, words, line breaks and terminal cell widths from
brightkiln's own tables, checked on every case of Unicode's test files; rich text styled one field per CSS property
(styles written as CSS declarations wherever they are text), font sets matched as CSS matches them with fallback per
grapheme cluster and synthesized bold and oblique, and layouts that wrap, align, kern, place decorations and answer
hit tests by grapheme cluster, drawn alike by the software and GPU renderers or by a renderer of one's own. The UI's
labels (wrapping, alignment, ellipses, rich text) and text fields (editing by grapheme cluster and word, wrapped
rows, a blinking caret, placeholders) are laid out by it, as are the image editor's text layers (rich text, point
and area text, fonts of one's own). bk_sans grows from ASCII to Latin, Greek, Cyrillic and symbols, with composite
glyphs from fontgen. All of it from Rust (`brightkiln::font`, `brightkiln::text`, `brightkiln::unicode`), C
(`bk_font_set_*`, `bk_rich_text_*`, `bk_layout_*`, `bk_unicode_*`) and Python (`brightkiln.text`,
`brightkiln.unicode`) with the same results, with a guide for the three languages (`docs/text.md`) and the text_lab
demo in each.

### The font reader and rasterizer

- The font reader: `brightkiln::font`, brightkiln's own reader of TrueType and OpenType files (`Face`,
  `face_count`): `.ttf`, `.otf` and collections; `head`, `hhea`, `maxp`, `hmtx`, `name`, `OS/2` and `post`
  (`LineMetrics`, `FaceInfo`, `FaceNames`); characters through `cmap` formats 0, 4, 6, 12 and 13, and variation
  sequences through format 14 (`Face::glyph`, `variant_glyph`, `for_each_mapping`); `glyf` outlines with composite
  glyphs (`Face::outline`, `Outline`, `Segment`), built and placed as FreeType builds and places them unhinted, so
  they match swash's outlines exactly (checked on every glyph of DejaVu Sans, bk_sans and the fixtures, and every
  character's glyph); limits on points, contours and nested components, errors (`FontError`) and never a panic
  on damaged files. Text layers and the UI's `Font` move onto it below.
  Fixtures from `scripts/make_font_fixtures.py` (fontTools, test-only) in `tests/assets/fonts/`; a `font_face`
  fuzz target.
- CFF outlines and text layers on the font reader: `Face::outline` reads `CFF ` outlines: Type 2
  charstrings, local and global subroutines, CID-keyed fonts (FDArray, FDSelect formats 0, 3 and 4), `seac`
  (explicit and through `endchar`), the flex operators and Type 1 flex, hints skipped, with limits on operands (513),
  nesting (10) and work, built as FreeType builds them unhinted (whole font units, font matrices) so that they match
  swash's exactly (every glyph and every character's glyph of the fixtures, and damaged CFF tables). Tables are now
  found as FreeType-compatible readers find them (a binary search of a sorted directory), and damaged TrueType
  glyphs read as they read them (a component cut short ends the glyph, contour ends past its end give no points,
  components are checked first). Text layers read their fonts with brightkiln's reader instead of swash (outlines,
  plus a crate-private `font::compat` reading line metrics, characters and advances as swash did until the layout came):
  every drawing stays byte for byte the same, every file swash loaded still loads, and a test compares both readers
  on thousands of damaged fonts. Fixtures from `scripts/make_font_fixtures.py`: `dejavu_cff.otf` (DejaVu Sans,
  2600 glyphs, converted with subroutines and `seac`) and `cid.otf` (every operator); a `font_cff` fuzz target.
- Kerning: `Face::kerning` gives a glyph pair's `Kerning` (the first glyph's advance, the second's offset
  and advance, in font units) from GPOS pair adjustment (lookup type 2, formats 1 and 2, through extension lookups)
  of the `kern` feature of `latn` (else DFLT, else the first script), or else from the `kern` table (format 0,
  Microsoft and Apple headers, the override bit). Checked against fontTools' reading on every pair of glyphs of three
  fixtures (`kern0.ttf`, `kern_apple.ttf`, `gpos_pair.ttf`, with the expected values in `.kerning.txt` files beside
  them) and of DejaVu Sans's printable ASCII and Latin-1 letters (988 kerned pairs). Applied in layout
  (below). The `font_face` fuzz target also kerns glyph pairs.
- Swash's readings stored: the tests comparing the font reader with swash now compare it with stored reference outputs
  written from swash (`tests/assets/fonts/ref/`, 20 KB of text, `BK_BLESS_FONT_REFS=1` writes them while swash is a
  dependency): per font, the line metrics, an FNV-1a 64 of each 256 glyphs' advances and outlines, of each Unicode
  plane's characters' glyphs and eight sample outlines (`font::tests`, 8 fonts); the damaged CFF copies as one hash
  per 100 rounds (`damaged_cff_matches_swash`); text layers' fonts and their damaged copies as which copies swash
  loaded and a hash per 25 (`text_swash_parity.rs`). Each test checked swash too until it was removed. The text
  layers' slow reference (`tests/imaging_doc_text.rs`) reads its fonts with `font::Face`, its test font's reading kept
  as a hash checked against swash. Nothing drawn changes.
- UI text on brightkiln's rasterizer, swash removed: `Font` reads its file with `font::Face` (first face,
  Unicode `cmap` subtables first) and draws glyphs with `imaging::path`'s coverage rasterizer (antialiased, nonzero,
  the outline scaled and filled, `round(coverage · 255)`). Glyphs sit at quarter-pixel horizontal positions: the pen
  is rounded to the nearest quarter pixel and each glyph is drawn at its quarter, each line's baseline on a whole
  pixel, so UI text changes slightly everywhere (goldens and the tutorial's screenshots written again). `Font`'s glyph
  cache and the GPU atlas are keyed by glyph id, size and quarter (characters sharing a glyph share its bitmap);
  `Font`'s cache starts over past 16 MB instead of 4096 glyphs. `measure` adds advances without rasterizing. No
  `catch_unwind` around fonts any more: the reader and rasterizer are brightkiln's own and fuzzed. swash leaves
  `[dependencies]` and `[dev-dependencies]`; the swash comparisons check the stored outputs only; text layers
  draw byte for byte as before. The `load_font` fuzz target becomes `font_raster` (sizes from 1 to 512 px and every
  quarter on damaged fonts).

### Unicode text

- Unicode tables and grapheme clusters: `brightkiln::unicode`, from brightkiln's own tables of the Unicode Character
  Database 17.0.0 (`src/unicode/tables.rs`, 33.5 KB of data in a three-stage lookup, written by
  `scripts/gen_unicode.py` from Unicode's files with Python's standard library, `--check` comparing): extended
  grapheme clusters by UAX #29 (`graphemes`, `grapheme_indices`, `next_grapheme_boundary`, `prev_grapheme_boundary`,
  `is_grapheme_boundary`; Indic conjuncts, emoji ZWJ sequences and flags), checked on every case of Unicode's
  `GraphemeBreakTest.txt` (766, none skipped); terminal cell widths per code point (`char_width`, as `wcwidth`) and
  per cluster (`cluster_width`, `str_width`: 0, 1 or 2, emoji presentation by U+FE0E and U+FE0F, flags 2,
  `AmbiguousWidth` narrow or wide); `general_category` and `east_asian_width`. Nothing allocates. Unicode's license
  beside the tables and the test files (gzipped, in `tests/assets/unicode/`), and Cargo.toml's license is now `(MIT OR
  Apache-2.0) AND Unicode-3.0`. A `unicode_text` fuzz target and a `unicode_bench` test (clusters, widths, moving back
  by clusters).
- Line breaking: `unicode::line_breaks` gives a text's line break opportunities by UAX #14 17.0
  (`LineBreak`: the offset and `BreakKind::Mandatory` or `Allowed`; the end of the text is mandatory), every rule
  from LB4 to LB31 with 17.0's additions (the unambiguous hyphen HH in LB20a and LB21a, LB20a for Hebrew letters,
  besides 15.1 and 16.0's quotation marks, LB15c and LB15d, East Asian quotes, numbers by LB25's expression and
  Aksara scripts), checked on every case of Unicode's `LineBreakTest.txt` (19 338, none skipped). A pair table of
  the classes (built once from the rules themselves: 380 of its 4608 entries defer to the rules with context) decides
  most boundaries; random texts break the same through the table and through the rules alone. No breaks inside
  Thai, Lao, Khmer and Myanmar runs (they need a dictionary). The tables gain the line break classes (36.3 KB).
  The `unicode_text` fuzz target and the `unicode_bench` test cover breaks too.

### Styles, font sets and layouts

- Styles, font sets and shaping: `brightkiln::text` (now public) gains the rich-text style model, one field per CSS
  property (`Style`: `font-family` with generic families, `font-size`, `font-weight` with `bolder` / `lighter`,
  `font-style`, `font-stretch`, `color`, `line-height`, `letter-spacing`, and `text-decoration`'s line, colour, style
  and thickness), computed as CSS computes them (`Computed`: unset values inherit, decorations do not but are drawn
  across nested spans), and `RichText` (a root style and nested spans, `style_runs`); `FontSet` (bk_sans built in;
  faces added from bytes or `font::Face`s, by their own family names or others; generic families, a default family and
  fallback families), matching a face per family by CSS Fonts 4's rules (stretch, then style, then weight) and a face
  per grapheme cluster (the first that has all of it, else its first character; else the first family's `.notdef`),
  with synthesized oblique (a 14° shear, or the oblique angle asked) and bold (FreeType's emboldening, an em over 24)
  where the family lacks them (`Synthesis`, `Outline::embolden`, `Outline::oblique`); `FontSet::shape` cuts rich text
  into runs of one face, size, synthesis, letter spacing and script (colour changes do not cut them) and kerns within
  each with the run's script (`Face::kerning_for` and `Face::kerner`: the script's OpenType tags, `dev2` before
  `deva`, then DFLT, then the `kern` table). `unicode::script` and `Script` (UAX #24, from `Scripts.txt`, with ISO
  15924 codes and OpenType tags), and the Word_Break property in the tables (`gen_unicode.py` reads `Scripts.txt`,
  `PropertyValueAliases.txt` and `WordBreakProperty.txt`, and stores `WordBreakTest.txt`). Synthesized outlines of
  bk_sans, DejaVu Sans and its CFF copy checked against stored outputs (`tests/assets/fonts/ref/synth.txt`), kerning
  by script against fontTools' reading (`gpos_scripts.ttf`, DejaVu's Latin, Greek and Cyrillic); a `text_layout` fuzz
  target, and `font_face` and `unicode_text` cover kerning by script, synthesized outlines and scripts. Nothing drawn
  changes.
- Lines: `FontSet::layout` lays rich text out in lines (`Layout`, `LayoutOptions`: a width or none,
  `Align` and a tab size) as CSS lays out inline text with `white-space: pre-wrap` and `overflow-wrap: anywhere`:
  white space kept and hanging at line ends (before a mandatory break only where it does not fit), mandatory breaks
  ending lines (text ending in one gets an empty last line), tabs to stops every 8 of the root's spaces, wrapping at
  `unicode::line_breaks`' opportunities, words too long cut by grapheme cluster, letter spacing and kerning taken off
  at line ends; start, end, center and justify (word separators, else between clusters; the last line and lines
  ending in a mandatory break at the start); line boxes by CSS's inline model (half leading, the root's strut,
  `normal` counting every face used); decorations' geometry (`DecorationRect`) from the decorating span's primary
  face (`post` underline, `OS/2` strikeout, else defaults; `Decoration` now carries that span's family, weight, style
  and stretch, and is no longer `Copy`); hit testing by grapheme cluster (`offset_at`, `caret` with `Affinity`,
  `selection_rects`) and `relayout` without shaping again. `FaceInfo::strikeout`'s doc said bottom edge; it is the
  top (as `OS/2` defines it; the value read is unchanged). Tests checked by hand, a randomized invariants test, the
  `text_layout` fuzz target extended to lines and hit testing, and `tests/text_bench.rs` (a 256 KB mixed paragraph
  with bk_sans and DejaVu Sans). Nothing drawn changes.
- Drawing laid-out text: `Layout::draw` onto a `Surface` and `Canvas::draw_layout` on the GPU (the same
  pixels), with the set that laid it out: underlines and overlines, then the glyphs (pens to quarter pixels,
  baselines to whole pixels, synthesized bold and oblique outlines), then line-throughs; decoration strokes at least
  a pixel thick, solid, double and dashed snapped to whole pixels, dotted and wavy antialiased, built only over what
  they are drawn on. One rasterizer for `Font` and layouts (`Font`'s pixels unchanged: bk_sans text through a layout
  draws the same bytes as `Font::draw`); a cache of glyph bitmaps in each `FontSet` (shared by its clones), keyed by
  face uid, glyph, size, quarter and synthesis, and the GPU atlas keyed the same way, `Font` ids and face uids from
  one counter; glyphs above 512 px drawn uncached, only where they show. Fixed: a glyph bitmap larger than an atlas
  page (a damaged font's glyph near 512 px) no longer reaches the atlas (it is drawn through a texture of its own).
  A `rich_text` golden (blessed after looking at it), a GPU comparison with software (`layouts_match_software`), and
  the `text_layout` fuzz target draws each layout.
- Fixed (from fuzzing): `Layout::offset_at` takes a point on the boundary between two line boxes as in the
  lower one (a box holds its top, not its bottom); the fuzz target and tests check that a caret round-trips only
  where its middle lies inside its line in f32, since lines far down can be thinner than f32 resolves there.
- Fixed (from fuzzing): drawing a layout no longer rasterizes glyphs that lie wholly outside what it is
  drawn on (their outlines' bounds are checked first; nothing is cached for them). A one-line layout 150 000 px wide
  of 500 px glyphs drew onto a 48 x 32 surface in 0.74 s, now 6 ms (release; minutes under the fuzzer).

### The UI's text

- Words, grapheme clusters in text editing, and text layers' fonts: `unicode::word_segments`,
  `word_segment_indices`, `next_word_boundary`, `prev_word_boundary`, `is_word_boundary` and `is_word_like`, UAX #29's
  default word boundaries from brightkiln's tables (WB3 to WB999: `don't`, `3.14`, `foo_bar` and `e.g` are one
  word; runs of spaces one segment; ideographs one each, no dictionary), checked on every case of Unicode's
  `WordBreakTest.txt` (1944, none skipped). Text inputs and text areas edit by grapheme cluster: Left, Right, Delete
  and Shift-selection step over whole clusters (accented letters, emoji sequences, flags, Hangul syllables, Indic
  conjuncts), clicks land between clusters, and Backspace removes one code point of the cluster before the caret
  but emoji sequences (ZWJ, flags, keycaps, skin tones, tags, variation selectors) whole, as Chrome does. Word moves,
  word deletes and double clicks use the word boundaries: white space is skipped, then one word or one run of
  punctuation and symbols (plain ASCII sentences stop where they did; `don't`, `3.14` and `beta.gamma` are now one
  word); dragging after a double click extends the selection by whole words, after a triple click by whole lines.
  Text layers read their fonts with brightkiln's reader alone (line metrics, characters and advances too; the
  crate-private `font::compat` reading them as swash did is gone): undamaged fonts draw exactly as before, the
  reader's lenient rules for text layers load all but a few damaged files swash loaded, and a document's font the
  reader cannot read now opens with bk_sans standing in (`TextFont::is_stand_in`; its bytes are kept and saved
  unchanged) where the document failed to open. Stored readings of damaged fonts:
  `tests/assets/fonts/ref/text_fonts.txt` (`BK_BLESS_FONT_TEXT=1`) replaces swash's `text_parity.txt`. The
  `unicode_text` fuzz target covers words; `ui_events` types grapheme sequences into a text input and a text area
  that wraps or not, and checks every selection; `unicode_bench` gains word rows.
- The UI's font set, laid-out text in the draw list, and labels that wrap: each `Ui` holds a
  `text::FontSet` (`Ui::font_set`), cloned from one built once so every UI shares its glyph cache; a registered font
  joins it as a family of its own, with bk_sans as the fallback. **`DrawCmd` is now `#[non_exhaustive]`** (match
  arms for it outside brightkiln need a `_` arm) and gains `DrawCmd::Layout` (a shared `Arc<text::Layout>`, the
  lines drawn, one colour for text without its own: changing it does not reshape), drawn by `Ui::draw`, `draw_canvas`
  (the same walk over glyphs and decorations as the software renderer) and `DrawCmd::draw_layout` (for renderers of
  your own); animations move and fade it; `DrawCmd` compares layouts by what they draw. Labels can wrap at a fixed width
  (`Ui::set_wrap_width`) or at the width the layout gives them (`Ui::set_wrap` on a label: measured again after
  arranging, then arranged once more if a height changed), align (`set_text_align`: start, end, centre, justify),
  cut with an ellipsis at a grapheme cluster boundary (`set_text_overflow`, `TextOverflow`; three full stops until
  bk_sans has U+2026), limit their lines (`set_max_lines`) and say whether all of their text showed
  (`is_truncated`, for tooltips). Rich labels (`add_rich_label`, `set_rich_text`, `rich_text`) show a `RichText`'s
  styles over the label's font, size and line height; spans without a colour take the theme's, spans with one keep
  it (its alpha scaled by the theme's, so fades and dimmed states reach it). UI layouts use `Font`'s whole-pixel line
  height, so wrapped lines sit as far apart as unwrapped ones. Labels that need none of this still draw as
  `DrawCmd::Text`, pixel for pixel (every golden unchanged). Drawing laid-out text skips lines and glyphs that cannot
  reach the target before looking them up (a long line is searched, not walked). C: `BK_UI_DRAW_LAYOUT`, one
  command per line drawn (its position, text through `bk_ui_draw_text`, font and size), drawn fully by `bk_ui_draw`
  and `bk_ui_draw_canvas`; Python's `DrawCmd` kind `"layout"`.
- Text inputs and text areas on the text engine: one `text::Layout` per hard line (an edit reshapes
  only its own line), drawn as `DrawCmd::Layout` for the visible lines only; with wrapping, rows are the layouts'
  lines (breaks where UAX #14 allows, white space hanging at a row's end), every line's row starts kept in one flat
  array, and full layouts cached up to about 1 MB of a text area's text (the least recently used dropped and shaped
  again when they show). Carets carry an affinity: End (and Super+Right) on a wrapped row goes after the space it
  ends with and stays on that row, drawn no further than the box's edge; clicks past a row's end land there; Up and
  Down keep their x across wrapped rows; carets, selections and clicks come from the layout's hit testing (at exact
  advances, so carets and selection edges move by up to a pixel and some lines wrap a word earlier or later). The
  IME composition is laid out inline (wrapping with the line) and underlined from the layout. Positions in the API
  stay character offsets, converted per line from the nearest known point (the line's ends, the caret, the anchor).
  Text areas and text inputs take `Ui::set_text_align` (start, end, centre; justify while wrapping), and text areas
  keep tabs, drawn to tab stops. A layout's baselines fall on the pixel rows `Font` draws them on (CSS's
  half-leading could round them a pixel lower; wrapped labels too). Bench rows (`text_bench`'s `editor_bench`):
  typing into a 1 MB line, wrapped or not, and a 10 MB wrapped text area taking a new width. Goldens of text
  fields blessed after a look (`ui`, `ui_inspector`, `ui_text`, the editor guide's screenshots).
- The caret, placeholders, macOS keys and big text areas: the text caret blinks on `Ui::step`'s clock
  (theme key `caret_blink`, seconds per phase, 0.5; 0 keeps it steady): it shows for half a second after typing,
  moving, a click or taking the focus, and a step asks for a redraw only when it shows or hides it; a `Ui` never
  stepped shows it steadily. Its width is the theme key `caret_width` (logical pixels, 1; at least a pixel). Both are
  theme-text keys and fields of `Theme`, and of C's `BkUiTheme` (at its end: **the header changes**) and Python's
  `Theme`. `Ui::set_window_focus` (and `window_focus`): while the window is unfocused the caret hides and does not
  blink; `Ui::handle_event` now takes `BK_EV_FOCUSGAINED` as well as `BK_EV_FOCUSLOST`, and the editor app tells its
  `Ui` both (`App::focus_gained` is new). Placeholders (`Ui::set_placeholder`, `placeholder`): a text input or text
  area shows one while empty, focused or not, in its style's disabled text colour, aligned like its text (wrapping in
  a wrapping area), until typing or an IME composition starts; the file dialog's name and folder path fields have
  one. Alt+Up/Down (and Ctrl+Up/Down) go to the paragraph's start or end, or the one before's start and the one
  after's end when already there, Shift extending (a text input's whole text); Cmd+Left/Right were already by visual
  row (now tested on wrapped rows). A wrapping text area of more than about a million characters rows only the lines
  near what shows (the view, a margin, the caret's line, the lines a vertical move crosses) and estimates the
  others' rows from the bytes per row seen so far: a new width lays out only the cached and nearby lines, and a line
  above the view that becomes exact moves the scrolling by its change, so what shows stays put (the scrollbar is
  approximate until then). Fixed: a text area with a scrollbar laid itself out at a trial width first on every
  layout, which dropped every line's rows (each edit of a big wrapped multi-line text rowed it whole again); it now
  starts from the scrollbars it showed. `Ui::check_text_field` (hidden, for fuzz targets) checks a field's positions,
  selection, rows and caret hit testing; `ui_events` and `editor_app` fuzz wrapping and rich labels, wrapped areas,
  placeholders, compositions and the window's focus with it. `editor_bench` gains blink rows and typing into the
  10 MB area. Goldens unchanged. Two tests that list theme text's last lines (`ui_anim`, `ui_theme_text`) gain the
  two keys.

### bk_sans and fontgen

- Composite glyphs and bk_sans for Latin and symbols: `fontgen`'s glyph text gains glyphs without a
  character (`glyph .acute.cap 0`), `anchor NAME X Y` lines and `use` lines placing another glyph moved, scaled
  (−2 to 2, negative mirrors) or by anchors (`use U+0301 top`: the mark's `_top` onto the base's `top`, with
  defaults at the x or cap height over the ink's middle); references may come later in the file, and unknown
  glyphs or anchors, cycles (shown as their chain) and uses nested more than 8 deep fail with the `use`'s line. A
  glyph of uses alone is written as a TrueType composite glyph (`maxp`'s component fields set), one mixing uses and
  strokes or with a mirrored use is flattened. **API changes:** `fontgen::Glyph` has `ch: Option<char>` and
  `components` (`Component`, `Component::at`; `Glyph` is `Default`), `SourceGlyph` has `name`, `anchors` and `uses`
  (`Use`), and `ch: Option<char>`; new `fontgen::flatten`, `FontSource::find`. `OS/2` lists the Unicode blocks
  and code pages a font covers. bk_sans grows from 100 glyphs to 419 (28 KB): all of Latin-1 and Latin
  Extended-A, Ș ș Ț ț and ȷ, 14 combining marks and 8 spacing ones, punctuation (dashes, quotes, daggers, •, …, ‰,
  primes, ‹ ›, ⁄), the spaces U+2002 to U+200A and U+202F, superscript ¹ ² ³ ⁴, € ₴ ₹ ₽ ™, ↔ ↕, √ ∞ ≈ ≠ ≤ ≥,
  ■ □ ▲ ▶ ▼ ◀ ○ ● ◦, ✓ ✔ ✕ ✗ and �; 194 of the glyphs are composites (accented letters from a base and one set of
  marks, lowercase ones and flatter capital ones above 750 units; Latvian letters with a comma below, ģ with a turned
  comma, ď ľ Ľ ť with ’). Printable ASCII keeps its glyph ids and outlines, so plain ASCII lays out and draws as
  before. Labels' ellipsis is now U+2026; menus draw their check mark as ✓ and radio dot as ● in bk_sans whatever the
  menu's font, and the submenu → in bk_sans too (menu goldens blessed after a look). Tests: every planned character
  mapped and drawn (nothing else mapped), every glyph within the line's ascent and descent, ASCII hashed against the
  old font, bk_sans read through its composites equal to its flattened twin (outlines and pixels at several sizes and
  quarter-pixel pens), and fontgen's intent equal to fontTools' reading of the file
  (`tests/assets/fonts/bk_sans.fonttools.txt`, `scripts/make_font_fixtures.py bk_sans`). bk_sans's stored readings
  (`bk_sans_ttf.txt`, its `synth.txt` lines, font 0 of `text_fonts.txt`) are written again from the reader. New fuzz
  target `fontgen_source` (glyph text built, read back, and compared with its flattened twin); `font_face` and
  `font_raster` get bk_sans seeds. Its first run on the Mac found that a glyph whose points spanned more than 16 bits
  (a flattened composite from 25350 to -13060) wrapped its point steps in `glyf` and drew wrong: `build_ttf` now
  refuses points outside −16383 to 16383, own or placed (a latent fault from 0.10's fontgen for shapes near ±16384).
- bk_sans for Greek and Cyrillic: bk_sans grows from 419 glyphs to 656 (42 KB) in the same monoline style.
  Monotonic Greek (U+0384 to U+03CE, ; and ͺ): Α Β Ε Ζ Η Ι Κ Μ Ν Ο Ρ Τ Υ Χ, ο ι κ μ ν place the Latin o ı ĸ µ v,
  the other letters are drawn (ς included); a steeper tonos over lowercase letters, and to the left of capitals, whose
  advance widens by the letter's shift; dialytika is the diaeresis, ΐ ΰ have both; · and ; for the ano teleia and the
  question mark. Cyrillic U+0400 to U+045F, Ґ ґ and №, and the letters of living languages from U+0492 to U+04F9
  (Kazakh, Kyrgyz, Tatar, Bashkir, Tajik, Uzbek, Chuvash, Mongolian; Ӏ ӏ): letters shaped as Latin or Greek ones
  place them (А В Е К М Н О Р С Т Х, а е о р с у х, Ѕ І Ј, Г П Ф from Γ Π Φ, к from ĸ, ћ from ħ, Ё Ї Ѐ from the
  accented Latin), И Я Э э з are mirrored (stored flattened), Ы Љ ы љ place Ь and ь, Й Ў Ѓ Ќ Ѝ Ӣ Ӯ Ӳ Ӱ Ӹ and their
  lowercase take the marks, Д Ц Щ Џ Җ Қ Ң Ҳ Ҷ and their lowercase have tails to −170, the rest is drawn; no
  localized forms (no GSUB). Code pages: ƒ ― ∂ ∆ ∏ ∑ ∫ Ω ◊ ﬁ ﬂ ʼ ₯ (most placing Σ Π Δ Ω or a dash), so
  Windows-1250 to 1254 and 1257, Mac Roman, Mac Cyrillic, Mac Greek and ISO 8859-5 and 8859-7 are covered whole;
  `OS/2` now lists the Greek and Cyrillic blocks and code pages. ASCII keeps its glyph ids and outlines; glyphs from
  U+2002 on and the unencoded marks get new ids. Tests: the coverage list grows, every character drawn either as
  its listed twin (А as A, Ё as Ë, ∑ as Σ...) or unlike every other, the code pages covered whole, the font under
  64 KB; `rich_tests`' and `layout_tests`' fallback cases move from Ж and α to Hebrew ק. bk_sans's stored readings
  (`bk_sans.fonttools.txt`, `bk_sans_ttf.txt`, its `synth.txt` lines, font 0 of `text_fonts.txt`) are written again;
  the `rich_text` golden's Greek and Cyrillic now draw in bk_sans (blessed after a look). The built-in font's
  descriptions (Rust, C header, Python, guides) list Greek and Cyrillic.

### Text layers

- Rich text layers: text layers move onto the text engine. `TextLayer` holds `RichText` (a root
  style and nested spans: families, sizes, weights, italics, colours, line heights, letter spacing, decorations),
  `fonts` (`TextLayerFont`: a font under a family name; a family the layer lacks falls back to bk_sans per grapheme
  cluster), a `frame` (`TextFrame::Point`, or `Area { width, height }`: wrapped at the width, aligned in it, lines
  past the height hidden, `overflows`), `align` (`Justify` added), `placement` and `antialias`; `size`, `color`,
  `line_spacing` and `font` become `set_size`, `set_color`, `set_line_spacing`, `set_font` and `font`, and
  `set_plain_text` keeps spans through an edit (`RichText::set_root`, `replace_range`). Laid out by
  `FontSet::layout` (kerning, synthesized bold and oblique, CSS line boxes), `TextLayer::layout` now gives the
  text engine's `Layout` with its `offset` in text space and the lines `shown` (`TextLine` is gone). Drawing
  fills each glyph's outline and each decoration (solid, double, dashed, dotted, wavy, unsnapped) through the
  placement, underlines first and line-throughs last; one colour draws exactly as 0.34 did, several are composited
  source-over. Styles have a text form, CSS declarations (`Style::to_css`, `from_css`, `is_valid`; strict: unknown
  properties and values out of range are errors with their byte offset; hex, `rgb()`, `color(srgb …)` and the 148
  named colours). `.bkimage` files with text layers are version 5 (`fonts` with family names, `style`, `spans`,
  `frame`); versions 2 to 4 and 0.34's session scripts read as rich layers drawn where 0.34 drew them (the
  placement moved by the half-leading 0.34 did not have; checked against files and a script 0.34 wrote, in
  `tests/assets/text_layers_034/`). The C settings text (and so Python's) takes `style`, `spans`, `frame` and
  `justify`, and still reads `size`, `color` and `line_spacing`, now for the root style; `bk_img_doc_text_layout`
  gives line boxes and carets at grapheme boundaries with their offsets. The text tool drags area text (a click
  still makes point text), the editor app answers it with a Text dialog (`dialog.text` in app scripts), and the
  options bar gains family, bold, italic and underline. Colour conversion maps every colour of the styles. ORA and
  PSD still get text's pixels. A line height set as 0.34's line spacing now puts half its leading above the first
  line (CSS's line box), so such layers made from code sit lower by that half (editor_lab's title, 4 pixels).
  Fuzz: `text_layer` rewritten (spans from fuzzed CSS, areas, two fonts, a `.bkimage`
  round trip; it checks pixels 64 rows at a time, so a layer at the size limit stays within libFuzzer's memory),
  `text_style` new; seeds for both.

### C and Python

- The text engine from C: font sets (`BkFontSet`: `bk_font_set_new`, `_clone`, `_free`, `_add_bytes`
  under a family name or the file's own, `_family_count`, `_family`, `_set_generic`, `_set_default_family`,
  `_push_fallback`), rich text (`BkRichText`: `bk_rich_text_new` with a root style, `_clone`, `_push_span`,
  `_set_root`, `_replace_range`, `_text`, `_root`, `_span_count`, `_span`, `_free`) and layouts (`BkLayout` from
  `bk_font_set_layout` with options text, `{"width", "align", "tab_size"}`; owning its text and a copy of its set:
  `_relayout`, `_set_width`, `_text`, `_size`, `_first_baseline`, `_lines`, `_glyphs`, `_decorations`, `_offset_at`,
  `_caret`, `_selection_rects`, `_draw`, `_glyph_bitmap`, `bk_gpu_draw_layout`, `_free`), styles as CSS text
  everywhere (`bk_text_css_normalize`), positions as byte offsets. Glyphs (`BkTextGlyph`) carry their pens rounded as
  brightkiln rounds them, so a renderer of one's own drawing their bitmaps gives the same pixels; the new structs end
  in `flags` and `reserved` fields for later versions (sizes checked from Rust and C). Unicode text: `bk_unicode_*`
  grapheme boundaries, word segments, line breaks, next and previous boundaries, widths, script, general category,
  East Asian width and version (invalid UTF-8 refused). The UI: `BK_UI_DRAW_LAYOUT` lines' glyphs, decorations,
  glyph bitmaps and drawing (`bk_ui_draw_layout_glyphs`, `_decorations`, `_to`, `bk_ui_glyph_bitmap`),
  `bk_ui_font_set`, labels' `set_wrap_width`, `set_text_align` (also text inputs and areas), `set_text_overflow`,
  `set_max_lines`, `is_truncated`, rich labels (`bk_ui_add_rich_label`, `set_rich_text`, `rich_text`),
  `set_placeholder`, `placeholder` and `set_window_focus`. Text layers: `bk_img_doc_add_text_font` (a font under a
  family name), `text_font_count`, `text_font_at`, and `text_layout_handle` (the layer's layout as a `BkLayout` with
  its origin, lines shown and placement). The C API guide's "Laid-out text" and "Unicode text"; `tests/ffi_text.rs`,
  `tests/ffi_ui_text.rs`, `tests/c/text_smoke.c`. Fuzz: `text_ffi_calls` new (the calls driven by bytes against Rust,
  options text and CSS from the input), seeded.
- The text engine from Python: `brightkiln.text` (`FontSet`, `Style` with CSS property keywords and typed
  getters, `size_px`, `weight`, `color`, `families`, to and from normal CSS text, `RichText` with `Span`s, `Layout`
  with `Line`, `Glyph`, `GlyphBitmap`, `Decoration` and `Rect` records, `Align`, `Affinity`, `TextError`) and
  `brightkiln.unicode` (grapheme clusters and boundaries, words, line breaks, next and previous boundaries, widths,
  script, general category, East Asian width, `VERSION`), positions as `str` indices converted to and from the C
  API's byte offsets (ASCII text as is), lone surrogates refused. `ui.Ui` gains `set_wrap_width`, `set_text_align`
  (`ui.TEXT_ALIGNS`), `set_text_overflow` (`ui.TEXT_OVERFLOWS`), `set_max_lines`, `is_truncated`, rich labels
  (`add_rich_label`, `set_rich_text`, `rich_text`), `set_placeholder`, `set_window_focus`, `font_set`, and the
  `"layout"` lines' `draw_layout_glyphs`, `draw_layout_decorations`, `draw_layout_to` and `glyph_bitmap`.
  `imaging.Document.add_text` and `set_text` take `style`, `spans` (str indices) and `frame`, their 0.34 `size`,
  `color` and `line_spacing` default to None (the layer's own defaults, the same pixels); `text_settings` gives span
  positions as str indices; `add_text_font`, `text_fonts` (`imaging.TextFontInfo`) and `text_layout_object`
  (`imaging.TextLayoutInfo`, with a `text.Layout`). Inline type hints in `text` and `unicode` (mypy-clean) and
  `py.typed`. Tests: `test_text.py`, `test_unicode.py` (every case of the three UCD break test files, as the Rust
  tests run them), `test_ui_text.py` and additions to `test_imaging_doc_text.py`; the reference gains `text` and
  `unicode`.

### The guide, the demo, the release and the roadmap

- The text guide: `docs/text.md`, the text engine from Rust, C and Python side by side (font sets and
  matching, styles as CSS and their normal form, rich text and editing it, layouts, hit testing and affinity,
  drawing, drawing your own glyphs, Unicode text, UI labels and text fields, text layers, bk_sans, errors and
  limits), every example run (Rust as doctests, `TextGuide`; C and Python by `test_docs.py`); bk_sans's specimen
  and decoration styles as pictures (`docs/images/text/`) and its coverage by Unicode block as a table, checked
  against what `tests/text_guide.rs` draws and against the font's `cmap` (`BK_BLESS=1` writes both). Rust gains
  what C and Python had for drawing glyphs with a renderer of one's own: `PositionedGlyph::pen_at` (`GlyphPen`: the
  pen rounded as the renderers round it) and `FontSet::glyph_bitmap` (`GlyphBitmap`, from the set's cache). The C
  API guide, the Python reference and the image editor guide link to the guide (the editor guide's note that
  styles, spans and frames come to Python later is gone).
- The text_lab demo: `examples/text_lab.rs`, `examples/text_lab.c` and `python/text_lab.py` lay rich
  text out and draw it with no window, and write the same files byte for byte: one paragraph showing every style
  property (`styles.png`, each span's normal CSS in `styles.txt`), a paragraph at two widths in four alignments
  with every line's box (`wrap/`), the nearest caret to points and a selection (`hit/`), glyphs drawn by the demo's
  own renderer from their bitmaps, checked equal to the engine's drawing (`glyphs/`), Unicode's clusters, words,
  breaks, widths and properties on a mixed sample (`unicode.txt`), UI labels that wrap, centre, cut with an
  ellipsis and show rich text, a placeholder and a wrapped text area (`ui/`), and a document with a point and an
  area text layer saved, opened again and flattened (`layers/`). `--font FILE` adds a font's faces as the `serif`
  family and the fallback, and the text layers' `Brand` family (bk_sans otherwise). Positions are printed as UTF-8
  byte offsets and lengths as thousandths of a pixel rounded half up, so the three print the same digits.
  `python/tests/test_text_lab.py` compares the three, with bk_sans alone and with DejaVu Sans, and checks which
  files the font changes; `tests/text_lab.rs` runs the Rust one. The text guide links to it.
- The release: version 0.35.0 (`bk_version()` 0x002300); README (the text engine: what is in, a section with an
  example, the guide, the tests, the limits); ROADMAP (0.35.0 done); the tutorial's text chapter points to the text
  engine and the guide; the user-facing docs, API docs and comments without the development plan's labels.
- Roadmap update, from v0.34.0: the terminal comes after numerics, as 0.40 (Terminal I: a low-level terminal layer
  like curses and blessed and more, and the UI toolkit in a cell mode drawing to a terminal with the same code and app
  scripts) and 0.41 (Terminal II: an embedded terminal emulator with a pseudo-terminal as a widget, bringing bk_mono's
  regular weight); every later version moves up by two (Type II 0.43, compression, encryption and signatures 0.51,
  Type III 0.58, Web Kiln III and IV 0.60 and 0.61). Type I (0.35) gains grapheme clusters and cell widths for the
  terminal. A mobile dev kit (I to III: iOS/iPadOS, Android, touch UI and editor) goes last under "Then" and stays
  last.
- CI fixes: clippy 1.100's `needless_range_loop` (which now looks through struct fields) in the MP3 side info and
  scale factors, Vorbis's FFT and output interleaving, and a particle test; XInput's `ERROR_DEVICE_NOT_CONNECTED`
  compiled only where the fake XInput uses it (Windows test builds had it unused); the thumbnail cache names a
  picture by its path with `/` on Windows too, so its file names are the same everywhere (the editor_lab demo's
  Windows run had other names); the Python GPU cursor test skips on builds without GPU support;
  `pin-project-lite` 0.2.17 (yanked) updated to 0.2.19; the sanitizer and coverage jobs free disk space and build
  with less debug info (their linkers died with SIGBUS on a full disk).

## 0.34.0 (2026-12-04)

Image editor. brightkiln gains an image editing app in its own window, built on its own UI: a dock of panels the user
arranges (tools, layers, history, colours, navigator, info), documents in tabs with rulers and guides, every menu with
its shortcuts, filters and adjustments with live previews, adjustment layers, and open and save dialogs with thumbnails;
it also runs with no window from app scripts, for demos, documentation and tests. Under it is a library usable without
any window: layered documents (pixel, text and adjustment layers, groups, masks, clipping and blend modes) drawn only
where they changed; their files (`.bkimage`, which keeps everything, OpenRaster on an in-house zip module, and PSD in
and out); an undo history of commands on copy-on-write tiles, recorded as session scripts that play back; selections
from an in-house coverage rasterizer; painting (a brush engine with pressure, the eraser, the clone stamp, fills,
gradients and shapes); geometry (crops, canvas and image sizes, turns, layer transforms and perspective); text layers;
0.33's filters applied inside the selection with previews on a thread; a canvas view that draws in the background,
zoomed, turned and on high-DPI screens; a tool controller that turns pointer and key events into edits; ICC colour
management (matrix/TRC profiles applied, a display transform, linear light); and the image browser (folders, thumbnails
on worker threads with a disk cache, the file dialogs). The UI toolkit gains commands, menus and shortcuts, modal
dialogs, a colour picker and thumbnail grids. All of it from Rust (`brightkiln::imaging::doc`, `brightkiln::editor`), C
(`bk_img_doc_*`, `bk_editor_*`) and Python (`brightkiln.imaging`, `brightkiln.editor`) with the same results, with a
guide for the three languages (`docs/editor.md`), a tutorial chapter, and the editor_lab and image_editor demos in each.

### Layered documents and their files

- Layered documents, from Rust, C and Python. `imaging::doc::Document` is a canvas of 8 or 16 bits (sRGB RGBA) holding a
  stack of `Layer`s: pixels at any offset, groups (isolated, or passing through), and adjustment layers applying one of
  0.33's colour adjustment steps to what is below; each with a name, visibility, a lock flag, opacity, any of the 19
  blend modes, an optional grey `LayerMask` (its own offset, shown or hidden outside, turned off without removing) and
  clipping to the base below. Layers get ids unique in the document and never reused, and change only through the
  document (`insert`, `push`, `edit`, `edit_pixels`, `remove`, `move_layer`, `duplicate`, `set_depth`), which converts
  pixels and masks to its formats and refuses bad values without changing anything (opacity outside 0..=1, a step that
  is not a colour adjustment or that dithers, groups nested over 64 deep, ...). Drawing is defined by `composite` calls:
  a document of pixel layers flattens to exactly the bytes of compositing its layers in turn, and the other kinds have
  their rules in the module documentation (checked against a whole-canvas reference of the rules on random documents).
  `render` draws any rectangle (the same bytes as that rectangle of `flatten`), cut by canvas tiles on threads with a
  cancel flag (`RenderOptions`); each change records the canvas tiles it touched (`stamp`, `changed_since`), and a
  `Renderer` keeps the tiles it drew and draws again only those that changed, across a document's copies too. C:
  `bk_img_doc_*` (a `BkImgDoc` handle, layers by `uint64_t` id; `BkImgNewLayer`, `BkImgLayerInfo`, `BkImgLayerMask`,
  `BK_IMG_LAYER_*` and `BK_IMG_LAYER_BLEND_*`; adjustment steps as text) and `bk_img_renderer_*`. Python:
  `imaging.Document`, `Layer` (a view by id, settings as properties, blend modes by name from `imaging.BLEND_MODES`),
  `LayerMask` and `Renderer`. A new guide, `docs/editor.md`, shows it all in the three languages, and a new demo,
  editor_lab (`examples/editor_lab.rs`, `examples/editor_lab.c`, `python/editor_lab.py`), builds a document of every
  kind of layer and writes the same files byte for byte from each. ROADMAP: 0.34's five parts; a consolidation
  version after Type I becomes 0.36, and compression, encryption and signatures 0.46 (later versions move up).
- A document's files, from Rust, C and Python. The native format, `.bkimage` (`Document::to_bkimage`, `save`;
  `imaging::doc::load`, `open`): one chunked binary file (CRC-32 per chunk, a `HEAD` chunk, a JSON manifest of the layer
  tree and every metadata field in the text form's style, the metadata's byte strings as `BLOB` chunks, an optional
  flattened PNG preview right after the manifest, read alone by `read_preview`, and one `TILE` chunk per 256-pixel tile,
  PNG-filtered and deflated, tiles all zero left out) that keeps every part of a document, ids and `next_id` included,
  and reads back equal; the bytes never depend on the thread count (tiles are compressed and read on threads). It is
  versioned (a newer version, a required chunk or manifest key it does not know is "made by a newer brightkiln"; unknown
  optional chunks are skipped with a warning), never panics on hostile files (a damaged chunk, a tile given twice, a
  raster no layer owns, repeated ids are format errors with their byte; `allow_partial` keeps the tiles that survive),
  and has limits (`imaging::Limits` for the canvas, rasters, chunks and metadata, plus `max_layers` and
  `max_document_bytes`). Importing (`Document::import`, through `load` / `open`; `Document::from_image`): any codec's
  file as a one-layer document, turned upright, an animation's frames (composed) or a TIFF file's pages as layers, the
  first visible. Exporting: `export` / `export_to` flattened through any codec's options, onto an optional background
  colour (PFM onto white), and `export_layers` / `export_layers_to` each layer drawn alone to its own file (a name
  template with `{index}`, `{name}`, `{id}`, names made safe and never two differing only in case, trimmed to the layer
  or the canvas size, groups as one file or their layers, hidden layers or not). The option sets have a text form
  (`SaveOptions`, `LoadOptions`, `ExportOptions`, `LayerExportOptions`). C: `bk_img_doc_load`, `_open`, `_from_image`,
  `_to_bkimage`, `_save`, `_read_preview`, `_export`, `_export_to`, `_export_layers`, `_export_layers_to` and
  `bk_img_layer_files_*`. Python: `imaging.load_document`, `open_document`, `read_preview`, `Document.from_image`,
  `to_bkimage`, `save`, `export`, `export_to`, `export_layers`, `export_layers_to`. Fuzz targets `decode_bkimage` and
  `bkimage_roundtrip`; `docs/editor.md` gains "Files" and the file's layout; editor_lab saves, reads back, exports,
  imports and writes each layer, in all three languages.
- Fixed: a document took an adjustment layer whose step's values the step refuses (a white balance of 0.3 K, say), and
  could then be neither drawn nor saved; `insert` and `edit` now check the values as the step does (on one pixel) and
  refuse it, changing nothing.
- Zip archives, from Rust, C and Python (`compress::zip`). `ZipReader` opens an archive from memory, a file or any
  `Read + Seek` (data before it allowed), reading the end records (ZIP64 too), the central directory and every local header;
  each `Entry` keeps its method number, flags, version fields, DOS time and extended timestamp, attributes, raw local
  and central extra fields and comment, and its name decoded as UTF-8 under the flag, from an Info-ZIP Unicode path
  field whose CRC matches, or as code page 437. `read`, `reader` (a piece at a time) and `raw_data` give an entry's
  data, checked against its size and CRC-32 (and its data descriptor's); other methods and encrypted entries list, and
  reading them fails with the new `ErrorKind::Unsupported` ("unsupported method 12", "entry 3 is encrypted";
  `compress::ErrorKind` is now `#[non_exhaustive]`). Hostile archives are refused: entries that share bytes or reach
  into the central directory, entries inflating past their recorded size, and `ZipLimits` (entries, the largest entry,
  all reads together). `ZipWriter` adds stored and deflated entries with their sizes in the local header (no data
  descriptors, so a stored `mimetype` comes first as OpenRaster and EPUB need), directories, raw copies of any entry
  (`add_raw`, renaming allowed), and streams from any `Read` (`add_from`, seeking back; the same bytes as `add`); ZIP64
  when needed or forced (`Zip64::Always`), UTF-8 names, deterministic bytes. `zip::safe_path` turns a name into a
  relative path that stays in its folder. The C API (`bk_zip_reader_*`, `bk_zip_writer_*`, `bk_zip_safe_path`,
  `bk_compress_error`; options as JSON text) and the new `brightkiln.compress` module also give whole-buffer `deflate` /
  `inflate` and the checksums. Checked against Python's `zipfile` both ways (ZIP64 forced, data descriptors, bzip2
  entries copied raw), Info-ZIP's `unzip -t` and `zip -fz`, hand-made damaged archives and two fuzz targets (`zip_read`,
  `zip_roundtrip`); a new guide (`docs/compress.md`); editor_lab packs its files into an archive, reads it back and
  copies it raw, in all three languages.
- OpenRaster (`.ora`, spec 0.0.6) in and out, from Rust, C and Python, on `compress::zip`. `Document::to_ora` /
  `save_ora` (`OraOptions`: DEFLATE `level`, threads, cancel; the bytes never depend on the thread count) write
  `mimetype` stored first, `stack.xml` (through `data::xml`), each layer as a PNG in `data/` at the document's depth
  (16-bit kept), `mergedimage.png` with the document's metadata (ICC, EXIF, text, density, ...) and a 256-pixel
  thumbnail; names, offsets, opacity, visibility, the edit lock (`edit-locked`), isolated and pass-through groups
  (`isolation`), `xres` / `yres` and the `svg:` blend modes are mapped. What OpenRaster cannot hold is baked into pixels
  with a warning each, keeping the look: masks multiplied into their layer's alpha (a masked group drawn into one layer
  first), a clipped run drawn into one layer, an adjustment layer, a pass-through group with a mask or an opacity below
  1 and the blend modes OpenRaster lacks (exclusion, subtract, divide) drawn with everything below them in their
  isolated stack into one layer, Add written as `svg:plus` only where exact; hidden layers caught in a baking are kept,
  hidden, above the baked layer; hidden adjustments and disabled masks are left out; metadata PNG cannot hold is renamed
  or left out with a warning. No private attributes: `.bkimage` stays the lossless format. `doc::load` / `open`
  recognise OpenRaster files (`DocFormat::OpenRaster`; an `auto` stack's opacity multiplied into its layers, `svg:plus`
  read as Add and the Porter-Duff and unknown operations as normal with warnings, unknown elements warned about, layer
  files of any codec decoded, SVG and unknown ones skipped, a missing one an error or, under `allow_partial`, an empty
  layer; 16 bits when any layer file or `mergedimage.png` is; limits from `LoadOptions`, its new `zip` field
  (`ZipLimits`) and the codecs'). C: `bk_img_doc_to_ora`, `bk_img_doc_save_ora` (warnings through `bk_img_warning`) and
  `BK_IMG_DOC_OPENRASTER`; Python: `Document.to_ora` (an `OraFile` of data and warnings), `save_ora` and the
  `"openraster"` kind; the option text gains `OraOptions` and `LoadOptions`' `zip`. Documents OpenRaster holds
  round-trip equal (ids given again in reading order), every kind of baking flattens to the document's pixels (masks
  within one level), Python's `zipfile` and `ElementTree` check the layout, `pyora` reads our files and writes files we
  read, and two fuzz targets (`decode_ora`, `ora_roundtrip`) run; `docs/editor.md` gains "OpenRaster"; editor_lab saves
  an `.ora`, reopens it and prints the warnings, in all three languages.
- PSD and PSB files read, as documents and as images, from Rust, C and Python, on an in-house reader (`imaging::psd`:
  the layout, then raw, run-length, ZIP and ZIP-with-prediction channels through `compress`, TIFF's PackBits decoder
  shared). `doc::load` / `open` recognise them (`DocFormat::Psd`, `BK_IMG_DOC_PSD = 4`, Python `"psd"`): RGB and
  greyscale files at 8 and 16 bits (`Lr16` included) give their pixel layers at their offsets, Unicode names (`luni`;
  Pascal names as MacRoman), opacity, visibility, clipping, locks, groups (isolated and pass-through, with their masks),
  the 19 blend modes brightkiln draws, user masks (the real user mask when there is one; disabled, reveal-outside,
  invert and density applied) and invert, levels, curves, posterize, threshold and channel mixer adjustment layers; what
  a document cannot hold comes in with a warning (other blend modes as normal, fill opacity folded into opacity, text
  layers, smart objects and fill layers as their pixels, effects, vector masks, blend-if, knockout, feather and the
  other adjustments left out; curves of more than two points, posterize above 2 levels and threshold on colour kept with
  a note that Photoshop's formulas differ); other colour modes come in as their flattened image, Lab, multichannel and
  32-bit files are refused. `Format::Psd` (`BK_IMG_FORMAT_PSD`, `Format.PSD`) decodes the flattened image of greyscale,
  RGB, CMYK, indexed and bitmap files through `imaging::decode` (read only: `can_encode` false; the white matte of
  transparent RGB and grey images undone; a file saved without it drawn from its layers with a warning), with ICC,
  resolution, EXIF and XMP from the image resources, and `probe` reads its header; `Format::all()` is now `&'static
  [Format]` (tests over it changed accordingly, and `bk_img_format_can_decode(9)` is PSD's now). Limits from
  `LoadOptions` (`max_layers` counts every record, `max_document_bytes` is checked before decoding) and the codecs',
  with `allow_partial` (cut files and damaged channels keep what they hold) and `strict` (damage an error, what is not
  kept still a warning). Hand-made files of every part (`tests/support/psd_fix.rs`), every cut and byte flip of a
  layered file, hostile headers and limits are tested; psd-tools writes files we read (layers, groups, clipping, 16
  bits) and its flattened image matches ours; a fuzz target (`decode_psd`) runs; `docs/editor.md` gains "PSD",
  `docs/imaging.md` and `docs/reference.md` name `Format::Psd` (and the reference no longer names a `Format.PFM` that
  does not exist).
- Documents written as PSD files, from Rust (`Document::to_psd` / `save_psd`, `PsdOptions`, `PsdFile`, `PsdCompression`,
  `PsdGrey`; the options' text form `{"compression": "rle" | "raw" | "zip", "grey": "rgb" | "auto" | "grey"}`), C
  (`bk_img_doc_to_psd`, `bk_img_doc_save_psd`, options as text) and Python (`Document.to_psd`, `save_psd`, `PsdFile`).
  The layers are written at the document's depth (16-bit layer info in `Lr16`), each channel run-length (a row too long
  for its count raw), raw, or ZIP with prediction, with Unicode and MacRoman names, offsets, opacity (rounded to 1/255,
  with a warning when that changes it), visibility, locks, all 19 blend modes, masks (disabled and reveal-outside kept),
  clipping, isolated and pass-through groups (written isolated, with a warning, where one clipped or a clipping base has
  a blend mode other than normal: it is drawn isolated then), and invert, levels, curves (with the `Crv ` section),
  posterize, threshold and channel mixer adjustment layers where their values are on PSD's grid (notes where Photoshop's
  formulas differ). Other adjustments are baked into pixels with what is below them, by OpenRaster's `Baker` given a PSD
  mode (OpenRaster's files are byte for byte as before). The composite is the flattened document over white, as
  Photoshop stores it; ICC, resolution, EXIF and XMP go into image resources, the rest of the metadata is left out with
  a warning; `grey: "auto"` writes a greyscale file when that is exact. A document over 30 000 pixels a side is refused,
  an empty document reads back empty. Tests: random documents PSD holds round-trip equal (the same bytes on 1 and 3
  threads, and written again), everything else bakes and flattens within one level, the composite decodes as the
  flattened document, greyscale, options, metadata, C and Python; psd-tools reads our files; a fuzz target
  (`psd_roundtrip`), and `decode_psd` writes what it reads. editor_lab saves `scene.psd`, reopens it, prints the
  warnings and decodes its flattened image, in all three languages; `docs/editor.md` "PSD" covers writing. Piece 1 is
  done.

### History and session scripts

- Commands and history. `imaging::doc::History` owns a document and changes it only through `Command`s (adding,
  removing, moving and duplicating layers; a layer's settings as `LayerSettings`, its offset, pixels, mask and step;
  pixels or mask values written into a rectangle; a layer replaced; the metadata and the depth), with the document's own
  method names (`push`, `insert`, `remove`, `move_layer`, `duplicate`, `edit`, `edit_pixels`, `edit_mask`, `set_meta`,
  `set_depth`) and `apply` / `apply_all`; `edit` turns what its closure changed into those commands (only the tiles of a
  raster that changed are written). Commands go into named steps (`begin` / `begin_merging` / `end` / `cancel`, nesting
  counted; a change outside a step is a step named after it, one that changes nothing makes none), `undo` (ending an
  open step first) and `redo`, a new change dropping what was left to redo. A step keeps only what its commands replaced
  (layer nodes cloned, their tiles shared), a layer's pixels once per step (a stroke of many writes costs each tile
  once), and a merge key continues the newest step (a slider); a cancelled step leaves the history as it was (what was
  left to redo too). Undo and redo mark the canvas tiles they change. `HistoryLimits` (1 GiB and 100 steps by default)
  drop the oldest steps first, counting each tile the document does not hold once (`bytes`, `steps`, `oversize` for
  steps over the limit alone, which are dropped too). `Document::edit_mask` (mask painting marking only its rectangle)
  is new. C: the document handle holds the history, off until `bk_img_doc_history_on` (`BkImgHistoryLimits`), after
  which every `bk_img_doc_*` change is a command; `bk_img_doc_history_off`, `_history_info` (`BkImgHistoryInfo`),
  `_history_step`, `_history_clear`, `bk_img_doc_undo`, `_redo`, `bk_img_doc_step_begin` (with a merge key),
  `_step_end`, `_step_cancel`, `bk_img_doc_layer_write_mask`. Python: `Document.history_on`, `history_off`,
  `clear_history`, `history` (`HistoryInfo`, `HistoryStep`), `undo`, `redo`, `with doc.step(name, merge=None):`
  (cancelled by an exception), `begin_step`, `end_step`, `cancel_step`, `Layer.write_mask`. Tests: random edit sequences
  of every command on `doc_fix` documents undone all the way give the original document and redone the final one, with
  every changed tile marked and a renderer matching the flattened document after each step; the counted bytes cover what
  the history really holds and stay within the limit; steps, merging, cancelling, failures, C against Rust and Python.
  `docs/editor.md` gains "History"; editor_lab edits a copy in five named steps, undoes two and redoes one, in all three
  languages.
- Fixed: a change to a clipped layer (clipping or unclipping it, hiding it, removing, moving or adding one) did not mark
  its base's canvas tiles, though the base draws differently while layers are clipped to it (a pass-through group as
  base is drawn isolated); a renderer could keep stale tiles there. The base's extent is now marked too.
- Session scripts. `History::record` starts recording a `Script` of what follows (dropping the steps kept so far: a
  script undoes only its own) and `take_script` gives it: every command in its step (name and merge key), undos, redos
  and new limits, with the canvas and the history's limits. Writes to one raster inside a step are joined into one write
  of the rectangle they painted; layers a command makes carry the ids they were given; ids the document gave to layers
  the script does not make (a cancelled step's) are skipped on playing (`skip_ids`). The text form is a
  `brightkiln_session` document (JSON or the binary form, through the pipelines' field visitors, so every error has its
  line, column and key path): commands as one-key objects (`insert`, `remove`, `move`, `duplicate`, `settings`,
  `offset`, `pixels`, `write_pixels`, `mask`, `write_mask`, `adjustment`, `replace`, `meta`, `depth`), pixels as PNG
  files (every sample kept) inline in base64 or, with `ScriptSaveOptions::files`, in `pixels/NNNN.png` beside the
  script; `Script::from_text`, `from_data`, `load`, `to_text`, `to_data`, `save`, `canvas`, `limits`, `len`,
  `new_document`. `Script::play` (and `play_document`) makes the steps in a history of the script's own limits, then
  gives the document and steps to the target (its redo dropped; its history off: the document only); layers made are
  named by the ids the document gives them; a canvas of another size or depth, an open step, a failing entry (named,
  with its position) or the cancel flag (`PlayOptions`) change nothing. C: `bk_img_doc_record_start`,
  `bk_img_doc_recording`, `bk_img_doc_record_take`, `BkImgScript` with `bk_img_script_from_text`, `_load`, `_to_text`,
  `_save`, `_play`, `_info`, `_new_document`, `_free`, `_live_handles`. Python: `Document.start_recording`, `recording`,
  `take_script`, `with doc.record() as rec:`, `imaging.Script` (`from_text`, `load`, `to_text`, `save`, `play`,
  `canvas`, `len`, `new_document`). Tests: random sessions on random documents (every command, steps, strokes, merges,
  cancels, undos, redos) recorded and played back give the same document and the same steps, through the text on 1 and 3
  threads, the binary form and pixel files; a C session writes the Rust script byte for byte; cut, flipped and hostile
  scripts (pictures over the limits, groups nested too deep, unknown entries, ids 0) fail cleanly with their position; a
  fuzz target (`session_script`). `docs/editor.md` gains "Session scripts"; editor_lab records its history part, saves
  `session.json`, reads it back and plays it onto the document as it was, in all three languages.

### Selections and painting

- Selections, and an in-house coverage rasterizer. `imaging::path` holds `Path` (lines, quadratic and cubic curves,
  rectangles, ellipses, polygons; flattened to 1/64 pixel, ellipses through points exactly on them, no trigonometry) and
  `coverage`: each pixel's area of the path, counted by winding number and capped at 1 (exact for outlines that do not
  cross themselves), or by pixel centre (the nonzero rule); 2²⁰ points, coordinates up to 2²⁴ and 2³¹ rows of edges at
  most, beyond which it fails cleanly. A `Document` now holds a selection (`selection`, `selection_stamp`): a
  canvas-sized grey mask at its depth, or none, changed through `Document::select` / `History::select` and
  `Command::Select` with a `SelectOp` and a `Combine` (replace, add as the larger value, subtract as old times one minus
  new, intersect as the smaller): rectangles, ellipses, polygons and the lasso (antialiased or not), the magic wand
  (`Wand`: tolerance in 8-bit units, contiguous by sides or corners, or global; `Sample::Merged` or a pixel layer),
  colour ranges (`ColorRange`: tolerance and a linear softness), a layer's alpha or mask (`LayerSource`), a mask given,
  all, none, invert, grow and shrink by a disc inside the canvas (exact distances for hard selections), feather (a
  Gaussian of `r / 2`), border; and `Command::SelectionToMask` / `SelectionToAlpha` (refused on locked layers). Each
  change is a step named after it that marks no canvas tiles; depth changes convert the selection; documents compare
  equal with it; `.bkimage` files keep it in an optional `SELN` chunk (only when there is one, so other files are as
  before); session scripts record `select` (its op as text: `{"ellipse": {...}}`, `"invert"`, `{"grow": 4}`, ...),
  `selection_to_mask` and `selection_to_alpha`, played by the tools again. `History::set_threads` sets the tools'
  threads (results never depend on it; playing a script uses the target's). C: `bk_img_doc_selection`,
  `_selection_stamp`, `bk_img_doc_set_selection`, `bk_img_doc_select_rect`, `_ellipse`, `_polygon`, `_lasso`, `_wand`,
  `_color_range` (settings as JSON text), `_from_layer`, `_all`, `_none`, `_invert`, `_grow`, `_shrink`, `_feather`,
  `_border`, `bk_img_doc_selection_to_mask`, `_to_alpha`, `bk_img_doc_set_threads`, with `BK_IMG_SELECT_*`. Python:
  `Document.selection`, `selection_stamp`, `set_selection`, `select_rect`, `select_ellipse`, `select_polygon`,
  `select_lasso`, `select_wand`, `select_color_range`, `select_from_layer`, `select_all`, `deselect`,
  `invert_selection`, `grow_selection`, `shrink_selection`, `feather_selection`, `border_selection`,
  `selection_to_mask`, `selection_to_alpha`, `set_threads`. Tests: the rasterizer against exact areas (rectangles,
  simple polygons cut to each pixel, ellipses, curves) and random shapes against a 128 x 128 supersampled reference
  (within 1/32 a pixel, 1/1000 on average), pixel centres exactly; every op against a whole-canvas reference of its rule
  on random `doc_fix` documents at both depths; `doc_fix::command` makes selection commands too, so the random
  undo/redo, marks and script tests cover them; scripts played on 1 and 3 threads; files; hostile values; C and Python
  against Rust; fuzz targets `path_coverage` and `session_script` (with the new commands). `docs/editor.md` gains
  "Selections"; editor_lab makes a selection in six steps, masks the warming layer with it and plays the session back,
  in all three languages.
- The brush engine. `Command::Stroke` (`History::stroke`) paints a `Stroke` on a pixel layer or a layer's mask, inside
  the selection, refusing locked layers: the brush (`StrokeTool::Paint`: a straight RGBA colour and any blend mode; luma
  on masks), the eraser (destination-out; 0 on masks) and the clone stamp (a pixel layer or the merged image as it was
  before the stroke, at a whole-pixel offset; a mask reads itself). A `Brush` has a size (0 to 4096), hardness, opacity,
  flow, spacing (0.01 to 10 of the diameter, at least 1/4 pixel), a round or image `Tip` (bilinear, from halved copies
  so it is never shrunk more than twice) and pen pressure on size and opacity (`size_pressure`, `opacity_pressure`, off
  by default). Dabs add up in a float coverage, `m = max(m, min(c, m + flow·v·(1 − m)))`, sparse by canvas tile and
  filled on the history's threads; the layer as it was is then composited once per touched tile under the coverage times
  the selection, so only those tiles are composited and marked. Painting outside a raster grows it by whole tiles of its
  own grid (its tiles stay shared; masks grow with their outside value; the eraser does not grow pixels). Live strokes
  (`stroke_begin`, `stroke_add`, `stroke_end`, `stroke_cancel`, `stroke_active`) paint as points come and end as one
  step equal to one call; every other change fails meanwhile. `Document::pick` reads a pixel or an alpha-weighted square
  mean from a pixel layer or the merged image. Hostile values fail cleanly (2²⁰ points, 2²⁴ dabs, 2³⁴ pixels of dabs,
  NaN and infinite values, buffers allocated fallibly). Scripts record `stroke` (the tool's values and points, an image
  tip as a picture), painted again when played; `History::record_hashed` gives each step a 64-bit FNV-1a hash of the
  document's tiles after it, checked by `Script::play` (a differing step is an error naming it; `Script::has_hashes`,
  `without_hashes`). C: `bk_img_doc_stroke`, `_stroke_begin`, `_stroke_add`, `_stroke_end`, `_stroke_cancel`,
  `_stroke_active`, `bk_img_doc_pick` (settings as JSON text, points as float triples),
  `bk_img_doc_record_start_hashed`, `bk_img_script_has_hashes`, `_drop_hashes`. Python: `Document.stroke`, `erase`,
  `clone_stamp`, `with doc.live_stroke(...) as s:` (`imaging.LiveStroke`), `stroke_active`, `pick`,
  `start_recording(hashes=True)` / `record(hashes=True)`, `Script.has_hashes`, `drop_hashes`. Tests: strokes (every
  tool, pixels and masks, image tips, pressure, both depths, with and without a selection) against a whole-canvas
  reference of the documented rule on `doc_fix` documents; live strokes split at random equal one call, with every
  changed tile marked and a renderer kept right meanwhile; `doc_fix::command` makes strokes, so the random undo/redo,
  marks, script and fuzz sessions cover them (the `session_script` target also paints live strokes and records with
  hashes); scripts with strokes played on 1, 2 and 5 threads; the hash check catching a changed stroke; hostile values;
  C and Python against Rust. `docs/editor.md` gains "Painting"; editor_lab paints inside a selection (a pressure stroke,
  a live eraser, a clone, a mask, a picked colour with an image tip) and plays the hashed session back, in all three
  languages.
- Fixed: a session script holding a raster of no pixels (an empty pixel layer, say) could not be written, as PNG needs
  at least one pixel; such a raster is now written `{"empty": [width, height]}` (and read back).
- Bucket fills, gradients and shapes. `Command::Fill` (`Fill`: from a pixel, matched as the magic wand matches, by a
  tolerance in 8-bit units, contiguous by sides or corners or anywhere, in the layer itself (its pixels or mask), the
  merged image or another pixel layer), `Command::Gradient` (`Gradient`: linear or radial, 1 to 256 stops mixed
  premultiplied, `Spread` pad, repeat or reflect) and `Command::Shape` (`Shape`: a rectangle, an ellipse, a polygon or a
  line, filled then stroked, antialiased or not), each a step (`fill`, `gradient`, `rectangle`, `ellipse`, `polygon`,
  `line`), inside the selection on pixel layers and masks, composited once per touched tile with an opacity and a blend
  mode (luma on masks), rasters grown by whole tiles, locked layers refused. `imaging::path` gains stroking:
  `Path::stroked` with a `LineStyle` (width 0 to 4096; `Join::Miter(limit)`, `Round`, `Bevel` on the outer side of
  corners, the inner side through the corner; `Cap::Butt`, `Round`, `Square`; arcs through points on them within 1/64
  pixel; every outline wound the same way, so overlapping parts add up; outlines overlapping themselves by the
  capped-sum rule). The painting tools share a `Painter` (target, growth, compositing) with the brush engine, and the
  wand's region search with the fill (selections unchanged). Scripts record `fill`, `gradient` and `shape` by their
  values, painted again when played. C: `bk_img_doc_fill`, `bk_img_doc_gradient`, `bk_img_doc_shape` (settings as JSON
  text). Python: `Document.fill`, `gradient`, `draw_rect`, `draw_ellipse`, `draw_polygon`, `draw_line`. Tests: each tool
  against a whole-canvas reference of its rule on `doc_fix` documents (both depths, with and without a selection, pixel
  layers and masks); stroke outlines against exact areas (mitered rectangles, rotated lines with every cap) and a
  supersampled distance reference (round joins and caps); `doc_fix::command` makes the three, so the random undo/redo,
  marks, script and fuzz sessions cover them; scripts with hashes on 1 and 3 threads; hostile values (degenerate
  polygons, NaN and huge coordinates, 2²⁰ + 1 points, 257 stops, bad styles); C and Python against Rust; a fuzz target
  (`stroke_outline`). `docs/editor.md` gains "Fills, gradients and shapes"; editor_lab adds a fill, a gradient and four
  shapes to its painting, in all three languages.

### Geometry and text layers

- The document's geometry. `Document::crop` (a rectangle, which may reach outside the canvas), `crop_to_selection`
  (`selection_bounds`: every pixel selected above 0), `canvas_size` (an `Anchor`, a middle rounded down), `image_size`
  and `rotate` (any angle about the centre, the canvas growing to its fitted bounds; multiples of 90° exact) resample
  every layer and mask through `resample::transform` into its fitted bounds (`Resampling`: Lanczos 3 by default, stored
  values, no dither; transparent edges, masks' outside value; the selection bilinear), and `orient` turns and mirrors
  the whole document by any EXIF `Orientation`, exactly (whole pixels). Every layer, mask and the selection change with
  the canvas; adjustments and the metadata stay. Crops and canvas sizes keep what falls outside the new canvas unless
  asked to `delete` it. Each is a step (`crop`, `canvas size`, `image size`, `rotate canvas 90` / `180` / `270`, `flip
  canvas horizontal` / `vertical`, `transpose canvas`, `transverse canvas`, `rotate canvas`); orientations, quarter
  turns and crops or canvas sizes that drop nothing keep no pixels (undone by moving or turning back), the others the
  old layers (tiles shared); a new canvas size marks every tile. Scripts record `crop`, `canvas_size`, `image_size`,
  `orient` and `rotate` by their values. C: `bk_img_doc_selection_bounds`, `bk_img_doc_crop`, `_crop_to_selection`,
  `bk_img_doc_canvas_size`, `bk_img_doc_image_size`, `bk_img_doc_orient` (EXIF 1 to 8), `bk_img_doc_rotate` (settings as
  JSON text). Python: `Document.selection_bounds`, `crop`, `crop_to_selection`, `canvas_size`, `image_size`, `orient`,
  `rotate`, `flip_horizontal`, `flip_vertical`. Tests: each operation against a whole-canvas reference of its rule
  (rasters placed by maps built from turns, mirrors and moves, and resampled through `transform`) on `doc_fix` documents
  of both depths with and without a selection, orientations also against the turned flattening and their inverses;
  `doc_fix::command` makes them, so the random undo/redo (every changed tile marked), script and fuzz sessions cover
  them; hashed scripts on 1 and 3 threads; hostile values (empty and huge sizes, NaN and infinite angles, offsets past
  `i32`); C and Python against Rust. `docs/editor.md` gains "Geometry"; editor_lab crops, grows, turns, mirrors, rotates
  and resamples a document and plays the hashed session back, in all three languages.
- Fixed: `History::edit_pixels` and `edit_mask` kept a step when their closure changed no pixel (an empty raster written
  outside, say), which a script of the session, recording only what changed, then lacked; such an edit now makes no
  step, as every other change of nothing.
- Layer transforms and perspective. `resample::Projective` (nine numbers, `x' = (a·x + b·y + c) / w`, mapped where `w >
  0`; `From<Affine>`, `quad` (a rectangle onto four corners, affine exactly for a parallelogram; folds refused), `then`,
  `inverse`, `apply`, `to_affine`, `bounds`) and `resample::project`: `transform` exactly for affine maps, else each
  output centre mapped back, the edge colour behind the horizon, and `transform`'s 2D sampler with the footprint from
  the forward map's Jacobian there (stretched at most 128 times; a window missing the image, in the source or mapped
  around the pixel, gives the edge colour); a repeating edge with a frame reaching behind the horizon, and an image
  corner behind it, refused. The `project` batch step (`matrix` or `quad`) reaches it from C and Python; a pipeline or
  batch holding it is written as version 2 (others stay version 1, so older readers read them), and versions past 2 are
  refused as made by a newer brightkiln. Documents: `Document::translate` (`"move"`, whole pixels), `transform` (`"free
  transform"`, every raster into its fitted bounds through `project`; a whole-pixel move is a move), `orient_layer`
  (`"flip layer horizontal"`, `"rotate layer 90"`, ...: exact, about `content_bounds`, the box of what shows, the turned
  box's corner rounded down) with `Parts` (`Both` by default, `Content`, `Mask`): groups move every layer and their own
  mask, adjustments only their mask; locked layers (or groups holding one) and missing parts refused. The selection's
  contents: `move_selected` and `transform_selected` lift `α·s`, leave `α·(1 − s)` (a mask's vacated part its outside
  value), map the lifted part and composite it over the rest, grown by whole tiles when it reaches outside, the
  selection mapped with it (a hard selection moved by whole pixels moves bytes); `SelectOp::Translate` and
  `SelectOp::Transform` move and map the selection itself. Moves and turns keep their values in the history, free
  transforms the old layer, the contents the tiles they changed and the old selection; scripts record `translate`,
  `transform`, `orient_layer`, `move_selected`, `transform_selected` and the two selection ops by their values. C:
  `bk_img_projective_from_affine`, `_quad`, `_then`, `_inverse`, `_apply`, `bk_img_doc_content_bounds`,
  `bk_img_doc_translate`, `_transform`, `_orient_layer`, `_move_selected`, `_transform_selected`,
  `bk_img_doc_select_translate`, `_select_transform` (settings as JSON text). Python: `imaging.Projective`,
  `Raster.project`, `Document.content_bounds`, `translate_layer`, `transform_layer`, `orient_layer`,
  `flip_layer_horizontal`, `flip_layer_vertical`, `move_selected`, `transform_selected`, `move_selection`,
  `transform_selection`. Tests: every operation against a whole-canvas reference of its rule on `doc_fix` documents
  (both depths, every kind of layer, masks, soft, hard and no selection); `project` against a per-pixel numpy reference
  of its definition (project.json, nearest exact) and equal to `transform` for affine maps, on any thread count;
  `doc_fix::command` makes the new commands (the older random sessions run new sequences, still passing;
  `imaging_doc_select`'s reference learned the two new ops, and a script test no longer takes a cut of only the closing
  newline for a damaged script); random sessions undone and redone with every changed tile marked and played as hashed
  scripts on 1 and 3 threads; hostile maps, offsets and sizes; C and Python against Rust; fuzz `projective_transform`,
  and `session_script` with the new commands. The batch text tests count one more step (45 names). `docs/editor.md`'s
  "Geometry" gains "Layer transforms"; editor_lab moves, turns, flips, tilts and puts layers in perspective, moves and
  squeezes the selection's contents and the selection, and plays the hashed session back, in all three languages.
- Text layers in Rust. `Content::Text` holds a `TextLayer` (`Layer::text`): `text` (lines break at `\n` only, no other
  control character), `font` (`TextFont::builtin()`, brightkiln's own bk_sans, or `TextFont::from_bytes` of a TrueType /
  OpenType face, up to 64 MiB, its bytes shared), `size` (0.5 to 4096 pixels per em), `color`, `line_spacing` (0 to 16),
  `align` (`TextAlign::Left`, `Centre`, `Right` about the origin, the top of the first line), `placement` (an `Affine`,
  text space to canvas) and `antialias`; `layout()` gives lines, widths, baselines and carets. The document draws a text
  layer whenever its settings or depth change: unhinted outlines from swash in font units, advances only (no kerning or
  shaping: 0.35), placed in f64 by the documented rule, each glyph a `Path` filled by the in-house rasterizer tile by
  tile (the glyphs whose bounds reach each tile, `path::rows_of`), the colour's alpha times the coverage, rounded; a
  layer then draws, clips, masks and blends as a pixel layer of those pixels (`drawn()`). Damaged fonts are contained (a
  glyph swash cannot give draws nothing). Moves, flips, turns, affine free transforms and every canvas geometry
  operation compose into the placement and draw it again; a perspective, painting, fills, gradients, shapes, writing
  pixels, the selection to alpha and lifting the selection's contents refuse a text layer; masks, selections from its
  alpha, the clone stamp, picking and fills read its pixels. `Document::set_text` / `History::set_text`
  (`Command::SetText`, `"edit text"`, also from `History::edit`), `rasterize` (`Command::Rasterize`, `"rasterize"`: a
  pixel layer of the same pixels); adding one is `"add text"`. The history keeps the old settings and drawing, counts
  each font's bytes once, and a step that mapped text puts its placement back exactly on undo (`Rec::Texts`). `.bkimage`
  is written as version 2 only when a text layer is there (text records in the manifest, each font once as a `BLOB`,
  pixels drawn again on reading); without one it is version 1, byte for byte as before. OpenRaster and PSD get the drawn
  pixels with a warning; layer export the pixels. Scripts: a `text` layer kind (font `"bk_sans"`, `{"ttf": base64}` or
  `{"file": path}`, written to `fonts/NNNN.ttf` with `files`), `set_text` and `rasterize`. C reports `BK_IMG_LAYER_TEXT`
  in a layer's info. Tests: the drawing against a slow reference of the rule (outlines read with swash, flattened as
  `Path` does, each contour clipped to each pixel, both fonts, both depths, every alignment, moves, turns, mirrors,
  scales and skews, with and without antialiasing); text layers drawn as pixel layers of their drawing on `doc_fix`
  documents (which now make text layers and text commands: older random sessions run new sequences, still passing; the
  geometry and transform references learned text placements, a few hand-picked checks were made independent of the
  random documents, and two flattening checks of a turned or cropped canvas allow text's redrawing two codes); random
  sessions undone and redone with every tile marked, hashed scripts on 1 and 3 threads; files and versions; hostile
  settings and fonts; fuzz `text_layer`, and `session_script` and `bkimage_roundtrip` with text. `docs/editor.md` gains
  "Text layers".
- Fixed: a session script read from text gave the layers a replace kept new ids (the text holds them only in the
  command's `ids`), while the same script played from memory kept them, so a script played while recording could read
  back to a document of other ids; reading a replace now gives its layers their recorded ids.
- Text layers from C and Python, and the demo. C: `bk_img_doc_add_text` (text and settings as JSON text, `{"text",
  "size", "color", "line_spacing", "align", "placement" (six numbers), "antialias"}`; a font as `BkImgTextFont`, a
  file's bytes and face, null for bk_sans; a font the document already uses is shared), `bk_img_doc_set_text` (the keys
  given change), `bk_img_doc_set_text_font`, `bk_img_doc_text`, `bk_img_doc_text_font`, `bk_img_doc_text_layout` (lines,
  baselines and carets as JSON) and `bk_img_doc_rasterize`; `bk_img_doc_layer_pixels` gives a text layer's drawn pixels.
  Python: `Document.add_text`, `set_text`, `set_text_font` (a font file's bytes or path), `text`, `text_settings`,
  `text_font`, `text_layout`, `rasterize`, and `Layer.kind` `"text"`. Tests: C and Rust sessions give the same
  `.bkimage` bytes and steps at both depths, the text, font and layout read back, one font given twice kept once, bad
  values and handles fail cleanly; the Python calls with the history, files, scripts and bad values. `docs/editor.md`'s
  "Text layers" gains Python and C examples, `docs/c-api.md` and `docs/reference.md` list the calls; editor_lab adds a
  title and a skewed note, edits, moves, flips, turns the canvas with them and rasterizes one, saves a version 2
  `.bkimage` and plays the hashed session back, in all three languages.

### Filters and previews

- Filters on layers inside the selection, and previews on a thread, in Rust. `Command::Filter` (`History::filter`)
  applies a `Filter` (a layer, its pixels or `mask`, and a 0.33 `Pipeline`; `Filter::step` for one step) as one step
  named after it (`"gaussian blur"`, `"filter"` for several): the steps run on the layer's whole image (its rectangle
  united with the canvas, transparent or the mask's outside value where it has no pixels, so neighbours are the old
  pixels inside the selection or not; masks as linear grey), and the result is mixed with the old pixels by the
  selection inside the canvas (`composite` with `Source` under the selection's codes; the top code takes the filtered
  bytes, 0 keeps the old), the target growing by whole tiles where it changes. Every step keeping the size and reading
  no pictures is taken (blurs, sharpen, unsharp mask, convolve, median, morphology, noise, edges, every adjustment, auto
  levels, auto contrast and equalize over the whole image, alpha steps); geometry, convert, quantize, metadata, overlay,
  alpha from grey and custom steps are refused, as are groups' and adjustment layers' pixels, text layers until
  rasterized, and locked layers. The work goes in bands of canvas tile rows, each a crop of the layer's image on its own
  tile grid with the steps' reach around it, so a small selection costs little and the pixels are the whole image's (add
  noise takes a crop's place, `filter::add_noise_at`; 0.33's results unchanged). `FilterPreview` (`History::preview`,
  which cancels the history's previous one, or `FilterPreview::start`) computes the canvas tiles meeting a region on a
  thread of its own, with `progress` (tiles done of tiles to do), `state` (`PreviewState`), `cancel`, `wait`,
  `wait_for`, `error`, `is_current` and `document` (a copy with the previewed target in, only its tiles marked);
  `History::apply_preview` makes it the step, computing only the tiles it lacks; both refuse a preview whose target,
  selection or canvas changed since it started. Scripts: `{"filter": {"id", "mask", "steps"}}` with 0.33's step text.
  Tests: every kind of step on pixels and masks at both depths against a slow reference of the rule (the pipeline run on
  the whole image by 0.33's code, then mixed by the selection per pixel) with hard, soft, empty and no selections and
  selections past the layer's edges; bands against the whole image for every local step (lib); refusals and growth;
  `doc_fix` sessions with filters (now also made by `doc_fix::command`) undone and redone with every changed tile
  marked; hashed scripts on 1, 2 and 7 threads; previews matching the step on 1, 2 and 9 threads, cancelled at random
  points, progress, stale documents, newer previews cancelling older; hostile values; fuzz `filter_preview`, and
  `session_script` with filters applied and previewed.
- Filters and previews from C and Python, the guide and the demo. C: `bk_img_doc_filter` (a layer, `mask`, a
  `BkImgPipeline`), `bk_img_doc_preview` (an optional region; a `BkImgPreview` handle, a newer preview of the document
  cancelling the older), `bk_img_preview_progress`, `bk_img_preview_state` (`BK_IMG_PREVIEW_RUNNING`, `_DONE`,
  `_FAILED`, `_CANCELLED`), `bk_img_preview_cancel`, `bk_img_preview_wait` (a timeout in milliseconds; other calls on
  the preview work while it waits), `bk_img_preview_is_current`, `bk_img_preview_render`, `bk_img_doc_apply_preview`,
  `bk_img_preview_free` (cancels and joins) and `bk_img_preview_live_handles`. Python: `Document.filter(layer, steps,
  mask=False)` (a `Pipeline`, a list of step dicts or one), `Document.preview(layer, steps, mask=False, region=None)`
  giving an `imaging.FilterPreview` (`progress`, `state`, `done`, `cancel`, `wait(timeout)`, `is_current`, `render`,
  `close` and `with`), and `Document.apply_preview`. Tests: C and Rust filters give the same `.bkimage` bytes and steps,
  undone to the start; C previews show and apply Rust's pixels, count progress, cancel, refuse a changed document and
  free their threads; bad values and handles fail cleanly; Python's filters against `Pipeline.apply` on the layer (with
  nothing and with a rectangle selected), masks, scripts, previews and bad values. `docs/editor.md` gains "Filters" and
  "Previews" (Rust, Python and C examples), `docs/c-api.md` and `docs/reference.md` list the calls; editor_lab blurs,
  smooths and sharpens inside a soft selection, replaces a preview by a newer one, saves the preview's view and applies
  it, and plays the hashed session back, in all three languages. A filter no longer grows a layer whose raster already
  covers the tiles it changes (found by the Python tests: a canvas-sized layer was grown to its tile grid).

### The canvas view

- Render caches and the tile pyramid, in Rust. `imaging::doc::RenderCache` (a shared handle, `Send + Sync`, 512 MiB by
  default; `new(budget)`, `budget`, `set_budget`, `clear`, `stats` giving `CacheStats`, `same`) keeps canvas tiles, the
  tiles of a pyramid's levels and the composed tiles of isolated groups under one byte budget, least recently used
  dropped first. `Renderer::with_cache` draws through one (`Renderer::new` is unchanged; `cache`), composing an isolated
  group of two or more layers once per canvas tile and taking it from the cache until something it was made from changes
  (its layers' settings and places, and the identities of the pixel, mask and drawn-text tiles meeting the canvas tile,
  held weakly), so a change inside one group, above it or of the group's own settings composes no other group again, and
  undo or a preview's copy finds the earlier tiles. `Renderer::render_level` draws any rectangle of a level of the tile
  pyramid (`level_count`, `level_size`: `ceil(w / 2^L)`): each level the one below halved, the 2 x 2 block's mean alpha
  and alpha-weighted mean colour rounded halves up (1 or 2 pixels at the edges), exactly 0.33's box resize by 2 on
  stored values where the block is whole; a level tile is kept with the newest stamp of the canvas tiles under it, so
  after a change only the tiles over changed canvas tiles are made again; levels are built tile by tile within the
  budget (a 2²⁸-pixel canvas through 16 MiB), on the options' threads, cancelled cleanly. `History` has a cache
  (`render_cache`, `set_render_cache`) its tools read the merged image through (the magic wand, colour range, merged
  fills, the clone stamp's merged source, picking), with the same results. The whole-canvas renders stay byte for byte.
  Tests: cached renders and levels against fresh flattenings and a slow reference of the halving rule after random
  sessions of every command with undo and redo, the canvas and level tiles drawn counted against the stamps not seen
  before; levels against `resize` with `Sampler::Box`; group tiles reused across changes elsewhere and undo; 1, 2 and 9
  threads; cancelling at random points; budgets of 0 to a few MiB held; long and huge canvases; bad levels and
  rectangles; the tools with and without a cache. Fuzz: `render_cache`.
- The canvas view, in Rust. `imaging::doc::View` shows a document zoomed and panned on a screen of physical pixels at a
  device scale (0.25 to 16): the zoom logical (1/128 to 128; `set_zoom` about an anchor, `zoom_step` along `zoom_steps`,
  `actual_size`, `actual_pixels`, `fit`, `fit_rect`, `fit_selection`), the origin in whole physical pixels (`pan_by`,
  `set_origin`; the view's centre kept over the canvas), the mapping both ways in logical and physical pixels
  (`to_canvas`, `to_screen`, `to_canvas_px`, `to_screen_px`, `pixel_at`). It draws the canvas in chunks of 256 physical
  pixels of the zoomed canvas, which panning only moves and a document change draws again only over the changed canvas
  tiles: at 100% and above the canvas pixel under each pixel's centre, below that an area average of the tile pyramid's
  level covering each pixel 1 to 2 times (weights in 4096ths), alpha-weighted, over a checkerboard at the document's
  depth, rounded once to 8 bits; around it the background and an edge line; the pixel grid from 800% and a user `Grid`
  (majors and minors); then the selection's outline (marching ants, or a static colour: `Outline`, `set_ants_phase`), a
  layer's bounds and `Guide`s (`ViewSettings`). `update` draws on a thread of its own (the view's thread count, through
  a `RenderCache` it can share with a history), a newer update cancelling the older, polled with `state` (`ViewState`),
  `progress`, `wait`, `wait_for`, `cancel` and `error`; until chunks are in, older ones (or the zoom before's, scaled)
  show. `render` gives the exact view as an RGBA8 raster, `pixels` and `draw` what is in now (a `Surface`), `show` a UI
  image (a viewport's), and `draw_gpu` (feature `gpu`) draws onto a `Canvas` from one texture per chunk uploaded once,
  byte for byte the same. Tests: the view's pixels at 14 zooms, pans, scales 1, 1.5 and 2 and fits against a slow
  per-pixel reference of the documented rule (the document flattened, levels by the reference halving), at both depths
  with selections, grids, bounds and guides; chunks drawn again only where documents changed after random sessions;
  panning drawing only new chunks; coordinate round trips at every zoom step and scale; 1, 2 and 9 threads; cancelled
  and replaced updates; a document changed meanwhile; bad values, empty views, extreme zooms and scales; the GPU against
  the software pixels. Fuzz: `canvas_view`.
- The canvas view and render caches from C and Python. C: a `BkImgView` (`bk_img_view_new`, `_free`, `_live_handles`,
  `_live_threads`) with its size and scale, threads, zoom (`_set_zoom` about an anchor, `_zoom_step`, `_zoom_steps`,
  `_actual_size`, `_actual_pixels`, `_fit`, `_fit_rect`, `_fit_selection`), pan and origin, the mapping both ways
  (`_to_canvas`, `_to_screen`, `_to_canvas_px`, `_to_screen_px`, `_pixel_at`), settings and guides as JSON text
  (`_settings`, `_set_settings`; keys left out take their defaults, `null` turns off the edge, the pixel grid, the user
  grid and the bounds), `_ants_phase`, `_update`, `_state` (`BK_IMG_VIEW_CURRENT`, `_WORKING`, `_FAILED`), `_progress`,
  `_wait` (with a timeout; the view is not held meanwhile, so a cancel or a newer update from another thread works and
  ends the wait), `_cancel`, `_error`, `_render` (exact, or cancelled when another call cancelled or replaced its
  drawing), `_pixels`, `_draw` (a `BkSurface`), `_show` (a UI image) and `_draw_gpu` (feature `gpu`); the view copies
  the documents it is given, so their handles may change or be freed while it draws. Render caches as handles of their
  own (`bk_img_cache_new`, `_free`, `_stats` with `BkImgCacheStats`, `_budget`, `_set_budget`, `_clear`, `_same`), a
  document's (`bk_img_doc_cache`, `bk_img_doc_set_cache`) and a view's (`bk_img_view_cache`, `_set_cache`) shared by
  handle, renderers drawing through one (`bk_img_renderer_new_cached`) and the tile pyramid's levels
  (`bk_img_doc_level_count`, `_level_size`, `bk_img_renderer_render_level`). Python: `imaging.View` (the same, with
  `settings` as a dict over `imaging.VIEW_DEFAULTS` and `configure`, states as names, `error` as the exception, and
  `close`, `with` and collection stopping the drawing and joining its thread), `imaging.RenderCache` with
  `imaging.CacheStats`, `Document.render_cache`, `Document.level_count`, `Document.level_size`, `Renderer(cache)` and
  `Renderer.render_level`. Tests: C views against Rust's pixels byte for byte at 12 zooms, pans, scales 1, 1.5 and 2 and
  four kinds of settings on six random documents of every kind of layer, at both depths, with and without a selection;
  the mapping, zoom steps and fits; settings text round tripped and refused at its column; waits with timeouts, cancels
  and newer updates from other threads, renders cut off, the document handle changed or freed while a view draws, a view
  freed during a wait, no handles or threads left; caches shared by documents, views and renderers, their counts against
  Rust's, levels against `Renderer::render_level`; surfaces, UI images and GPU canvases; hostile values (NaN and
  infinite zooms, pans and anchors, empty, huge and badly scaled views, null and freed handles). Python: the same calls,
  the settings dict, threads and closing, a UI viewport showing the view, and Python views against Rust's pixels
  (`test_imaging_rust.py`). Fuzz: `view_ffi_calls` (C calls against a Rust view); `scripts/test_all.sh` runs the C
  view's GPU test with the Rust one's.
- Fixed: `View::pixel_at` overflowed (a panic in debug builds) for a screen pixel far from the origin, and
  `View::set_origin` kept an origin so far out that drawing overflowed: the subtraction now saturates and the origin is
  clamped to 10^15 physical pixels, as panning and zooming already clamp it.
- The canvas view's guide and demo. `docs/editor.md` gains "The canvas view" (zoom, fits, pan and the mapping; drawing
  in the background, chunks redrawn only over changes, polling and headless renders; settings, grids, outlines, bounds
  and guides; sharing a history's render cache; the tile pyramid's levels; in Rust, Python and C, each run by the test
  suite) and the UI guide "A document in a viewport" (a view as big as a viewport, shown in it, a click turned into the
  canvas pixel under it). The editor_lab demo, in all three languages and byte for byte, shows the document in a canvas
  view sharing its render cache (`view/`): headless renders at 1/3, 1/2, 100%, 200% and 800% about one point, at a
  device scale of 2, with the selection's ants at two phases, with a user grid, a layer's bounds, two guides and a
  static outline, and after a layer is hidden (one chunk of twelve redrawn), the canvas pixel under the view's centre,
  and level 2 of the tile pyramid.

### The UI toolkit

- Commands, menus, context menus and shortcuts in the UI toolkit. Commands (`Ui::add_command`, named or not) are what
  menu items and shortcuts run, holding the state their items show: enabled, checkable (`CommandCheck::Check`) or one of
  a radio group, checked; running one flips a checkable command and queues `UiEventKind::Command`. Menu bars
  (`add_menu_bar`), menus and submenus (`add_menu`, `&` mnemonics), items (`add_menu_item`, with a check mark or dot, an
  icon and the command's shortcut shown) and separators; a menu added to any other container is a context menu, opened
  on its widget (`set_context_menu`) by a right click, the Menu key or Shift+F10, or from code (`open_menu`). Open menus
  are popups over everything, kept inside the viewport (flipped, moved, scrolled when too tall; only the rows that show
  are drawn), taking the pointer (a press outside closes them and goes no further) and the keyboard: F10, a tap of Alt
  or Alt+letter reach the bar (Ctrl+F2 on a Mac, no Alt there), arrows, Home, End, Enter, Space, mnemonic letters and
  Escape (one level at a time, the focus given back); `MenuOpened` and `MenuClosed` events. Shortcuts (`bind_shortcut`)
  are `Chord`s with a platform-free `primary` modifier (Cmd on a Mac, Ctrl elsewhere: `Ui::set_platform`) in a `Scope`
  (global, or a widget holding the focus; inner ones win), refused when they collide in their scope on either platform;
  a focused text input keeps the keys typing and editing need; menus show them ("Ctrl+S", "Shift+Cmd+S"); the shortcuts
  text (`shortcuts_text`, `set_shortcuts_text`, `brightkiln shortcuts 1`, scopes named by `set_scope_name`) saves and
  reads them for user settings. Three new theme styles (`menu_bar`, `menu`, `menu_item`; in theme text, and in the C
  `BkUiTheme`, which grows: C callers rebuild); `UiError::Shortcut`. C: `bk_ui_command_*`, `bk_ui_shortcut_*`,
  `bk_ui_shortcuts_text`, `bk_ui_set_shortcuts_text`, `bk_ui_set_scope_name`, `bk_ui_set_platform`,
  `bk_ui_add_menu_bar`, `bk_ui_add_menu`, `bk_ui_add_menu_item`, `bk_ui_add_menu_separator`, the context and open menu
  calls and their rectangles, `BK_UI_EVENT_COMMAND`, `_MENU_OPENED`, `_MENU_CLOSED`, four widget kinds. Python: the same
  on `ui.Ui`, `UiEvent.command`, `ui.PLATFORMS`, `ui.CHECK_KINDS`, `ui.ShortcutParseError`. The tutorial's UI chapter
  and the C API guide gain "Menus, context menus and shortcuts"; the editor_lab demo (three languages, byte for byte)
  drives a menu bar, submenus, a context menu and shortcuts headless (`ui/`), and `ui_demo.py` gives its game a context
  menu and a shortcut. Tests: goldens at scales 1, 1.5 and 2 in the default and a custom theme, pointer and keyboard
  sequences, C and Python against Rust (events and pixels), hostile values; fuzz `shortcut_text` and `ui_events`.
  `tests/ui_theme_text.rs` changed with the theme (three more styles); a stray `arrows.png` in the repository's root is
  deleted.
- Modal dialogs in the UI toolkit. A dialog (`Ui::add_dialog`, `WidgetKind::Dialog`) is a title bar, a body for the
  app's widgets (`dialog_body`, a scroll box) and a row of buttons (`add_dialog_button`, each answering a `u32` result),
  kept out of the root's children and laid out, drawn and hit only while open (`open_dialog`): centred, at most the
  viewport less 16 logical pixels each side (taller content scrolls), on a stack of open dialogs with the theme's new
  `dim` drawn under the top one. The top dialog holds the keyboard and the pointer: presses, the wheel and motion
  outside it are taken and reach nothing, Tab and the arrows stay inside, only shortcuts scoped inside it run (the
  `modal_top` hook made real), menu bars outside cannot be reached while its own context menus work, and the focus moves
  to its first focusable widget (or its default button) and comes back when it closes, also through stacked dialogs and
  removals. Enter presses the default (`set_dialog_default`; a focused text input is submitted first, a focused button,
  text area or view keeps Enter, a disabled default takes it and does nothing), Escape and the back action answer the
  cancel result (`set_dialog_cancel`), and each answer closes the dialog with `UiEventKind::DialogClosed { result }`, or
  queues `DialogResponse` while it holds (`set_dialog_hold`) until `close_dialog`; removing an open dialog closes it
  with no event. Built in: `message_dialog` and `question_dialog` (`Buttons`, `Answer` codes), removed once closed.
  Theme: `dialog` and `dialog_title` styles and the `dim` colour (in theme text, and in the C `BkUiTheme`, which grows:
  C callers rebuild). C: `bk_ui_add_dialog`, `bk_ui_dialog_body`, `bk_ui_dialog_button_row`, `bk_ui_add_dialog_button`,
  `bk_ui_dialog_button_result`, `bk_ui_set_dialog_default` / `_default`, `bk_ui_set_dialog_cancel` / `_cancel`,
  `bk_ui_set_dialog_hold` / `_hold`, `bk_ui_open_dialog`, `bk_ui_close_dialog`, `bk_ui_dialogs`, `bk_ui_is_dialog_open`,
  `bk_ui_message_dialog`, `bk_ui_question_dialog`, `BK_UI_BUTTONS_*`, `BK_UI_ANSWER_*`, `BK_UI_KIND_DIALOG`,
  `BK_UI_EVENT_DIALOG_CLOSED`, `_DIALOG_RESPONSE`. Python: the same on `ui.Ui`, `UiEvent.result`, `ui.BUTTONS`,
  `ui.ANSWER_*`. The tutorial's UI chapter gains "Dialogs", the C API guide "Modal dialogs" and the ui module's docs
  "Modal dialogs"; the editor_lab demo (three languages, byte for byte) fills a layer's properties in a holding dialog
  with a question stacked over it and a message (`ui/dialog.png`, `ui/message.png`), and `ui_demo.py`'s Reset button
  asks first. Tests: goldens at scales 1, 1.5 and 2 in the default and a custom theme, keyboard and pointer sequences
  (focus, Enter, Escape, stacked, holding, shortcuts and context menus inside, the gamepad's actions), C and Python
  against Rust (events and pixels), hostile values; fuzz `ui_events` with dialogs. `tests/ui_theme_text.rs` changed with
  the theme (two more styles and `dim`), and `test_demos.py`'s gamepad test answers the new Reset question.
- The colour picker and the images the UI owns. A colour picker (`Ui::add_color_picker`, `WidgetKind::ColorPicker`)
  holds a colour as exact codes at 8 or 16 bits (a document's depths): an HSV square with hue and alpha strips (drag, or
  arrow-key steps), the old colour (a click goes back) and the new, up to 16 preset swatches
  (`set_color_picker_swatches`) and the recent colours (`recent_colors`, 16-bit codes shared by every picker of a `Ui`,
  newest first, saved and read as text), and R, G, B, A (codes), H, S, V (degrees and percent, 2 decimals at 8 bits and
  4 at 16) and hex fields (`parse_color_text`: 8- or 16-bit digits at either depth) taking their text on Enter or when
  the focus leaves. Every 8-bit colour and 16-bit colours (every value per channel and a seeded million) round trip
  exactly through the model, hex and the HSV fields; a grey keeps its hue and black its saturation.
  `color_picker_value`, `set_color_picker_value`, `color_picker_f32` / `set_color_picker_f32` (for a document's tools),
  `color_picker_hsv`, `set_color_picker_depth`, `color_picker_part` (`PickerPart`); each user change queues `Changed` on
  the picker. `Ui::color_dialog` puts one in a dialog with OK and Cancel (OK adds the colour to the recent ones;
  `dialog_color_picker` reads it after it closes). The UI's own images: ids from `0x8000_0000` (the lowest free first),
  drawn by both renderers, freed with their widget, read with `image_pixels`, `image_owner` and `owned_image_count`,
  refused by `update_image` and `set_gpu_image`. Theme: the `color_picker` style (in theme text and the C `BkUiTheme`,
  which grows: C callers rebuild). C: `bk_ui_add_color_picker`, `bk_ui_color_picker_value` / `_set_`, `_float` /
  `_set_..._float`, `bk_ui_color_picker_hsv`, `bk_ui_set_color_picker_depth`, `bk_ui_set_color_picker_swatches`,
  `bk_ui_color_picker_part` (`BK_UI_PICKER_*`), `bk_ui_parse_color`, `bk_ui_recent_colors`, `bk_ui_add_recent_color`,
  `bk_ui_set_recent_colors`, `bk_ui_recent_colors_text` / `_set_`, `bk_ui_color_dialog`, `bk_ui_dialog_color_picker`,
  `bk_ui_image_size`, `bk_ui_image_read`, `bk_ui_image_owner`, `bk_ui_owned_image_count`, `BK_UI_KIND_COLOR_PICKER`.
  Python: the same on `ui.Ui`, `ui.parse_color`, `ui.PICKER_PARTS`. The tutorial's UI chapter gains "Colour pickers",
  the C API guide "Colour pickers and the UI's own images" and the ui module's docs "Colour pickers"; the editor_lab
  demo (three languages, byte for byte) answers a 16-bit colour dialog from its fields and uses an 8-bit picker by the
  pointer (`ui/picker.png`), and `ui_demo.py`'s ship takes its colour from a colour dialog. Tests: goldens at scales 1,
  1.5 and 2 in the default and a custom theme, pointer, keys and fields, depth changes, owned images, C and Python
  against Rust (events, colours and pixels), hostile values; fuzz `color_text` (new) and `ui_events` with pickers.
  `tests/ui_theme_text.rs` changed with the theme (one more style).
- The thumbnail grid, as the base of the image browser. A thumbnail grid (`Ui::add_thumbnail_grid`,
  `WidgetKind::Thumbnails`) is a view: items from a `RowSource` (top level only; the first cell the label, the icon
  shown until the thumbnail comes) as square thumbnails with labels in rows that wrap to the width and scroll, of which
  only the rows that show are asked for, laid out and drawn (a million items cost what a screenful does). It shares the
  views' selection (multiple at first), cursor, anchor and events: a click selects one, Ctrl+click toggles, Shift+click
  selects a range; Left and Right move by an item, Up and Down by a row, Page Up and Page Down by the rows that show,
  Home and End to the ends; Space, Ctrl+A, Enter and double clicks as in lists; the gamepad's directions move by item
  and row. Labels too wide are cut and end in "...". Thumbnails come by event: an item that comes into view without one
  queues `UiEventKind::ThumbnailWanted { key }` (after the layout, once while it shows), and `set_thumbnail` keeps a
  copy fitting the box (`set_thumbnail_size`, 96 logical pixels) at the physical size, shrunk by a premultiplied area
  average with integer weights and never enlarged, as an image the UI owns; until then the box shows the item's icon or
  the theme's `placeholder`. The copies stay under a byte budget (`set_thumbnail_budget`, 64 MiB), the least recently
  shown dropped first, never one that shows; a new scale or box size drops them and asks again; `forget_thumbnail` drops
  changed ones; `thumbnail_image`, `thumbnail_rect`, `thumbnail_count`, `thumbnail_bytes`, `grid_columns`. A right press
  on a view's row or item (lists, trees, tables and grids) now moves the cursor there first, selecting just it unless it
  is selected already, before the context menu opens; the Menu key and Shift+F10 open a view's context menu at its
  cursor's row. Theme: the `thumbnail` style, `placeholder` and `thumbnail_gap` (in theme text and at the end of the C
  `BkUiTheme`, which grows: C callers rebuild). C: `bk_ui_add_thumbnail_grid`, `bk_ui_set_thumbnail`,
  `bk_ui_forget_thumbnail(s)`, `bk_ui_set_thumbnail_size` / `bk_ui_thumbnail_size`, `bk_ui_set_thumbnail_budget` /
  `bk_ui_thumbnail_budget`, `bk_ui_thumbnail_usage`, `bk_ui_thumbnail_image`, `bk_ui_thumbnail_rect`,
  `bk_ui_grid_columns`, `BK_UI_KIND_THUMBNAILS`, `BK_UI_EVENT_THUMBNAIL_WANTED`. Python: the same on `ui.Ui`
  (`thumbnail_usage` gives count and bytes), the ``"thumbnails"`` kind and the ``"thumbnail_wanted"`` event. The
  tutorial's UI chapter gains "Thumbnail grids", the C API guide "Thumbnail grids" and the ui module's docs a part on
  them; the editor_lab demo (three languages, byte for byte) fills a grid of 40 layer pictures given late, moves through
  it by keys, opens a context menu on an item and sets the budget (`ui/thumbs.png`, `ui/thumbs_end.png`), and
  `ui_demo.py` picks the game's sky from a Backdrop grid whose thumbnails come one per frame. Tests: goldens at scales
  1, 1.5 and 2 in the default and a custom theme, layout at every scale, 5 000 and a million items drawing only what
  shows, keys and the pointer, late and forgotten thumbnails, the budget, the area average against a floating-point one,
  context menus, C and Python against Rust (events, usage and pixels), hostile values, live handle counts; fuzz
  `ui_events` now covers all of these (a grid with thumbnails, the budget, the box size and item counts).
  `tests/ui_theme_text.rs` changed with the theme (one more style, `placeholder` and `thumbnail_gap`).
- What every list, tree, table and thumbnail grid does besides clicks and keys (`ui`; C and Python too). Type-ahead
  find: text typed while a view has focus (`Ui::type_text`) moves the cursor to the first row from it whose first cell
  begins with it, case ignored by `char::to_lowercase` (`starts_with_folded`); the same letter again steps on through
  the rows starting with it, a second's pause of `Ui::step` starts again, Space inside a search is text, and plain
  printable keys are not taken as shortcuts while a view has focus. `RowSource::find_prefix` (Rust) answers it for large
  sources (by default it fills rows in turn). Rubber bands: in views that select several, a drag from empty space (a
  grid's gaps, below a list's rows), or from a row past its text (the press still selects the row; a drag then bands),
  selects what the band meets, Shift adding to and Ctrl toggling the selection before the press; Escape puts it back,
  the view scrolls on each step while the pointer is past its top or bottom, the cursor ends on the item under the
  band's corner, and a plain click on empty space clears the selection. Rows marked `ViewRow::movable` (C
  `bk_ui_row_set_movable`, Python `ViewRow.movable`) can be dragged among their siblings (lists, trees, grids; a line
  shows where they go): `UiEventKind::RowMoved { key, index }` (C `BK_UI_EVENT_ROW_MOVED`, the index in `ascending`;
  Python ``"row_moved"`` with `UiEvent.index`), and the app moves it. A thumbnail grid's copies can go through a display
  map (`Ui::set_thumbnail_display`, C `bk_ui_set_thumbnail_display` and Python `Ui.set_thumbnail_display` with a colour
  transform), as a colour picker's images do. Dialogs keep a fixed size given by `set_size` (tested; no change needed).
  Tests: `tests/ui_view_gestures.rs` (goldens `ui_gestures_band_*`, `ui_gestures_move_*`), `tests/ffi_ui_gestures.rs`,
  `python/tests/test_ui_gestures.py`; fuzz `ui_events` with the new ops.

### The tool controller, guides and rulers

- The tool controller's core (Rust), and views that turn. `imaging::doc::tools::Tools` turns pointer, pen, wheel, key
  and modifier events in a view's logical coordinates (sub-pixel, any device scale, mapped through the view's zoom, pan,
  rotation and mirror) into commands on a `History` and changes of a `View`, headless: `Input` (`Down`, `Move` with
  coalesced `Sample`s carrying the caller's time, pressure and tilt, `Up`, `Wheel` by lines or pixels, `Key`, `Mods`,
  `Leave`, `FocusLost`, `Deactivated`, `ModalOpened`), and `ToolEvent`s polled back (`Status` with the canvas position,
  pixel, the merged colour as codes and the selection's or the box's size; `StepMade`, `ToolChanged`, `CursorChanged`
  with `ToolCursor` data and its nearest `BK_CURSOR_*`, `LayerChosen`, `GuidesChanged`, `ViewChanged`, `OptionsChanged`,
  `Refused`). Tools: move (auto-selecting the topmost layer showing a pixel, or its outermost group; what is selected of
  a pixel layer when something is; guides dragged and dropped off the view; Shift along an axis or diagonal), marquee
  (rectangle or ellipse on whole pixels; Shift, Alt and Space during the drag), lasso (freehand or polygonal: clicks,
  Backspace, Enter, a click on the first corner), magic wand (merged or the current layer), pan, zoom (a click, Alt out,
  scrubby, or a box) and rotate view (Shift snaps, a double click straightens). Selection tools combine by the modifiers
  at the press and move the outline when pressed inside the selection; arrows nudge (1, Shift 10). Each gesture is at
  most one step: a move holds a step open and does it again from the start at each new place, so the step, and a session
  script, hold only the final command; Escape cancels, and focus lost, deactivation, a modal dialog and a second pointer
  cancel the gesture under way, a missed release ends it. Temporary tools: Space (pan; with the primary modifier zoom),
  the primary modifier with a selection tool (move); the middle button pans with any tool; the wheel scrolls or zooms.
  `Tools::commands` (22 with default shortcuts: tool keys, zoom, fit, 100%, rotation, flip, select all, none, invert,
  undo, redo), `Tools::install` into a `Ui` and `run_command`. Options and presets as data with a text form like the
  theme's (`ToolSettings`, `brightkiln tools 1`). The view: `View::set_rotation` (any angle, about its centre; the
  chunks do not depend on it, so turning draws nothing again) and `set_flip`, a turned view sampling its plane
  bilinearly (quarter turns and mirrors exact; mapping, zooming, panning and fitting follow), and `View::set_overlay`
  with `Overlay` shapes in canvas coordinates drawn at a fixed size on the screen (lines solid, in ants or black on
  white, ellipses, square and round handles, shading outside a polygon) through the coverage rasterizer; on the GPU a
  turned view, and the box an overlay draws on, are put together on the CPU (the same pixels). Unturned views without an
  overlay draw exactly as before. Tests (`tests/imaging_doc_tools.rs`): turned views against the plane of an unturned
  one by the rule, mapping and fitting, handles the same size at every zoom and scale, lines, ants and shading; every
  tool by scripted events at device scales 1, 1.5 and 2, zooms, turns and a mirror against the commands it should make
  on a second history, with undo and redo after each; modifiers changed midway; cancels and every interruption;
  temporary tools; commands through a `Ui`; status and cursors; scripts recorded from gestures played back; options
  text; hostile values. Fuzz `tool_events` (event sequences through fuzzed views: no step left open, scripts play back,
  undoing every step gives the first document).
- Free transform and crop in the tool controller. `edit.free_transform` (primary+T) opens a free transform of the
  current layer (what is selected of a pixel layer when something is), its box the layer's content bounds or the
  selection's: corner handles scale about the opposite corner (Shift keeps the proportions, Alt about the centre, the
  primary modifier moves a corner alone for a perspective), edge handles stretch, a press inside moves, outside turns
  about a pivot that can be dragged (Shift snaps), arrows move; a preview document (the layer transformed bilinearly) is
  what `Tools::shown` gives meanwhile, and Enter, a double click inside, a tool chosen or `finish` commit it as one
  `"free transform"` step with the document's sampler (`History::transform` / `transform_selected` from the box onto the
  quad); Escape and undo cancel it. The crop tool (`Tool::Crop`, C) draws a box on whole pixels (Shift square, Alt from
  its centre), changed by its handles (Shift keeps the proportions), moved, and turned from outside; the primary
  modifier draws a straightening line (the box turns so the line becomes level or upright, the whole canvas when there
  was no box); the outside is shaded. Committed (Enter, a double click inside, a tool chosen), it is one `"crop"` step:
  a turn of the canvas the other way, then the crop (`CropOptions::delete`, default on, also in the options text as
  `crop.delete`). Sessions stay open across clicks; an interruption puts back the drag under way and keeps the session.
  `Tools::transform_quad`, `Tools::crop_box`; `ToolCursor::ResizeNwse` / `ResizeNesw` (handles by their direction on the
  screen). Every change a controller makes of several commands is now one step (a crop's turn and cut). Tests: corners,
  edges, Alt, Shift and the primary modifier changed midway, moves, turns about a moved pivot, perspectives, the
  preview, Escape, interruptions, commits by tool and double click, the selection's contents, crop boxes drawn, resized,
  moved, turned and straightened against the commands they should make, at every scale, zoom and turn; fuzz
  `tool_events` with both.
- Painting in the tool controller. New tools: `Tool::Brush` (B) and `Tool::Eraser` (E) paint the current layer's pixels,
  or its mask (`Tools::set_mask`, `edit.paint_mask`), as a live stroke, one `stroke_add` per event (only the tiles
  touched change, so a view redraws only the chunks over them) and one `"brush"` / `"eraser"` step on release holding
  the stroke's points (a script plays them back to the same pixels); the pointer's samples go through a pulled-string
  stabiliser (`BrushOptions::smoothing`, logical pixels, 0 to 100) and centripetal Catmull-Rom curves (`curves`; steps
  of at most a quarter of the brush's size, one point of lag, the tail drawn to the real end on release), deterministic
  from the events alone; a pen's pressure goes through `PenOptions::pressure`, a `PressureCurve` of 2 to 8 points
  (Fritsch-Carlson's monotone cubic, the identity by default), mice pressing fully, tilt carried but not read; a pen's
  eraser end is the eraser, with its own options, while its events come; Shift+click draws a line on from the last
  stroke's end; the overlay shows the brush's outline at the pointer (`OverlayLine::Contrast`; a cross under 4 logical
  pixels). An interruption keeps a stroke as painted so far, Escape drops it. `Tool::Eyedropper` (I; Alt held with a
  painting tool) picks the foreground colour (Alt: the background) through `Document::pick` (1, 3 or 5 pixels a side,
  merged or the current layer), `ToolEvent::ColorPicked` giving codes at the document's depth; `Tools::foreground` /
  `background` and their setters, `color.swap` (X) and `color.reset` (D), `ToolEvent::ColorsChanged`. `Tool::Fill` (a
  `"fill"` step: tolerance, contiguous, diagonal, merged, opacity, blend mode) and `Tool::Gradient` (G and Shift+G
  between them): a gradient is drawn as it is dragged in a step held open and drawn again from the start at each change;
  once released its ends stay as handles to drag (Shift snaps the angle on the screen), and Enter, a press away, a tool
  chosen or `finish` keep it as one `"gradient"` step, Escape or undo drop it (`Tools::gradient_ends`; kinds, spread,
  stops `fg_bg` or `fg_clear`, reverse). `Tool::Text` (T): a click asks the app for text (`ToolEvent::TextWanted`) for a
  text layer clicked (a drag moves it) or a new one at the point, given with `Tools::set_text` (`"add text"` above the
  current layer with the text options and the foreground colour, or `"edit text"`). Keys: [ and ] the size, Shift+[ and
  ] the hardness, number keys the opacity (two within `GeneralOptions::digit_time` an exact percent: `Input::Key` gains
  `time`, `Input::key_at`). Options text groups `brush`, `eraser`, `eyedropper`, `fill`, `gradient`, `text`, `pen`, with
  presets for each tool; `Tools::last_stroke`; `ToolCursor::Brush`, `Eyedropper`, `Fill`, `Text`. A stroke latency bench
  (`tests/imaging_doc_tools_bench.rs`, ignored). Tests: each tool by scripted events against the commands it should
  make, at every scale, zoom, turn and mirror; the stabiliser and curves against a reference of their rule; the pressure
  curve against Fritsch-Carlson written again; the eraser end, Shift+click, interruptions, Escape, keys, options text,
  scripts played back, hostile values; fuzz `tool_events` with every new tool, command and option.
- Fixed: `Tools::apply_preset` did nothing for a crop preset (its options were read but not applied, and it returned
  false).
- The tool controller from C and Python, the guide and the demo. C: `BkImgTools` (`bk_img_tools_*`) takes the document
  and view handles in each call (the document's history must be on: gestures cancel and redo their steps), events as
  `BkImgToolInput` with `BkImgToolSample` arrays (`BK_IMG_INPUT_*`, `BK_IMG_DEVICE_*`, `BK_IMG_BUTTON_*`, `BK_UI_MOD_*`
  bits), polled as `BkImgToolEvent` (`BK_IMG_TOOL_EVENT_*`, their text valid until the next poll), tools as
  `BK_IMG_TOOL_*`, cursors as `BK_IMG_TOOL_CURSOR_*` with the nearest `BK_CURSOR_*`, options and presets as the
  `brightkiln tools 1` text, commands by name and `bk_img_tools_install` on a `BkUi`, colours, the mask flag, text
  answered, the view updated with a free transform's preview (`bk_img_tools_update_view`), the last stroke, a gradient's
  ends, a transform's quad and a crop box; `BkImgView` gains `bk_img_view_rotation` / `_set_rotation`, `_flipped` /
  `_set_flip` and `_overlay` / `_set_overlay` (overlay shapes as a JSON array). Python: `imaging.Tools` (`press`,
  `move`, `release`, `wheel`, `key`, the interruptions, `poll` / `events` giving `imaging.ToolEvent`s, `set_tool`,
  `run_command`, `install`, `options`, `configure`, `apply_preset`, `layer`, `mask`, `foreground`, `background`,
  `set_text`, `update_view`, ...), `imaging.TOOLS`, `TOOL_CURSORS`, `TOOL_EVENT_KINDS`, and `View.rotation`,
  `View.flipped`, `View.overlay`. `docs/editor.md` gains "The tool controller" (Rust, Python and C, run by the tests)
  and "The canvas view" turned views and overlays; the C API guide and the reference their parts. editor_lab gains a
  `tools` section in the three languages, byte for byte: a scripted session through a view at scale 1.5 (selections, a
  move, a free transform, a smoothed pen stroke with pressure, the pen's eraser end, a fill, a gradient with an end
  dragged, an eyedropper pick, text, a crop), the view turned and mirrored with the brush's outline over it, pictures,
  and the steps played back from a script. Tests: a session through C against Rust at three scales, zooms, turns and
  depths (documents, events, overlays, steps, view places), the view calls, hostile values and live handles; Python's
  calls; fuzz `tools_ffi_calls` (fuzzed C calls against Rust).
- Guides, rulers, snapping and numbers, what the app's canvas and options bar need from the library, from Rust, C and
  Python. Guides belong to the document now (`Document::guides`, `set_guides`, `History::set_guides` as a `"guides"`
  step; at most 4096, each within 1e9 of the origin): crops and canvas sizes move them with the canvas, image sizes
  scale them, quarter turns and mirrors map them, each undone exactly; they mark no tile. Every view draws its
  document's guides (`View::set_guides` and the view settings text's `guides` are gone). `.bkimage` keeps them in a
  `GUID` chunk (version 4, only when there are guides), PSD in its grid and guides resource (1032, to 1/32 pixel, a
  warning when one is rounded; psd-tools reads them), OpenRaster leaves them out with a warning; session scripts record
  them (`"guides"`). `View::ruler_marks` gives a ruler's marks for the view and the document's density (`RulerUnits`:
  pixels, inches, centimetres, millimetres; majors at 1, 2 or 5 times a power of ten at least 64 logical pixels apart
  with their numbers, minors at least 6; none for a turned view). The tool controller drags guides as steps held open
  (`"move guide"`, `"add guide"`, `"remove guide"`) and out of a ruler (`Tools::guide_from_ruler`), snaps
  (`GeneralOptions::snap`, off by default, `snap_to_guides`, `snap_to_canvas`, `snap_distance`: marquees, crop boxes, a
  free transform's box, moved layers and selections, guides to the canvas's edges and centre), gives and takes a free
  transform's box in numbers (`TransformNumbers`), sets a crop box by numbers (`set_crop_box`), keeps a crop ratio
  (`CropOptions::ratio`, `crop.ratio = 3:2`), and samples a colour once for the app (`sample_once`,
  `ToolEvent::Sampled`). C: `bk_img_doc_guides`, `bk_img_doc_set_guides`, `bk_img_view_ruler_marks` (`BkImgRulerMark`,
  `BK_IMG_RULER_*`), `bk_img_tools_guide_from_ruler`, `_transform_numbers`, `_set_transform_numbers`
  (`BkImgTransformNumbers`), `_set_crop_box`, `_sample_once`, `_sampling`, `BK_IMG_TOOL_EVENT_SAMPLED`. Python:
  `Document.guides`, `View.ruler_marks` (`RulerMark`, `RULER_UNITS`), and the same on `Tools` (`TransformNumbers`).
  `docs/editor.md` gains "Guides, rulers and snapping"; editor_lab gains a `guides` section in all three languages.

### Colour management

- Colour profiles and transforms (`imaging::color`). `Profile::parse` reads ICC version 2 and 4 RGB matrix/TRC and grey
  TRC profiles (sampled `curv` and all five `para` functions), every offset and size checked; lookup-table, CMYK, Lab,
  device-link, named-colour and version 5 profiles are recognised and refused (`ErrorKind::Format`, saying which), and
  `ProfileInfo::read` describes any profile without refusing it. sRGB, linear sRGB and Display P3 are built in;
  `Profile::rgb` (chromaticities and a `Curve`, Bradford-adapted to D50) and `Profile::grey` build others, written as
  ICC version 4 profiles with an MD5 profile ID and read back, so `Profile::icc` / `to_meta` embed and read back equal;
  `Profile::from_meta` finds an image's profile in the PNG order (ICC, sRGB chunk, gamma and chromaticities).
  `color::Transform` maps between profiles by the relative colorimetric intent at 8, 16 and 32 bits on a `Runner`'s
  threads, with a documented exact rule (codes decoded through per-code tables, the matrices in float64, codes found by
  counting the destination curve's thresholds), alpha kept, grey and RGB pixels changing mode with the destination,
  palettes transformed, equal profiles copying. Pipelines gain `Step::ConvertProfile` (`ProfileConversion`: `to`,
  `source`, `assume`, `embed`, `keep_unsupported`; text `convert_profile`, profiles by name or as ICC files), written as
  pipeline version 3; nothing applies a profile unless asked. Tests: every pair of seven profiles (built, and written by
  hand in versions 2 and 4 with falling curves) on every mode at 8 and 16 bits, code for code against an independent
  reference (`tests/support/icc_ref.rs`); Little CMS through Pillow's ImageCms within one code
  (`test_color_reference.py`, `examples/color_reference.rs`); damaged and refused profiles; fuzz `icc_profile` (any
  bytes, transforms against the reference) and `icc_roundtrip`; a bench (`imaging_color_bench`).
- Documents with colour profiles, the view's display transform and the picker's display map. `Document::profile` is the
  working profile (the metadata's, sRGB when none; a grey one stands as an RGB profile of its curve),
  `Document::assign_profile` tags (no tile changes) and `Document::convert_profile` converts every pixel layer and text
  colour (masks and adjustments left alone); both are history commands (`Command::AssignProfile` / `ConvertProfile`,
  `History::assign_profile` / `convert_profile`, steps "assign profile" and "convert to profile") and script entries
  (`assign_profile`, `convert_profile`; profiles by name or ICC inline). `LoadOptions::profile` converts what is loaded
  (each TIFF page from its own profile), and loading keeps a profile it cannot apply (a warning for imported images or
  when converting; pages with other profiles warn too); `ExportOptions::profile` and `LayerExportOptions::profile`
  convert the flattened image and embed the target; the option texts take `profile`, and colour profiles in every text
  form are a built-in name, `{"file": ...}` or `{"icc": base64}` (a pipeline's profile not read from a file is now
  written inline). `View::set_display_profile` draws the canvas through a monitor profile (chunks keyed by the two
  profiles; checkerboard, grids and overlays as given; nothing changes without one), `View::display_color` gives a
  stored colour as shown. The UI gains `ColorMap` (which `color::Transform` implements) and
  `Ui::set_color_picker_display`: the picker's square, strips and swatches are drawn through it while its colour and
  fields stay the stored codes. Tests: `tests/imaging_doc_color.rs` (conversion against the transform layer by layer,
  history and scripts, loading and exporting, the view at whole levels against the transform of the plain view, the
  picker).
- Linear light per document. `Document::set_linear_light` (off by default; a history command, `Command::SetLinearLight`
  / `History::set_linear_light`, step "linear light", script entry `linear_light` with `on`) draws a document in its
  working profile's linear values: each pixel and text layer is decoded by the profile's own curves (any curve, per
  channel, not only sRGB's) into linear floats, layers, groups, clipping and masks composite as before on those floats
  with 0.33's `composite` (no rounding between layers, at either depth), and the result is encoded back by the curves'
  thresholds (the profiles' rule). Adjustment layers still work on stored values (the backdrop encoded to the document's
  depth, the step run, the result decoded and mixed in linear light); filters keep their own light setting; a working
  profile brightkiln cannot apply is read with sRGB's curve. The pyramid halves colour in linear values when it is on;
  group tiles are kept per curves; turning it on or off, and assigning other curves while on, marks every tile.
  `.bkimage` writes version 3 (manifest `linear_light`) only for such documents, so every other file is as before;
  OpenRaster and PSD export warn that it is not kept. A document without it draws bit for bit as before. Tests: the
  drawing reference (`tests/imaging_doc.rs`), the pyramid and the view extended with a linear mode on random documents
  and random profiles (`tests/support/lin_ref.rs`, its curves read again by `icc_ref`), `tests/imaging_doc_linear.rs`
  (history, scripts, files).
- Editing in linear light. In a document drawn in linear light, strokes, the clone stamp, fills and shapes composite a
  pixel layer in linear values (the layer and the paint decoded by the working profile's curves, one `composite`, the
  result encoded; a pixel left as it was, or copied whole from the paint, keeps its codes exactly, whatever the curve),
  gradients decode their stops (unrounded) and mix them in linear values, and image size, rotation, free transforms and
  transformed selections resample pixel layers in linear values (the nearest sampler only picks pixels, so nothing is
  decoded). Masks and the selection stay coverage; documents without it paint and resample exactly as before. Tests: the
  stroke, fill, gradient, shape, geometry and layer-transform references gain a linear mode
  (`LinRef::composite_keeping`), live strokes in linear light, a flat curve's untouched codes kept.
- Colour management from C and Python, with docs and a demo. C: `BkImgProfile` handles (`bk_img_profile_parse`,
  `_builtin`, `_rgb`, `_grey` from `BkImgPrimaries` and a `BkImgCurve`, `_from_meta`, `_icc`, `_name`, `_info`,
  `_curve`, `_equal`, `_free`), `bk_img_icc_header` (any profile's header), `BkImgTransform` handles
  (`bk_img_transform_new`, `_apply` on rasters, `_apply_pixels` in place, `_is_identity`, `_free`), documents
  (`bk_img_doc_profile`, `_assign_profile`, `_convert_profile`, `_linear_light`, `_set_linear_light`, history steps when
  on), views (`bk_img_view_set_display_profile`, `_display_profile`, `_display_color`) and pickers
  (`bk_ui_set_color_picker_display`). Python: `imaging.Profile`, `Curve`, `Transform`, `profile_header`,
  `SRGB_PRIMARIES` / `DISPLAY_P3_PRIMARIES`; `Document.profile`, `assign_profile`, `convert_profile`, `linear_light`;
  `View.display_profile`, `display_color`; `Ui.set_color_picker_display`; a Profile wherever an option or step takes a
  profile, and `profile=` on `Document.export` and its kin. Docs: a colour management section in the imaging guide, a
  colour section in the editor guide (working profile, assign and convert, linear light, the display profile and which
  one a Mac app should pass for GPU and software windows), the C API and Python reference; editor_lab's `color` section
  in Rust, C and Python (the same files byte for byte). Tests: `tests/ffi_imaging_color.rs`,
  `python/tests/test_imaging_color.py`; fuzz `profile_ffi_calls`.

### The image browser

- The image browser's folder model, in Rust (`imaging::browse`). `Listing::read` lists a folder: `Entry`s with their
  name as the system gives it (`display_name` with U+FFFD where it is not UTF-8), file, folder or other (a link counts
  as its target), size, date, hidden flag (a dot name, Windows' attribute, a Mac's `UF_HIDDEN`) and the error of an
  entry that could not be read; `ListOptions` filter files by extension (`Filter::Images`, `Documents`, `Openable` (the
  default), `All`, `Formats`), keep hidden entries or not and cap the count (1 000 000, then `truncated`); `Sort` by
  name in natural order (`IMG_2` before `IMG_10`, letters without case, ties by the name's bytes), size, date, kind or
  dimensions (given by the caller; unknown last), folders first. Every entry has a key (FNV-1a of its name, moved on
  past a collision) that stays across sorts and changes. `Watcher` reads the folder again every interval on its own
  thread (or now, `poll_now`) and gives `Change`s (added, removed, changed, the folder failing and readable again,
  truncation), which `Listing::apply` takes, keeping keys. `file_info` reads a file's format and size from its first 256
  KiB (`InfoOptions`; a GIF's frames or a JPEG with long segments before its frame header read whole up to 16 MiB):
  image codecs through `probe`, with the EXIF orientation where the readers apply it (JPEG, PNG, TIFF, WebP), so
  `FileInfo::size` is what decoding gives; `.bkimage` from its `HEAD` chunk, OpenRaster from `stack.xml` by seeking in
  the archive, PSD from its header; `extension_matches` tells a misnamed file. `Infos` runs it on worker threads:
  requests by key and `Priority` (visible, soon, later), moved, cancelled one by one or all at once (a new generation),
  polled; a panic in a job is caught and answered as an error, and a file still being read after 10 s (a network folder
  that hangs) is answered "not responding", its worker set aside and replaced (at most 4 set aside at once). `places`
  gives the home, desktop, documents, downloads and pictures folders (`user-dirs.dirs` on Linux), the volumes and the
  root; `UserPlaces` holds the app's bookmarks and recent folders, as text. `format_time` shows dates at an offset the
  app gives. Tests: `tests/imaging_browse.rs` (every format's details against decoding and loading, turned files,
  damaged files, links, odd names, watching), lib tests of the worker pool, natural order, dates and places; fuzz
  `browse_info`.
- Thumbnails for the image browser, in Rust (`imaging::browse`). `thumbnail` / `thumbnail_of_bytes` make an 8-bit sRGB
  RGBA thumbnail whose long side is at most its `bucket` (128, 256, 512 or 1024 physical pixels, the smallest at least
  the size asked): from the file's own preview when `ThumbOptions::embedded` allows (`IfLargeEnough` by default: at
  least the bucket; `.bkimage`'s `PREV` found by seeking from chunk to chunk, OpenRaster's thumbnail, PSD's resource
  1036 or 1033, a JPEG's EXIF thumbnail when it has the image's shape), else decoded (JPEG at the coarsest DCT scale
  that still reaches the bucket, OpenRaster's merged image, a document drawn, any codec's image, all turned by their
  EXIF orientation), shrunk by the thumbnail grid's area average (`ui`'s rule, now shared) and mapped to sRGB by its
  profile (`ThumbProfile` says whether it was converted, assumed or could not be applied); files over 512 MiB and images
  over 100 megapixels are refused. `Thumbnail` gives the picture's size as shown and its `ThumbSource`. `DiskCache`
  keeps them as PNG files named by the MD5 of the path and bucket, with the path, size, date, bucket and rule version as
  text keys checked on reading (`Stamp`), a hit marking the entry used; `prune` drops entries whose pictures are gone,
  leftover temporary files, then the least recently used down to 90% of the budget (512 MiB); the folder and files are
  private to their owner on Unix, and `default_dir` gives each system's usual place. `Thumbnailer` makes them on worker
  threads by priority, with a memory cache (128 MiB; hits answered at the next poll without a thread) and the disk cache
  (files under 64 KiB, and files in the cache itself, not kept), pruning at start and every 64 entries written; `forget`
  drops a changed picture. Tests: `tests/imaging_browse_thumbs.rs` (every codec, size and bucket against a reference
  built from public calls, profiles, orientation, every embedded preview, limits, damaged files, the disk cache's keys,
  damage, versions, pruning order and odd paths, the thumbnailer's caches); fuzz `browse_thumbnail`.
- The open and save dialogs and the browser panel, in Rust (`imaging::browse`). `FileDialog`
  (`FileDialogOptions::open()` / `save(name)`, `new`, `open`, `update` each frame, `handle` for every event giving a
  `FileDialogResult`: `Opened(paths)`, `Saved { path, format }` or `Cancelled`) is a `ui` dialog of a fixed size holding
  the places (system places, bookmarks that can be dragged and removed, recent folders), a path bar (one button per
  part, "..." for those that do not fit, Ctrl+L or a click on its empty space for a text field taking a path, `~` for
  home), the folder as a table (name, size in decimal units, kind, dimensions as the details come, date; sorted by its
  header) or a grid of thumbnails (Ctrl+1, Ctrl+2; through `BrowserOptions::display`), a preview pane (a 256-pixel
  thumbnail and the file's details, or a count), a View menu, the entries' and places' context menus, and the keys
  (Backspace or Alt+Up, Alt+Left, Alt+Right, Ctrl+H, F5, Enter, Escape, type-ahead). The open dialog selects several
  files and has a filter button; the save dialog has a name field (a typed extension of a format offered picks it, any
  other name gets the chosen format's), a format button with a menu, Options... (the format's main options in an
  inspector above it: compression levels, previews, JPEG quality, subsampling and progressive, WebP lossless, quality
  and effort, TIFF compression, GIF colours and dither, PSD compression and colour) and a question before replacing a
  file. `Browser` is the same without the buttons, for a dock (`BrowserEvent`: `Activated`, `Selected`,
  `FolderChanged`). `doc::SaveFormat` (`.bkimage`, OpenRaster, PSD or an image with `ExportOptions`; `all`,
  `for_extension`, `write`, text `{"jpeg"...}`-style as `{"image": {...}}`) is what the save dialog gives;
  `Thumbnailer::poll_where` lets parts of an app share one thumbnailer. Tests: `tests/imaging_browse_dialog.rs` (goldens
  `browse_dialog_*`), the lib tests of the name rules, sizes, paths and options.
- More for the file dialogs and the browser panel. Folders show thumbnails in the grid: `folder_thumbnail` draws a
  folder holding up to four of its pictures (the first by name that can be made) in a 2 x 2 grid, and
  `Thumbnailer::request_folder` makes them on the workers (kept in memory by the folder's stamp, not on disk). New
  folder (the save dialog's button, Ctrl+Shift+N, the entries' menu) and Rename (F2, the menu) ask for a name in a
  dialog above (refusing names that exist, slashes and the rest `bad_name` refuses, with a message, the dialog kept),
  then select the result. Tab in the path field completes the part after the last slash from its folder (case ignored;
  hidden entries only when the part starts with a dot): one match taken whole, a folder with its slash, several to what
  they share, and Tab again with nothing to add shows them in a menu (at most 32). `BrowserState` (folder, view, sort,
  hidden files, the panes' weights, the grid's box size; `to_text` / `from_text`) is read and given back by
  `FileDialog::state` / `set_state` and `Browser::state` / `set_state`. In `ui`: `Ui::set_tab_completes` makes Tab in a
  text input queue `UiEventKind::Complete` instead of moving the focus (C `bk_ui_set_tab_completes`,
  `BK_UI_EVENT_COMPLETE`; Python `Ui.set_tab_completes`, ``"complete"``). Tests: `tests/imaging_browse_dialog.rs` (the
  new parts; goldens with a folder's thumbnail), `tests/ui_view_gestures.rs`, `tests/ffi_ui_gestures.rs`,
  `python/tests/test_ui_gestures.py`.
- The image browser from C and Python. C (`src/ffi_imaging_browse.rs`): folders (`bk_img_folder_*`: listed, sorted,
  watched, polled for changes by key), file details (`bk_img_file_info`, `bk_img_infos_*` on workers), thumbnails
  (`bk_img_thumbnail`, `bk_img_folder_thumbnail`, `bk_img_thumbnailer_*` on workers, shareable with dialogs and panels,
  each polling only its own keys), the disk cache (`bk_img_disk_cache_*`), `bk_img_places`, `bk_img_format_time`, the
  open and save dialogs (`bk_img_file_dialog_*`: made, opened, updated and given the `BkUi`'s events, the result's paths
  and save format as text, parts, overlays, state, choice) and the panel (`bk_img_browser_*`); paths as bytes, options
  as text (new `from_text` / `to_text` for `ListOptions`, `ThumbnailerOptions`, `BrowserOptions`, `FileDialogOptions`).
  Python: `brightkiln.browse` (`Folder`, `file_info`, `Infos`, `thumbnail`, `folder_thumbnail`, `Thumbnailer`,
  `DiskCache`, `places`, `format_time`, `FileDialog`, `Browser`). A save format's text always names the codec
  (`{"image": {"format": {"png": {}}}}`, not `{"image": {}}`). Tests: `tests/ffi_imaging_browse.rs`,
  `tests/c/imaging_browse_smoke.c`, `python/tests/test_browse.py` (the disk cache's names against hashlib's MD5); fuzz
  `browse_ffi_calls`.
- The image browser's guide and demo, which ends 4b. `docs/editor.md` gains "The image browser" (after "Files"): folders
  listed, sorted and watched, file details on workers, thumbnails (buckets, the memory cache, the disk cache and its
  file names, embedded previews, folder thumbnails, one thumbnailer shared), places, bookmarks and recent folders, the
  open and save dialogs (their parts and keys), embedding a dialog (each frame's `update` and `handle`, the result, the
  state kept as text) and the browser panel, with examples in Rust, C and Python run by the test suite. editor_lab gains
  a `browser` section in all three languages, working in OUT_FOLDER/browser as its current folder so every path is
  relative and the output the same on any machine: four pictures and a folder with fixed dates, listed by name, size and
  dimensions, thumbnails made twice through a disk cache (decoded, then from the disk) and the cache's file names, and a
  save dialog driven by keys over an existing file (the replace question answered Yes). The tutorial's "File dialogs"
  chapter moves to 0.36, whose documentation pass ends with a review by CI tests on GitHub (ROADMAP).

### The editor app

- The editor app's shell, `brightkiln::editor` (Rust; every feature set, no window yet). `App` owns a `Ui` and is driven
  by its own pointer, wheel, key and text calls (`handle_event` takes a window's `InputEvent` with the `window` feature)
  and `frame`, drawn by `draw` or `screenshot`: a menu bar, the options bar and a dock of the toolbox (`tools`) and the
  document area (`documents`), itself a dock with a closable panel per document (`doc.N`, so documents are tabs that can
  be split), each with its `History`, `View` (fitted when first shown, sized to its viewport, drawn on its threads) and
  `Tools` (the tool, options and colours carried to whichever document is active; the canvas's pointer, wheel and keys
  go to the active one's tools, none while a dialog is open). File: New (a dialog of size, resolution, 16 bits and a
  transparent background, remembered), Open (several files; one already open is made active), Open Recent (10, newest
  first; a file that fails is dropped with an error dialog; Clear Recent), Save (to its file in its format, else Save
  As), Save As (`.bkimage`, OpenRaster, PSD; the document then belongs to that file), Export (the flattened image in a
  codec's format, offering the imported file's or the last export's name and folder), Close and Quit; the open, save and
  export dialogs share one `Thumbnailer` and their bookmarks. A document is unsaved while its history's new
  `History::state` differs from the state it was opened or saved at (" *" on its tab); Close asks Save, Don't Save or
  Cancel, Quit asks for each unsaved document in the order they were opened (Cancel stops it, nothing closed) and then
  closes them all and writes the settings (`is_done`). Imported images have no file: Save goes to Save As, offering
  `.bkimage`. Shortcuts: the app's bound everywhere (primary+N, O, S, Shift+S, Shift+E, W, Q, Ctrl+Tab and
  Ctrl+Shift+Tab; undo and redo too), the tools' while the focus is in the document area, primary being Cmd on the Mac
  (`AppOptions::platform`). The settings folder (`AppOptions::settings`) holds `layout.txt` (the main dock, also written
  when the user changes it), `settings.txt` (`AppSettings`: recent files, window size, a display profile, rulers and
  their units, the New dialog's values, the tools' text, tool and colours; snapping on by default), `browser.txt` and
  `places.txt`; a missing or bad file gives the defaults with a note (`take_notes`), and nothing is written without a
  folder. Library additions: `History::state` (each change a new number, from one counter for all histories; undo and
  redo give back the number of the state they return to; a played script's steps keep the target's state below them),
  `Ui::set_tab_closable` / `tab_closable` / `tab_close_rect` and `UiEventKind::CloseRequested` (a close mark on the tab,
  or a middle click on the header; `BK_UI_EVENT_CLOSE_REQUESTED` and Python's `"close_requested"`, with their setters
  from C and Python), `FileDialog::set_user_places`.
- The editor app's canvas surroundings. Each document's panel has rulers along its top and left (`View::ruler_marks`
  drawn into the `Ui`'s images when the view, its size or the units change; numbers along the top, one character under
  another down the left), a corner button cycling the units (pixels, inches, centimetres, millimetres), View > Rulers
  (primary+R) and Ruler Units; a press on a ruler drags out a guide (`Tools::guide_from_ruler`: horizontal from the top,
  vertical from the left), snapping on by default (View > Snap, primary+Shift+;, and a check box in the options bar, for
  every document), View > Clear Guides as a step. The toolbox is a button per tool (the current one drawn pressed and
  checked in the Tools menu). The options bar shows the chosen tool's options from its text (check boxes for true and
  false, fields for the rest, applied on Enter, a refused value shown again with a note) and, while a free transform or
  a crop box is open, their numbers (centre, width, height, angle: `set_transform_numbers`, `set_crop_box`). The menus
  hold every tool command: Edit (undo, redo, free transform, paint on mask), Select (all, none, invert), View (zoom,
  fit, actual size, reset rotation, flip, rulers, units, snap, clear guides), Tools (each tool, marquee shape, lasso
  mode, brush size and hardness, swap and default colours) and Window. The default layout gives the toolbox a tenth of
  the width.
- The editor app's panels and the Image, Layer and Filter menus. The main dock gains five panels, placed on the right by
  the default layout (a `layout.txt` saved without them gives the default, with a note): **Layers** (the active
  document's tree, top first: a visibility check box, a thumbnail and the name with markers for text, adjustments,
  pass-through, clipping, masks, lock, blend mode and opacity; rows dragged among their siblings, between other rows or
  into a group; several rows selected with Ctrl and Shift, the cursor row the tools' target; a double click opens the
  layer's properties; controls for the target's blend mode (a menu of radios), opacity (a slider and a field; drags
  merge into one step), lock, clipping and pass-through; New, Group, Mask, Adjust (a menu) and Delete), **History**
  (Start and the steps, those undone dimmed; a click goes back or forward to it), **Colours** (foreground and background
  swatches opening the colour picker at the document's depth, Swap, Default, Pick from the canvas through
  `Tools::sample_once`), **Navigator** (the document drawn small from the render cache's pyramid with the view's box, a
  press or drag centres the view there, a zoom slider in powers of two) and **Info** (the pointer's position in the
  ruler units, the merged colour under it as codes, the selection's or canvas's size). Image menu: Mode (8 or 16 bits,
  linear light, assigning or converting to sRGB, Display P3 or linear sRGB), Adjustments (fourteen), Image Size (keeping
  proportions, six resamplers), Canvas Size (nine anchors), Rotate Canvas (quarter turns, 180, any angle), flips, Crop
  to Selection. Layer menu: new layer, group and adjustment layer (fourteen), duplicate, delete, rename, properties,
  group, ungroup, layer mask (add, reveal, hide, from the selection, enable, apply, delete), clipping, lock, rasterize,
  merge down, merge layers, merge visible, flatten. Filter menu: Gaussian and box blur, sharpen, unsharp mask, median,
  minimum/maximum, add noise, find edges. Adjustments and filters open a dialog built from a table of their options
  (sliders with number fields that update as they are typed, check boxes, choice buttons; Enter is OK), Curves with its
  curve dragged on a graph (points added, moved, dragged off to remove; master, red, green and blue), Levels over the
  image's histogram; on a layer they show the threaded preview of the view's part with its progress, Cancel stopping it,
  OK applying the preview's step (`apply_preview`, or the filter computed then); on an adjustment layer they change its
  step live inside an open step, a new adjustment layer and its settings making one step (Cancel removes it). Library
  additions: `Document::merge`, `group_layers`, `ungroup` and `History::merge`, `merge_down`, `merge_visible`,
  `flatten`, `group_layers`, `ungroup` (`Command::Merge`, `Group`, `Ungroup`, recorded in session scripts as `merge`,
  `group` and `ungroup`); the UI's `Ui::set_rows_move_anywhere` with `ViewRow::holds_rows` and
  `UiEventKind::RowMovedTo`, and `ViewRow::dim` (C: `bk_ui_set_rows_move_anywhere`, `bk_ui_row_set_holds_rows`,
  `bk_ui_row_set_dim`, `BK_UI_EVENT_ROW_MOVED_TO` with `BkUiEvent`'s new `parent` and `has_parent`; Python:
  `Ui.set_rows_move_anywhere`, `ViewRow.holds_rows` and `.dim`, `"row_moved_to"` events with `parent`).
  `App::widget_named` and `widget_names` name the app's widgets and the open dialog's parts. Tests:
  `tests/editor_panels.rs`, `tests/editor_dialogs.rs`, `tests/imaging_doc_merge.rs`, and in `tests/ui_view_gestures.rs`,
  `tests/ffi_ui_gestures.rs`, `python/tests/test_ui_gestures.py`.
- The editor app's entry points and its demo. `editor::run(AppOptions, &[PathBuf])` (the `window` feature) opens the app
  in a window at the size its settings remember, drawn by the software renderer at the screen's pixels, the title naming
  the active document, the pointer the tool's shape over a canvas, the close button as Quit, and the settings written
  when it ends. `editor::run_script` drives the app with no window from an app script (`brightkiln editor script 1`,
  then `size`, `open`, `command`, `set` (a field, check box, slider or colour picker), `answer` (a result, or `file` for
  a file dialog: `App::answer_file_dialog`), `key` (a chord, or `down`/`up`), `type`, `click`, `double`, `press`,
  `move`, `release` and `wheel` on a named widget (with an offset), `canvas X Y` or `at X Y`, `show` (a panel's tab),
  `frames`, `wait` (until views, previews and dialogs have finished: `App::busy`), `screenshot` and `quit`); errors name
  the line; `ScriptReport` gives the lines run, the screenshots, the notes and dialogs' messages, and whether it quit;
  screenshots, files and the settings folder go into the output folder. `App::canvas_to_window`, `cursor`, `draw_frame`,
  `frame_layout`. C: `bk_editor_run`, `bk_editor_run_script`, `bk_editor_options_defaults` (`BkEditorOptions`,
  `BkEditorReport`, `BK_EDITOR_PLATFORM_*`), the app's setters (`bk_ui_set_tab_closable`, `bk_ui_tab_closable`,
  `bk_img_doc_state`) and the merges and groups (`bk_img_doc_merge`, `_merge_down`, `_merge_visible`, `_flatten_layers`,
  `_group_layers`, `_ungroup`). Python: `brightkiln.editor` (`run`, `run_script`, `ScriptReport`, `PLATFORMS`,
  `SCRIPT_HEADER`), `Ui.set_tab_closable`, `Ui.tab_closable`, `Document.merge`, `merge_down`, `merge_visible`,
  `flatten_layers`, `group_layers`, `ungroup` and `state`. The demo `image_editor` in Rust, C and Python
  (`examples/image_editor.rs`, `examples/image_editor.c`, `python/image_editor.py`): a window (`--settings`, files to
  open), or `--script OUT` running `examples/image_editor.txt` (a landscape made as a user would: gradient sky, a sun
  selected, filled and blurred through its preview, hills painted and grouped, a hue/saturation adjustment layer, a flip
  undone, the info panel), six screenshots and the document saved and exported, the same files from the three languages
  and on any thread count. Fuzz target `editor_app` (user actions, or an app script), and `session_script` with merges
  and groups; fuzzing found a layout growing by the scale every frame, so an image along a `Fill` axis now asks for no
  room. Tests: `tests/editor_script.rs`, `tests/ffi_editor.rs`, `tests/image_editor.rs`, `python/tests/test_editor.py`,
  `python/tests/test_image_editor.py`.
- The app's documentation. `docs/editor.md` gains "The app": the window and its dock (the panels, `layout.txt` and the
  settings folder's four files), documents (New, Open, Open Recent, Save, Save As, Export, Close and Quit with their
  questions), every menu as a table of items, commands and shortcuts (Windows and Linux, and the Mac), the panels
  (layers, history, colours, navigator, info), the filter and adjustment dialogs (previews, Cancel, Curves, Levels,
  adjustment layers), the app script in full (every line, targets, widget names, the output and base folders) with a
  worked script, and starting the app from Rust, C and Python. The tutorial gains "21. An image editor", which builds
  the demo's landscape step by step with the screenshots its script draws (`docs/images/editor/`); "When something goes
  wrong" is now 22. `tests/editor_guide.rs` checks that the chapter names every command, widget, dialog part and script
  word, that its menu tables match the menus, that its scripts run, and that the tutorial's scripts are the demo's and
  its pictures what the demo draws. Fixes: the colours panel's Pick now sets the foreground colour (the sampled colour
  was dropped), and "Black & White" shows its `&` in the menus (it was taken as a mnemonic). c-api.md and reference.md
  link the app chapter.

### The release and the roadmap

- The release: version 0.34.0 (`bk_version()` 0x002200); README (the image editor: what is in, a section with an
  example, the guide, the tests, the limits); ROADMAP (0.34.0 done); the user-facing docs and API docs without
  the development plan's labels; and seed inputs for the editor's fuzz targets (`fuzz/seeds/`).
- Web Kiln divided into I to V; HTML, CSS and URLs as data (I) and pages and sites from code (II) brought
  forward to 0.37 and 0.38; later versions renumbered.
- Numerics added as 0.39.0 (arrays, linear algebra, the FFT, statistics, numerical methods and charts, for the
  rest of the library to build on); later versions move up by one, and Type III gains maths typesetting.
- Platform services (native folder watchers, the local time zone, the monitor's ICC profile, dragging files out
  to other apps) join 0.36.0's consolidation.

## 0.33.0 (2026-11-25)

Image processing. `brightkiln::imaging` holds images as `Raster`s in any pixel format (grey, grey and alpha, RGB,
RGBA, indexed with a palette, CMYK ink; 8 or 16 bits or 32-bit floats; sRGB or linear), stored in copy-on-write
tiles, with their metadata (`ImageMeta`: orientation, density, colour tags, ICC, EXIF, XMP and text, unknown chunks
and segments). Every codec is written in-house from the published format descriptions: PNG and APNG, JPEG (every
process but hierarchical, read and written: baseline, 12-bit, progressive, lossless and arithmetic-coded, with scan
scripts), WebP (lossless and lossy with alpha, animated, near libwebp's sizes and quality), TIFF (strips, tiles,
pages, deflate, LZW, PackBits, CCITT and JPEG), GIF with its own quantizer, BMP, QOI and the PNM family, behind one
way in and out (`Format`, `decode`, `encode`, `probe`) that never panics on hostile input. On them: filters,
resampling and transforms, colour adjustments and histograms, blend modes and compositing with masks, dithering
and quantizing, animations composed and rebuilt into their smallest frames, pipelines of steps and batch runs over
folders on every core (planned first, admitted under a memory budget, written in order, nothing half-written left
on failure or cancel), all as `brightkiln_pipeline` and `brightkiln_batch` documents. Results are the same bytes
for any thread count, and checked against libpng, libjpeg-turbo, libwebp, libtiff, giflib, gifsicle, Pillow, scipy
and scikit-image. All of it from Rust, C (`bk_img_*`) and Python (`brightkiln.imaging`) with the same bytes, with a
guide for the three languages (`docs/imaging.md`), a tutorial chapter, and the image_lab demo in each language.

- Piece 6c, the release: this summary, ROADMAP (0.33.0 done), README (images: what is in, a section with an
  example, the guide, the tests, the known limits), version 0.33.0 (`bk_version()` 0x002100), and `dev/plan.md`
  turned to 0.34.0 with 0.33's open points carried into it.
- Piece 1a, the raster core: `brightkiln::imaging` with `Raster`, an image in grey, grey + alpha, RGB, RGBA or
  indexed (palette) mode at 8 or 16 bits or as 32-bit floats, tagged sRGB or linear, straight alpha, stored in
  copy-on-write tiles of 256 pixels (clones share tiles until written; `shared_tiles`); bulk access by rectangle in
  any format with a stride (`read_rect` / `write_rect`), single pixels as normalized RGBA, `fill`, `from_bytes` /
  `to_bytes`; `convert` between every format (`ConvertOptions`: background for dropped alpha, luma weights, luma in
  linear light, palette for indexed output); deterministic in-house `exp`, `ln`, `pow` and sRGB curves
  (`srgb_to_linear`, `linear_to_srgb`), exact round trips for every 8- and 16-bit code; `ImagingError` with an
  `ErrorKind`, and `Limits` for untrusted files; the PNM family (`imaging::pnm`: PBM, PGM, PPM plain and raw, PAM,
  PFM) read and written, with a fuzz target.
- Piece 1b, threads, edges and palettes: `Runner` runs imaging work on threads (`map_tiles`, `bands`, `threads: 0`
  for one per core, cancelling with `with_cancel` and `ErrorKind::Cancelled`), always cutting work by tiles or fixed
  bands so results are bit-identical for any thread count; `read_region` reads rectangles reaching past the image
  with an `Edge` (clamp, wrap, mirror, reflect, transparent or a colour) and `grow` adds a filter's halo;
  `Raster::from_surface` / `to_surface` and, with the `gpu` feature, `to_gpu_image`; dithering when precision shrinks
  (`ConvertOptions::dither`: ordered Bayer 2 to 16 placed by image coordinates, or error diffusion with seven
  kernels, optionally serpentine; alpha of exactly 0 or 1 is never dithered) and `ConvertOptions::threads`; an
  in-house quantizer (`quantize`, `Raster::to_indexed`, `QuantizeOptions`: up to 256 colours, reserved entries,
  median cut plus refinement, exact colours kept in a stable order when they fit, non-opaque entries first, one
  shared transparent entry) and fixed palettes (`uniform_palette`, `grey_palette`); nearest-palette mapping now
  compares colours with premultiplied alpha.
- Piece 2a1, inflate: a new always-built module `brightkiln::compress` with in-house DEFLATE decoding (stored, fixed
  and dynamic blocks) inside the zlib and gzip wrappers or raw (`Format::Raw`, `Zlib`, `Gzip`, `Auto` to detect the
  wrapper); whole buffers with `inflate` / `inflate_with` (`InflateOptions`: limits, a preset dictionary, every gzip
  member or only the first) or a piece at a time with `Inflater` (`decompress` takes input and output buffers of any
  size and reports a `Progress`; all memory reserved up front) and the `InflateReader` adapter; every header field and
  checksum checked, gzip header fields kept (`GzipHeader`); hostile input never panics and never allocates past
  `Limits` (output size, gzip field size); `CompressError` gives an `ErrorKind` and the byte offset where the problem
  was found; `crc32_update` (moved here from the data module, which now uses it) and `adler32_update`; a fuzz target
  comparing whole and streaming decoding.
- Piece 2a2, deflate: in-house DEFLATE compression in `brightkiln::compress`, raw or inside the zlib and gzip
  wrappers: `deflate` / `deflate_with` for whole buffers (`DeflateOptions`: level 0 stored to 9 smallest, default 6;
  `Strategy::Default`, `HuffmanOnly` or `Rle` for filtered image rows; a preset dictionary for raw and zlib with the
  zlib dictionary id; every gzip header field from `GzipHeader`), a `Deflater` for pieces (`compress` with `Flush::None`,
  `Sync`, `Full` or `Finish`, `reset`, `total_in` / `total_out`, `is_done`; all memory reserved up front) and the
  `DeflateWriter` adapter (`flush` is a sync flush; dropping it unfinished still ends the stream). Hash-chain LZ77 with
  greedy (levels 1-3) or lazy (4-9) matching, blocks split where the statistics change and each written as whichever of
  stored, fixed or dynamic is smallest, and length-limited codes built by package-merge. The output depends only on
  the data, the options and the flush points: the same on every machine, and the same whether the input comes at once
  or in pieces of any size. Tests through the inflater (every level, wrapper and strategy, every piece size, flush
  points that decode mid-stream or restart decoding), a `deflate_roundtrip` fuzz target and an ignored speed and ratio
  bench (`tests/compress_bench.rs`).
- Piece 2b1, PNG decoding: `imaging::png` reads every colour type at every bit depth (grey 1 to 16 bits, RGB, palette,
  grey + alpha, RGBA), interlaced (Adam7) or not, all five row filters, into a `Raster` (bit depths below 8 scaled to
  8 bits exactly, 16-bit samples native-endian, a tRNS colour key becoming an alpha channel, palettes kept as indexed
  rasters with their tRNS alpha or expanded to RGBA with `expand_palette`, a gamma of 1.0 tagging the raster linear).
  `decode`, `decode_reader` and the streaming `PngDecoder` (pieces of any size; the compressed image data is
  decompressed row by row and never held whole) give a `Decoded` with the raster, its `ImageMeta`, the `PngHeader`,
  warnings and the count of bytes after the end; `probe` reads only the header. Metadata (new `ImageMeta` beside the
  raster, shared with later codecs): gamma, chromaticities, sRGB intent, ICC profile (decompressed), Latin-1 and
  UTF-8 text (compressed or not), density, time, EXIF, significant bits, background and unknown ancillary chunks with
  their place in the file. EXIF orientation is applied on load (`apply_orientation`; the tag is then set to 1) with
  the new `Raster::orient` and `Orientation`. Every chunk's CRC is checked: damage to the image is an error, damage
  elsewhere (bad or misplaced ancillary chunks, data after IEND, a missing IEND) a warning unless `strict`;
  `allow_partial` keeps an image whose data ends early. `ImagingError` gains `offset` (shown as "at byte N"), and
  `Limits` gains `max_chunk` and `max_metadata`. Animated PNGs give their default image with a warning (frames come
  with GIF in piece 4). Tests on generated files of every kind and on damaged files, cross-checks with files from
  another encoder, and a `decode_png` fuzz target comparing whole and streaming decoding.
- Piece 2b2, PNG encoding: `png::encode`, `encode_with` (with an `ImageMeta`) and `encode_to` (into any writer, chunk
  by chunk) with `EncodeOptions`: `OutputDepth` (`Auto` keeps 8 and 16 bits and writes floats at 16 bits, `Eight`,
  `Sixteen`), `space` (floats are written as sRGB unless `Some(Linear)`), `dither`, `reduce`, `Filter` (none, sub, up,
  average, Paeth or adaptive per row), `Compression` (`Fast` Huffman only, `Default` level 3, `Small` trying
  filters, levels and palette forms for the smallest file, `Custom`), Adam7 `interlace`, `idat_size`, `keep_unsafe_chunks` and
  `write_color_tag`. Lossless reduction picks the form with the fewest raw bytes: 16-bit samples that fit 8 bits, grey
  for equal channels, a tRNS colour key or no alpha where every pixel allows it, grey at 1, 2 or 4 bits, a palette of
  up to 256 colours (non-opaque entries first so tRNS stays short; never for linear rasters); indexed rasters keep
  their palette, trimmed of unused entries at the end, unless another form is strictly smaller. Decoding gives back
  the same samples (the same colours for indexed rasters). Metadata is written in a fixed chunk order: colour
  information following the space written, significant bits and the background colour converted to the colour type
  chosen (left out when they cannot be written exactly), orientation written into EXIF (a minimal EXIF block when
  there is none), Latin-1 and UTF-8 text compressed or not, unknown chunks in their place when safe to copy; keys,
  names, text and chunk names are checked. The output is the same, byte for byte, for the same input and options on
  every machine. Tests through the decoder for every mode, depth and option, metadata round trips, a cross-check with
  another decoder, every error message, a `png_roundtrip` fuzz target and an ignored speed and size bench
  (`tests/imaging_png_bench.rs`).
- Piece 2c1, JPEG decoding (sequential): `imaging::jpeg` with `decode`, `decode_reader`, a streaming `JpegDecoder`
  (`feed`/`finish`, errors sticky, the same result for pieces of any size: an MCU that runs out of input is decoded
  again once more arrives) and `probe` (headers up to the first scan). Baseline and extended Huffman files, 8 and 12
  bits, 1, 3 or 4 components with any sampling factors 1 to 4 (ratios that are not whole numbers included),
  interleaved and one-component scans, restart intervals. Integer arithmetic only: an inverse DCT within the IEEE 1180
  accuracy limits, linear upsampling with exact rational weights (or nearest), YCbCr with 16-bit fractions, so every
  machine gives the same pixels. `JpegHeader` (`Process`, `Coding`, `JpegColor`, `Component`), `DecodeOptions`
  (`cmyk: CmykOutput` RGB by the plain ink formula or `Keep`, `upsampling: Upsampling`, `allow_partial`, `strict`,
  `keep_metadata`, `apply_orientation`, limits). Colour: an APP14 colour-transform segment first, then JFIF, then
  'R','G','B' component ids; CMYK stored inverted when marked so. 12-bit files give 16-bit rasters. Metadata: JFIF or
  EXIF density, EXIF (orientation applied), an ICC profile reassembled from its APP2 chunks, XMP as text, comments,
  other APPn segments in the new `ImageMeta::jpeg_segments` (`RawSegment`). Damage inside the image data is an error,
  or with `allow_partial` a warning and decoding resumes at the next restart marker (blocks that could not be read are
  mid grey); damage outside it is a warning, or an error when strict. A baseline file without Huffman tables uses the
  standard ones. New `Mode::Cmyk` (ink, a storage mode converted through RGB by the same formula; PNG and PNM write it
  as RGB). Tests with a test-side writer (optimal or standard tables, every colour, sampling and precision) against a
  float reference, pieces against whole files with damage, every message, a cross-check with another decoder, and a
  `decode_jpeg` fuzz target.
- Piece 2c2a, progressive JPEG decoding: Huffman-coded progressive files (8 and 12 bits) with DC first and refinement
  scans (interleaved or not), AC first scans with end-of-band runs and AC refinement scans with correction bits, in any
  order the standard allows; a progressive file decodes to exactly the pixels of its sequential twin. Scan headers that
  cannot be read (bad spectral selection, an AC scan of several components, bad successive approximation) are errors;
  scans that do not follow the earlier ones (an AC scan before its DC scan, a band coded twice, a refinement that skips
  a bit) and end-of-band runs past their interval or scan are warnings, or errors when strict. Damaged progressive
  data skipped with `allow_partial` keeps what earlier scans gave. `DecodeOptions::max_scans` (default 1000) limits
  files made of a great many scans. `JpegDecoder::snapshot` renders the image decoded so far (for previews, also after
  an error) and `JpegDecoder::scans_done` counts finished scans. Tests with a test-side progressive writer (the usual
  progression and random valid scripts, restarts, every colour, sampling and precision) against sequential twins,
  snapshots after every piece, every message, a cross-check with another decoder; the `decode_jpeg` fuzz target takes
  snapshots too.
- Piece 2c2b1, lossless JPEG decoding: Huffman-coded lossless files (SOF3) with 2 to 16 bits per sample, 1, 3 or 4
  components with any sampling, predictors 1 to 7, any point transform and restart intervals decode exactly (integer
  only, whole or in pieces, with snapshots). Samples of up to 8 bits come out 8-bit and deeper ones 16-bit, widened
  by repeating their bits; `significant_bits` gives the precision less the point transform when that is not the
  whole depth. Damaged samples are mid grey. New errors: "predictor 0 is only for hierarchical files", "predictor N
  is not valid", "a lossless scan's Se must be 0", "point transform N is not valid for P-bit precision", "N-bit
  precision is not supported for lossless JPEG (2 to 16 bits)", "bad lossless difference category N"; soft: "a
  lossless scan's Ah is not 0 (ignored)" and "lossless samples out of range were clamped". SOFB now reports
  arithmetic coding as not supported yet. YCbCr conversion uses 64-bit products.
  Tests: a test-side lossless writer (every predictor, precision 2 to 16, colour, sampling, point transform and
  restart interval) checked sample for sample, random files whole and in pieces with snapshots, damaged intervals,
  every message.
- Piece 2c2b2, DNL markers and scaled JPEG decoding: a frame height of zero set by a DNL marker after the first
  scan works for sequential, progressive and lossless files: the first scan's rows grow as they arrive (within
  `max_height`, `max_pixels` and 65535 rows), the scan ends at padding on a row boundary, and the header says 0 and
  `snapshot` gives `None` until the height is known. A missing DNL, or one asking for more rows than were decoded, is
  damage (with `allow_partial`: the decoded rows, or the missing rows mid grey); one short of the decoded rows is a
  warning and drops the extra rows. New errors: "the frame's height is zero and no DNL marker follows the first
  scan", "the DNL marker's height N needs more rows than the first scan decoded (M)", "the DNL marker must follow
  the first scan", "the DNL segment's length is not 4", "the DNL marker's height is zero", "the image data goes past
  65535 rows"; soft: "the DNL marker's height N is short of the decoded rows (M); the extra rows were dropped". The
  old "a height of zero (set later by a DNL marker) is not supported" is gone. `DecodeOptions::scale` with
  `Scale { Full, Half, Quarter, Eighth }` (`divisor()`) decodes at reduced size with 4 x 4, 2 x 2 and 1 x 1 integer
  inverse transforms on each block's lowest frequencies (1 x 1 is the block mean exactly), output `ceil(size / d)`,
  orientation after scaling, snapshots included; lossless files ignore it. Tests: DNL twins of every kind of file
  (whole, in pieces, snapshots, probe), every DNL problem, scaled output against a float reference (an eighth
  exactly), eighth-size previews from a progressive file's DC scans; the fuzz target covers the scales.
- Piece 2c3a1, arithmetic-coded sequential JPEG decoding (SOF9, 8 and 12 bits): the standard's adaptive binary
  arithmetic decoder (probability estimation state machine, renormalization, byte stuffing, zeros supplied at a
  marker) and its DC and AC coding models, written in-house in `jpeg/arith.rs`. The decoder's registers are a Copy
  state and the statistics roll back through a journal, so an MCU that runs out of input is decoded again later and
  pieces of any size give the same result; restart intervals reset the statistics. DAC segments set the conditioning
  (DC bounds L and U, AC Kx; defaults 0, 1, 5), are checked in every file, and may come before the frame header.
  Up to 4 bytes a coder leaves unread before the marker that ends its data are not junk. The header reports
  `Coding::Arithmetic`. New errors: "the DAC segment's length is not a multiple of 2", "a DAC segment's table class
  N is not 0 or 1", "arithmetic conditioning table N is past 3", "DC conditioning bounds L l, U u are not valid (0
  <= L <= U <= 15)", "AC conditioning Kx k is not valid (1 to 63)", "an arithmetic-coded magnitude is too large", "an
  arithmetic-coded zero run goes past the end of its band"; until piece 2c3a2, "arithmetic-coded progressive JPEG
  is not supported yet", "arithmetic-coded lossless JPEG is not supported yet" and "a height of zero (set later by a
  DNL marker) is not supported yet in arithmetic-coded files" replace the old single message. The test-side JPEG
  writer moved to tests/jpeg_writer/ (shared by the JPEG tests) and gained an arithmetic encoder; tests in
  tests/imaging_jpeg_arith.rs: arithmetic twins equal their Huffman twins bit for bit (every colour, sampling,
  precision, conditioning, restarts, stripped or kept trailing zeros; whole, in pieces, with snapshots, strict),
  DAC problems, coding errors, damage and truncation.
- Piece 2c3a2, arithmetic-coded progressive (SOF10) and lossless (SOF11) JPEG decoding, and arithmetic-coded files
  whose height comes from a DNL marker. Progressive scans follow the same order rules, `max_scans` and snapshots as
  Huffman ones, with statistics reset at each scan and restart interval: DC first and refinement scans, AC first
  scans and AC refinement scans (end-of-block decisions only past the last coefficient already non-zero, correction
  bits, newly non-zero coefficients with a fixed-estimate sign), rolled back cleanly when input runs out. Lossless
  scans use the standard's two-dimensional conditioning: 25 contexts from the classes of the left and upper samples'
  differences (zero at column 0, on the first line and across a restart interval's start) and two magnitude sets
  chosen by whether the upper difference is large; a DC/lossless table now has 158 statistics bins. While the height
  waits on a DNL marker, an arithmetic-coded first scan is buffered until the marker after it arrives: a DNL marker
  sets how many rows the scan holds, any other marker (or the end of the file) ends it at the first row start where
  the data has reached it, giving the usual missing-DNL error or, with `allow_partial`, the decoded rows. Whole and
  pieces give identical results. The three interim "not supported yet" messages are gone. The test writer gained
  `arith_prog`, `arith_lossless`, lossless and refinement encoding in `ArithW`, and arithmetic frames in `with_dnl`;
  new tests: progressive twins (standard and random scripts) and lossless twins (every predictor, point transform
  and precision 2 to 16) under every DAC kind with trailing zeros stripped and kept, DNL twins and problems, scaled
  output against the twins and the reference, damage, and proptests for each process. Checked outside the
  repository against libjpeg-turbo 2.1.5: its arithmetic progressive, restart and sequential transcodes of our files
  and its `cjpeg -arithmetic -progressive` output decode exactly like its Huffman versions, and its `djpeg` reads
  our arithmetic files exactly like their Huffman twins.
- Piece 2c3b, JPEG render threads and wrap-up: `DecodeOptions::threads` (0, the default, is one per core) runs the
  rendering, in `finish` and `snapshot` alike (inverse transforms at every scale, upsampling, colour conversion,
  lossless output), on the piece-1b `Runner`: planes are cut into fixed bands of 16 block rows per component and the
  raster is built tile by tile, so the pixels are the same for every thread count; images of fewer than 65536 stored
  samples render on one thread. Reading the entropy-coded data stays single-threaded and streaming.
  `JpegDecoder::with_cancel` takes a flag that stops the next `feed` and any render in progress with
  `ErrorKind::Cancelled` (sticky, like other errors). The `imaging::jpeg` module docs were rewritten as one guide
  (reading, output, processes, damage, threads), the `imaging` module docs now name JPEG decoding, PNG encoding,
  CMYK and the thread rule, and `JpegHeader::precision` gives the lossless range. Tests in
  tests/imaging_jpeg_threads.rs: every process, Huffman and arithmetic, every scale, CMYK kept and converted, YCCK,
  odd and nearest sampling, 12 and 16 bits, damaged and cut files and snapshots taken while feeding give the same
  pixels for 1, 2, 3, 4, 7 and all threads; cancelling before, during and after feeding. An ignored bench
  (tests/imaging_jpeg_bench.rs): a 6-megapixel photo-like image as baseline, progressive, 12-bit, lossless and
  arithmetic files, one thread against all cores, whole against 64 KiB pieces (reading and render timed apart), and
  every scale.
- Piece 2c, JPEG decoding, in all: `imaging::jpeg` reads every non-hierarchical JPEG process in-house, sequential
  (baseline and extended), progressive and lossless, each Huffman- or arithmetic-coded, at 2 to 16 bits, with 1, 3
  or 4 components and any sampling, from whole files or pieces of any size (with previews of the image so far), at
  full size or reduced by 2, 4 or 8, heights from DNL markers, metadata (density, EXIF with the orientation applied,
  ICC, XMP, comments, other segments), a real `Mode::Cmyk` for ink, and damage either refused or skipped to the next
  restart marker. Integer arithmetic throughout, so pixels are the same on every machine, for every way of feeding
  the file and every thread count. Checked against a float reference, against Huffman twins for every arithmetic
  file and against libjpeg-turbo, and fuzzed whole against pieces.
- Piece 2d, faster arithmetic-coded JPEG reading and no `image` crate in the library. The arithmetic decoder looks
  up each estimate's Qe and both next estimates in one table, decodes decisions inline, renormalizes several bits at
  a time and reads ordinary bytes on a fast path; the rollback journal stays (profiling showed it costs about 1%).
  Reading arithmetic-coded data is about a quarter faster for sequential files and a sixth for progressive ones on
  the bench; pixels, errors, warnings and byte positions are unchanged (checked against the previous decoder with
  60 000 fuzzed files, whole and in pieces). Surfaces now load from files through `imaging::png` and
  `imaging::jpeg` (`imageio::decode`, `bk_surface_load`, `bk.image.load`): the limits stay at 16384 pixels a side
  and 2^27 in all, errors start with "PNG:" or "JPEG:" (or say the bytes are neither), and `encode_png` writes with
  `png::encode`, so files may be smaller (palette or grey forms) and their bytes differ, with the same pixels.
  Changes for C and Python: 12-bit, lossless, arithmetic-coded and CMYK/YCCK JPEGs now load; the EXIF orientation
  is applied; JPEG pixels can differ by a few levels from before (a different decoder); 16-bit images of 2^26 to
  2^27 pixels, refused before, now load; a PNG tagged as linear still keeps its stored values. The `image` crate is
  now a dev-dependency only, for tests that cross-check the codecs against an independent decoder and encoder. New
  tests in tests/imageio.rs.
- Piece 2, codecs I, in all: in-house DEFLATE, zlib and gzip (`brightkiln::compress`), PNG reading and writing with
  metadata, and JPEG reading of every non-hierarchical process with render threads, all streaming and bounded by
  `Limits`; surfaces load and save through them, and the library no longer depends on the `image` crate.
- Piece 3a, filters: `imaging::filter` with `convolve` (`Kernel`, separable or not, any anchor, bias),
  `gaussian_blur` (exact up to σ 8, `GAUSSIAN_EXACT_MAX_SIGMA`, then a 3-pass extended box cascade matching σ²
  exactly; `BlurMethod`), `box_blur`, `sharpen`, `unsharp_mask` (amount, σ, threshold), `detect_edges` (Sobel,
  Scharr, Laplacian; magnitude plus optional direction), `add_noise` (Gaussian, uniform, salt and pepper; seeded by
  position, stable across versions), `median` and `morphology` (dilate, erode, open, close; square, disk or custom
  `Shape`; any `Channels`). Each takes an options struct with a shared `FilterOptions` (`Edge`, `Light`, dither,
  threads, cancel) and returns a new raster in the input's format (indexed and CMYK come back as RGB or RGBA). Blurs
  and sharpening work in linear light with premultiplied alpha by default; edges, noise, the median and morphology on
  stored values; the median and morphology are exact. Results are bit-identical for every thread count. In-house
  `atan2` and cosine join the deterministic maths.
- Piece 3a-perf, a faster filter read/write path with results unchanged byte for byte: 8-bit, 16-bit and float
  grey, grey + alpha, RGB and RGBA tiles decode straight into working floats (premultiplied in the same pass) and
  encode straight back, ordered dither included; separable filters and morphology's open and close keep their
  intermediate pass as plain float tiles; the 8- and 16-bit median works on stored codes, with a sorting network for
  the 3 x 3 square and a serpentine walk for the histogram. The filter bench gains a σ 0 Gaussian row (the bare read
  and write) and median radius 1 rows at 8, 16 and 32 bits.
- Piece 3b1, resizing: `imaging::resample` with `resize`, `resize_by` and `crop_subpixel`, taking a `Resize` (a
  `Sampler`: nearest, bilinear, Catmull-Rom, Mitchell, Lanczos 3 by default, or box/area; an optional sub-pixel source
  window that may reach past the edges; and the shared `FilterOptions`). Shrinking widens the kernel by the scale
  factor; two separable float passes run in linear light with premultiplied alpha by default and write back through
  the filters' direct path, dither included. Nearest is an exact pick that keeps every format, indexed included; scale
  1 at a whole-pixel offset is an exact copy with any kernel; box by 2 is the mean of each 2 x 2 block. New
  `Raster::crop` and `Raster::pad` (whole pixels, through any `Edge`). Results are bit-identical for every thread
  count. The kernels are checked against numpy and scipy (python/tests/test_resample_reference.py, through
  examples/resample_reference.rs); new tests in tests/imaging_resample.rs and a resize bench.
- Piece 3b2, affine transforms: `resample::Affine` (a 2 × 3 source-to-output matrix with `IDENTITY`, `translate`,
  `scale`, `rotate` (clockwise on screen, exact at quarter turns), `rotate_about`, `shear`, `flip_h`, `flip_v`, `then`,
  `inverse`, `apply` and `bounds`), `transform` with a `Transform` (sampler, `Frame` — `Fit`, `Same` or a `Rect` — and
  `FilterOptions`, edge `Transparent` by default) and `rotate` about the centre. Each output centre maps back through
  the inverse; the 2D window weighs `k(e₁)·k(e₂)` with `e = B·d` from the SVD of the linear part, stretched along
  directions that shrink so nothing aliases, kernel values from a fixed 4096-step table; pixels whose window lies
  wholly outside a colour edge are that colour exactly. Nearest is an exact pick in every format (indexed converted
  only when a pick may fall outside a colour edge). Quarter turns, mirrors and transposes at whole-pixel offsets are
  lossless byte moves (format kept, no dither; the identity is an exact copy with any kernel), and axis-aligned scales
  run as `resize` of the turned image. New `Raster::rotate90`, `rotate180`, `rotate270`, `flip_horizontal` and
  `flip_vertical`. A box resize by whole factors on stored 8- and 16-bit values without dither is now computed in
  integers: the exact rounded mean (halves up; colour weighted by alpha), which changes 3b1's results only at exact
  ties. The sRGB encoding step shared by filters and resampling takes one step per value at 8 bits (results
  bit-identical). Checked against a numpy reference and `scipy.ndimage.affine_transform`; new tests in
  tests/imaging_transform.rs and rotation rows in the resample bench.
- Piece 3c1, colour adjustments and histograms: a new `imaging::adjust` module of point operations, each a function
  with an options struct holding an `AdjustOptions` (light, dither, threads, cancel): `brightness_contrast`,
  `exposure` (stops, linear light by default), `gamma`, `levels` (per channel and master `Level`s, alpha, clip),
  `curves` (Fritsch–Carlson monotone cubics, straight beyond the ends), `hsl` (hexcone), `vibrance`,
  `color_balance` (shadows / midtones / highlights, keeping luma), `white_balance` (Planckian temperatures and tint
  or picked gains, linear light by default), `invert`, `threshold`, `posterize`, `greyscale` with weights,
  `channel_mixer` (4 × 5), and `set_alpha`, `multiply_alpha`, `alpha_to_grey`, `alpha_from_grey`. Everything but
  exposure and white balance works on the stored values by default. Colour stays straight and alpha passes through
  bit for bit; indexed images change their palette and stay indexed (unless dithered); CMYK comes back as RGB.
  Neutral settings return the input's tiles; channelwise adjustments on 8- and 16-bit images run through per-code
  tables made by the float path itself, so both give the same bytes. `histogram` (per code at 8/16 bits, binned
  floats with below / above / NaN, optional luma, transparent pixels optionally left out), and `auto_levels`,
  `auto_contrast` (with their `_settings`) and `equalize` (per channel or by luma) built on it. Checked against a
  numpy reference (examples/adjust_reference.rs, python/tests/test_adjust_reference.py) in both lights, with and
  without alpha; new tests in tests/imaging_adjust.rs and a new bench, tests/imaging_adjust_bench.rs.
- Piece 3c2, blend modes and compositing: a new `imaging::composite` module. `composite(dst, src, &Composite)` puts
  a source at a whole-pixel offset (negative allowed, clipped) with a `PorterDuff` operator (clear, source,
  destination, over, destination over, in, destination in, out, destination out, atop, destination atop, xor,
  lighter; bounded to the source's rectangle), a `BlendMode` (normal, multiply, screen, overlay, darken, lighten,
  colour dodge / burn, hard / soft light, difference, exclusion, add, subtract, divide, and the non-separable hue,
  saturation, colour and luminosity with `luma_weights`: Rec. 709 by default, `LUMA_W3C` to match browsers), an
  opacity and an optional coverage `Mask` (own offset; alpha, grey or luma channel); `blend` for same-size images.
  Stored values by default, linear light per call; alpha premultiplied internally; the source converted as
  `convert` would; destinations without alpha store the premultiplied result; indexed and CMYK destinations come
  back as RGB(A). Tiles the source does not touch are shared with the destination; pixels with zero coverage or a
  fully transparent source keep their bytes, and opaque normal over copies the source's converted codes exactly.
  Checked against a numpy reference (examples/composite_reference.rs, python/tests/test_composite_reference.py);
  new tests in tests/imaging_composite.rs and bench rows. `adjust::histogram` now counts 8- and 16-bit codes and
  palette indices directly (identical counts, tests/imaging_histogram_codes.rs).
- Piece 4a, one way in and out, BMP and QOI: `imaging::Format` with `Format::detect` (by content: PNM, PNG, JPEG,
  BMP, TIFF, QOI, WebP, GIF; TIFF, WebP and GIF are recognized and read in later pieces), `imaging::decode` / `open`
  (`OpenOptions`: limits, orientation, metadata, strict, partial, palette expansion, a file-size limit) giving
  `Opened { raster, meta, format, warnings }`, and `imaging::encode` / `save` by `EncodeOptions` (PNM, PFM, PNG, BMP,
  QOI; `for_path` from the extension; `save` writes a temporary file and renames it). New `imaging::bmp`: reads
  every common BMP (OS/2 1.x and 2.x and Windows headers up to V5; 1/2/4/8-bit palettes, RLE4/RLE8 with skipped
  pixels transparent, 16/32-bit with default layouts or bit fields of any width including alpha, 24-bit, PNG/JPEG
  inside; top-down and bottom-up; density, V5 ICC profiles and the sRGB intent) and writes 1/4/8-bit palette,
  24-bit and 32-bit files with metadata. New `imaging::qoi`: reads and writes QOI exactly (colour-space flag as the
  raster's colour space). Fuzz targets decode_bmp and decode_qoi, mutation and limit cases in
  tests/decode_robust.rs, cross-checks against `image` (its `bmp` and `qoi` features added to the dev-dependency),
  tests/imaging_bmp.rs, imaging_qoi.rs, imaging_file.rs, and tests/imaging_codecs_bench.rs. ROADMAP: Type I (own
  text engine) is 0.35.0; Type II (0.37.0), Type III (0.51.0), a font editor (0.52.0) and Web Kiln (0.53.0) added.
- Piece 4b1, TIFF reading: a shared LZW core (private, for TIFF now and GIF later: one string table set by the
  variant, the bit reader passed in). New `imaging::tiff` (`probe`, `pages`, `decode`, `decode_page`,
  `DecodeOptions`, `Decoded`, `PageInfo` with `Compression`, `Photometric`, `SampleFormat`, `Predictor`, `Layout`):
  both byte orders, classic and BigTIFF, strips and tiles, planar configuration 1 and 2; grey 1/2/4/8/16-bit
  (WhiteIsZero and BlackIsZero), palette 1/2/4/8-bit, RGB(A) 8/16-bit, 32-bit float grey and RGB(A), CMYK (InkSet
  1) into `Mode::Cmyk`; associated alpha un-premultiplied, unspecified extra samples as unassociated alpha with a
  warning; compression none, PackBits, LZW (also old-style), Deflate (8 and 32946), horizontal predictor (8/16/32-bit)
  and floating-point predictor, FillOrder 2; strips and tiles decoded in parallel (the same result for any thread
  count); ICC, XMP, resolution, orientation, description / artist / software / copyright text, DateTime and the
  EXIF and GPS directories (rebuilt as a standalone EXIF block) as metadata; every offset and count checked,
  limits before allocation, damage with byte offsets, `allow_partial` keeping what decoded. `imaging::decode` /
  `open` read TIFF (`OpenOptions::page` picks the page). CCITT and JPEG compression come in 4b2. Fuzz target
  decode_tiff, mutation and limit cases in tests/decode_robust.rs, tests/imaging_tiff.rs (fixtures from
  tests/support/tiff_fix.rs, cross-checks against `image`, its `tiff` feature added to the dev-dependency), and
  TIFF rows in tests/imaging_codecs_bench.rs.
- Piece 4b2, TIFF CCITT and JPEG: `imaging::tiff` reads CCITT bilevel data (1-bit grey, WhiteIsZero or
  BlackIsZero, as 8-bit 0/255): Modified Huffman (compression 2), Group 3 1D and 2D (3: T4Options, optional EOLs
  before 1D rows, fill bits, RTC) and Group 4 (4, EOFB optional); uncompressed mode refused at its option tag; a
  damaged row ends its strip or tile (earlier rows kept). And new-style JPEG (7) through the in-house JPEG decoder:
  abbreviated streams with JPEGTables spliced in front, strips and tiles, YCbCr (the frame's subsampling, a
  disagreeing YCbCrSubsampling tag a warning), RGB, grey and CMYK (ink; Adobe-inverted data turned back), the
  colours forced from PhotometricInterpretation through a crate-private hook in `jpeg`, frames larger than their
  unit cut (up to whole MCUs), errors with the byte in the strip or the JPEGTables value; 12-bit, planar and
  extra-sample JPEG refused. 1-bit grey rows convert eight pixels at a time. No public API change. Tests:
  tests/imaging_tiff_ccitt.rs (a test-side G3/G4 encoder in tests/support/tiff_fix.rs, libtiff-made files in
  tests/support/tiff_libtiff_fax.rs), tests/imaging_tiff_jpeg.rs (pixels bit-identical to `jpeg::decode` of each
  strip made standalone; libtiff-made files in tests/support/tiff_libtiff_jpeg.rs; `image` cross-check on grey and
  RGB pages), CCITT and JPEG bases in tests/decode_robust.rs, G4 and JPEG rows in tests/imaging_codecs_bench.rs.
- Piece 4c, TIFF writing: `tiff::encode` (one page) and `tiff::encode_pages` (several, each with NewSubfileType 2
  and PageNumber) with `tiff::EncodeOptions` (compression, Deflate level, predictor, `EncodeLayout`, byte order,
  `BigTiff`, reduce, threads). Grey, grey + alpha, RGB, RGBA at 8/16 bits and 32-bit float, CMYK 8/16 (InkSet 1),
  unassociated alpha (ExtraSamples 2); indexed rasters as palette pages at the fewest of 1/2/4/8 bits (a palette
  with alpha written as RGBA); with `reduce` 8-bit grey at 1/2/4 bits when its values allow (bilevel at 1 bit).
  Integers written as sRGB and floats as linear light (other spaces converted first), as the decoder reads them.
  Compression none, PackBits, LZW (a crate-private encoder in `imaging::lzw`), Deflate (`compress`) and CCITT
  Group 4 for 1-bit pages (a crate-private encoder in `tiff::ccitt`); horizontal and floating-point predictors
  chosen by default; strips of about 64 KiB, set rows, or tiles (multiples of 16); chunky only; little- or
  big-endian; BigTIFF chosen when the file would pass 4 GiB, or forced; strips and tiles compressed in parallel
  (the same bytes for any thread count). Metadata out as 4b1 reads it: ICC, XMP, resolution, orientation, the four
  text tags, DateTime, Make/Model and the EXIF (with interoperability) and GPS directories from `ImageMeta::exif`
  (values turned to the file's byte order). `imaging::EncodeOptions::Tiff`, `Format::Tiff.can_encode()` and
  `EncodeOptions::for_path("x.tif" / "x.tiff")` write TIFF (the asserts that TIFF saving fails in
  tests/imaging_file.rs and tests/imaging_tiff.rs changed). Tests in tests/imaging_tiff_encode.rs (every mode,
  compression, layout, byte order and BigTIFF; `image` on the chunky 8/16-bit files), fuzz target tiff_roundtrip,
  encode columns and sizes for the TIFF rows in tests/imaging_codecs_bench.rs. QOI decoding reworked (pixels as
  `u32` with byte-lane adds, one dispatch per op, straight into tile storage; results bit-identical).
- Piece 4d1, lossless WebP reading: a new module `imaging::webp` with `probe` (`WebpHeader`: size, lossless,
  extended, alpha, animated, frames) and `decode` (`webp::DecodeOptions`: limits, orientation, metadata, palette
  expansion, strict, partial, threads; `webp::Decoded`). The RIFF container (chunk sizes checked against the file and
  the RIFF size, odd sizes padded, `VP8X` flags cross-checked against the chunks as warnings) and every VP8L feature,
  in-house from RFC 9649: an LSB-first 64-bit bit reader, simple and normal prefix codes with two-level tables built
  into one arena (`compress`'s canonical-code count shared through a new crate-private `huffman::canon`), the meta
  prefix-code image (unused groups checked but not kept), the colour cache, LZ77 with the 120 short distance codes,
  copies as spans, and the four transforms undone in reverse order (all 14 predictor modes, 14 and 15 as black with a
  warning, as libwebp does; colour transform; subtract green; colour indexing at 1, 2, 4 and 8 bits per pixel).
  8-bit sRGB out: RGBA when the stream's alpha_is_used hint is set, RGB otherwise; images whose last transform to
  undo is colour indexing come out as `Mode::Indexed` (palette padded with transparent black up to the highest index
  used; `expand_palette` for RGBA). From `VP8X` files: ICCP, EXIF (orientation applied, resolution read) and XMP;
  animated files give their first frame on a transparent canvas with a warning; lossy (`VP8 `) files are a Format
  error until 4d2. The predictor runs row by row, the other transforms and the tile filling by bands (the same result
  for any thread count); limits checked for the image, every sub-image and the prefix-code tables. `Format::WebP`
  can be decoded by `imaging::decode` / `open`. Bit-identical to libwebp 1.3.2's dwebp on a 1,875-file corpus made
  with cwebp, webpmux and img2webp (outside the repo; small files kept in tests/support/webp_libwebp.rs). Tests in
  tests/imaging_webp.rs with a test-side VP8L writer (tests/support/webp_fix.rs), WebP bases in
  tests/decode_robust.rs, fuzz target decode_webp, WebP rows in tests/imaging_codecs_bench.rs; `image`'s `webp`
  feature added to the dev-dependency for cross-checks.
- Piece 4d2, lossy WebP reading: `imaging::webp::decode` reads `VP8 ` chunks (simple files, `VP8X` files with an
  optional `ALPH` chunk, lossy first frames of animated and mixed files), in-house from RFC 6386 and RFC 9649 and
  bit-identical to libwebp 1.3.2's `dwebp`: VP8 key frames (frame tag and header, libwebp's boolean decoder with its
  end-of-data rule, segments with map and absolute or delta values, the simple and normal loop filters with
  sharpness and mode/reference deltas, 1/2/4/8 token partitions, quantizer deltas, coefficient probability updates,
  skipped macroblocks, all intra modes with libwebp's edge values, the inverse WHT and DCT; an inter frame is a
  Format error), each macroblock row filtered right after it is reconstructed (prediction reads the unfiltered
  samples kept aside), then YUV 4:2:0 to RGB by bands through the `Runner` with libwebp's fancy upsampling and
  integer conversion (no dithering; the same result for any thread count); `ALPH` raw or VP8L-compressed (through
  `vp8l::stream`, the green channel taken by a new `transform::plane`, `render` sharing its row code) with libwebp's
  horizontal, vertical and gradient unfilters, alpha straight. New option `DecodeOptions::fancy_upsampling`
  (default true; false is `dwebp -nofancy`). The last `ALPH` before the image is used, as libwebp does (a second one
  is a warning). Damage: VP8 partition sizes past the chunk are a warning; with `allow_partial` the macroblock rows
  decoded before damage are kept (the rest zero) and damaged alpha levels leave the rest of the alpha opaque, else
  both are errors. Bit-identical to dwebp (and `dwebp -nofancy`) on a 1,290-file corpus (cwebp `-q`, `-m`,
  `-segments`, `-f`, `-sharpness`, `-strong`/`-nostrong`, `-sns`, `-pass`, `-af`, `-sharp_yuv`, the presets and the
  alpha options on sizes from 1 x 1; img2webp `-lossy` and `-mixed`; outside the repo; small files added to
  tests/support/webp_libwebp.rs as `LOSSY`). Tests in tests/imaging_webp_lossy.rs with a test-side VP8 writer
  (tests/support/webp_vp8_fix.rs: a boolean encoder, a key-frame writer and its own RFC-style reconstruction, a
  small closed-loop encoder, `ALPH` chunks); image-webp 0.1.3 checked: its alpha matches, its colour only on the
  smallest images. Lossy and ALPH bases in tests/decode_robust.rs, lossy rows in tests/imaging_codecs_bench.rs.
- Piece 4e, lossless WebP writing: `imaging::webp::encode` / `encode_with_stats` (and `imaging::encode` /
  `save` through the new `EncodeOptions::WebP`) write simple `VP8L` files, or `VP8X` files with `ICCP`, `EXIF`
  (orientation set in it as the PNG encoder does) and `XMP ` when there is metadata, in-house from RFC 9649. New
  `webp::EncodeOptions` (`effort` 0 to 9, default 6, in the spirit of `cwebp -lossless -z`; `exact`, default off;
  `reduce`, default on; `write_icc` / `write_exif` / `write_xmp`; `threads`), `EncodeStats` and `TransformKind`.
  RGB(A) 8-bit as is, grey as RGB(A), indexed rasters through colour indexing with their own palette and indices,
  other depths, linear light and CMYK converted to 8-bit sRGB; the alpha_is_used hint from the pixels (an all
  opaque RGBA raster decodes as RGB, at most 256 colours as indexed unless `reduce` is off). The stream: subtract
  green, the predictor (all 14 modes chosen per block against the image's running histograms), the cross-colour
  transform (multipliers searched per block), colour indexing with pixel bundling, each kept only when it pays and
  chosen by an entropy estimate (at effort 9, several sets encoded and the smallest kept); LZ77 with a hash-chain
  match finder, runs and a cost-model parse (shortest path), the 120 short distance codes; the colour cache size
  chosen by estimate; the meta prefix image with histograms clustered (entropy bins, best-pair merges, each block
  remapped); length-limited canonical codes through `compress::huffman` with run-friendly smoothing where smaller,
  simple 1-2 symbol codes, trimmed code-length lists. Analysis by bands through the `Runner` (the same file for
  any thread count); `transform::predict_any` shares the decoder's predictors. Every file of a 36-image corpus
  (photos, palette art, screenshot, alpha gradient and cut-outs, 1 x 1 to 1500 x 1000, every input mode) at every
  effort, `exact` on and off, decodes to the input with dwebp 1.3.2, our decoder and image-webp 0.1.3, and is
  accepted by webpinfo; total size against `cwebp -lossless -z N` (`-exact` likewise) from -1.6% (effort 0) to
  +1.6% (effort 9), +0.1% at the default. Tests in tests/imaging_webp_encode.rs, an encoding case in
  tests/decode_robust.rs, fuzz target webp_roundtrip, WebP encode rows in tests/imaging_codecs_bench.rs.
- Piece 4e2, faster WebP decoding, results unchanged: VP8L groups whose green literals and red, blue and alpha
  codes take at most 6 bits together read each literal pixel with one lookup in a packed table (built by the
  general reader over every 6-bit window, so exact by construction); groups whose codes all fit the 8-bit root
  table read without the subtable check (and without refills inside a pixel); the select and clamp predictors
  (modes 11 to 13) run in 16-bit lanes with masks, their left-independent parts a chunk at a time, and the modes
  that don't use the left pixel without a dependency from pixel to pixel; the colour transform in 16-bit
  multiplies (vectorized), colour indexing unpacked per bundle width from a fixed-size table, subtract green and
  colour indexing read the stored row without a copy (indexed output too), RGB output four pixels at a time, the colour cache at a fixed
  size with masked indices, short overlapping back-reference copies element by element. Lossy: the normal and simple loop
  filters skip an edge's arithmetic and write-back when no lane passes the masks, and vertical edges gather and
  scatter their lines with 8 x 8 byte transposes. On the sandbox (callgrind, decode only, 6 MP): cwebp lossless
  photo -28% instructions, palette art -20%, our encoder's photo -28%, the bench's writer-made photo -16% and
  palette art -17%, cwebp lossy photo -15%. Regenerated
  corpora (232 lossless, 270 lossy with fancy and point upsampling, animated first frames, 114 files of our encoder
  at efforts 0, 6 and 9) decode identically before and after, and as dwebp 1.3.2 does. Crate-private, test-only
  path counters and a slow-path switch (`vp8l::fast`); unit tests in vp8l.rs, transform.rs and vp8_filter.rs
  (packed groups at and over the 6-bit limit, a single-symbol code in a packed group, codes of exactly 8 and of 9
  bits, writer streams both ways, every predictor against the scalar one with edge bytes, rows of every width
  class, the transposes).
- Piece 4f1, animations and GIF: `imaging::AnimatedRaster` (a canvas, `AnimFrame`s each a raster in any format
  with its place, `Delay` as a fraction of seconds, `Dispose` none / background / previous and `Blend` source /
  over, `plays` with 0 forever, a background colour, a `still` image for APNG later, metadata), kept as stored and
  composed by `canvases` (one canvas at a time, 8- or 16-bit RGBA, transparent or the file's background, rounded
  "over" or libwebp's integer one) or `compose_frame`; `from_canvases` builds one from pictures, cropped to what
  changed; `validate`. `imaging::gif` reads GIF87a and GIF89a (global and local tables, interlacing, the graphic
  control extension, NETSCAPE2.0 / ANIMEXTS1.0 loop counts, comments, ICC and XMP extensions, the aspect ratio;
  frames cut to the screen, damage read as far as it goes with `soft` warnings and `allow_partial`) and writes
  GIF89a (indexed rasters exactly, others through one palette from all frames with an 8 x 8 ordered dither on
  canvas coordinates, exact local tables when needed or smaller, alpha cut at 128, animations GIF cannot say
  written as their composed canvases), on the shared LZW core (a GIF mode for its encoder). `decode_animated` /
  `open_animated` / `encode_animated` / `save_animated` and `Format::can_animate` in `imaging::file`; GIF is now
  readable and writable through `decode` / `encode` (`EncodeOptions::Gif`); `Limits::max_frames` and
  `max_animation_bytes`; `quantize` takes several frames internally (results unchanged). Our canvases match Pillow
  12.3 on every frame of a 72-file corpus (Pillow and gifsicle 1.94 at every optimization level, local tables,
  lossy, interlaced) and of our encoder's 288 files of it, which giftext also reads. Tests in
  tests/imaging_gif.rs and tests/imaging_anim.rs, GIF cases in tests/decode_robust.rs, unit tests in anim.rs and
  lzw.rs; fuzz targets decode_gif, decode_animation and animation_roundtrip; GIF rows in
  tests/imaging_codecs_bench.rs. Two old assertions change: GIF is no longer "not supported yet" for writing
  (tests/imaging_file.rs `save_and_open`) or reading (`decode_matches_each_codec`).
- Piece 4f2, APNG and animated WebP: `png::decode_animated` (`DecodedAnimation`) reads every frame of an animated
  PNG (`acTL`, `fcTL`, `fdAT`, decoded as they arrive by the streaming decoder in the file's own format: the
  default image as frame 0 or as `AnimatedRaster::still`, delays kept as stored, `num_plays`, `Previous` on frame 0
  read as `Background`; sequence numbers out of order or missing, `acTL` frame counts the file does not have, a
  first `fcTL` that does not match the image, unknown ops and frames past the canvas (cut to fit) are `soft`; a
  damaged later frame ends the animation with a warning). `png::encode_animated` writes one: every frame in one
  IHDR format (palettes merged when the colours used fit 256 entries, otherwise widened to a mode and depth that
  holds each frame), reduction judged over all frames together, the still image or frame 0 (widened to the canvas)
  as the default image (`EncodeOptions::default_image`, `DefaultImage::Auto` / `FirstFrame`), delays as exact or
  nearest 16-bit fractions, `Compression::Small` per frame. `webp::decode_animated` (`DecodedAnimation`) reads
  every `ANMF` frame (lossless, and lossy with `ALPH`), the `ANIM` background and loop count (problems with it
  `soft`; a damaged or misplaced later frame ends the animation with a warning); `webp::encode_animated` writes
  every frame with the lossless encoder, odd offsets widened by a pixel (clear for `Over` frames, from the canvas
  for `Source` ones), and animations WebP cannot say (`Previous` after frame 0, a widened frame cleared over
  pixels that were not clear) from their composed canvases, cropped to what changed. `imaging::decode_animated`
  / `encode_animated` read and write every frame of both (a one-frame animation is now written as APNG or
  animated WebP), and `Format::Png.can_animate()` / `Format::WebP.can_animate()` are true. `OverMath::Libwebp`
  now also does what libwebp's animation decoder does with key frames and with pixels inside a cleared frame's
  rectangle (not blended), so its canvases match libwebp's bit for bit; the still decoders and encoders are
  unchanged (`decode` of APNG and animated WebP files, and still PNG and WebP encodes, are byte-identical to before
  on the corpora). Our canvases match `anim_dump` (webp 1.3.2) and Pillow 12.3 on all 227 frames of a 40-file WebP
  corpus (img2webp, gif2webp over Pillow GIFs, webpmux) and on all 415 frames of our encoder's files, and apngdis
  2.9 on a 27-file APNG corpus (Pillow, apngasm) and on our encoder's files, exactly except where partly clear
  pixels are blended over others (within 1 for one blend; more on two frames of a noise animation where such
  blends build up frame after frame; Pillow draws APNG `OVER` as paste-with-mask, squaring partial alpha, so it is
  a reference only without such pixels); every corpus animation round-trips exactly through both writers
  (146 files), which pngcheck, webpinfo, Pillow, apngdis and anim_dump read. Tests in tests/imaging_apng.rs and
  tests/imaging_webp_anim.rs; APNG and WebP in the animation_roundtrip fuzz target, `decode_animated` in decode_png
  and decode_webp; APNG and animated WebP rows in tests/imaging_codecs_bench.rs. Assertions changed in
  tests/imaging_gif.rs `the_one_way_in_and_out`: PNG and WebP can animate, and PNG animations are written instead
  of "PNG writing of animations is not supported yet".
- Piece 4g1, pipelines: new module `imaging::batch` with `Pipeline` (built with `then` / `push`), `Step` (one
  variant per existing operation, holding that operation's own options: `AutoOrient`, `Orient`, `Rotate`, `Crop`,
  `Pad`, `PadTo`, `Resize`, every filter, every adjustment, `SetAlpha` / `MultiplyAlpha`, `Overlay` for
  watermarks, `Convert`, `Quantize`, `Meta`, `Custom`), `ApplyOptions` (threads, cancel flag, animation limits and
  compose options, replacing each step's own threads and cancel) and `Applied`; `Pipeline::apply` gives exactly
  what the same calls by hand give (each step's hand call is named in its docs, and errors name the step:
  `step 2 (resize): ...`); `Pipeline::apply_animated` runs the steps on composed canvases and rebuilds the frames
  with `AnimatedRaster::from_canvases` (delays, plays, background, metadata kept; the APNG default image through
  `apply`), with `AutoLevels`, `AutoContrast` and `Equalize` measured over every frame together and `Quantize` making
  one palette (crate-private `auto_many` / `equalize_many` in `adjust`, the one-image results unchanged). Helpers
  that resolve against each image's size: `Size` (exact, width, height, fit, fill, long or short edge, scale; sides
  rounded half away from zero), `Region` (pixels, fractions, aspect), `Anchor` (nine places), `Overlay` /
  `OverlayScale` (`Overlay::place`), `MetaEdit` / `MetaParts`, `CustomStep`. New `imaging::auto_orient` (the
  orientation loading applies, for an image loaded without it; equal to loading with it for PNG, WebP and TIFF in
  every orientation) and `imaging::probe` / `Probe` (format, stored size, decoded bytes per pixel, animation and frame
  count from the header alone, all formats). Tests in tests/imaging_batch.rs (every step against its hand call on
  8-bit RGBA and 16-bit RGB on 1, 3 and all threads, chains, animations against canvases by hand, joint steps
  against one tall image of every canvas); python/tests/test_batch_reference.py checks ten pipelines against Pillow
  12.3 (moves, crops and padding exact; resizing, box blur, auto levels, grey and watermarks within one code); new
  fuzz target probe_image.
- Piece 4g2a, batch runs (planning and a sequential runner): `imaging::batch::Batch` (inputs, pipeline, output,
  `OutputFormat`, `Existing`, `AnimationIn` / `AnimationOut`, open options) and `Batch::run(&RunOptions) -> Report`,
  which never panics. `Input` (`File`, `Files`, `Folder(FolderInput)` with `recursive`, `Select` (`Extensions`,
  `Detected` default, `All`), hidden files and links off by default, `Bytes`, `Image`, `Animation`); folder files
  sorted by relative path bytes, a file given twice runs once with a warning, items numbered from 0. `Output`
  (`Folder(OutputFolder)` with `Template` and `keep_structure`, `Memory`, `Sink`); `Template::parse` with `{stem}
  {name} {ext} {src_ext} {dir} {index} {index:N} {width} {height} {format} {frame} {frame:N}`, `{{` / `}}`, empty
  parts dropped, errors with columns (`TemplateError`), names kept inside the output folder; collisions found before
  running on the fields known then (ASCII case ignored; sizes and frames cannot tell names apart) and again as files
  are written. `OutputFormat` (`Fixed`, `SameAsInput` with per-format options and a fallback, PFM kept, `ByInput`);
  `Existing` (`Error` default, `Skip`, `Replace`, `SkipUpToDate`), checked while planning and when writing (no-clobber
  hard link, rename otherwise); an output that is the item's own input only with `Replace`, another item's input
  never. Animations: `AnimationIn::Keep` / `FirstFrame`, `AnimationOut::FirstFrame` (only the first image is read
  and processed, with a warning), `Error`, `Frames` (composed frames as files through `{frame}`). Files open with
  `apply_orientation: false` (`Step::AutoOrient` turns them). `RunOptions` (`threads`, `in_flight`,
  `max_in_flight_bytes`, `stop_on_error`, `cancel`, `on_item`, `progress: Arc<Progress>` with `snapshot()`,
  `dry_run: DryRun { Off, Plan, Process }`); items run one after another here (4g2b runs them in parallel), each
  image's operations with `max(1, threads / in_flight)` threads; outputs written to a temporary name and renamed, in
  item order. `Report` (`items`, `totals`, `warnings`, `error`, `ignored`, `cancelled`), `ItemResult` (with `step`
  and `frame` of a failure), `ItemStatus`, `SkipReason`, `ItemOutput`, `Totals`, `Report::summary()`,
  `Report::to_data()`. New field `OpenOptions::threads` (JPEG, TIFF and WebP decoding; results unchanged). Tests in
  tests/imaging_batch_run.rs.
- Piece 4g2b, batch runs in parallel: `Batch::run` makes items on worker threads (`RunOptions::in_flight` at
  once, 0 for one per thread; an item counts from when it is taken until its commit) and plans and commits them on
  the calling thread in item order, so the files, their bytes, the report and the `on_item` / sink order are the
  same with any thread count, `in_flight` and budget. Items are admitted strictly in index order under
  `max_in_flight_bytes`: 3 x the decoded bytes from `probe` (an animation read whole: 3 x one composed RGBA canvas
  per frame, the APNG frame count from `acTL`; the whole budget when the header cannot say), lowered once made to
  what is held in memory for `Output::Memory` / `Output::Sink`, given back at commit; an image larger than the
  budget runs alone. Folder outputs are written by the workers to hidden temporary files in the output folder
  (`.bktmp-{pid}-{run}-{index}-{k}`) and linked or renamed into place at commit (copied beside the target first
  when it is on another disk); with `stop_on_error` or on cancelling, later items already made are thrown away
  with their temporary files. `Progress::in_flight` / `bytes_in_flight` are kept up to date. Panics in a
  `Step::Custom` become that step's error (`panicked: ...`, also for `Pipeline::apply`), in the sink the item's
  failure, in `on_item` the item's failure after the call (`Progress` now counts an item after `on_item`).
  Tests: `tests/imaging_batch_parallel.rs` (the same results over six thread / `in_flight` / budget settings with
  failures, a panic, skips, a sink failure and `stop_on_error`, for folder, memory and sink outputs; admission
  under the budget; estimates; progress read from another thread; failing and cancelling mid-run with the folder
  listed); a Pillow cross-check of a whole folder batch (`examples/batch_folder_reference.rs`,
  `python/tests/test_batch_folder_reference.py`); the `batch_speed` bench (64 images of 2 to 4 MP, the batch at
  1 and all threads against the same steps by hand).
- Piece 4g3, the text form of pipelines and batches: `brightkiln_pipeline` and `brightkiln_batch` documents,
  version 1 (`{"format": ..., "version": 1, ...}`), read and written through `brightkiln::data` by
  `Pipeline::from_text` / `from_data` / `load` / `to_text` / `to_data` / `save` and the same on `Batch` (JSON text,
  or the binary form through the tree; `load` tells them apart by `BKDT`). Every step is a one-key object holding
  its options' fields (the `base` options `edge`, `light`, `dither` in the same object; `threads`, `cancel` and
  `OpenOptions::apply_orientation` are not written), values equal to their defaults left out (compared bit for
  bit), keys in field order, short values on one line, floats shortest-exact (`f32` as its shortest `f32`
  decimal), so writing what was read gives the same text. Reading is strict: unknown and repeated keys, wrong
  types, out-of-range numbers, unknown names and versions, and the ranges each operation checks (sigma, levels,
  curves, kernels, shapes, palettes, dithers, encoder options...) are errors with the line, column and path
  (`steps[2].resize.fit[1]`); a test checks that every value the text form refuses is refused when the step
  runs. Paths are joined to `LoadOptions::base` (the document's folder for `load`) and written relative to the
  folder given, by their parts (`../art/logo.png`). Pictures and files the steps hold (`Overlay` images, masks,
  `MetaEdit::SetIcc`) are read when the document is (through `LoadOptions::files`, the disk by default; a batch's
  own `open` options decode them, page 0) and recorded in the new `Pipeline::sources` (`Sources`: path to image,
  matched by shared storage, or to bytes); writing a picture made or changed in code, `Step::Custom`, inputs held
  in memory and `Output::Sink` are errors naming them. A batch's output format is `output_format`. New
  `PartialEq` on `Step`, `Pipeline` (steps only), `Batch`, `Input`, `Output`, `Overlay`, `CustomStep` (name and
  the same function) and the options of every step (`FilterOptions` / `AdjustOptions` compare cancel flags as the
  same flag). The format is documented in the batch module's rustdoc. Tests: lib tests over every step variant
  (an exhaustive match) and option value, through text and the binary form, every error message, the operations'
  ranges, paths and layout; `tests/imaging_batch_text.rs` with the golden `tests/batch_text/full.json` (read, run
  in a temporary folder, written back unchanged, run again from the binary form with the same files); the
  `batch_text` fuzz target.
- Piece 4h, the JPEG encoder: `jpeg::encode` with `jpeg::EncodeOptions` (`quality` 1 to 100, default 75, the
  standard's annex K tables scaled the IJG way; `chroma_quality`; `tables: Option<QuantTables>` in row order;
  `subsampling: Subsampling` S444, S422, S420 (default), S440, S411; `color: Option<JpegColor>` (grey, YCbCr,
  RGB, CMYK, YCCK; chosen by the raster's mode when `None`); `progressive` (libjpeg's ten-scan script for YCbCr,
  six scans otherwise, with successive approximation and end-of-band runs); `optimize` Huffman tables (default on,
  always for progressive; standard tables otherwise); `restart: Restart` (`None`, `Rows(n)`, `Mcus(n)`);
  `alpha: AlphaFill` (`Flatten([255, 255, 255])` default, `Ignore`, `Error`); `write_jfif` / `icc` / `exif` /
  `xmp` / `comments` / `segments`; `threads`). Baseline (SOF0) and progressive (SOF2) Huffman files, 8 bits:
  16-bit, float and linear rasters are converted to 8-bit sRGB, palettes expanded. Integer colour conversion,
  box-averaged chroma, an integer separable forward DCT (within 0.25 of the float DCT) and rounded quantization,
  in fixed bands of MCU rows, so the bytes are the same on every machine and for any thread count. Metadata: JFIF
  density, EXIF with the orientation set (minimal EXIF when there is none), XMP, the ICC profile over APP2 segments,
  Adobe APP14 for RGB / CMYK / YCCK, kept `jpeg_segments` (not the ones the encoder writes), comments split at
  65 533 bytes; anything too long for its segment is an error. `EncodeOptions::Jpeg`, `Format::Jpeg.can_encode()`
  and `for_format` / `for_path` (".jpg"); batch `OutputFormat::SameAsInput` now writes JPEG inputs as JPEG (the
  tests that said JPEG is not written now say it is: the 4g2a PNG-fallback check, `for_path("x.jpg")` in
  tests/imaging_file.rs, tests/imaging_gif.rs and the `file.rs` doc test, and the text form's unknown-format case); the text form's `"jpeg"` output format with every option (in the batch module's rustdoc). Decoder fix
  found by cross-checking with libjpeg: YCCK files decoded their cyan, magenta and yellow complemented (the
  test-side JPEG writer's reference had the same mistake; now both match libjpeg and Pillow, checked on a
  libjpeg-made file in `tests/assets/libjpeg_ycck.jpg`); other decoding is unchanged. Tests:
  `tests/imaging_jpeg_encode.rs` (every colour, subsampling and process; baseline, progressive, standard tables
  and restarts decode to the same pixels; thread counts; sizes and PSNR in fixed ranges; tables as written;
  metadata; modes and alpha; errors; the `image` crate reads every file), lib tests (the FDCT against the float
  DCT, colour conversion, optimal Huffman tables limited to 16 bits, the bit writer), the `jpeg_roundtrip` fuzz
  target, a Pillow cross-check (`examples/encode_reference.rs`, `python/tests/test_encode_reference.py`: Pillow
  reads every file within 4 levels of us, and our files are 0.99 to 1.03 times the size of Pillow's at the same
  settings with the same PSNR within 0.06 dB) and the `imaging_lossy_bench` bench.
- Piece 4i1, lossy WebP stills: `webp::EncodeOptions::lossy: Option<LossyOptions>` (`None`, the default, keeps
  lossless output bit-identical; `EncodeOptions` drops `Eq`), with `LossyOptions` as `cwebp`'s settings and
  defaults (`quality: f32` 0 to 100, default 75; `effort` 0 to 6, default 4; `filter_strength` 60; `strong_filter`
  true; `sharpness` 0; `auto_filter` false; `segments` 4; `sns` 50; `partitions` 0) and `alpha: AlphaOptions`
  (`quality` 100, `filter: AlphaFilter` None / Fast (default) / Best, `effort` 0 raw or 1 compressed, default 1). Our
  own VP8 encoder (RFC 6386), integer only, so the bytes are the same on every machine and thread count: libwebp's
  RGB to YUV (chroma averaged in its gamma-0.8 light, alpha-weighted; `exact` off smooths the colour under clear
  pixels), its analysis and k-means segments with spatial noise shaping, its quality curve in fixed point, mode
  decisions by distortion (efforts 0 to 2, with libwebp's texture test at 0 and 1) or by rate and distortion (3
  to 6, rates from precomputed level costs), trellis quantization (5: of the final choice; 6: while choosing, and
  a second pass with the first pass's probabilities), fitted token probabilities and skip probability, segment
  merging, per-segment filter levels (raised for blocky macroblocks, or chosen by trying them with
  `auto_filter`), 1 to 8 token partitions; reconstruction through the decoder's own prediction and transforms
  (`webp/vp8.rs` exposes them; decoding unchanged). The `ALPH` plane: levels reduced below alpha quality 100,
  filtered as libwebp estimates or by trying all four, raw or compressed by our VP8L encoder (effort following the
  lossy effort). Containers: simple `VP8 `, or `VP8X` with `ALPH` and metadata as for lossless files; sides up to
  16 383. Input modes converted as for lossless files. Text form: `"lossy": {...}` with every key (`alpha:
  {quality, filter, effort}`), in the batch module's rustdoc; `Format::WebP` docs. Tests:
  `tests/imaging_webp_lossy_encode.rs` (every effort and quality, fixed size and PSNR ranges, thread counts,
  options read back from the frame header, alpha exact and filtered every way, alpha quality, `exact`, the `image`
  crate reading the alpha plane, input modes, metadata, errors), lib tests (the bool coder against the decoder's,
  fixed-point log2 / exp2, the quality curve against libwebp's doubles, transforms inverted by the decoder's, level
  costs equal to the token walk, the reconstruction equal to the decoder's at every effort, trellis never worse),
  the text form's samples and errors, the `webp_lossy_roundtrip` fuzz target, a Pillow cross-check
  (`examples/encode_reference.rs`, `python/tests/test_encode_reference.py`: Pillow (libwebp 1.6.0) decodes every
  file exactly as we do; sizes 0.90 to 1.01 times Pillow's at the same quality and method with PSNR within 0.32 dB,
  and smaller at method 0, where libwebp fits its probabilities to a quarter of the image) and the bench rows in
  `tests/imaging_lossy_bench.rs`.
- Piece 4i2, lossy WebP targets and animations: `LossyOptions::target: Target` (`None`, the default;
  `Size(bytes)`: the largest file at or under it; `Psnr(dB)`, 1 to 99: the smallest file reaching it, measured on
  the decoded 8-bit RGB, or colour times alpha and alpha) found by a deterministic bisection over quality from
  `quality`, at most `passes` encodes (1 to 10, default 6; the PSNR threshold in fixed point), the alpha plane
  written once; `webp::EncodeOptions::frames: FrameCoding` for `encode_animated` (`AsStill`, the default: as
  stills, lossy when `lossy` is set; `Smaller`: each frame both ways, the smaller kept, as `img2webp -mixed`;
  `Each(Vec<FrameKind>)`: `Lossless` / `Lossy` per frame, a list of the wrong length an error), lossy frames as
  `ALPH` + `VP8 ` in their `ANMF` chunks (canvases close to the source's, no longer the same; targets not used).
  Text form: `"target": "none" | {"size": n} | {"psnr": x}`, `"passes"`, and `"frames": "as_still" | "smaller" |
  {"each": [...]}`. Tests: targets (fit, more passes closer, unreachable targets, thread counts, alpha), every
  frame coding (chunks per frame, canvases, the wrong length), the text form's samples and errors, the
  `webp_lossy_roundtrip` fuzz target with targets and two-frame animations, and the Pillow cross-check composing
  our lossy animations exactly as we do.
- Piece 4j1, two bug fixes and the profiling kit. `compress::Inflater::decompress` no longer loses the bytes it wrote
  before an error: such a call returns them with `Status::OutputFull` and the next call (or `finish`) returns the
  error, so a PNG with a bad row (a bad filter type, a palette index past the palette) followed by a later DEFLATE
  error (a bad checksum, a distance too far back) gives the row error however it is fed (it gave the DEFLATE error
  when fed whole; `inflate` / `inflate_with` results are unchanged), and the PNG decoder reports such a held error at
  the end of each piece it feeds, so it still comes before a later bad chunk CRC. `webp::encode_animated` composes as
  libwebp does (`OverMath::Libwebp`) where it builds frames from composed canvases (the composed path, and the pixels
  added to a widened `Source` frame), so a file plays the same in libwebp whichever way it was written (they were off
  by a level, up to 17 for nearly clear pixels, where partly clear pixels were drawn over others); and when frames
  have alpha, the frames as they would be written (widened, Previous on the first frame written as Background) are
  composed as libwebp plays them and compared with the animation's canvases, the composed path taken where they
  differ (libwebp draws some frames after a cleared one without blending: a frame widened to cover the canvas and
  cleared, or a first frame with Previous, made the next frame one level off). Two round-trip tests and the
  `animation_roundtrip` fuzz target's WebP case now compare canvases composed as libwebp does. A PNM (or PAM, PFM)
  with a width or height of 0 is an error ("PNM image has no pixels", as QOI; it decoded to an empty image, and
  `decode_animated` gave an animation its own `validate` refused; found by `decode_animation`). The lossy bench's
  alpha row measures as the tests do (colour times alpha, with the alpha; the alpha's own PSNR beside it).
  `tests/imaging_profile.rs` (ignored workloads for Instruments) and `scripts/profile_top.py` (top functions of an
  `xctrace` export). Tests: the PNG files fed whole and in pieces of 1 to 97 bytes (and a fuzz-found file with a bad
  zlib checksum and a bad IDAT CRC), PNM files without pixels, the inflater's bytes before an error for every piece
  and output size, and the writer composing as libwebp (a Previous frame, a widened Source frame, the covering
  cleared frame, Previous on the first frame, found by `animation_roundtrip`); cross-checked with `anim_dump` and
  Pillow on 28 animations (174 frames).
- Piece 4j2a, speed with every result bit-identical: the GIF quantizer, the nearest-colour search and lossy WebP
  decoding. The quantizer's colour hash folds its high bits down (buckets were picked by bits that depend only on
  alpha, so opaque colours collided), and 8-bit RGB to RGBA conversion copies bytes where the per-pixel path is
  checked to give just that. Indexed conversion (`convert`, `to_indexed`, the GIF writer) finds the nearest colour
  through cells (32 levels of red, green and blue by five bands of alpha), each keeping in palette order the entries
  that can be nearest to some colour in it, so lookups measure a few entries and still find the full scan's (the
  first on a tie); the cells are made only past 1 024 lookups, so small images keep the plain scan; without
  dithering, 8-bit RGB or RGBA pixels are looked up as their bytes where that is checked to match. The GIF writer's
  colour lookups use the quantizer's hash. Lossy WebP decoding reads tokens with the bit reader in locals, uses
  libwebp's shortcut transform for blocks with only coefficients 0, 1 and 4, and clears only the coefficient blocks
  it used. On the sandbox, per 6 MP picture (one thread): quantize 1 090 to 90 ms, the mapping 2 868 to 127 ms, the
  bench's 8-frame photo GIF 10.4 to 0.72 s; lossy decoding 3 to 6% fewer instructions. Checked by 161 lossy decodes
  (84 cwebp files at 15 settings, 77 of ours), 768 palettes and indexed conversions (8 pictures in 8- and 16-bit RGB,
  RGBA and grey, 5 palettes including one of repeated entries, 7 dithers, 1 and 2 threads) and 212 GIF files, all
  byte for byte against 4j1, and by lib tests of the cell search against the full scan and of the byte shortcuts
  against the per-pixel path. `tests/imaging_profile.rs` workloads run `BK_PROFILE_SECS` seconds (10 by default);
  `dev/checks.md` profiles with macOS's `sample` (Instruments' `xctrace` needs the full Xcode), so
  `scripts/profile_top.py` is gone.
- Piece 4j2b1, the lossy WebP encoder's kernels, every file byte for byte the same: the forward transform on four
  16-bit lanes (a block's rows, then its columns after a transpose, multiplies widened to 32 bits), the decoder's
  inverse transform on four 32-bit lanes for blocks that need it (the prediction alone or plus its DC for the
  others, as the decoder does), quantization and dequantization on sixteen lanes in raster order with the zigzag
  as a fixed permutation, squared errors at fixed sizes, the rate of a block and the trellis read from cost tables
  by coding position (each position's context taken from the level before it), and fewer copies of the work
  buffers per macroblock (`imaging/webp/lanes.rs`; the decoder is untouched). Lib tests check each kernel against
  the scalar code it replaced. On the sandbox (baseline x86-64, so no 32-bit vector multiply), the encode alone
  takes 5 to 7% fewer instructions at quality 75 efforts 0, 4 and 6 and quality 90; the Mac's NEON decides the
  rest. The lossy bench gains a quality 75 effort 5 row, each WebP file's FNV-1a, and `lossy_webp_threads`
  (efforts 4 and 6 on 1, 2, 4, 8 and all threads). Checked by FNV-1a of 1 989 of our encodes (22 pictures at 90
  settings, each on 1 to 8 threads), the bench's 7 files and 153 cwebp decodes, all against 4j2a.
  `scripts/test_quick.sh` is the Mac's focused check of a sub-piece (format, clippy, then what `dev/quick.txt`
  lists: tests, bench rows with their files' FNV-1a, `sample` profiles), with one report to send back;
  `scripts/test_all.sh` now runs once per piece.
- Fix (Python): `data._ffmt`, the library's float text in Python, now breaks an exact tie between two shortest
  forms as the library does (562949953421312.25 is `562949953421312.3`, where Python's repr gives `.2`); found by
  the hypothesis test on the Mac. Checked against the library on 300 000 floats (857 of them ties).
- Piece 4j2b2, the lossy WebP encoder on all threads, every file byte for byte the same on any thread count: the
  macroblock loop runs as a wavefront (rows taken in order by scoped threads; a row encodes macroblock x once the
  row above has made x and x + 1, whose bottom pixels, contexts and modes come over a channel; each row starts
  from fresh state and writes its own slice of the reconstruction, and the rows are joined in order), for both
  passes of effort 6. The token counts behind the fitted probabilities are taken in row bands, the auto filter
  tries its levels in parallel, and the colour conversion runs in bands of rows (`Runner::each`). Cancellation is
  checked per row. Lib tests: 1 to 8 threads give the same file and reconstruction at every effort (a test
  counter checks the rows really passed tops over channels), a cancelled encode stops, and the colour conversion
  is the same in bands. New: the `lossy_encode_q75e4_all` profile workload. Checked by the FNV-1a of the same
  1 989 encodes on 1 to 8 threads, the bench's 7 files and 153 cwebp decodes, all against 4j2a. On the M4 Pro (all
  threads, 6 MP, against 4j2a): quality 75 effort 4 325 to 56 ms, quality 90 785 to 121, effort 6 839 to 100,
  effort 0 68 to 31; quality 75 effort 4 takes 322, 177, 103, 65 and 57 ms on 1, 2, 4, 8 and all threads. With
  alpha 229 to 198 ms: the alpha plane's lossless encode now sets the time.
- Piece 4j3a, smaller animations, APNG: `imaging::FrameLayout` (`Optimized`, the default; `AsGiven`) as
  `png::EncodeOptions::frame_layout`, text form `"frame_layout": "optimized" | "as_given"`. With `Optimized`,
  `png::encode_animated` rebuilds the frames from the composed canvases (`imaging::layout`), in the one format they
  are written in (a shared palette kept): frame 0 as before, then each frame the frame as given or the rectangle
  that changed, drawn with `Source` or with `Over` and its unchanged pixels clear (only where every changed pixel
  is opaque and the format has a clear value, so no player blends partly clear pixels), after the frame before it
  is left, cleared or put back, whichever a quick estimate finds smallest (DEFLATE level 1 over at most about
  65 000 pixels, in bands of rows), ties to the frame as given; a frame that changes nothing becomes 1 x 1. Frame
  count, delays and plays are kept, and the file is never larger than with `AsGiven`: the frames as given are
  written after it, stopping once they pass its size, and kept only when smaller. Written as given at once:
  animations not in sRGB, rebuilds that choose every frame as given, and rebuilds that reach a frame they cannot
  write (a format without a clear value). `AsGiven` gives the bytes of 4j2b2 (588 files: 41 animations and their
  whole canvases under 7 option sets, and the bench's three files); `Optimized` gives 40.8% of their bytes in total,
  with the same canvases in our decoder and, in apngdis and Pillow, the input's canvases or exactly what they show
  for the as-given file. Tests: each candidate kind (a test counter), ties, Previous, dead ends, the fallback and its
  early stop (a switch choosing the largest estimate), the palette lookup, every mode and depth, the still image;
  `every_kind_of_frame_round_trips` checks frame positions with `AsGiven` and canvases with both; the
  `animation_roundtrip` fuzz target writes APNG both ways, also from whole canvases. Bench: `animation_layouts`
  (in `imaging_codecs_bench`, with each file's FNV-1a). On the sandbox (6 MP, 8 frames): the photo animation given
  as whole canvases 40.8 MB to 11.6 MB (the file of its tiles), 4.8 s to 4.3 s; the tile animations keep their
  bytes, at 0.57 to 1.03 s (palette art) and 1.32 to 1.85 s (photo) for the rebuild's canvas work.
- Piece 4j3b, smaller animations, WebP: `webp::EncodeOptions::frame_layout` (`FrameLayout::Optimized` by default)
  and its text form. `webp::encode_animated` rebuilds the frames through the same `imaging::layout` core, with the
  canvases composed as libwebp does: frame 0 cropped to what is not clear, frames at even offsets, no Previous,
  every candidate drawn as libwebp draws it (its key frames, its unblended pixels inside a cleared frame) and kept
  only when it gives the canvas, estimates by the lossless encoder at effort 0 (lossy frames: the lossy one at
  effort 0; `Smaller`: the smaller), `Over` frames only where the frames as given already make the file say it
  has alpha and, for lossy frames, with lossless alpha; frames keep their kinds, count and durations. The rebuilt
  animation is compared once more before it is written, and the frames as given (with an early stop) are written
  instead when smaller. The shared core gained libwebp drawing, the first frame, odd frames as given left out, and
  `Lookup` moved there; APNG's choices and bytes are those of 4j3a. As given, every file is byte for byte that of
  4j2b2 (1 092 corpus files under 6 WebP option sets, and the bench's 16 rows); optimized, lossless frames come to
  40% of the as-given bytes and lossy ones to 60%, and anim_dump and Pillow give exactly the input's canvases on
  all 920 lossless frames. Tests: lib tests of the candidates, cropping, odd offsets, palettes, lossy alpha, the
  fallback and its early stop, libwebp's key frames; `imaging_webp_anim` writes frames as given where it checks
  them and both ways where it checks canvases; `animation_roundtrip` and `webp_lossy_roundtrip` write WebP both
  ways (never larger). Bench (`animation_layouts`, rows named by format): on the sandbox the photo animation given
  as whole canvases 24.9 MB to 8.1 MB lossless (19.6 to 14.1 s) and 219 KB to 59 KB lossy (2.4 to 2.8 s), each the
  file of its tiles; animations already small keep their bytes, at 11 to 13% more time lossless and twice the time
  lossy (0.59 to 1.25 s). Piece 4 is done.
- Piece 4k1, TIFF writes JPEG compression: `tiff::Compression::Jpeg` with `tiff::JpegOptions` (on the new
  `tiff::EncodeOptions::jpeg`; text form `"jpeg"`, written only when not the defaults): quality, chroma quality,
  tables, subsampling, colour (YCbCr by default, RGB, grey, CMYK ink as stored; YCCK and 4:4:0 are errors),
  optimized tables and alpha as `jpeg::EncodeOptions` has them. Each strip or tile is an abbreviated baseline
  stream, the tables shared by the page in JPEGTables (optimized from the counts of every unit), with the
  YCbCrSubsampling, YCbCrPositioning and ReferenceBlackWhite tags; strips are whole MCU rows (rows per strip
  rounded up), tiles a whole number of MCUs wide. The file is the same for any thread count. Every existing JPEG
  and TIFF file is byte for byte as before (2 191 checked against b1e7d25). Each unit decodes to exactly the pixels
  of a standalone JPEG file of its rectangle; libtiff (`tiff2rgba`), tifffile and Pillow decode our files within
  1 to 4 levels of our decoder (more at 4:1:1, where libjpeg repeats chroma), at 0.95 to 0.98 times the size of
  `tiffcp -c jpeg:75` with the same PSNR. Bench (sandbox, 6 MP photo): strips encode 65 ms and decode 61 ms,
  tiles 69 / 71 ms, 1.1% of the raw size. `tiff_roundtrip` writes JPEG pages too (45 000 runs in 10 minutes, no
  crash). The profile kit gained `lossy_encode_alpha_q75e4_all` for 4k4.
- Piece 4k2a, 12-bit JPEG files: `jpeg::EncodeOptions::precision` (0 or 8 as before, or 12; text form
  `"precision"`) writes the extended process (SOF1) or progressive (SOF2) at 12 bits, from the raster's 16-bit form
  (alpha flattened in 16 bits), every colour and subsampling, with restarts. Quality-scaled tables keep values up
  to 32 767 (16-bit DQT where a value passes 255, as libjpeg without forced baseline), Huffman tables are always
  optimized, the DCT's columns run in 64 bits. 8-bit files are byte for byte as before (2 191 checked against
  b1e7d25). libjpeg-turbo 3.2.1 (imagecodecs) decodes our 12-bit files within 4 levels of 4 095 of our decoder, and
  ours are 0.997 to 1.003 times its size at the same PSNR. Tests: `imaging_jpeg_precision` (every subsampling,
  progressive equal to sequential, threads, 16-bit tables, flat and extreme samples, alpha, YCCK, errors);
  `jpeg_roundtrip` writes 12-bit files too (105 000 runs in 10 minutes, no crash). The lossy bench gained two
  12-bit rows and every JPEG row its file's FNV-1a (sandbox: quality 75 4:2:0 at 12 bits 347 ms, 3.2 MB, against
  216 ms and 0.41 MB at 8).
- Piece 4k2b, lossless JPEG files: `jpeg::EncodeOptions::lossless` with `jpeg::Lossless` (predictor 1 to 7, point
  transform; text form `"lossless"`) writes process 14 (SOF3) at 2 to 16 bits (`precision`, the raster's 8 or 16
  by default): grey, RGB or CMYK coded exactly (YCbCr and YCCK are errors), the prediction and its restart rules as
  the standard gives them (restart intervals of whole rows), a Huffman table per component built for the image.
  Files decode to exactly the raster when the precision is its depth and the point transform 0, and to exactly the
  decoder's widening of the coded samples otherwise (every precision and predictor tested). libjpeg-turbo 3.2.1
  decodes all 35 cross-check files exactly as we do (`jpegsof3` too, where it reads restarts), at 0.99 to 1.01
  times its size. DCT-based files unchanged (2 191 checked). `jpeg_roundtrip` writes lossless files too (133 000
  runs in 10 minutes, no crash); the codec bench gained three lossless rows (sandbox, 6 MP photo: encode 307 to
  367 ms, 49 to 58% of the raw size).
- Piece 4k3a, arithmetic-coded JPEG files: `jpeg::EncodeOptions::coding` (`jpeg::Coding`, now with
  `Default`; text form `"coding"`) writes every process with the standard's adaptive binary arithmetic coder:
  sequential (SOF9), progressive (SOF10) and lossless (SOF11), at 8 and 12 bits and every lossless precision, with
  restarts and the default conditioning (no DAC). Every file decodes to exactly the pixels of its Huffman-coded
  twin. For pictures of whole MCUs the scan data is byte for byte what `jpegtran -arithmetic` writes from our
  Huffman file (45 files: sequential, progressive, restarts, YCCK, quality 100); djpeg and Pillow decode them as
  the twins, libjpeg-turbo 3 the 12-bit ones. 4 to 9% smaller than optimized Huffman at 8 bits, 22 to 33% for
  16-bit lossless (sandbox bench: quality 75 4:2:0 at 159 ms and 358 KB against 139 ms and 412 KB).
- Piece 4k3b, progressive scan scripts and extended XMP: `jpeg::EncodeOptions::scans` takes a `jpeg::ScanScript`
  (up to 32 `jpeg::Scan`s: components as a bit mask, Ss, Se, Ah, Al; text form `"scans"`), checked against the
  standard's rules and for completeness, errors naming the scan; files decode to the sequential file's pixels, and
  `jpegtran -scans` gives the same scan data byte for byte (Huffman and arithmetic). A XMP packet over 65 504 bytes
  is written as extended XMP (XMP part 3: chunks with the MD5 GUID, a minimal main packet with
  `xmpNote:HasExtendedXMP`, an in-house MD5), and the decoder reads extended XMP that checks out into the text
  entry `XML:com.adobe.xmp.extended` (those segments no longer come back raw), which the encoder writes again as
  given with the main packet's GUID set; exiftool reads ours whole. Existing files unchanged (2 191 checked).
  `jpeg_roundtrip` also writes both codings and random scripts (55 700 runs in 10 minutes), `decode_jpeg` ran on
  extended XMP seeds (14 400 runs in 7 minutes), no crash. 4k (TIFF JPEG and the JPEG writer) done but for speed.
- Piece 4k3c, the last cross-check: the JPEG committee's reference decoder (Thomas Richter's libjpeg) reads all 315
  arithmetic-coded lossless files of a sweep (every predictor, point transforms, precisions 2 to 16, grey, RGB,
  CMYK, restarts, 16-bit noise) exactly as their Huffman twins, and 24 arithmetic DCT files as theirs;
  libjpeg-turbo gives the expected samples for all the Huffman files. `jpeg::EncodeOptions::coding`'s docs now say
  which readers take arithmetic-coded files (Pillow none over about 64 KB). No code changed. Tarballs are now applied
  with `tar xmf` (CLAUDE.md): `xf` kept the sandbox's file times, and cargo then reused older builds.
- Piece 4k4a, lossy WebP decoding on threads (pixels unchanged): frames of 1 024 macroblocks or more decode as a
  pipeline on `DecodeOptions::threads`: the calling thread reads each macroblock row's modes and tokens, one thread
  reconstructs the rows behind it and one loop-filters them (the same one under 4 threads), the others convert
  bands of tiles to RGB as their rows become final, and the `ALPH` plane decodes beside them; pixels, warnings and
  errors are the same on every thread count, and a decode that will fail converts nothing. The loop filter takes U
  and V through one 16-lane kernel, and the conversion writes straight into the tiles. The codec bench's lossy rows
  give one-thread times and the decoded pixels' FNV-1a; new profile workloads `lossy_decode_ours_1t` and
  `lossy_decode_alpha`; `decode_webp` compares 1 and 3 threads. Sandbox (2 cores): 130 to 99 ms (test writer's
  file), 78 to 64 ms (ours, q75) after 4k4a1; the Mac's numbers are in the 4k4a2 report.
- Piece 4k4b, the lossy encoder's serial parts on threads (files unchanged): the alpha plane's filter tries share
  the Runner's threads, and inside the VP8L encoder the cache size is chosen size by size, the literal, match and
  run candidates are costed at once and the symbols are written in pieces, on the threads; the colour conversion
  reads the raster's rows in its bands (no RGBA copy for RGB8 / RGBA8); the boolean writer renormalizes in one
  shift; the tokens are walked on threads, a group of rows at a time, and each partition's coder runs on a thread
  of its own. One-thread encodes run as before; a golden check of 848 encodes (lossy and lossless, 1 and 3
  threads) matches 1bcd36f.
- Piece 4k4c, `FrameLayout::Optimized` on frames already small (files unchanged): the rebuild compares states and
  candidates with the composed canvas only inside the rectangles that change (the frame before's and this
  frame's), draws them on one scratch canvas and takes them back instead of cloning whole canvases, reads the
  composed canvas without copying it (`Canvases::step`, crate-private), and chooses without an estimate when every
  candidate is one raster. Lib tests check every narrow diff and comparison against the whole canvas. New profile
  workloads `apng_layout_photo` and `webp_lossy_layout_photo`. 4k4c2: WebP's as-given pass reuses the rebuilt
  frames' chunks where a frame is the same (frames at odd offsets came out of the rebuild as the widened frames
  written as given and were encoded twice), and `scripts/test_quick.sh` touches the profile workloads before
  building them. 4k4 (speed) done.
- Piece 5a1, imaging from C: `bk_img_*` rasters (`BkImgPixelFormat`; made empty or from bytes with a stride,
  cloned, read and written by rectangle in any format, pixels, fill, palette, converted, compared, to and from
  surfaces), metadata handles (`BkImgMetaFields` for the single fields, the ICC profile and EXIF), `bk_img_decode` /
  `_open` / `_encode` / `_save` / `_probe`, formats (`BK_IMG_FORMAT_*`), and control handles (threads and a cancel
  flag any thread may set). Options are text in the batch documents' schema: new `OpenOptions::from_text` /
  `to_text` (the batch `open` keys and `apply_orientation`), `EncodeOptions::from_text` / `to_text` (an
  `output_format` value) and `ConvertOptions::from_text` / `to_text` (a convert step's keys); threads are not part
  of the text. Errors: new codes `BK_ERR_LIMIT` and `BK_ERR_CANCELLED`, the kind and byte through `bk_img_error`,
  text errors placed through `bk_data_error_position` / `_path` / `_text`, a decode's warnings through
  `bk_img_warning`. Handles are checked table entries, locked only while copied or changed. `tests/ffi_imaging.rs`
  checks every call against Rust (bytes, pixels, metadata, warnings and errors; hostile rectangles, strides and
  files by proptest), `tests/c/imaging_smoke.c` the header from C, and the new `options_text` fuzz target the
  option text; `scripts/test_quick.sh` runs C tests (`c <file>` in `dev/quick.txt`).
- Piece 5a2, imaging from Python: `brightkiln.imaging` over the C API: `PixelFormat` (with `GREY8` ... `RGBA_F32`),
  `Raster` (`new`, `from_bytes` with a stride reading any bytes-like object in place, `from_numpy`, `from_surface`,
  `tobytes` / `write` by rectangle in any format, `to_numpy` and `with raster.edit() as a:` as copies Python owns,
  pixels by `raster[x, y]`, `fill`, `palette`, `convert`, `copy`, `to_surface`, equality), `Meta` (every single field
  as a property, the ICC profile and EXIF), `decode` / `open` / `encode` / `save` / `probe` with keyword arguments
  built into the option text (`encode(r, "jpeg", quality=90)`, `decode(b, limits={"max_width": 4096})`), `Format`,
  `Control` (threads, cancel from any thread), `default_options` / `normalize_options`; errors as `ImagingError`
  (`LimitError`, `FormatError`, `ImagingIOError`, `InvalidError`, `Cancelled`, with kind and byte) and option errors
  as `brightkiln.data.DataError`. `python/tests/test_imaging.py` covers the API and its argument checks;
  `test_imaging_rust.py` compares 252 encodes, 1 275 decodes and probes and 126 conversions with Rust's
  (`examples/imaging_ffi_reference.rs`) byte for byte.
- Piece 5b, animations, TIFF pages and metadata entries from C and Python: `bk_img_anim_*` (an animation handle:
  canvas, play count, background, still image, metadata, frames read, set, inserted and removed with
  `BkImgFrame`; built from canvases or one raster; validated; one canvas or all of them, with canvas options as
  text), `bk_img_decode_animated` / `_open_animated` / `_encode_animated` / `_save_animated`,
  `bk_img_tiff_pages` and `bk_img_tiff_encode_pages`, and text entries, raw PNG chunks and raw JPEG segments on
  metadata handles. New `ComposeOptions::from_text` / `to_text` (`format`, `background`, `over`). Python:
  `Animation` (frames as a list of `Frame`, `compose`, `canvases`, `from_canvases`, `from_raster`),
  `decode_animated` / `open_animated` / `encode_animated` / `save_animated`, `tiff_pages`, `encode_pages`, and
  `Meta.text` / `png_chunks` / `jpeg_segments` with `add_text`, `remove_text`, `find_text`.
  `tests/ffi_imaging_anim.rs`, the C smoke test, `test_imaging_anim.py` and new `test_imaging_rust.py` sections
  check them against Rust; `options_text` fuzzes the canvas options too.
- Piece 5c1, single-image operations from C and Python: five new `Step`s, so pipelines gain them too (the pipeline
  document stays version 1, every existing step's bytes unchanged): `Transform` (`resample::transform`; text
  `"matrix"` as six numbers or `"moves"`, a list of `translate` / `scale` / `rotate` / `rotate_about` / `shear` /
  `flip_h` / `flip_v` combined in order with `Affine::then` and written back as the matrix), `ResizeBy`,
  `CropSubpixel`, `AlphaToGrey` and `AlphaFromGrey` (a picture). `Step::from_text` / `to_text` read and write one
  step, pictures looked up in a `Sources` first. Convert and quantize steps, and `bk_img_raster_convert`, now stop
  part way when cancelled (crate-private runner paths: `Raster::convert_on`, `to_indexed_on`, `quantize_on`;
  results unchanged). C: `bk_img_apply` (any step as text, results in `BkImgImage`), a sources handle
  (`bk_img_sources_*`: named rasters and bytes, the only place step text takes pictures from in one-off calls),
  `bk_img_step_count` / `_name` / `_normalize`, `bk_img_orient`, `bk_img_auto_orient`. Python: a `Raster` method
  per step from one table (`r.gaussian_blur(sigma_x=2)`, `r.resize(long_edge=1200, only_shrink=True)`,
  `r.transform(moves=[{"rotate": 30}])`; rasters and bytes in the keyword arguments are the step's pictures and
  data), `Raster.apply`, `index` and `dither` (the convert step), `step_names`, `normalize_step`, `INDEXED8`.
  `tests/ffi_imaging_ops.rs` (every step on three formats against Rust, cancel while running, hostile arguments),
  `tests/c/imaging_ops_smoke.c`, `test_imaging_ops.py`, `test_imaging_ops_reference.py` and a `test_imaging_rust.py`
  section check them; `options_text` fuzzes one step's text.
- Piece 5c2, two images and data out from C and Python: `bk_img_blend` (`{"mode": ...}`), `bk_img_composite` (the
  overlay step's compositing keys, the mask by name from a sources handle), histograms (`bk_img_histogram`: a
  handle with `_info`, `_bins`, `_channel`, `BK_IMG_HIST_LUMA`), `bk_img_auto_levels_settings` /
  `_auto_contrast_settings` (levels step text, which `bk_img_apply` turns into the auto step's result),
  `bk_img_edges` (magnitude and direction), `bk_img_quantize` (one palette for one raster or several together, the
  quantize step's palette), `bk_img_uniform_palette`, `bk_img_grey_palette`; option kinds `BK_IMG_OPTIONS_BLEND`,
  `_COMPOSITE`, `_HISTOGRAM`, `_EDGES`, `_AUTO_LEVELS`, `_QUANTIZE` for `bk_img_options_default` / `_normalize`.
  Python: `blend`, `composite` (`mask=` a raster or a dict), `histogram` (`Histogram`, `ChannelCounts`; numpy
  arrays when numpy is there), `auto_levels_settings`, `auto_contrast_settings`, `edges`, `quantize`,
  `uniform_palette`, `grey_palette`. `tests/ffi_imaging_data.rs`, the C smoke test, `test_imaging_ops.py` and the
  compositing reference cases through Python check them; the new `imaging_ffi_calls` fuzz target drives the C
  calls from bytes on a pool of handles, every result against Rust and the live handle counts back where they
  started. Fixed on the way: resizing panicked on a large upscale of a tiny image (an output row's kernel window
  starting before the previous row's, at the clamped edges; found by `options_text` through `resize_by`); results
  that did not panic are unchanged. The 5c1 Python cancel test now cancels a single-threaded error diffusion (a
  blur on every core could finish before the flag was set), and `tests/ffi_imaging.rs` asks for option kind 99 as
  the unknown one (9 is now `BK_IMG_OPTIONS_QUANTIZE`).
- Piece 5d1, pipelines and batch runs from C: `RunOptions::from_text` / `to_text` (`in_flight`,
  `max_in_flight_bytes`, `stop_on_error`, `dry_run`; threads, cancelling, progress and the item callback stay the
  caller's), `ApplyOptions::from_text` / `to_text` (`limits`, `compose`), and `Report::to_text` / `save`, a written
  `brightkiln_report` version 1 document (`format`, `version`, what `to_data` holds with each error's
  `error_kind`, paths relative to the base; `to_data` unchanged). C: `bk_img_pipeline_*` (from and to text, steps
  inserted as text with pictures from a sources handle, custom steps of C code through `BkImgCustomStep`, run on
  the batch run's worker threads, with `bk_img_set_error` and `release` called once when the last holder is
  freed; applied to rasters and animations), `bk_img_batch_*` (documents, inputs as text, bytes, rasters and
  animations, outputs as text, the run with `on_item` in item order on the calling thread, a non-zero return
  cancelling it), `bk_img_report_*` (totals, items, outputs, memory output bytes copied or taken, warnings, the
  document) and `bk_img_control_progress` (a control now carries a run's progress counters).
  `tests/ffi_imaging_batch.rs` (the golden batch document through C against Rust: files, bytes and report text;
  memory runs, callbacks, cancelling, custom steps on worker threads, option text, hostile arguments) and
  `tests/c/imaging_batch_smoke.c` check them. Fixed: freeing a handle (every imaging `*_free`, and the data API's
  document, reader, writer and entity map frees) no longer clears the thread's error record, so a free run by
  Python's garbage collector between a failing call and the reading of its error keeps the error (5c2's
  `test_errors` saw an empty `DataError` on the Mac).
- Piece 5d2, pipelines and batch runs from Python: `Pipeline` (from a list of step dicts, `then`, `append`,
  `insert`, `del`, indexing as dicts, `names`, `from_text` / `load` with `pictures=`, `to_text` / `save`, `apply`
  with `meta=` and the apply options as keyword arguments, `apply_animated`, `copy`) and `Pipeline.custom(fn)`: a
  step of Python code (`fn(raster, meta)` gives a Raster, `(Raster, Meta)` or None), called on the batch run's
  worker threads holding the GIL, an exception becoming the step's error; `Batch` (output `"memory"` or a folder,
  `add_input` for paths, document inputs, bytes, rasters and animations, `from_text` / `load`, `to_text` / `save`,
  the `pipeline` property, `run(control=, on_item=, **run_options)`: `on_item` in item order, a true return or an
  exception cancelling the run, the exception raised again with its `report`); `Report` (`items` of `Item` with
  their `Output`s, memory outputs' bytes in `Output.data`, `totals`, `summary`, `cancelled`, `error`, `warnings`,
  `to_text`, `save`); `Control.progress`. `test_imaging_batch.py` and a `test_imaging_rust.py` section (the golden
  batch document run from Python gives Rust's report text and every output's bytes) check them (piece 5 done).
- Piece 6a, the imaging docs: `docs/imaging.md`, one guide for Rust, C and Python (the shape of the API side by
  side; rasters, files and their options, metadata, controls, operations and sources, animations and pages,
  pipelines and custom steps, batch runs with progress and cancelling, reports, errors and limits), each idea with
  examples in the three languages, the Rust ones run as doctests (`ImagingGuide`) and the C and Python ones by
  `test_docs.py`; the C part of `docs/c-api.md`'s imaging section (handles and bytes, option text, the error record,
  controls, custom steps and `on_item`, report lifetimes, a custom step in a batch run); an `imaging` section in
  `docs/reference.md` naming every public Python name, which `test_docs.py` now checks, with the docstrings of the
  exported records; a tutorial chapter (20, images and photos); `brightkiln::imaging`'s module docs brought up to
  date. `scripts/test_quick.sh` takes `doc <filter>` lines.
- Fixed in 6a: PNG wrote a density given in inches as a bare aspect ratio (pHYs unit 0 with the inch figures), so
  300 dpi read back as 300 per unknown unit; it now writes pixels per metre, as BMP does (300 dpi is 11 811 per
  metre). Other densities write the same bytes as before; `tests/ffi_imaging.rs`'s and `test_imaging.py`'s PNG round
  trips of 300 x 150 dpi now expect 11 811 x 5 906 per metre.
- Piece 6b, the image_lab demo, the same program in Rust (`examples/image_lab.rs`), C (`examples/image_lab.c`) and
  Python (`python/image_lab.py`), run with no window into a folder given: a scene and a logo made from integer
  formulas, metadata (a text entry, a density), the scene written in every format brightkiln writes (PNG, JPEG and
  progressive JPEG, lossless and lossy WebP, TIFF with LZW, GIF, BMP, QOI) and read and probed back, an animation of
  the logo moving across it written as GIF, APNG and WebP and composed back, six operations (the Rust one as
  functions and a step built in code, C through `bk_img_apply` with the logo from a sources handle, Python as
  `Raster.apply` with the logo as a Raster), a pipeline document loaded with its logo from the file it names, run
  and written back in its normal form, a batch document over the files written with a progress line per item and a
  saved report, and the same batch cancelled from its callback after the second item (each demo checks that only
  finished files are left). `tests/image_lab.rs` runs the Rust one (one thread against all, and twice into one
  folder); `python/tests/test_image_lab.py` runs the Python one (and with one thread), builds and runs the C one and
  runs the Rust one, and every file the three write is the same byte for byte (the cancelled run's folder aside,
  which timing decides).

## 0.32.0 (2026-11-11)

Data formats. One value tree, the `Document`, holds JSON, XML, CSV and brightkiln's own binary form alike: nodes keep
their kind (XML elements, comments, CDATA, instructions and doctypes included), their order and their position in the
source, numbers keep their exactness (exact ints, shortest round-trip floats, bignums as exact text), and every error
gives a line, column, byte offset and the path to the value. Limits on depth, string size, node count and input size
keep untrusted input in bounds. Every format has a pull reader fed in pieces and a checked streaming writer sharing
one `Event` type, for files and streams larger than memory (JSON Lines included). Documents map to Rust types
(`ToData` / `FromData`, `bk_data_struct!`, `bk_data_enum!`, lenient or strict), to Python dataclasses, enums,
NamedTuples and annotated classes, and to ECS components through an `EntityMap`. Worlds gain prefabs (reusable entity
templates with variants, instances written as their differences and updated when the prefab changes) and save and
load as JSON, XML or the binary form as well as world text, at any hierarchy depth and in linear time. All of it from
Rust, C (`bk_data_*`, `bk_ecs_prefab_*`, `bk_ecs_world_*_data`) and Python (`brightkiln.data`), with a level-data
browser demo. The release also brings every guide up to date: a data chapter and a sound-and-music chapter in the
tutorial with a new audio demo, every C function described in the C API guide, every public Rust item documented, and
the README rewritten for what brightkiln is now.

- Piece 5c5, the release: this summary, ROADMAP (0.32.0 done; a save-game layer in the gameplay systems), version
  0.32.0 (`bk_version()` 0x002000).
- Piece 1, the value tree and JSON: new module `brightkiln::data`. A `Document` holds a tree of nodes addressed by
  `NodeId` (from 1, never reused: removed or replaced nodes are refused, not reached by mistake), read through
  `Node` views (`get`, `at`, `items`, `entries`, `as_i64`, `as_f64`, ...) and changed with `set`, `push`, `insert`,
  `append` and `remove`; an owned `Value` builds and compares trees from Rust. Numbers keep their exactness: ints
  are exact `i64`, floats are `f64` (read correctly rounded, written in their shortest form that reads back to the
  same bits, always with `.` or an exponent), and a number neither can hold is a bignum kept as its exact text
  (`-0` reads as the float `-0.0`). Objects keep key order; repeated keys are an error, or kept, or the last wins
  (`Duplicates`); objects with more than 16 keys keep an index. `JsonReader` is a strict JSON pull reader fed in
  pieces split anywhere (memory bounded by the largest token), with events and their positions, a UTF-8 byte order
  mark skipped and JSON Lines (`ReadOptions::multiple`). `DataError` has the line, column (in characters) and byte
  offset (`line 3, column 7: expected ':', found '2'`). `Limits` caps nesting (256 by default), string and number
  length (64 MiB), node count and input size; reading, writing, comparing and removing never recurse, so even
  unlimited depth is safe. JSON is written compact or pretty (spaces or tabs), optionally with sorted keys and
  ASCII-only escapes, from any node, to a `String`, a stream or a file; NaN and infinities are an error or `null`
  (`NonFinite`); bytes are written as base64 strings (`base64_encode` / strict `base64_decode`) and read back as
  strings. Writing a tree and reading it back gives the same tree (`Document::same`, floats to the bit). New fuzz
  target `parse_json` (round trips and piece-by-piece reading against whole reading) in the scheduled fuzz jobs.
- Piece 2a, XML: XML reads into the same tree with nodes of its own (`Kind::Element` with its name as written and
  ordered attributes, `Comment`, `CData`, `Instruction`, `Doctype`; text is strings), so documents round-trip with no
  convention; the root is an array of the top-level nodes (`Document::xml_element` finds the element). `XmlReader`
  is a pull reader in the `JsonReader` shape (`Step` is now generic over its event type), giving `XmlEvent`s whose
  text runs are never split by how input was fed; it checks well-formed XML 1.x in UTF-8 (one root, matching tags,
  unique attributes, valid names and characters, the declaration's version/encoding/standalone; a UTF-16 byte order
  mark is a clear error). The five predefined entities and character references are decoded and any other entity is
  an error even when the DOCTYPE declares it, so entities are never expanded; the DOCTYPE is kept as raw text. Line
  ends become `\n`, and attribute whitespace is normalized as XML specifies. `XmlOptions` (in `ReadOptions::xml`)
  drop comments, instructions or whitespace-only text, merge CDATA into text, trim text, or turn off the namespace
  checks (undeclared prefixes are errors by default). Attributes keep their positions (`Node::attr_pos`) and count
  toward `Limits::max_nodes`; nesting, text and tag sizes are limited too. New `Node::name`, `attrs`, `attr`, `text`;
  `Document::set_attr`, `remove_attr`, `normalize_text` (merges neighbouring strings, as reading gives them), `push`
  onto elements, `namespace` / `attr_namespace` (declarations in scope, `xml` built in). XML is written compact or
  pretty (children on lines of their own only where an element holds no text, so text never changes), with escapes
  that keep line ends and tabs in attributes, `&#x..;` with `ascii_only`, and an optional declaration
  (`WriteOptions::xml_declaration`); scalars inside elements are written as text, bytes as base64. `to_plain` turns
  an element into a plain object (`@attr`, `#text`, repeated children as arrays, text-only elements as their text,
  optional typing of numbers and bools) and `Value::from_plain` turns one back, for mapping. XML nodes written as
  JSON are a clear error. New fuzz target `parse_xml` in the scheduled fuzz jobs.
- Piece 2b, CSV: `Document::read_csv` / `parse_csv` / `read_csv_from` / `load_csv` read CSV into an array of rows
  (arrays of fields, or objects keyed by a header row with `CsvOptions::header`, repeated names following
  `ReadOptions::duplicates`), and `to_csv` / `write_csv` / `save_csv` write arrays of arrays or of objects (a header of
  every key in first-seen order, repeated keys taking more columns, `sort_keys` sorting them). `CsvOptions` (in both
  `ReadOptions::csv` and `WriteOptions::csv`) sets the separator and quote (any characters), the written line ending
  (`LineEnding::Lf` or `CrLf`; reading accepts `\n`, `\r\n` and `\r`), `infer` (unquoted fields typed: empty is null,
  `true`/`false`, numbers in JSON's syntax as ints, floats or bignums; `007`, `+5`, `1.`, `NaN` stay strings),
  `ragged` rows (with a header, extra fields keyed by column number), `quote_all`, `skip_blank` and a `comment`
  character. Quoted fields may span lines and double their quotes; a leading BOM is skipped. The writer quotes only
  where needed, including any string `infer` would read as something else, so tables round-trip exactly with or
  without typing; it refuses nested values and a row that would be a blank line while `skip_blank` is on.
  `CsvReader` is a pull reader in the same shape (`CsvEvent::Field { text, quoted }` / `EndRow`, memory bounded by
  the largest field, identical events and errors however the input is split). Errors have lines and columns ("this
  row has 3 fields, but the first row has 2", "a quote inside an unquoted field ..."). Tests: tests/data_csv.rs
  (proptest round trips of random string, typed and object tables, random bytes read the same in pieces); fuzz
  target parse_csv.
- Piece 3a1, the binary form: `Document::to_binary` / `write_binary` / `save_binary` and `read_binary` /
  `read_binary_from` / `load_binary` keep every node kind exactly (ints, floats to the bit including NaN payloads
  and `-0.0`, bignum text, bytes, key order and repeated keys, XML elements, comments, CDATA, instructions,
  DOCTYPEs). Layout (format version 1): `BKDT`, a version byte, a flags byte (several values, source positions, a
  CRC-32 trailer); one tag byte per value with LEB128 varints (zigzag for ints) and raw f64 bits; the ints -32 to 95
  in the tag itself; containers closed by an end marker, so data streams; an implicit string table for keys, names
  and short strings. `WriteOptions::checksum` (on by default) and `WriteOptions::binary_positions` (keeps source
  lines, so text cached as binary still reports them). `BinaryReader` is a pull reader in the usual shape
  (`is_multiple`, `has_positions`, `has_checksum`, `attr_positions`), linear when fed in tiny pieces; newer versions,
  unknown flags or tags, bad varints, invalid UTF-8, damaged checksums and truncation are refused with byte offsets
  (errors with line 0 and an offset now display as `byte 12: ...`), and lengths beyond the limits fail before any
  allocation. `Event` (now `#[non_exhaustive]`) gains `Bytes`, `StartElement`, `EndElement`, `Comment`, `CData`,
  `Instruction` and `Doctype`, the one event type every format shares (`XmlEvent::into_event`);
  `Document::events` walks any subtree as events without recursion. New fuzz target `parse_binary`.
- Piece 3a2, streaming writers: `JsonWriter`, `XmlWriter`, `CsvWriter` and `BinaryWriter` take events (`write`,
  `write_at`, `write_node` for a subtree) and write to any `io::Write` without a tree, giving the same output as
  the tree writers for the same events. They are checked state machines: keys only in objects and each followed by a
  value, every start closed by its own end, one root value; any other order, an unclosed container at `finish`, or
  a format rule broken (XML names and documents, CSV rows, numbers) is an error, and the first error sticks.
  `JsonWriter::lines` writes JSON Lines and `BinaryWriter::multiple` a run of values read back as an array;
  `CsvWriter` takes object rows' columns from the first row or from `columns` given up front; pretty XML indents
  an element when its first child is markup (text after that is refused). The `Events` adapter pulls events from
  any `io::Read` through any `PullReader` (`JsonReader`, `XmlReader`, `CsvReader`, `BinaryReader`) as an iterator,
  with `bytes_read` for progress.
- Piece 3b1, mapping to Rust types: `ToData` (to an owned `Value`) and `FromData` (from a `Node`, so errors keep
  the source position) for the integers (range-checked, wide ones through bignums), floats (f32 written in its
  shortest form, bit-exact back), bool, char, String, `()`, Option (null or missing is `None`), Box, Vec,
  VecDeque, BTreeSet, BTreeMap (string or integer keys), arrays and tuples (exact lengths), `Bytes` (bytes nodes
  or base64 strings), `Value`, `Vec2` (`[x, y]` or `{x, y}`) and `Color` (`"#rrggbbaa"`, `"#rrggbb"` or
  `[r, g, b(, a)]`). `bk_data_struct!` (defaults, renamed entries, skipped fields) and `bk_data_enum!` implement
  both for your own types. `MapOptions` chooses whether unknown fields are errors and whether values read from text
  (`lenient()`, for CSV and XML). Mapping errors carry a path: `line 3, column 9: players[2].hp: expected an
  integer, found a string` (`DataError::path`, `in_key`, `in_index`, `new`, and `data::expected`).
  `Document::map` / `from_data`, `data::from_json` / `to_json` / `from_binary` / `to_binary`, `write_value` on every
  streaming writer, and `DocBuilder`, which builds one document per value from events (with positions) for
  reading huge files a record at a time.
- Piece 3b2, XML in place and ECS components as data: `bk_data_struct!` types, `Vec2`, maps and collections read
  straight from XML elements (a field is an attribute or the child elements of that name, repeated children fill
  a `Vec`, `#text` is the element's own text, text-only elements read as their text, empty ones as structs with
  every field missing; values read as text, positions kept, attributes' included; unknown attributes, children
  and text follow `MapOptions`); `FromData::from_items` hook; `data::from_xml`, `to_xml`, `to_element`,
  `from_csv` and `to_csv` shortcuts. ECS: `EntityMap` (entities numbered from 1 per document, like the world
  text's `#n`), `World::component_to_data` (an object of fields: vec2 `[x, y]`, color `"#rrggbbaa"`, enums by
  name, entities by number or null) and `World::component_from_data` (from an object or XML element; adds the
  component, missing fields keep their values, all-or-nothing, `no entity 7 in this document`), for runtime and
  Rust components alike.
- Piece 4a, the data C API (`bk_data_*`): documents are `BkDataDoc` handles and nodes `uint32_t` ids. Read with
  `bk_data_parse` / `bk_data_load` in any format (`BK_DATA_JSON`, `_XML`, `_CSV`, `_BINARY`) under one
  `BkDataOptions` (`bk_data_options_default`; limits, duplicates, multiple values, XML and CSV options, and the
  writing options), navigate (`bk_data_root`, `_node_kind`, `_len`, `_parent`, `_child`, `_key`, `_pos`,
  `bk_data_object_find` / `_find_all`), read values through `BkDataValue` with text by length (`bk_data_node_text`,
  `_name`), work with elements (attributes by index or name with positions, own text, namespaces, set/remove
  attributes, normalize text), build (`bk_data_add`, `_append`, `_set`, `_remove`, `_add_copy`), compare
  (`bk_data_same`) and write to a buffer or file (`bk_data_write`, `bk_data_save`). Input errors are
  `BK_ERR_DECODE`, misuse `BK_ERR_INVALID`; `bk_data_error_position`, `_path` and `_text` give the parts of the last
  data error. Streaming: `BkDataReader` (`bk_data_reader_new`, `_feed` in any pieces, `_finish`, `_next` giving
  `BkDataEvent`s with their text, name and attributes read by length; CSV gives raw fields and row ends) or whole
  documents with `bk_data_reader_next_document` (one per top-level value, one per row for CSV); `BkDataWriter` to
  memory (`bk_data_writer_take`, `_pending`) or a file, plain, JSON Lines or several binary values, taking events or
  subtrees, CSV columns up front, order checked. ECS components as data: `BkEcsEntityMap` (`bk_ecs_entity_map_*`),
  `bk_ecs_component_to_data` and `bk_ecs_component_from_data` (with `BkDataMapOptions`). Internally, CSV's row
  building is shared by the tree reader and the per-row documents. docs/c-api.md has a Data formats section with
  runnable examples; tests/ffi_data.rs (C against Rust, pieces against whole, round trips, hostile input) and
  tests/c/data_smoke.c (in CI).
- Piece 4b1, data from Python: new module `brightkiln.data`. `loads_json` / `dumps_json` (and `_xml`, `_csv`,
  `_binary`, plus `load` / `save` for files) read and write plain objects: ints of any size, bit-exact floats,
  `decimal.Decimal` for bignums that are not whole numbers, `bytes`, lists, dicts (or `data.Pairs`, keeping repeated
  keys), and `data.Element`, `Comment`, `CData`, `Instruction` and `Doctype` for XML; options are keyword arguments
  mirroring `BkDataOptions`, and JSON Lines and several binary values read and write as lists. Plain objects cross
  into the library in one call each way, carried in the binary form. `data.Document` / `data.Node` walk, edit and
  build trees whose nodes keep their positions (elements, attributes, namespaces and repeated keys included), and
  write or save any subtree. `data.Reader` streams `data.Event`s or one `Document` per value or CSV row, from bytes,
  a file or anything readable, fed in pieces split anywhere; `data.Writer` streams events and whole values to
  memory or a file (JSON Lines, several binary values, CSV columns up front). Errors are `data.DataError`, a
  `ValueError` with `line`, `column`, `offset`, `path` and `message`. New python/tests/test_data.py (Hypothesis
  round trips through JSON and the binary form).
- Piece 4b2, mapping from Python: `data.from_data(cls, src)` reads plain objects, a `data.Node` or a `data.Document`
  as typed values, and `data.to_data(obj)` writes them back, with the Rust mapping's rules, messages and paths
  (`players[2].hp: expected an integer, found a string`) plus line and column when the source has positions. Types:
  int, float, bool, str, bytes (or strict base64), None, Any, Optional, list, tuple, set, frozenset, dict with str or
  int keys, Enums (by value, else name), dataclasses (renames and skips through field metadata), NamedTuples,
  annotated classes (`__data_names__`, `__data_skip__`), and the markers `data.Vec2` and `data.Color`; options
  `unknown_fields`, `from_text` and the `lenient` / `strict` shortcuts. Shortcuts `from_json` / `to_json` and the
  same for binary, XML (elements read in place, as in Rust) and CSV. ECS: `ecs.EntityMap` and
  `World.component_to_data`, `component_to_node` and `component_from_data` over the C calls. New
  python/tests/test_data_map.py (an error table matching Rust's, XML in place, Hypothesis round trips through every
  format).
- Piece 5a1, prefabs in world text (Rust): `prefab "Name"` blocks (`from "Other"` for variants) define reusable
  entity templates, and `entity "Name" from "Prefab"` makes an instance with edits: changed fields, added components,
  `- Component` removals, `at "Child/Path"` edits to a prefab child (renames, `#n`, extra children) and
  `- at "Path"` removals. `World::define_prefab` (from a live tree; the root becomes an instance), `instantiate`,
  `prefab_names`, `prefab_of`, `unlink`, `remove_prefab` and `to_text_flat`. Saving writes instances as their
  differences from the prefab; redefining a prefab updates live instances wherever they still hold the old value.
  World text with prefabs starts `brightkiln-world 2`; worlds without are written exactly as before.
  `WorldTextError` gains `column` and is displayed as `line 3, column 9: message`. New tests/ecs_prefab.rs.
- Piece 5a2a, the world as data (Rust): `World::to_data` (JSON and the binary form) and `World::to_element` (XML)
  write the same model as world text (prefabs, instances as what differs from their prefab, entity references as
  local `"id"` numbers; `_flat` variants write everything in full), and `World::load_data` reads either shape back
  with the same loading and update-on-redefine rules. The world's own keys, elements and attributes are always
  checked; component fields follow `MapOptions`. Errors have line, column and path
  (`entities[0].components.Stats.target: no entity 7 in this document`) and change nothing. Shortcuts `to_json`,
  `load_json` (strict), `save_data` / `load_data_file` with the new `data::Format`. Component field reading is
  shared with `component_from_data`. New tests/ecs_worlddata.rs (exact shapes, JSON and XML error tables, files,
  special values, a proptest of random prefab worlds through JSON, binary and compact/pretty XML).
- Piece 5a2b1, prefabs and the world as data from C: `bk_ecs_prefab_define`, `_instantiate`, `_remove`, `_unlink`,
  `_count`, `_name` and `_of`; `bk_ecs_world_to_text_flat`; `bk_ecs_world_text_error_position` (line and column of
  the last world text error on the thread); `bk_ecs_world_to_data` (into a document, under any node),
  `_write_data`, `_save_data`, `_load_data` (from a document node), `_read_data` and `_load_data_file`, with load
  errors as `BK_ERR_DECODE` carrying a position and path. `bk_data_add_copy` now copies without recursion, so
  subtrees of any depth can be copied (it used to refuse beyond 512 levels). New tests/ffi_world_data.rs (bytes equal
  to Rust's in every format, flat or not, compact or pretty; a load error table checked against Rust; prefab calls;
  files; deep copies; a proptest of random worlds), additions to tests/c/data_smoke.c, and a "The world as data"
  section in docs/c-api.md.
- Piece 5a3, worlds of any depth: saving and loading a world (world text, JSON, XML and the binary form, flat or
  with prefabs) no longer recurse over the hierarchy, so a chain 100 000 entities deep saves and loads on a 2 MiB
  stack. Every walk over specs and prefab expansions (writing, reading, expanding prefabs and variants, numbering
  references, comparing, copying and dropping them) uses its own stack; the data forms are built a node at a time
  instead of through one deep `Value`; error paths are kept in a shared table instead of a copy per level. Output,
  error messages and positions are unchanged (checked against the previous version on 400 random worlds and
  thousands of damaged documents). New `World::read_options` (the default read options without a depth limit):
  `World::load_json` uses it, and so do `bk_ecs_world_read_data` and `bk_ecs_world_load_data_file` given null read
  options; `World::load_data_file` takes the options given. Giving a childless entity a parent (as loading does
  for every entity) no longer walks the new parent's ancestors. Indented output (world text, pretty JSON and XML)
  still grows with the square of the depth. New tests/ecs_deep.rs.
- Piece 5a3b, prefab bookkeeping in linear time: a prefab node is now known by its serial in the prefab's
  expansion (with each prefab's parent and child-index tables built once) instead of by a path of child indices, so
  instance links, saving instances, matching their entities and redefining prefabs cost time and memory linear in
  the world's size: deep prefab children, deep `at` edits, instances nested in instances, long variant chains and
  wide prefabs (children found by name through an index; "given twice" through a set). `at` edits made while saving
  get a path only when they are written; redefinition matches old prefab children to new ones parent by parent and
  gathers links once for all changed prefabs, then brings world transforms up to date once from the topmost updated
  instances. Moving an entity among its own siblings no longer walks its parent's ancestors. Output, error messages
  and positions are unchanged (checked against the previous version on 400 random worlds and thousands of damaged
  documents), with three deliberate changes. Fixed: when updating one instance destroyed a prefab child holding
  another instance, that dead instance was still updated and its new prefab children were left as stray root
  entities. An instance entity that no longer sits where its prefab puts it follows its prefab node through a
  redefinition (or stops being part of the instance when that node is gone) instead of keeping an index path that
  the new prefab reads differently. World transforms are brought up to date once, after every instance is updated,
  so an entity whose Transform2D the update removes keeps its last GlobalTransform2D instead of one computed half
  way through. tests/ecs_deep.rs now checks
  prefabs at 100 000 deep through compact JSON, binary and compact XML (instances nested 100 000 deep, a redefined
  100 000-long variant chain, a 50 000-wide prefab). An `at` edit at depth d still writes a path of d steps.
- Piece 5a3b2, world transforms in linear time: the physics sync (placing bodies and reading them back), the
  emitter sync and prefab redefinition share one cache of world transforms per pass, each entity computed once
  from its nearest computed ancestor (the same fold, so results are bit-identical); a body whose Transform2D the
  sync writes drops only its own cached subtree. `World::destroy_keep_children` computes the entity's world
  transform once and splices its children into its place in one step, so it costs time linear in the number of
  children at any depth (before: their number squared, plus the depth for each child with children of its own).
  Results are unchanged (checked against the previous version on 400 random scenes of nested bodies, emitters,
  reparenting and `destroy_keep_children`). New tests/ecs_globals.rs: bodies and emitters along a 100 000-deep
  chain, `destroy_keep_children` of an entity 50 000 deep with 50 000 children.
- Piece 5a2b2, prefabs and the world as data from Python: `ecs.World.define_prefab`, `instantiate`,
  `prefab_names`, `prefab_of`, `unlink`, `remove_prefab` and `to_text_flat`; `World.to_data` (a `data.Document`
  holding the world object, or the `<world>` element with `xml=True`; `flat=True` for no prefabs), `to_node` (a world
  inside a bigger document), `load_data` (from a Node, a Document, a dict or XML elements), `write_data` /
  `to_json`, `save_data`, `read_data` / `load_json` and `load_data_file` in JSON, XML and binary. Errors are
  `data.DataError` with the line, column (or byte offset) and path the library reports; the reading calls have no
  depth limit unless `max_depth` is given, and are strict unless given a mapping keyword. `ecs.WorldTextError` has
  a `column`, and reads as `line 3, column 9: msg`. New python/tests/test_world_data.py: the library's error tables,
  random prefab worlds through JSON, binary and XML (compact and pretty), prefab redefinition, a 20 000-deep world.
- Piece 5b, python/data_demo.py, a level-data browser: a level kept as JSON (entities), CSV (tile grid) and XML
  (settings), written by the demo into its folder, shown as a tree of nodes (a `ui.RowSource` keyed by node id) with
  an inspector of the selected node (kind, path, line and column; values and attributes edited through `Node.set`
  and `set_attr`) and drawn from all three through the mapping layer (dataclasses, an Enum, a `#text` field, read in
  place from the XML element). F1 writes every document in every format with its size and a round-trip check (or
  the library's reason a format cannot hold it), F2 streams a generated JSON Lines file through `data.Writer` and
  then `data.Reader` 64 KiB a tick with a progress bar, F3 shows broken files' errors with line, column and path
  and a mark under the column, F4 saves an entity world (a prefab and its instances) inside a save document and
  loads it back. Both loops, both windows; tests in python/tests/test_demos.py.
- Piece 5c1, data docs: a "Data formats" chapter in docs/tutorial.md (chapter 18; "When something goes wrong" is
  now 19) with runnable examples of plain objects and JSON options, XML, CSV, the binary form, documents with
  positions and editing, errors and limits, streaming, mapping to classes, components and worlds as data, pitfalls
  and data_demo.py. Rustdoc: every public item of `brightkiln::data` documented (event and value variants, `Pos`,
  `DataError` fields with an example), broken links fixed, and the ECS module docs cover world data, component
  mapping and prefabs. docs/c-api.md names every `bk_data_*` call; new scripts/check_c_docs.py lists header
  functions the C docs never mention (it understands the `_suffix` shorthand), and test_docs fails on any gap in
  the data, prefab, entity-map and world-data calls.
- Piece 5c2, C API docs completeness: every C function is now named and described in docs/c-api.md or
  docs/audio.md. 5c2a: docs/audio.md's "From C" covers buffers, files and synthesis, the mixer (voices, buses,
  effects, events), the soundboard and output and streams, and docs/c-api.md gains "Drawing on surfaces" and "The
  GPU" (with the window twins). 5c2b: the rest: event kinds, commands and the four ECS syncs one by one, the
  collision grid's editing, lists and casts, every physics body accessor, emitter and particle-set state, the UI
  getters beside their setters, camera, tile-layer, action and gamepad reads, and `bk_version`, with runnable C
  examples extended or added for each (events and commands, the syncs, grid queries and casts, an impulse, emitter
  state). The Conventions now list every checked-handle area and say several windows can be open at once; Complete
  examples lists the particle and display smoke tests. test_docs fails on any undocumented `bk_` function.
- Piece 5c3, whole-crate rustdoc: `#![warn(missing_docs)]` on the crate, and every public item documented (989
  were not: key codes, the C ABI's constants and struct fields, gamepads, actions, the window, UI, audio, GPU,
  collision, ECS fields and more). The C ABI's new comments reach include/brightkiln.h. The crate root's docs are now
  an overview of the whole library (a first program, the modules by area, features, conventions, then the C ABI's
  conventions). New runnable module examples: actions, collision, gamepads (a virtual pad), sprite blits, timers,
  presenting, keys, and audio (playing a tone through the mixer, buses and looping, effects, the soundboard,
  synthesis). Key code docs come from scripts/gen_keys_rs.py. `cargo doc` gives no warnings with `-D warnings` in
  every feature set (the broken `Actions::handle_event` link is fixed).
- Piece 5c4, an accuracy sweep of the guides and the README. The tutorial says what is true now (several windows,
  sound, worlds saved as data with prefabs) and has a new chapter, "19. Sound and music": playing short sounds and
  streamed music, buses, effects, rendering without a sound card and the soundboard, in plain steps; "When something
  goes wrong" is now 20. New `python/audio_demo.py`: a small room full of sound (effects, a streamed generated tune,
  buses with a low-pass and a delay, a hum that follows the ball, drum pads with choke groups), driven by input
  actions on a fixed step, with `--silent`, tested headless for exact, repeatable sound. The Python reference no
  longer says only one window can exist, describes which windows a `run()` loop drives, drops limits that 0.31
  removed (cursor shapes, drag hovering, 511-byte file paths), has a contents list, and follows the tutorial's
  order, with the audio sections after data. The audio guide points to the tutorial chapter and the demo. The
  README is rewritten for what brightkiln is now: every demo, new sections on collision and physics, the ECS and
  data formats, the tutorial's chapters, Testing rows for every area, and Known limits for data formats and a Linux
  window note. The README's Python examples are now run by the documentation tests too.

## 0.31.0 (2026-11-07)

Display fundamentals. A window's surface or GPU canvas can follow the window's size at its real pixel density
(sharp on high-DPI screens; resize events carry the surface size, the logical size and the scale, so a UI reflows
at `Ui.scale` instead of stretching); fixed, scaled surfaces stay the default. Windows have size limits and four
modes (windowed, borderless fullscreen, maximized, exclusive fullscreen at a video mode from a monitor's list), GPU
windows have vsync control, and a mode change asked for while another is under way is held so the window ends in
the mode asked for last (on macOS borderless is instant fullscreen on the current desktop). More than one window can be open, software and GPU alike, each with its own events, state
and id (`BkInputEvent.window`), polled one by one or all driven by one `run()` loop through frame callbacks; GPU
windows share a GPU context by default. Each window has its own cursor shape (thirteen, plus a per-widget UI
cursor), and files dragged onto a window arrive as hover, drop and cancel events with full paths. The built-in font
is reachable from C and Python. All of it from Rust, C and Python, with the UI and editor demos on following
windows (the editor with a second view) and a new window demo.

- Piece 5b2c, a macOS fix before the release: winit 0.29.15 deadlocks when macOS refuses a system fullscreen entry
  (seen as a hang when a window was closed while borderless and the next one went borderless at once). On macOS
  `BORDERLESS` now uses instant fullscreen on the current desktop (menu bar and dock hidden, no animation and no
  ~400 ms stall; `get_window_mode` still reports `BORDERLESS`), opening borderless included. Leaving it turns it off
  first; going borderless from system fullscreen leaves that first and finishes once the window has settled; with a
  monitor number the window is moved there first ("the window could not be moved onto that monitor" otherwise).
  Several borderless windows are re-stacked when one leaves out of order, so the dock and menu bar come back, and a
  window closed while borderless gives them back. System fullscreen entries (exclusive, the title-bar button) wait,
  across all windows, until none is under way and a second has passed since the last started or ended; a window
  closed in system fullscreen counts. A mode change also notices the window's size changing without a resize
  event (macOS drops those a window sends between two pumps of a polling loop), so polling loops no longer wait out
  the 3 s timeout per change. On macOS a system fullscreen change counts as done only once the window has really got
  there: an entry when the window reports the mode and covers its monitor (allowing for a camera notch), leaving when
  it is out of system fullscreen, then quiet for 250 ms; readings during the animation (the new mode at the old size,
  or a size larger than the screen) do not count, and such a change gives up only after 8 s. Known limit on macOS: winit 0.29 keeps the exit a
  finished `run()` asked for, so exclusive fullscreen asked for by a polled window after a `run()` loop has ended in
  the same process never finishes its transition and does not come back to windowed (moving to winit 0.30 fixes it). A change asked for right
  as exclusive fullscreen seemed to settle was lost before. Unit tests of the hold, two-step changes, re-stacking and
  arrival; `scripts/mac_check_5b2.py` part 3 (`--macos-only`): close while borderless or exclusive then the same at
  once, two borderless windows, the other monitor, and a hang watchdog; a failing case prints the mode each window
  ended in and a per-frame trace of the last change.
- Piece 5b2b, the release. README: the window demo in the demo list, a "Windows and displays" section and a row in
  the tests table; tutorial pointers to `python/window_demo.py` (fullscreen and monitors, more than one window,
  cursor shapes and dropped files, "Where next"), and the old one-line "Dropped files" section folded into
  "Cursor shapes and dropped files"; ROADMAP: 0.31.0 done; `scripts/mac_check_5b2.py`, a hand check on a real
  screen (the window demo's tour, exclusive fullscreen included unless `--no-exclusive`, and fast mode changes 0, 1
  and 6 frames apart and in seeded random bursts, each in both loops and both window kinds); version 0.31.0
  (`bk_version()` 0x001F00).
- Piece 5b2a, mode changes that are never lost. On macOS a window-mode change asked for while a fullscreen animation
  was still running was dropped (borderless, then maximized and windowed a few frames apart ended maximized). Now
  every window keeps its mode changes: a change asked for while an earlier one is under way is held, only the last
  one asked for is kept (one asking for what the change under way gives drops the held one), and it is given to the
  window system once the window has settled: it has resized and then been quiet for 250 ms, and, into or out of
  fullscreen, 1 s has passed since the change started; 3 s ends the wait in any case (a window system that ignores
  the change). If the window then reports another mode than the one asked for last (leaving fullscreen, macOS can put
  back the maximized state the window had before, and a change asked for as a window first appears can be lost), that
  mode is asked for again, up to twice. Held changes are carried on while the program polls (`pump_events`) or runs the window
  (each turn of the `run()` loop), for polled, run and joined windows alike. `set_window_mode` still checks the mode,
  monitor and video mode at once and reports errors as before; `get_window_mode` keeps reporting what the window is.
  New: Rust `Display::mode_changing` / `GpuDisplay::mode_changing`, C `bk_display_window_mode_changing` /
  `bk_gpu_window_window_mode_changing` (1 while a change is under way or held, 0 also for null), Python
  `is_mode_changing()` on every window. `python/window_demo.py`'s tour waits on it and no longer asks twice.
  Tests: Rust unit tests of the bookkeeping (held and last wins, a request for the change under way, hold, quiet,
  timeout, asking again when the window settles in another mode, no wait for the current mode, resizes noted by
  `Input`), C checks (display_smoke 128-130, gpu_display_smoke
  86-92: fast changes end in the last mode), `python/tests/test_mode_change.py` (fast changes in both kinds and both
  loops end in the last mode).
- Piece 5b1, the window demo. New `python/window_demo.py` covers every 0.31 point from one panel that reflows as the
  window changes (follow mode at the window's scale): status rows for the window mode, logical window size, surface
  size, scale, follow, vsync and the offered vsync modes (GPU), the monitors and the window's own; a list view of its
  monitor's video modes (the pick starts at the monitor's own size and highest refresh rate); keys F11 (borderless),
  Shift+F11 (exclusive fullscreen at the picked mode, a chord), M (maximized), W and Esc (windowed; Esc from windowed
  quits), F (follow on/off), V (cycle vsync), N (a second window showing its own id, sizes and events) and C (cycle a
  forced cursor shape, then back to the UI's); a grid with one cell per cursor shape (`set_widget_cursor`, so hovering
  shows it); and a drop area listing the last 8 hover, drop and cancel events from either window with window, index
  and full path. The `Game` never touches the window: `main` hands it a `WindowInfo` each frame and applies the
  requests it queues. Both loops, both window kinds; `--second` opens the second window at start, and `--tour` (with
  `--tour-frames N`) runs a scripted sequence through every mode, vsync mode, the second window and every cursor,
  each mode or follow step waiting (up to 5 s) for the window to report the change; `--no-exclusive` leaves exclusive
  fullscreen out. The slow monitor and video-mode lists are read only at start, after a mode change and when the
  window moves to another monitor, never per frame or per resize.
  Tests: `python/tests/test_window_demo.py` (requests, chords, Esc, drops, reflow at scale 2 and with follow off, the
  cursor grid, the video-mode list, the tour, software vs GPU within 2, and `--tour` through real windows in both
  loops and kinds) and six new run cases in `test_demos.py`.
- Piece 5a, the UI demos on following windows. `python/ui_demo.py` and `python/editor_demo.py` open their windows
  with `follow=True` (software and GPU): the UI's viewport is the surface's size in screen pixels and its scale the
  window's scale factor, set after opening and on every `VIDEORESIZE`, so resizing the window reflows the panels
  instead of stretching the game area and pushing the right-hand panel off the surface, and both are sharp on high-DPI
  screens. ui_demo's F3 factor (1x / 1.25x) now goes on top of the window's scale. Both demos show the UI's cursor
  every frame (`Ui.cursor` with the window's `set_cursor`): ui_demo's viewport has a crosshair of its own, the editor
  shows a hand over an object in the game. The editor gets a second view window (F6, or `--view` at start): the level
  alone at the window's own size, zoomed in on the selection (the wheel zooms, a click picks, keys drive the same
  actions), joining the main window's `run()` through `set_on_frame` or polled beside it; its close button closes it.
  The editor's actions gain `view` (F6). ui_demo's key hint is two short lines (a long one kept the game area from
  shrinking, so at 1.25x the panel overflowed even before) and its window has a smallest size (800 x 500). Fixed: a
  hit test between removing a widget and the next layout (`Ui::cursor` after an immediate-style panel dropped a
  widget) panicked on the removed widget. Tutorial: fitting a UI to a following window, the editor's second view.
  Tests: reflow at scale 2 and on resizes (nothing pushed off the surface), the cursors, the second view (centring,
  picking, cursor, zoom limits, keys, close) and its software vs GPU drawing within 2, and the editor run with the
  view in both loops and both window kinds.
- Piece 4, cursor shapes and dropped files. Thirteen `BK_CURSOR_*` shapes (arrow, text, hand, crosshair, wait, four
  resize directions, move, not-allowed, grab, grabbing; always built, in `brightkiln::cursor`) set per window with
  `set_cursor` / `cursor` (Rust `Display` and `GpuDisplay`, C `bk_display_set_cursor` / `bk_gpu_window_set_cursor`
  and their getters, Python `set_cursor` / `get_cursor` on every window and on `mouse`); the window system is asked
  only when the shape changes, and a hidden cursor keeps its shape. `Ui::cursor` (C `bk_ui_cursor`, Python
  `Ui.cursor()`) reports the shape the UI wants: resize arrows over and while dragging split bars, table column edges
  and floating windows' edges, move while dragging a panel or floating window, a closed hand while panning, an I-beam
  over enabled text fields and while selecting text; `set_widget_cursor` / `widget_cursor` give a widget (and its
  descendants) a shape of its own, `BK_CURSOR_AUTO` taking it away. Dropped files: new `BK_EV_DROPHOVER` (16) for
  each file a drag brings over the window and `BK_EV_DROPCANCEL` (17) for a drag that leaves (Python `DROPHOVER`,
  `DROPCANCEL`); file events now carry the file's place in its drop (`a`, Python `Event.index`), a per-window path
  serial (`c`) and the full path length (`d`), and the full path of any of a window's last 256 files is had by serial
  (`drop_path`, C `bk_display_drop_path` / `bk_gpu_window_drop_path`); Python's `Event.path` is always the full
  path. A full event queue never drops `DROPFILE`.
- Piece 3b, one `run()` for every window: a window given a frame callback (Rust `Display::set_on_frame` /
  `GpuDisplay::set_on_frame` on an `Rc<RefCell<..>>`, C `bk_display_set_on_frame` / `bk_gpu_window_set_on_frame`
  with a `{user, frame, release}` struct, Python `win.set_on_frame(fn)`) is drawn and presented by any run loop, at
  most once per frame and again after a resize, skipped while hidden, minimised or covered; its events go to the
  loop's one event callback, tagged with `window`. Windows can be opened and closed from the callbacks (a window
  closed from its own frame callback is freed when it returns; the window running the loop refuses, and in Python
  closing it stops the loop and closes it afterwards); with no event callback a closed extra window is hidden and
  leaves the loop (closed in Python). Other windows keep queueing their events; events a window queued before
  joining go to the loop. `flip` does nothing for windows a running loop presents. `has_on_frame` everywhere;
  `bk_display_close` / `bk_gpu_window_close` now return a status. Other windows keep their pace while the window
  running the loop is not drawn.
- **Display**, piece 3a: more than one window. Software and GPU windows can be open at once, sharing one event-loop session: polling
  any window checks the window system once and routes every event to its window's queue (a window nobody polls keeps
  a bounded backlog: motion and size changes merge from 1024 waiting events, the oldest drop beyond 4096 with their
  effect on the key and pointer state kept, `QUIT` and `RESIZED` never dropped); key and pointer state per window; a
  window's close button gives `QUIT` for that window only. Window ids from 1, never reused: `Display::id`,
  `GpuDisplay::id`, C `bk_display_window_id` / `bk_gpu_window_id`, and a `window` field at the end of `BkInputEvent`
  (ABI change; Python `Event.window`). GPU windows share the GPU context of the first open GPU window that can present
  to them (`GpuDisplay::open_on` / C `bk_gpu_window_open_shared` / Python `gpu.Window(context=...)` pick one).
  Python: `bk.Window` (the software window; `display` is one), and every window gains `id`, `is_key_down`,
  `get_pressed_keys`, `get_mouse_pos`, `get_mouse_buttons`, `mouse_in_window` and its own `has_focus`; `key` and
  `mouse` talk to the main window (`display`, else the oldest open window).
- **Display**, piece 2b: the built-in font from C and Python. `bk_font_builtin()` makes bk_sans as a `BkFont`
  (released with `bk_font_free`) and `bk_font_builtin_data(&len)` gives its TrueType bytes (owned by the library);
  Python has `Font.builtin()` and `Font.builtin_data()`. bk_sans gains the arrows ← ↑ → ↓ and the minus sign −,
  so input-action labels draw with it. The demos, the README, tutorial and reference examples, the Rust examples
  and the tests that only need some font now use the built-in font; DejaVu Sans stays only for tests that load a
  font file or need characters bk_sans lacks, and for the existing golden images. `ui_demo.Game` takes an optional
  `second_font` instead of a font path.
- **Display**, piece 1: software windows whose surface follows the window's size. `WindowOptions` (C:
  `BkWindowOptions` from `bk_window_options`, checked by `bk_window_options_check`; Rust: `Display::open_with`;
  C: `bk_display_open_ex`) gives the size, the surface mode (`BK_SURFACE_FIXED`, the default and the old behaviour,
  or `BK_SURFACE_FOLLOW`), high-DPI (one surface pixel per screen pixel, or per logical pixel), resizable and
  minimum/maximum sizes. A following surface is resized in place when the program is given `BK_EV_RESIZED` (the
  pointer and the Python `Surface` stay the same), and mouse positions are in its pixels. `BK_EV_RESIZED` now also
  carries the window's logical size (`c`, `d`) and scale factor (`fx`); for a following surface `a`, `b` are its
  size. At run time: `set_surface_mode`, `surface_mode`, `high_dpi`, `scale_factor`, `window_size` (screen
  pixels), `set_resizable`, `set_min_size`, `set_max_size`. `Surface::resize` (C `bk_surface_resize`, Python
  `Surface.resize`). Python: `display.set_mode(..., follow=, high_dpi=, resizable=, min_size=, max_size=)`,
  `display.get_follow` / `set_follow` / `get_scale` / `get_window_size` / `set_resizable` / `set_min_size` /
  `set_max_size`, and `window_size` and `scale` on `VIDEORESIZE` events. A window that fails to open no longer loses
  the event loop for the next one.
- Piece 2a: the GPU window's canvas can follow the window's size too (`GpuDisplay::open_with`, C
  `bk_gpu_window_open_ex`, Python `gpu.Window(..., follow=True, ...)` with every `display.set_mode` keyword), resized
  in place behind the same handle when the `BK_EV_RESIZED` event is delivered, with mouse positions and events in
  canvas pixels and the scale factor; never larger than the GPU allows. `Canvas::resize` / `bk_gpu_canvas_resize` /
  `Canvas.resize` keep the top-left pixels like `Surface::resize`. Window modes for both windows: windowed,
  borderless fullscreen, maximized and exclusive fullscreen (`BK_WINDOW_*`; Python `WINDOWED`, `BORDERLESS`,
  `MAXIMIZED`, `EXCLUSIVE`), at open (`WindowOptions::window_mode`) and at any time (`set_window_mode`), with the
  monitor list, each monitor's video modes (largest first) and the current monitor (`BkVideoMode`, `BkMonitorInfo`;
  Python `VideoMode`, `Monitor`, `get_monitors`, `list_modes`). Vsync for GPU windows (`BK_VSYNC_FIFO`, `_MAILBOX`,
  `_IMMEDIATE`; `WindowOptions::vsync`, `set_vsync`, `vsync_modes`), falling back to FIFO where the system lacks a
  mode. `BkWindowOptions` gains `window_mode` and `vsync` at the end.

## 0.30.0 (2026-11-02)

- **ECS**, piece 1: the store, from Rust (`brightkiln::ecs`). A `World` of entities (`Entity`: a slot index and a
  generation in 64 bits, 0 meaning none; freed slots are reused first-in first-out with a new generation, so stale ids
  are caught, and a slot whose generation would wrap is retired) and their components, each component type a sparse
  set. Components are Rust types, made with `bk_component!` (which lists their fields) or a hand-written `Component`
  impl, or registered at run time by name and fields (`register_dynamic`; `FieldKind`: bool, i32, u32, f32, vec2,
  color, entity, enum, text) and stored as bytes laid out like a C struct (`ComponentInfo::offset` / `size`,
  `bytes` / `set_bytes`). Both kinds are reachable by component id and field index (`add_id`, `remove_id`, `has_id`,
  `get_field` / `set_field` with `Value`, `components_of`). Typed queries (`query`, `query_mut` over `&T`, `&mut T`
  given as `Mut`, `Option<..>` and tuples of up to 8, with `with` / `without` / `changed` / `added` filters) and
  queries by id (`Query`, `query_entities`) list entities in a deterministic order: the dense order of the smallest
  required component. Change detection by ticks (`tick`, `advance_tick`, `added_tick`, `changed_tick`; `Mut` marks a
  change only when written through). `Commands` record changes during a query (`spawn` makes the entity at once) and
  `World::apply` runs them in order. `EcsError` for failures.
- **ECS**, piece 2: systems, events, the hierarchy and world text, from Rust. A `Schedule` of named systems
  (`add`, `add_before`, `add_after`, `remove`, `names`, `last_run`; any `FnMut(&mut World, &mut SystemCtx)` or
  `System` impl) runs in order once per fixed step (`run(world, dt)`): the world's tick advances before each system,
  `SystemCtx` gives `dt`, the system's `last_run` and `this_run` ticks (for `changed` / `added` filters) and
  `commands`, applied after the system returns. Events: Rust event types (`send_event`, made like components) and
  runtime kinds by name and fields (`register_event_dynamic`, `send_event_values`, `read_event_seqs`,
  `event_field`), each with a sequence number, held for the step they were sent in and the next (`update_events`,
  called by `Schedule::run`), read once per `EventCursor` (`read_events`; `SystemCtx::read` keeps a cursor per
  system). The world sends `Spawned` (for `Commands::spawn` when applied), `Destroyed`, `ComponentAdded` and
  `ComponentRemoved`. Hierarchy: parents, ordered children and an ordered root list (`set_parent` with a sibling
  index, refusing cycles with `EcsError::Cycle`; `parent`, `children`, `child_count`, `roots`, `sibling_index`,
  `descendants`, `clear`); `destroy` now takes the descendants, `destroy_keep_children` moves them to the
  grandparent keeping their world transforms (as `set_parent_keep_global` does), and `Commands` gained
  `set_parent`, `destroy_keep_children` and `send_event`. Built-in components `Name`, `Transform2D` (position,
  clockwise degrees, scale, relative to the parent) and `GlobalTransform2D`, kept by `propagate_transforms`
  (rotation and scale compose without skew; `compose`, `local_of`, `apply`). World text (`to_text` / `load_text`,
  `save` / `load`): indented `entity` lines with names and `#n` ids for referenced entities, component lines of
  `field=value`, floats that read back to the same bits; loading adds new roots and reports errors with their line
  (`WorldTextError`), changing nothing.
- **ECS**, piece 3: built-in game components and their syncs, sprite drawing and editor views, from Rust. New
  built-in components (ids 4 to 10, so other components now start at 11): `Velocity` (moved by
  `integrate_velocity` when there is no body), `Sprite` (app image key, sheet frame, pivot, tint, flips, z,
  visible), `SpriteAnim` (a named clip, time, speed, playing), `Body` and `Collider` (shape rect / circle / segment
  with size and offset, body kind, mass, material, layers, sensor), `Emitter` (a named particle preset, offset,
  follow angle, linger) and `CameraFollow` (offset, priority, active); built-in events `Contact` (kind 5) and
  `AnimFinished` (6). Syncs, each a `System` over a shared object it locks and usable without a schedule:
  `PhysicsSync` keeps a `collide::World`'s bodies (which it owns) in step with colliders (`push`: bodies made,
  reshaped, remade on a kind change, removed with their entity or collider, moved when the entity moved; `step`;
  `pull`: positions back into `Transform2D` relative to the parent and velocities into `Velocity`, contacts sent as
  `Contact`), `AnimSync` plays clips by name into `Sprite::frame`, `EmitterSync` makes emitters from presets in a
  `ParticleSet`, moves them with their entities and stops (lingering) or removes them when the entity goes, and
  `CameraSync` points a `Camera2D` at the highest-priority follower. `sprite_draws` lists visible sprites by z with
  ties in hierarchy order; `draw_sprites` (and `draw_sprites_gpu`) draw them through an optional camera, taking
  frames from each image's sprite sheet. `EntityInspector` (a `PropertySource`: a group row per component then its
  fields, keys from `inspector_group_key` / `inspector_field_key`; edits advance the tick and propagate an edited
  transform) and `Outliner` (a `RowSource` over the hierarchy keyed by entity bits, labelled by `entity_label`)
  show a shared world in the UI. World text leaves out `Body` (the sync remakes bodies after loading).
- **ECS**, piece 4a: the store, systems, events, hierarchy, transforms and world text from C and Python. C
  (`bk_ecs_*`): `BkEcsWorld`, `BkEcsSchedule` and `BkEcsCommands` handles; entities as `uint64_t`; components
  registered with `BkEcsFieldDef`s and read and written by id and field index with `BkEcsValue` (text by length and
  `_text` calls), as bytes, or as `BkEcsTransform`s; the built-ins as `BK_ECS_C_*` / `BK_ECS_EV_*`; queries with
  `BkEcsQuery` (`with`, `without`, `changed` / `added` since a tick); commands (`bk_ecs_cmd_*`, `bk_ecs_apply`,
  callbacks with `BkEcsCommandFn`); systems as `BkEcsSystem` callbacks, which may use their world freely while they
  run, with a `BkEcsSystemCtx` for `dt`, ticks, their commands and their own event cursors; events with
  `BkEcsEventCursor`; the hierarchy, transform propagation and transform math; world text, save and load (with the
  bad line). Python `brightkiln.ecs`: `World` (components as dicts of field values, queries, events as
  `(seq, fields)`, hierarchy, `Transform`s, text), `Commands`, `Schedule` of `fn(world, ctx)` systems (exceptions
  re-raised after `run`), `SystemCtx`, `EventCursor`, `ComponentType` / `EventType` (the built-ins as module
  attributes) and `WorldTextError`. Docs: the C API's ECS section, the Python reference and tutorial chapter 17.
- **ECS**, piece 4b: the built-ins, syncs, sprite drawing and editor views from C and Python. C: typed
  `BkEcsVelocity`, `BkEcsSprite`, `BkEcsCollider` (`BK_ECS_COLLIDER_*` shapes) and `BkEcsCameraFollow` get / set calls
  with initialisers, `bk_ecs_get_name` / `_set_name`, `bk_ecs_get_body`; `bk_ecs_integrate_velocity` and ready-made
  `bk_ecs_velocity_system` / `_propagate_system`; `BkEcsPhysicsSync` (over a `BkPhysicsWorld`), `BkEcsAnimSync`
  (clips copied from `BkAnimation`s), `BkEcsEmitterSync` (over a `BkParticleSet`, presets from `BkEmitterConfig`s)
  and `BkEcsCameraSync` (over a `BkCamera`) handles, each with its plain calls and a `_system` call filling a
  `BkEcsSystem` that shares it (lock order: world, then sync, then what it drives); `bk_ecs_sprite_draws` as
  `BkEcsSpriteDraw`s, `bk_ecs_place_sprite`, and `bk_ecs_draw_sprites` / `_gpu` with a key -> image table;
  `BkEcsInspector` and `bk_ecs_inspector_source` / `bk_ecs_outliner_source` filling a `BkUiPropertySource` /
  `BkUiRowSource` (while the world is busy on another thread they answer from what they last read and refuse
  edits). Python: `World.integrate_velocity`, `World.sprite_draws` (`SpriteDraw`), `draw_sprites` (Surface or GPU
  canvas), `VelocitySystem`, `PropagateSystem`, `PhysicsSync`, `AnimSync`, `EmitterSync`, `CameraSync` (all usable
  in `Schedule.add`), and `EntityInspector` / `Outliner` for `ui.Ui.set_inspector_source` / `set_view_source`.
  Rust: the inspector and outliner logic moved to crate functions over `&mut World` (behaviour unchanged).
- **ECS**, piece 5: the demos. New `python/ecs_demo.py`: an arena game whose every object is an entity (walls, ship,
  drones each carrying a spinning ring of pods, coins, bullets, explosions and a "game" entity with the score), with
  runtime components and a runtime event, one `Schedule` on the fixed 1/60 s step (input systems, the velocity and
  propagate systems, all four syncs, contact and AnimFinished handling, `changed` / `added` queries, Commands for
  spawning and for recursive or keep-children destroys), sprites drawn through the camera on a Surface or a GPU
  canvas, and F5 / F9 saving and loading the whole game as world text. `python/editor_demo.py` rebuilt on the ECS:
  the level is a world of group entities and their objects, the outliner is `ecs.Outliner`, the properties page an
  `ecs.EntityInspector` (edits change the scene), the objects table a `RowSource` over a query, Delete removes the
  selection with its children, F5 / F9 save and load the world. Both are in `test_demos.py` (both loops, both
  windows, software against GPU). Version 0.30.0.

## 0.29.0

- **UI advanced**, piece 1: panels, from Rust. Splits (`Ui::add_split`, `Orientation`): panes side by side or one
  under another with bars between them, shared by weight (`set_pane_weight` / `pane_weight`) and kept within each
  pane's minimum and maximum size; bars drag with the pointer, and a focused split moves its active bar with the arrow
  keys along its axis (8 logical pixels), Home and End, with Enter or Space picking the next bar. Tabs (`add_tabs`,
  `set_tab_title` / `tab_title`, `select_tab`, `selected_tab`, `tab_rect`): one page shown under a bar of headers; a
  click picks a page, dragging a header reorders the pages, focused tabs take Left / Right (Shift moves the page),
  and Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+Page Down and Ctrl+Page Up switch pages from inside (the tabs take the focus).
  Scroll boxes (`add_scroll`, `set_scroll_axes` / `scroll_axes`, `set_scroll_offset` / `scroll_offset`,
  `scroll_content_size`, `scroll_into_view`): children in a column that may be larger than the box, scrolled by the
  mouse wheel (`Ui::pointer_wheel`, also from `handle_event`, Shift for sideways, passing to an outer box at the end),
  by dragging an empty part of the content or anywhere with the middle button, by the scrollbars that show when
  needed (drag the thumb, press the track for a page) and by Page Up / Page Down; moving the focus with keys, the
  gamepad or `focus` scrolls the focused widget into view, and children scrolled out of view take no pointer input.
  Along a `Fill` axis the three ask only for their children's minimum sizes. New event kinds `Scrolled` and
  `Reordered` (`Changed` also covers bars and tab picks); new widget kinds `Split`, `Tabs` and `Scroll`. Themes gain
  the `split`, `tabs`, `tab`, `scroll` and `scrollbar` styles and `split_width` / `scrollbar_width`, in theme text
  too (older theme files still load). C gets only the new kind and event constants (`BK_UI_KIND_SPLIT`, `_TABS`,
  `_SCROLL`, `BK_UI_EVENT_SCROLLED`, `_REORDERED`) for now; the rest comes to C and Python in piece 4.
- UI docking (piece 2, Rust core + tests): `Ui::add_dock` with named panels (`add_dock_panel`) in a tree of splits and
  stacks the dock manages, normalized after every change; floating windows (`WidgetKind::Float`) that move by their
  title bar, resize by their edges, raise on press and keep inside the dock; dragging a tab out of its strip shows
  drop targets (join or split the stack under the pointer, or take a quarter along a dock edge) with a preview, and
  dropping elsewhere floats the panel; Escape cancels; `dock_move` with `DockTarget`; `UiEventKind::Docked`; layout
  saved and loaded as text by panel name (`dock_layout_text`, `set_dock_layout_text`, `save_dock_layout`,
  `load_dock_layout`, `DockLayoutError`); theme styles `dock`, `float`, `dock_preview` and values `dock_tear`,
  `float_border`, `dock_target` (older theme files still load); C constants `BK_UI_KIND_DOCK`, `BK_UI_KIND_FLOAT`,
  `BK_UI_EVENT_DOCKED`.
- UI views (0.29 piece 3a): virtualized lists, trees and tables (`Ui::add_list`, `add_tree`, `add_table`) fed by a
  `RowSource` (`set_view_source`, `view_invalidate`) that is asked only for the rows that show, cached and recycled as
  they scroll; selection, cursor and expanded rows kept by key (`SelectionMode` None/Single/Multi, `selection`,
  `set_selection`, `view_cursor`, `set_expanded`); clicks with Ctrl/Cmd and Shift, arrows, Home/End, Page Up/Down,
  Space, Enter, Ctrl+A and gamepad directions; tree expanders and Left/Right; row check boxes and icons; table columns
  (`add_table_column`, Fixed/Fit/Fill, resized by dragging header edges) with sort events and indicator; new events
  Expanded, Collapsed, Toggled, Sorted and ColumnResized; `Ui::step` clock (double clicks) and `Ui::set_modifiers`;
  theme styles `view`, `row`, `column_header` and `tree_indent`; `BK_UI_KIND_LIST`/`TREE`/`TABLE`.
- Text editing (piece 3b): text inputs and the new multi-line text area (`add_text_area`, `WidgetKind::TextArea`,
  `BK_UI_KIND_TEXT_AREA`) share one editor with per-line storage (only visible lines measured and drawn), optional
  wrapping (`set_wrap`), selection (`text_selection`, `set_text_selection`, `selected_text`), word/line/document
  moves, mouse drag selection with edge auto-scroll and double/triple clicks, grouped undo/redo (`undo`, `redo`,
  `set_undo_limit`, undoable `replace_range`), a clipboard hook (`Clipboard`, `set_clipboard`) and IME composition
  (`ime_preedit`, `ime_commit`, `ime_cancel`, `ime_rect`, `ime_wanted`); theme-wide `selection` colour. `caret` is
  now a character offset (it was a byte offset).
- **UI advanced**, piece 4a: panels, docking, views and text editing from C and Python. C: `BkUiTheme` gains the
  panel, dock and view styles and the theme-wide lengths and selection colour (a layout change); `BkUiEvent` gains
  `data` and `ascending`, with `BK_UI_EVENT_EXPANDED`, `_COLLAPSED`, `_TOGGLED`, `_SORTED` and `_COLUMN_RESIZED`;
  splits, tabs and scroll boxes (`bk_ui_add_split`, `_set_pane_weight`, `_add_tabs`, `_select_tab`, `_tab_rect`,
  `_add_scroll`, `_set_scroll_offset`, `_scroll_into_view`, `_pointer_wheel`, ...); docking (`bk_ui_add_dock`,
  `_add_dock_panel`, `_dock_move` with a `BkUiDockTarget`, the queries, floating windows and layout text get, set,
  save and load); lists, trees and tables fed by a `BkUiRowSource` of callbacks filling rows through `bk_ui_row_*`,
  with selection, cursor, expansion, table columns and sorting; text areas, selection, `bk_ui_replace_range`, wrap,
  undo and redo, a `BkUiClipboard` of callbacks, and the IME calls; `bk_ui_step`, `_time`, `_set_modifiers`. A
  callback that calls back into its own Ui gets `BK_ERR_INVALID` instead of a deadlock. Python: the same as `Ui`
  methods, `RowSource` and `ViewRow` (exceptions in callbacks raised after the call), `DockTarget`,
  `DockLayoutError`, a clipboard as two callables, and the new kinds, event kinds and data, and theme settings. Docs:
  C API sections and examples, reference entries, a tutorial part with the dock layout format.
- **UI advanced**, piece 4b: immediate-style panels and the editor demo. Rust: `Ui::imm_begin_split` (with
  `imm_pane_weight`, applied only when the pane is made), `imm_begin_scroll`, `imm_begin_tabs` and `imm_begin_tab` (true
  when its page shows); a tabs scope keeps the user's page order (new pages go at the end), and weights, offsets and the
  shown page stay in the widgets. `imm_begin` takes a dock panel (one frame per panel) and refuses the dock and its
  stacks. C: `bk_ui_imm_begin_split`, `_begin_scroll`, `_begin_tabs`, `_begin_tab`, `_pane_weight`. Python: `Imm.split`,
  `scroll`, `tabs`, `tab` (``with im.tab("Scene") as shown:``) and `pane_weight`. Docs: guide, C API "Immediate panels"
  with an example, reference entries, a tutorial part on tool panels as code. Demo: `python/editor_demo.py`, a docked
  level editor with an outliner tree, a sortable objects table, a notes text area, an immediate-style properties panel
  and the level in a viewport, with layouts switched as layout text.
- **UI advanced**, piece 5a: property inspectors bound to data, from Rust. `Ui::add_inspector` shows the properties
  of a `PropertySource` (your data: `count`, `property` filling a reused `Property` with a key, name, `PropValue`,
  depth and read-only flag, and `set`, which may refuse an edit) as name and editor rows: a checkbox for a bool, a
  slider for a bounded number (a text input otherwise), a text input, a button cycling a choice's options (Left and
  Right too), a swatch and `#rrggbbaa` input for a colour, 2 to 4 number inputs for a vector, and foldable group
  headers (rows deeper than a group belong to it; folded rows are not built). Text commits on Enter or when it loses
  focus; text that does not parse goes back. `set_inspector_source`, `take_inspector_source`, `inspector_refresh`
  (rows matched by key, so focus, hover and folding carry over), `inspector_widget`, `set_inspector_name_width` /
  `inspector_name_width` (120 by default), `set_inspector_expanded` / `inspector_expanded`; new event `Edited { key }`
  (folding queues `Expanded` / `Collapsed`), new widget kind `Inspector` (`BK_UI_KIND_INSPECTOR`).
- **UI advanced**, piece 5b: widget animation and transitions, from Rust. `Ui::animate` with an `Anim` (`offset`,
  `opacity`, `tint`, `size`, `scroll`, `value`, with `.ease()` and `.delay()`) moves an `AnimProp` of a widget from
  where it is along an `Ease` (`Linear`, `InQuad`, `OutQuad`, `InOutQuad`, `OutBack`, `Step`), advanced only by
  `Ui::step` as a closed form of the time stepped, so the same steps give bit-identical results; a new animation of
  the same property replaces the old one from its current value. `cancel_anim`, `finish_anims`, `animating`,
  `anim_value`, `imm_animate` (starts only for a new target, so it can run every frame); new event `AnimDone { anim }`
  with an `AnimId`. Offset and opacity apply to a widget and everything in it when drawn (hit tests keep the
  layout). Theme transitions, opt-in durations (0 by default, in theme text too): `hover_fade`, `tab_slide`,
  `float_fade`.
- **UI advanced**, piece 5c: inspectors and animation from C and Python, docs, demo and the version bump. C: a
  `BkUiPropertySource` of callbacks filling properties through `bk_ui_property_*` and taking edits as a
  `BkUiPropValue`, `bk_ui_add_inspector`, `_set_inspector_source`, `_inspector_refresh`, `_inspector_widget`,
  `_set_inspector_name_width`, `_set_inspector_expanded` and their getters; `bk_ui_animate`, `_cancel_anim`,
  `_finish_anims`, `_animating`, `_anim_value`, `_imm_animate`; `BK_UI_PROP_*`, `BK_UI_ANIM_*`, `BK_UI_EASE_*`,
  `BK_UI_EVENT_EDITED` and `_ANIM_DONE` (with `data`); `BkUiTheme` ends with the three transition times. Python:
  `PropertySource`, `Property`, `PropValue`, `Anim`, the `Ui` methods, `Imm.animate`, `PROP_KINDS`, `ANIM_PROPS`,
  `EASES`, `UiEvent.anim` and the theme settings. Docs: C API sections with examples, reference entries, tutorial
  parts on inspectors and animation. Demo: the editor's properties panel shows the selected object in an inspector
  (renaming, regrouping, recolouring, moving and hiding it) and slides and fades it in when the selection changes.
  `bk_version()` is 0x0000_1D00.

## 0.28.0

- **UI core**, piece 1a: an in-house font maker and brightkiln's own font, from Rust. `fontgen` writes TrueType files
  (`build_ttf`: head, hhea, maxp, OS/2, name, cmap format 4, hmtx, loca, glyf, post; quadratic contours; `.notdef` box
  added; glyphs in character order, no timestamps, so the same input gives the same bytes) from `FontInfo` and `Glyph`s.
  `FontSource` reads a glyph text format (`brightkiln font 1`; header lines for family, units, ascent, descent, line gap,
  cap and x heights, default stroke, copyright and license; then `glyph C ADVANCE` with `line`, `loop`, `arc`, `ring`,
  `dot`, `fill` and `width`) and turns centre-line strokes into outlines: butt caps at the end points, mitred corners
  (bevelled when sharp), arcs as quadratic pieces of at most 45 degrees, angles clockwise as seen like `blit_ex`,
  filled parts clockwise and holes anticlockwise, overlaps joined by the nonzero rule. Errors name their line.
  **bk_sans**, a monoline geometric sans covering printable ASCII (tabular digits), is drawn in that format in
  `assets/fonts/bk_sans.glyphs`, built into `assets/fonts/bk_sans.ttf` and licensed like brightkiln (MIT OR
  Apache-2.0); `Font::builtin()` loads it and `Font::builtin_bytes()` gives the file. Tested: valid table and file
  checksums, character mapping, outline orientation, joins and caps, a test that the committed font matches its source
  (rebuild with `BRIGHTKILN_UPDATE_GOLDEN=1`), every printable ASCII character drawing, and properties (random sources
  always build valid, reproducible fonts; random text never panics the parser).
- **UI core**, piece 1b: brightkiln's own GUI toolkit, from Rust (`ui` module). A `Ui` owns a retained widget tree:
  `WidgetId`s count from 1 and are never reused, the root (id 1, an anchor box) always fills the viewport, removing a
  widget removes its subtree, and stale ids fail every call (`None` or `UiError::NoSuchWidget`). Widgets: rows,
  columns (gap, cross-axis `Align` Start/Center/End/Stretch), grids (`Fixed`/`Fit`/`Fill` column tracks, rows as tall
  as their tallest cell), anchor boxes (nine `Anchor` points plus an offset, overlapping, later on top), labels,
  buttons and image widgets (registered `ImageId`s, stretched, with a tint). Layout is in logical pixels with `Size`
  `Fixed`/`Fit`/`Fill(weight)` per axis, min/max, padding and margin; `set_scale` maps to physical pixels, rounding
  edges so neighbours share them exactly; `Fill` shares never go below a widget's content or above its maximum while
  there is room. Two passes (measure bottom-up, arrange top-down, no recursion), rerun only after a change. Drawing
  goes through a renderer-independent draw list (`DrawCmd`: `Rect`, `RectOutline`, `Text`, `Image`,
  `PushClip`/`PopClip`, in physical pixels; `Ui::draw_list`) that `Ui::draw` renders on a `Surface` and
  `Ui::draw_canvas` on a GPU `Canvas` (images uploaded on first use), both through `Font`'s shared layout; containers
  clip their children, and text too big for its widget is clipped. Fonts are registered as `FontId`s (`FontId(1)` is
  `Font::builtin()`). Input: `handle_event` (or `pointer_moved`/`pointer_button`/`pointer_left`, which need no
  window) returns whether the UI consumed the event; the topmost button or widget with a background takes the
  pointer (clipped by its containers), a left press captures it and a release inside clicks; `poll` returns
  `UiEvent`s in order and `clicked(id)` reports clicks since the last draw. Disabled buttons block but do not click.
  `Theme` holds a `WidgetStyle` per kind (per-state `StateColors`, padding, text size, border width), and any widget
  can have its own style. Tested: unit tests, properties (children stay inside their parents, row and column children
  never overlap, layout and draw lists are deterministic) and one golden image (`tests/golden/ui.png`) that both the
  software and GPU renderers match.
- **UI core**, piece 2: controls, focus and navigation, from Rust. Checkboxes (`add_checkbox`, `checked`/`set_checked`;
  a click toggles), horizontal sliders (`add_slider(min, max, value)`, `value`/`set_value` clamped and checked finite,
  optional `set_slider_step`; a press jumps there and dragging follows; `Fit` width from the theme), single-line text
  inputs (`add_text_input`; typing through `type_text` or `BK_EV_TEXTINPUT`, Backspace, Delete, Left/Right, Home/End,
  a click places the caret, the text scrolls to keep the caret drawn in view, `set_max_chars`, never splitting a
  UTF-8 character) and viewports (`add_viewport`: a render target shown in the UI, from `update_image` on the software
  path or `set_gpu_image` with `Canvas::to_image` on the GPU; pointer input over it passes through to the game and
  `viewport_point` maps window pixels to the image's). Events gain `Changed` (user edits only), `Submitted` (Enter)
  and `Back` (Escape or the back action). Focus: shown, enabled buttons, checkboxes, sliders, text inputs and viewports
  take it (`focus`, `focused`, `clear_focus`; a click focuses, a press elsewhere clears it, hiding, disabling or
  removing drops it), drawn as an outline in the theme's focus colour. Keys come through `handle_event` or plain
  `key(code, down, mods)` calls, which say whether the UI consumed them (releases too): Tab/Shift+Tab go in tree order,
  wrapping; arrows move to the nearest focusable widget that way by rectangle centres (sideways distance counting
  double, ties to the lower id) or step a slider; Enter/Space click or toggle; a focused text input takes every key;
  `set_key_nav(false)` leaves navigation keys to the game. Gamepads work through the actions layer:
  `handle_actions(&Actions, &UiNav)` reads the app's own up/down/left/right/accept/back actions as pressed this
  frame. `Theme` gains `checkbox`, `slider`, `text_input` and `viewport` styles, `focus`, `slider_length` and
  `text_input_length`. Tested: unit tests for every control and focus move, properties (Tab visits every focusable
  widget once per cycle, slider values stay in range and on their step, text inputs never split a character) and the
  golden image, extended with the new widgets in normal, focused and disabled looks on both renderers, plus a GPU
  viewport test.
- **UI core**, piece 3: the UI from C and Python. C: a `BkUi` handle (`bk_ui_*`, a table number never reused, each
  call locked) with every Rust call one to one: the tree, layout settings and rectangles, styles and themes as plain
  structs (`BkUiStyle`, `BkUiStateColors`, `BkUiTheme`, `bk_ui_theme_default`), fonts from a `BkFont` and images from
  a `BkSurface` (`bk_ui_update_image`, and `bk_ui_set_gpu_image` from a `BkGpuImage`), checkboxes, sliders, text
  inputs and viewports, focus, `bk_ui_key` with `BK_UI_MOD_*` bits, `bk_ui_type_text`, the pointer,
  `bk_ui_handle_event` (window builds), `bk_ui_handle_actions` with a `BkUiNav` of action ids, `bk_ui_poll` into a
  `BkUiEvent`, and drawing onto a surface, a GPU canvas or into a `BkUiDrawCmd` array (`bk_ui_draw_list`,
  `bk_ui_last_draw_list`, `bk_ui_draw_text`). Optional values (padding, style, slider step, character limit) are
  pointers, null for none; enums are `BK_UI_*` constants; bad ids and wrong kinds are `BK_ERR_INVALID`. Python:
  `brightkiln.ui` with `Ui`, `Size` (`ui.FIT`, `Size.fixed`, `Size.fill`; a number means fixed), `Edges`,
  `StateColors`, `WidgetStyle`, `Theme`, `UiNav`, `UiEvent` and `DrawCmd`; alignments, anchors, kinds and event kinds
  as strings; `Ui.handle_event` takes window `Event`s and `Ui.key` takes `KMOD_*` bits; stale ids raise
  `ui.NoSuchWidget`. Tests: C trees and input against Rust (proptest), the golden scene through C and from Python,
  a C smoke test, and Python Hypothesis properties (layouts, Tab cycles, slider values, text edits).
- **UI core**, piece 4: docs and demos. The tutorial has a new section 16, "User interface" (runnable Python: a menu
  over a game, layout with rows, columns, grids and anchors, sizes, padding, margins, gaps and alignment, the controls
  and their events, focus with keyboard and gamepad navigation through actions, themes and per-widget styles, fonts
  and images, a viewport showing a render target with clicks passing through to the game, scale for high-DPI screens,
  the GPU path with `set_gpu_image`, drawing from the draw list, and pitfalls); "When something goes wrong" is now
  section 17. The reference's `ui` section has clearer wording and short examples (themes, typed text, key handling,
  `handle_actions`, `handle_event`, the draw list), and the README a UI section with a runnable example.
  `python/ui_demo.py` (new): a settings panel with every kind of widget and container (a grid form with a text input,
  sliders and checkboxes, rows of buttons, disabled widgets) beside a small game shown in a viewport whose render
  target follows the viewport's size, with a HUD (image, labels, translucent per-widget style) pinned over it; dark and
  light themes, a second font, a 1x/1.25x scale toggle, keyboard navigation through the UI and gamepad navigation
  through actions (`handle_actions`), clicks in the viewport steering the ship, a fixed 1/60 s step, and the GPU path
  (offscreen canvas, `to_image`, `set_gpu_image`); tested without a window and software against GPU within 2.
  `python/actions_demo.py`'s controls screen is now built from UI widgets: a button per action with a label of its
  bindings, focus moved by the menu actions through `handle_actions` (keys and pads, wrapping at the ends), buttons that
  click on release, and while listening or asking about a clash the picked row shown hot, the others disabled and the
  feedback in a label; new `ui_left`/`ui_right` actions.
- **UI core**, piece 5a: themes as text, from Rust, C and Python. A small format of brightkiln's own (header
  `brightkiln theme 1`, then `name = value` lines such as `button.hovered.background = 70 80 116`,
  `button.padding = 12 6`, `button.text_px = 16`, `focus = 255 196 64`, `slider_length = 120`; `#` comments; colours
  `R G B` or `R G B A`; padding 1, 2 or 4 numbers; anything left out keeps the default theme's value).
  `Theme::to_text` writes every setting in a fixed order with numbers that read back exactly; `Theme::from_text` reads
  all or nothing, with `ThemeError::Parse` naming the line (unknown names, settings given twice, bad numbers, values
  out of a style's limits); `Theme::load`/`save` use files (`ThemeError::Io`). C: `bk_ui_theme_to_text`,
  `bk_ui_theme_from_text`, `bk_ui_theme_load`, `bk_ui_theme_save` (the line in `*line`, `BK_ERR_IO` for files).
  Python: `Theme.to_text`, `Theme.from_text`, `Theme.load`, `Theme.save` and `ui.ThemeParseError` (a `ValueError`
  with `line`). `ui_demo.py` reads its light theme from `python/themes/light.txt` and reloads it with F5 (a new
  `reload` action). Tested: round trips (random valid themes, in Rust and Python), stable text, every error naming its
  line, random text never panicking, C against Rust, files, and the demo's reload.
- **UI core**, piece 5b: an immediate-style helper over the retained core, from Rust, C and Python, and the version
  bump. Between `Ui::imm_begin(panel)` and `Ui::imm_end`, per-frame calls `imm_label`, `imm_button` (true when
  clicked this frame), `imm_checkbox(text, &mut bool)`, `imm_slider(min, max, &mut f32)`, `imm_text_input(&mut
  String)` (true when the user changed the value, which is written back; a value the app changed is shown instead),
  `imm_image`, and nested `imm_begin_row`/`_column`/`_grid` scopes closed by `imm_end_scope` reconcile into ordinary
  retained widgets: a call reuses last frame's widget with the same kind and place among same-kind calls in its scope,
  or the same `imm_id`; widgets not called are removed when their scope closes and the children follow the call order
  (other children are kept after them). `imm_last`, `imm_created`, `imm_active`; `UiError::Immediate` for calls out
  of place and ids used twice. New in the retained core: `Ui::submitted(id)` (a text input submitted this frame). C:
  `bk_ui_imm_*` (in/out value pointers; text inputs read back with `bk_ui_text`) and `bk_ui_submitted`. Python:
  `Ui.imm(panel)` gives a `ui.Imm` used as `with im:` with `label`, `button`, `checkbox`, `slider`, `text_input`
  (returning the value to keep), `image`, `row`/`column`/`grid` context managers, `id=` on every call, `last`,
  `created`, `changed`, `submitted`; `Ui.submitted`, `Ui.imm_active`. `ui_demo.py` adds an immediate-style debug
  overlay (F3, a new `debug` action) over the game view. Tested: reuse across frames, removal, ids through changing
  lists, events answered on the next call, values both ways, misuse, C against Rust, the Python wrapper, the demo
  overlay, and random frame sequences (deterministic; a call kept between frames keeps its id, anything else gets a
  new one; children follow the calls). `bk_version` reports 0.28.0. Version 0.28.0.

## 0.27.0

- **Particles**, piece 1: emitters, from Rust (`particles` module, plus a `rng` module). `Rng` is a small seeded
  generator (a counter scrambled by an integer hash; any seed, `state`/`set_state` to replay; `next_u32`, `next_f32`,
  `range`, `below`, `chance`). An `Emitter` has an `EmitterConfig` (spawn shape: point, rect, circle, ring or line,
  turned with the emitter; `rate` per second, a `burst` on `start`, an optional `duration`, `max_particles`; per-particle
  `(min, max)` ranges for life, speed, sizes at birth and death, spin and starting rotation; a `direction` and `spread`
  cone added to the emitter's angle; `gravity`; `drag`; up to 4 colour stops over a life; world or local `space`), a
  position, an angle and its own `Rng`. `update(dt)` moves, ages and removes particles, then spawns new ones, each
  moved on by the part of the step after its birth so fast streams do not clump; births are counted from when the rate
  last changed, so the rate stays exact over any number of steps. A full pool drops new particles and counts them;
  more due in one step than `max_particles` tries only the newest, so a step's work is bounded. Particles stay in
  birth order (oldest first, for drawing) and carry their position, velocity, age, life, size, angle and colour, ready
  to draw. `start`, `stop`, `burst`, `is_done`, `clear`, `set_config` (checked; values in `BK_MAX_*` limits).
  `ParticleSet` holds many emitters by `u32` id (from 1, never reused), updates them in id order, and `spawn`s
  fire-and-forget emitters that remove themselves when done. Same-machine bit-identical results. Property-tested:
  replays, pool and life limits, birth order, exact rates, set replays.
- **Particles**, piece 2: drawing, from Rust, on both renderers. `BlitOptions` gains `tint` (a colour multiplied into
  every texel, alpha included; white by default) and `blend` (`BlendMode::Alpha`, the default, or `BlendMode::Add`,
  which adds colour times alpha, saturating, for glows); the defaults draw exactly as before. `Surface::draw_particles`
  and `gpu::Canvas::draw_particles` draw any particles in order (`Emitter::particles`, or the new
  `ParticleSet::particles`, oldest first) in a `ParticleStyle`: solid squares or discs sized by the particle and
  coloured by it, or a `ParticleSprite` (an image or sprite-sheet frames, optionally animated once over each
  particle's life) scaled to the particle's size, turned by its angle and tinted by its colour; alpha or additive. An
  optional `Camera2D` maps world to screen, scales by the zoom, keeps drawing inside its viewport and skips particles
  outside it. The GPU draws a whole call as one batch; additive sums are exact. Tested: exact pixels for tint, additive,
  squares, discs, frames and the camera; the GPU within 2 per channel of software for every style; determinism.
  (Tint and blend reach `BkBlitOptions` with the C API in piece 3.)
- **Particles**, piece 3: the C API and Python. C: `BkRng` (a plain value with `bk_rng_init`, `_next_u32`,
  `_next_f32`, `_range`, `_below`, `_chance`, the same numbers as Rust); `BkEmitterConfig` (plain struct, `BK_SPAWN_*`
  shapes, `BkParticleRange` pairs, `0xRRGGBBAA` colour stops, `BK_SPACE_*`; `bk_emitter_config_init`, `_validate`,
  `_color_at`); `BkEmitter` and `BkParticleSet` handles with every Rust call (particles read out as `BkParticle`
  lists, `bk_particle_progress`, `bk_emitter_clone`), and `bk_particleset_emitter`, a `BkEmitter` handle that refers
  to an emitter inside a set; drawing with `bk_surface_draw_particles` / `_emitter` / `_particleset` and the
  `bk_gpu_canvas_draw_*` twins in a `BkParticleStyle` (`BK_PARTICLE_SQUARE`/`_DISC`, `BK_BLEND_ALPHA`/`_ADD`,
  optional sheet and frames), with an optional image and camera. `BkBlitOptions` gains `tint` (used with the new
  `BK_BLIT_TINT` flag, so zeroed structs still draw untinted) and `blend`; `bk_camera_place` hands both back. The
  `BK_MAX_PARTICLES`, `BK_MAX_COLOR_STOPS`, `BK_MAX_PARTICLE_VALUE` and `BK_MAX_PARTICLE_LIFE` limits are in the
  header. Python: `brightkiln.particles` (`Rng`, `EmitterConfig`, `Emitter`, `ParticleSet` whose `get` gives emitter
  views, `Particle`, `Style`, `live_handles`), `Surface.draw_particles` and `gpu.Canvas.draw_particles`, and `tint=`
  and `blend=` on `Surface.blit`, `Canvas.blit` and `Camera.place`; bad input raises `ValueError`. Tested: a C smoke
  test (software and GPU), Rust FFI proptests (config round trips; C emitters, sets and views replaying Rust under
  random calls; C drawing equal to Rust's; tint and blend through blits and `place`; Rng parity; misuse), Python tests
  (replays, views, software against GPU within 2 per channel for every style, blend and a camera).
- **Particles**, piece 4: docs and demos. Tutorial chapter 15, "Particles" (one-shot effects with `spawn`, a looping
  emitter carried through a set view, local and world space, sprites and sheet frames, additive glow, drawing through
  the camera, replays with seeds, `Rng` and `rng_state`, pitfalls), and `tint` and `blend` in the sprites chapter.
  Runnable rustdoc examples on every public item of `particles`, `rng` and `particle_draw`. New
  `python/particles_demo.py`: a fountain of sprite-sheet droplets, a carried torch whose flame switches between local
  and world space, explosions on demand (additive sparks and smoke as one-shots, colours from a seeded `Rng`), snow
  made above a following, zooming camera over a parallax backdrop, live particle counts, and a replay key that plays
  every input since the last reset again from the same seeds and checks the frame comes out the same; software or GPU
  window, callback or polling loop. `python/tilemap_demo.py` gains landing dust (bigger for harder landings), debris
  from crumbling blocks and coin sparkles, seeded from the demo's seed. Tested: both demos in both loops and both
  windows, software against GPU within 2 per channel, replays and same-inputs determinism, local/world space, one-shot
  clean-up, the effects in the tilemap demo.
- **Particles**, piece 5a: presets as text, from Rust, C and Python. An `EmitterConfig` saves to and loads from a
  small text format of brightkiln's own: a `brightkiln particles 1` line, then one setting per line named as the config
  fields are (`shape ring 12`, `life 1 2` or one number for both ends, `gravity 0 -20`, `colors ffd040ff ff400000`,
  `space local`...), in any order, each at most once, settings left out keeping their defaults, `#` comments. Every
  value is checked against the config's limits with an error naming the line (from 1) and the problem; saved text
  writes every setting with numbers that read back bit for bit (`-0` included). Rust: `EmitterConfig::to_text`,
  `from_text`, `save`, `load` and `PresetError` (`Parse { line, message }` or `Io`). C: `bk_emitter_config_to_text`,
  `_from_text`, `_load`, `_save` (`BK_ERR_INVALID` with the line, `BK_ERR_IO`; the config is unchanged on error).
  Python: `EmitterConfig.to_text`, `from_text`, `save`, `load` and `particles.PresetParseError` (a `ValueError` with
  `line`). `particles_demo.py` now reads every effect from preset files in `python/presets/`, and P reloads them (a
  broken file is reported with its line and the old presets stay). Tested: exact text, every error and its line,
  files, property tests (random valid configs over their whole ranges round-trip bit for bit; reordered settings with
  comments read the same; random and nearly-right text never panics and whatever loads is valid and stable; a mangled
  line is reported where it is), C against Rust, the C smoke test, Python round trips with Hypothesis, the demo's
  reload.
- **Particles**, piece 5b: collision, from Rust, C and Python. `EmitterConfig` gains `collision` (`Off`, the
  default; `Die`; `Bounce`), `restitution` (0 to 1, default 0.5: how much speed into a surface comes back), `friction`
  (0 to 1, default 0: how much speed along it each bounce takes) and `collision_mask` (the grid layers it hits, every
  one by default). The collider is passed at update time: `Emitter::update_colliding(dt, &SpatialGrid)` and
  `ParticleSet::update_colliding` (a `TileCollider` feeds tiles into a grid; `World::grid()` gives a physics world's
  bodies); plain `update` never collides. Each step a particle's move is cast as a segment through the grid, so fast
  particles never pass through walls, zero-thickness segments included; a bounce reflects the normal part of the
  velocity (scaled by restitution) and scales the tangent part by `1 - friction`, puts the particle a hair off the
  surface and goes on for the rest of the step, at most 4 hits per particle per step. A move that starts inside a
  shape dies with `Die` and moves freely with `Bounce`; local-space carrying is not swept. `Emitter::hits` counts
  bounces and deaths. Particles born during a step collide for the rest of it. Preset text gains `collision
  off|die|bounce`, `restitution`, `friction` and `collision_mask` as 8 hex digits; 5a files load unchanged
  (defaults). C: `BkEmitterConfig.collision` (`BK_COLLISION_OFF`, `_DIE`, `_BOUNCE`), `restitution`, `friction`,
  `collision_mask`; `bk_emitter_update_grid`, `bk_emitter_update_world`, `bk_particleset_update_grid`,
  `bk_particleset_update_world`, `bk_emitter_hits`. Python: `EmitterConfig.collision` (`"off"`, `"die"`,
  `"bounce"`), `restitution`, `friction`, `collision_mask`; `Emitter.update(dt, collide)` and
  `ParticleSet.update(dt, collide)` with a `collide.SpatialGrid` or `collide.World`; `Emitter.hits()`.
  `particles_demo.py`: the ground, the fountain's basin, a ledge, a block and a thin ramp are in a grid; sparks
  bounce, fountain drops die where they land, snow settles (all from their presets), C turns collision off and on, and
  the HUD counts hits. `tilemap_demo.py`: crumbling blocks' debris bounces on the tiles below. Tested: dying, exact
  bounces, sliding, the per-step hit bound, masks, starting inside, local space, tile colliders and worlds, sets and
  one-shots, property tests (no tunnelling through a closed box at any speed and angle, rects or a segment; bit-for-bit
  determinism), C against Rust (grid and world), the C smoke test, Python tests, preset round trips and errors, and
  the demos.

- **Particles**, piece 5c: software blending rounds to nearest, like the GPU blender. Every 8-bit product in a
  software blend is `round(c * k / 255)` (one shared rule, `sprite::div255`/`mul255`; 255 is odd, so there are no
  ties): straight-alpha "over" (`set`, fills, lines, circles, text, `blit`, `blit_ex`), opacity, tint and additive. The
  GPU's integer tint/opacity/additive step in the sprite shader and its premultiplied additive colours round the same
  way. Results move by at most 1 per channel; the golden images `shapes`, `blit_alpha_sprite` and `blit_ex` were
  regenerated and the tint docs (Rust, C, Python) say `round`. Software and GPU still agree within 2 per channel
  in every demo test. `particles_demo.py`'s fountain drops now bounce (`restitution 0.15`, `friction 0.6`) and settle
  in the basin instead of dying. `bk_version` reports 0.27.0. Version 0.27.0.

## 0.26.0

- **2D camera and tilemaps**, piece 1: the camera, from Rust (`camera` module, `Camera2D`). It shows world point
  `center` at the middle of a screen `viewport` (also the clip to draw with), magnified by `zoom` (held between
  `BK_MIN_SCALE` and `BK_MAX_SCALE`); `zoom_about` zooms keeping a screen point fixed, and `scroll` moves the view.
  Optional world `bounds` keep the view inside (centring it along an axis where the bounds are smaller). Pixel
  snapping (on by default) rounds the view's offset to whole pixels without letting anything outside the bounds show.
  `world_to_screen`, `screen_to_world`, `visible_world`, `world_rect_to_screen` (edges rounded one by one, so
  neighbouring tiles share edges at any zoom) and `place`, which turns a world sprite into `blit_ex` arguments for
  either renderer and culls it when off view. `follow` a target with a dead zone and a `follow_speed` (0 catches up
  at once; otherwise each update moves `speed * dt` of the way, never overshooting). `shake(amplitude, duration,
  frequency)` from seeded value noise, fading with the square of the time left; a weaker shake does not cut a stronger
  one short. No rotation. Same-machine bit-identical results (only `+ - * /`, `floor` and `sqrt`). Property-tested:
  round trips, bounds covering the view, shared edges, following never overshooting, determinism.
- Piece 2: tile layers on both renderers, from Rust (`tiles` module). A `TileLayer` is a grid of `u32` tile ids
  (0 empty, `n` frame `n - 1`; the top bits `BK_TILE_FLIP_X`, `BK_TILE_FLIP_Y` and `BK_TILE_DIAG` mirror and, combined,
  turn tiles by quarter turns; `tile_id` / `tile_frame` helpers) with a cell size, offset, opacity and visibility, plus
  `cell_at`, `cell_rect`, `cells_in` and `world_bounds`. A `TileSet` is an image and the `SpriteSheet` cutting it.
  `Surface::draw_tiles` and `Canvas::draw_tiles` draw only the cells the camera sees, inside its viewport and the clip;
  each tile fills its cell's `world_rect_to_screen` rectangle (stretched if the frame differs), with exact integer
  steps shared by both renderers, so there are no seams or overlaps at any zoom and the GPU draws the same pixels. On
  the GPU each tile is one quad and a layer is one batch. Layers save and load as a small text format (`to_text`,
  `from_text`, `save`, `load`). Property-tested: text round trips, and a full layer covering exactly its rectangle,
  every pixel once, at random zooms, offsets and turns.
- Piece 3: the camera and tile layers from C and Python. C: `BkCamera` handles (`bk_camera_*`: every setting, the
  conversions, `place` into `BkBlitOptions`, follow, shake, update) and `BkTileLayer` handles (`bk_tilelayer_*`:
  settings, cells, the whole grid out and in as an array, geometry, text to and from a buffer, `load` with the bad
  line, `save`), `bk_tile_id` / `bk_tile_frame`, new `BkRect` and `BkAabb` value types, and live-handle counts. A tile
  set is not a handle: `bk_surface_draw_tiles` and `bk_gpu_canvas_draw_tiles` borrow your image and take a
  `BkSpriteSheet`. `BK_ERR_IO` is now defined without the audio feature (tile files use it). Python:
  `brightkiln.camera.Camera` (properties and methods mirroring Rust; world rectangles as `collide.Rect`; `place`
  returns `(dest, options)` for `blit(image, dest, **options)`) and `brightkiln.tiles` (`TileLayer`, `TileSet`,
  `FLIP_X`/`FLIP_Y`/`DIAG`/`FRAME_MASK`/`MAX_CELLS`, `tile_id`, `tile_frame`, `TileParseError` with `.line`), with
  `Surface.draw_tiles` and `Canvas.draw_tiles`. C smoke tests (`camera_smoke.c`, `tiles_smoke.c`) and Python tests,
  including software and GPU tile drawing agreeing (exact where opaque, within 2 where faded).
- Fix (0.25 physics): a fast dynamic body could sink deep into a static body, or into the seam between two (a
  floor and a wall), and be pushed along it out of the room; found by the physics property test. A dynamic body that
  moves more than a quarter of its smaller side in a step is now swept against the static bodies it is not already
  touching: at the first hit it loses its speed into it (bouncing as a contact would) and slides along it for the rest
  of the move, so it cannot tunnel through thin walls either.
- Piece 4: documentation and a demo. Rustdoc: a runnable example for almost every item of `camera` and `tiles`
  (including `Canvas::draw_tiles`). `docs/c-api.md`: "Camera" and "Tile layers" sections with runnable C examples.
  `docs/reference.md`: the camera and tiles sections expanded (a frame loop, the tile text format in full, more
  examples). `docs/tutorial.md`: a new chapter 14, "Camera and tilemaps" (the old 14 is now 15). README: a camera
  and tile maps section. `python/tilemap_demo.py`: a scrolling platformer whose level is tile text
  (`python/tilemap_level.txt`) with flipped and turned tiles, a faded background layer and a cover over a secret
  room that fades out and hides; the camera follows with a dead zone and follow speed inside the level's bounds,
  zooms about the mouse, toggles pixel snapping and shakes on hard landings with a fixed seed; coins are sprites
  placed and culled with `Camera.place`, and a click names the tile under the mouse. Tested in `test_demos.py` on
  both loops and windows, with software and GPU drawing agreeing within 2.
- Piece 5: tile collision and parallax, from Rust, C and Python. `TileCollider` (Rust `tile_collide` module,
  re-exported from `tiles` and the crate root) merges a layer's solid cells (`SolidTiles::any`, `frames`, `ids` or a
  function) into rectangles, chunk by chunk: in each chunk, row by row, a free solid cell takes the longest run of
  free solid cells to its right and grows down while the span below is free and solid. Rectangles never cross a
  chunk's edge and come out the same for the same cells, whatever the edit history. `sync_grid` / `sync_world` keep
  them in a `SpatialGrid` or as static bodies in a `World` (with `TileBodyOptions`); after `invalidate`, a sync
  rebuilds only the marked chunks and an unchanged chunk keeps its shape ids; `owns`, `ids`, `rects`, `detach_*`; one
  target per collider (`TileError::WrongTarget`). `Camera2D::parallax(fx, fy)` derives a camera for a backdrop
  scrolling at those factors, lined up at world (0, 0), keeping viewport, zoom, snapping and shake. C:
  `BkTileCollider` handles (`bk_tilecollider_*`, with `BK_TILE_SOLID_*` modes and a `BkTileSolidFn` predicate),
  `BkTileBodyOptions`, `bk_camera_parallax`, and `tests/c/tilecollide_smoke.c`. Python: `tiles.TileCollider`
  (frames, ids or a callable; syncs a `collide.SpatialGrid` or `collide.World`) and `Camera.parallax(fx, fy,
  into=)`. Property-tested: exact cover, determinism, incremental rebuilds equal to fresh ones, and move-and-slide
  crossing chunk seams without snagging. Docs: rustdoc examples, a "Tile collision" section and parallax in
  `docs/c-api.md` (runnable C, with a C predicate), tutorial sections on tile collision and parallax, reference
  entries and the README. `tilemap_demo.py` now keeps its level in its `World` with a `TileCollider`; crumbling blocks
  shiver and fall a moment after being stood on and grow back once the player is out of the way (a bridge over a
  bottomless chasm, stepping stones over spikes, an attic roof that drops into a hidden room), with a checkpoint
  flag, deaths and respawns; a floating ledge opens the route over the platforms and rooftops; and far hills
  and distant clouds scroll behind through one parallax camera. New demo tests cover crumbling, regrowing, the hazards,
  the attic and parallax speeds.

## 0.25.0

- **2D collision**, piece 1: the core, from Rust (`collide` module). Shapes: an axis-aligned rectangle (`Aabb`), a
  circle, a convex polygon of 3 to 8 points (checked convex; either winding; `rotated_rect` and `regular` helpers;
  turned in degrees clockwise on screen, as sprites are) and a segment, in `f32` screen coordinates with y down, all
  closed (touching counts, with depth 0). `collide(a, b)` returns a `Contact`: the unit normal from `a` to `b`, the
  least depth that separates them, and one or two contact points halfway through the overlap (two when edges lie
  against each other); `overlaps` gives the same answer as a yes or no. `Shape::raycast(from, to)` casts a segment
  and returns the first `RayHit` (`t` from 0 to 1, point, normal facing the cast; a cast starting inside hits at
  once with `inside` set). `Shape::contains_point`, `aabb`, `translated` and `center`, and a small `Vec2`. Results are
  bit-identical for the same inputs on the same machine (no hash order, only `sqrt`, sines from the crate's own
  series). Property-tested against plain reference versions: the overlap depth is checked against the least overlap
  over a set of directions that holds the answer, and casts and point tests against separately computed signed
  distances.
- **2D collision**, piece 2: the broad phase and character movement, from Rust. `Shape::cast(motion, other)` sweeps a
  shape along a straight motion and returns the first `CastHit` (time of impact `t` from 0 to 1, point, normal facing
  the mover; shapes already overlapping hit at once with `start_overlap` only when the motion goes deeper, so a shape
  resting on a floor can slide along or step off it). `SpatialGrid`: a sparse grid of square cells with
  `insert`/`set_shape`/`translate`/`remove`, a `user_data` number per shape, ids (`ShapeId`) that count up and are
  never reused, `query_aabb`, `query_shape`, `query_point`, every overlapping pair (`pairs`, `contacts`), `raycast`
  (walking the cells in order) and `cast`, with `_filtered` versions to skip shapes; shapes covering more than 64
  cells go on a list every query checks. Every list comes back sorted by id. `move_and_slide(shape, motion, options,
  filter)` sweeps a character, stops a small skin short of what it meets and slides along it (at most 4 sweeps by
  default), pushes out of anything it starts in, and returns the position, the hits, `on_floor`/`on_wall`/
  `on_ceiling` (by a configurable up direction and a 45 degree floor slope by default) and `clip` for velocities.
  Property-tested: casts against a finely sampled time of first overlap, every grid query, pair, raycast and cast
  against testing every shape, and slides never ending inside anything.
- **2D collision**, piece 3: from C and Python. C (`bk_collide_*`): shapes are plain `BkCollideShape` values (kind
  `BK_COLLIDE_RECT`/`CIRCLE`/`POLYGON`/`SEGMENT`, up to 8 `BkVec2` points, a radius), built with `bk_collide_rect`,
  `_circle`, `_segment`, `_polygon`, `_rotated_rect` and `_regular` and checked on every call (`bk_collide_check`);
  `bk_collide_contact`, `_overlaps`, `_raycast`, `_cast`, `_contains_point`, `_aabb`, `_translate` and `_center`. A
  `BkCollideGrid` handle follows the gamepad and actions handle rules (never reused; stale handles are
  `BK_ERR_HANDLE`); shape ids are `uint32_t` from 1 (0 is never an id), and an id the grid does not hold answers 0
  rather than an error. Lists (`_ids`, `_query_aabb`, `_query_shape`, `_query_point`, `_pairs`, `_contacts`, slide
  hits) come back as `(array, cap, *count)`, sorted by id. Queries, casts and `bk_collide_grid_move_and_slide` take
  `ignore`, one id to pass through. `bk_collide_slide_defaults` and `bk_collide_clip`. Python (`brightkiln.collide`):
  immutable `Rect`, `Circle`, `Segment` and `Polygon` shapes (with `Polygon.rotated_rect` and `regular`), `Contact`,
  `RayHit`, `CastHit`, `SpatialGrid` and `SlideResult` with `clip`; points are `(x, y)` tuples and bad input raises
  `ValueError`. Tested from C (`tests/c/collide_smoke.c`) and with pytest, Hypothesis checking every grid query,
  pair, contact and raycast against testing each shape, and slides never ending inside anything.
  Fixes found by those tests: the grid now files and picks candidates by bounding boxes padded by a hair (relative
  1e-5), so shapes the exact tests round to touching just outside their boxes (a few ulps apart, or a gap whose
  square underflows) are found as testing every shape finds them; and a shape with edges so short their squared
  length underflows (a rect a subnormal high) keeps normals for them, where before it could overlap things far away.
- A [roadmap](ROADMAP.md) for the versions after this one, linked from the README.
- **2D collision**, piece 4: docs and a demo. Tutorial section 13 (shapes and contacts, rays, the grid,
  move-and-slide for a platformer and seen from above, swept casts for fast bullets, pitfalls); a collision section in
  the C guide with a complete example (a box falling, landing and walking into a wall, a raycast, a sized list); the
  reference's collide entries filled out with edge cases and examples. `python/collide_demo.py`: a platformer (a 30
  degree slope to climb, a 60 degree one that stops you, a ceiling, a moving platform to ride) and a top-down room
  (pillars, angled blocks, a narrow corridor, a moving block), switched with Tab, read through input actions (keys,
  mouse and pads), with swept-cast bullets, a mouse ray and a debug view of grid cells, outlines, contacts, normals
  and floor/wall/ceiling flags (F1). Tested in `test_demos.py`: both modes in both loops and both windows, and
  without a window: landing, walls, slopes, ceilings, riding the platform, bullets, sliding seen from above while
  never ending inside anything, and the debug view drawing the same on the GPU as in software.
- **2D collision**, piece 5a: layers and masks, and rigid bodies from Rust. Every grid shape is on layers (a bit set,
  `DEFAULT_LAYER` 1 at first) with a mask of the layers it collides with (`ALL_LAYERS` at first): `set_layers`,
  `layers`, `layers_match`. `pairs` and `contacts` list two shapes only when each one's mask holds a layer of the
  other. A `QueryFilter { ignore, mask }` (`accepts`) drives new `query_shape_with`, `query_point_with`,
  `raycast_with`, `cast_with` and `move_and_slide_with`; the ignored shape's own mask applies too, so asking as a shape
  follows its layers. C and Python: the grid's queries, casts and slides take a `mask` after `ignore` (`mask=` in
  Python, default `ALL_LAYERS`), plus `bk_collide_grid_set_layers`/`_layers`, `BK_COLLIDE_ALL_LAYERS` and
  `BK_COLLIDE_DEFAULT_LAYER` (`SpatialGrid.set_layers`/`layers`, `collide.ALL_LAYERS`/`DEFAULT_LAYER`). `World`: static,
  kinematic and dynamic bodies (no rotation) in a `SpatialGrid`, body ids being shape ids; `BodyDef` (velocity, mass
  or density times area, restitution, friction, gravity scale, layers, sensor, user data); gravity (0, 980) by
  default; `step(dt)` runs fixed 1/60 s steps from an accumulator (at most 8, `alpha` for drawing between) and
  `step_once`; sequential-impulse contacts warm-started from the last step, with restitution (the larger of the two,
  above a bounce threshold) and Coulomb friction (the square root of the product), then a small position fix that
  adds no velocity; `apply_impulse`, `apply_force`, `set_velocity`, `set_position`, `contacts` and begin/end `events`.
  Unit-tested (resting, stacking, bouncing, friction, an elastic collision, kinematic pushing, sensors, masks,
  determinism) and property-tested (momentum conserved, piles stay in a closed box and settle, same bits for the same
  steps, layer filters against a reference).
- **2D collision**, piece 5b: rigid bodies from C and Python. C: a `BkPhysicsWorld` handle under the grid's handle
  rules, `BK_BODY_STATIC`/`KINEMATIC`/`DYNAMIC`, `BkBodyDef` filled by `bk_body_def_defaults`, and
  `bk_physics_world_*`: `new`/`free`, `settings`/`set_settings` (`BkPhysicsSettings`: gravity, fixed step, substeps,
  iterations, bounce threshold; all or nothing) and `set_gravity`, `add`/`remove`/`clear`/`contains`/`len`/`ids`, per
  body `kind`, `shape`, `position`, `velocity`, `mass`, `material`, `gravity_scale`, `sensor`, `layers` and
  `user_data` (with setters), `apply_impulse`/`apply_force`, `step`/`step_once`/`alpha`, `contacts`
  (`BkBodyContact`) and `events` (`BkContactEvent`) as lists, `raycast`/`cast`/`query_shape`/`query_point` over the
  bodies, and `move_and_slide` for a body (it passes through itself and does not move it). An unknown id, or a call
  that does not apply to a body's kind, answers 0; values that are not finite are `BK_ERR_INVALID`. Python:
  `collide.World(cell_size, gravity=, step=, ...)` with settings properties, `add(shape, kind, ...)` returning a
  `Body` (`position`, `velocity`, `shape`, `mass`, `restitution`, `friction`, `gravity_scale`, `sensor`, `data`,
  `set_layers`, `apply_impulse`, `apply_force`, `remove`; equal by world and id; a removed one raises `ValueError`),
  `step`, `contacts` (`BodyContact`) and `events` (`ContactEvent`) holding bodies, the queries answering bodies,
  `move_and_slide`, `close` and context manager, `World.live_handles`. Tested from Rust, C
  (`tests/c/physics_smoke.c`) and pytest (`python/tests/test_physics.py`).
- **2D collision**, piece 5c: rigid-body docs, the demo, and a bounce fix. Fixed: a bounce was judged on velocities
  that already held the step's gravity, so that gravity was bounced back too, and with the default gravity and bounce
  threshold anything bouncier than about 0.18 hopped on the floor for ever; bounces are now judged on the velocities
  from before gravity and forces (`bouncy_bodies_come_to_rest`). Docs: tutorial section 13 gains layers and masks and
  rigid bodies (the three kinds, stepping and `alpha`, impulses and forces, contacts, sensors and events, a kinematic
  character moved by a slide that pushes crates) and more pitfalls; the C guide a physics world section with a
  complete example (a character shoving a crate, a sensor coin); the reference `collide.World`, `collide.Body`,
  `BodyContact` and `ContactEvent` in full; the `World` rustdoc two runnable examples. `python/collide_demo.py` now
  runs on a `World`: the level is static bodies, the moving platform kinematic, and the player a kinematic body moved
  by move-and-slide that walks through crates and shoves them; B (or the right face button) drops crates and balls
  (at most 24), coins are sensors on their own layer, bullets mask out coins and the player and knock crates about,
  and the debug view shows the World's contacts. Tested in `test_demos.py`: crates and balls settling (one riding the
  platform), pushing a crate, a coin collected once, a bullet passing a coin to hit a crate, the 24-body cap and reset,
  and the same inputs giving the same game.

## 0.24.0

- **Input actions**, piece 1: the core, from Rust (`actions` module). Named **button** and **axis** actions that a game
  reads instead of raw input, each bound to any number of keys, mouse buttons, pad buttons, pad axes (whole or one
  half), or pairs of keys or pad buttons acting as an axis. Feed it window events (`handle_event`) and pad events
  (`handle_pad`), call `update` once a frame, then read `down`, `pressed`, `released` and `value`; this works the same
  with the polling and callback loops and with both window kinds. Because it follows events, a tap between two frames
  still reads as pressed and released. Buttons are down while any binding is active (a pad axis counts once pushed to
  the action's threshold); an axis takes the binding pushed furthest and then its own deadzone; pad bindings apply to
  every pad. Losing the focus releases keys and mouse buttons, and a pad that goes away releases its controls;
  auto-repeats are ignored; binding and setting changes take effect at once without making edges. `vector` reads two
  axes as a direction no longer than 1. Tested against a plain model on random sequences of input, updates and
  binding changes, and end to end with virtual pads.
- Input actions, piece 2: **rebinding**, from Rust. Bindings text (`actions::text`): one line per action, such as
  `axis move_x (deadzone 0.2) = keys a d, pad left_x, pads dpad_left dpad_right`, with `#` comments and `;`
  separators as in the pad mapping text; keys go by their constant names (`space`, `lshift`, `kp0`), pad controls by
  the gamepad module's names (`left_y-` for half an axis), mouse buttons as `left`...`forward`. `Actions::save` writes
  every action in id order (settings only where not default) and `Actions::load` gives each listed action exactly the
  kind, settings and bindings listed, adding the ones that are missing and leaving unlisted ones alone; a text with an
  error (named by line) changes nothing, and saving what was loaded gives the same text. `Binding` displays and parses
  in the same form. `Actions::conflicts` lists the actions already reading an input (a key of a pair, an overlapping
  half of an axis). `Actions::listen` hears the next fresh key, mouse button, pad button or axis push past
  `BK_ACTION_LISTEN_PUSH` (inputs already held do not count), returned once by `take_listened` (or `cancel_listen`);
  the input heard fires nothing and is held back until let go, so binding it at once makes no edge either.
- Input actions, piece 3: **from C and Python**. `Actions::listen_for(id)` listens for one action, so a stick is heard
  as the whole axis for an axis action and as the pushed half for a button action. `Binding::label` /
  `label_for(pad_kind)` give what to show a player ("Space", "Page Up", "Mouse Left", "Left Stick ←", "Right
  Trigger", "A / D"; "A", "Cross", "RT", "L2" for a known kind of pad), built once in Rust for C and Python; the text
  form stays the one to save. C: `bk_actions_*` with the gamepad API's handle rules (new/free, add, id/count/name/kind,
  handle a window event, a pad event or raw input via `BK_ACTION_INPUT_*`, update, the reads and `vector`, bindings
  as text one at a time, deadzone/threshold, save/load with the error line in the message, conflicts,
  listen/listen_for/cancel/take, `bk_actions_label`), with a C smoke test. Python: `actions.Actions` (actions by
  name or id, `handle` takes window `Event`s and `gamepad.PadEvent`s, bindings as text, `labels`) and
  `actions.label`, with tests.
- Input actions, piece 4: **docs and a demo**. The reference's actions section now has the bindings text in full
  (every key, mouse and pad name, settings, the rules, how loading and saving behave), how actions behave (frames,
  buttons, axes and deadzones, pads, focus, listening, conflicts) and a table of labels for each kind of pad. The
  tutorial has a new section 12, input actions: the star catcher steered by an axis with the callback loop, the same
  pattern with the polling loop, and a controls screen using `listen`, `conflicts`, `labels` and save/load to a file.
  The C API guide has an input actions section with a C example that the docs tests compile and run. New demo,
  `python/actions_demo.py`: a small game read only through actions (software or GPU window, either loop,
  `--virtual` for a pad that plays by itself) with a controls screen that shows each action's bindings as the
  connected pad prints them, rebinds by listening (an axis from a stick, a trigger or two keys or pad buttons), warns
  about a clash and moves the input or keeps both, saves to and loads from a file, and resets to the defaults, driven
  by the keyboard, the mouse or a pad. `test_demos.py` runs it in every window and loop and drives its game and
  controls screen with made-up events and virtual pads.
- Input actions, piece 5: **one pad per player, and chords**. `Actions::set_pad(Some(id))` limits a set to one pad
  (`None`, the default, reads every pad), so each local player gets their own set fed every event; the keyboard and
  mouse are read as usual and listening hears only that pad. If the pad goes away its controls are released,
  `pad_lost` turns true and no other pad takes its place (ids are never reused, so a returning pad is assigned
  again). Chords: `Binding::KeyChord(Mods, key)` and `MouseChord(Mods, button)`, written `key ctrl+s`,
  `key ctrl+shift+z`, `mouse alt+left` (modifiers ctrl, shift, alt, super; either side's key counts). The most specific
  binding wins, decided when the key goes down: with Ctrl+S bound a plain S does not fire on Ctrl+S, but a plain key
  with no chord on it still fires with modifiers held (Shift to run, W to walk), and a press stays as decided until
  let go. A chord conflicts only with the same chord; `listen` hears chords, and a lone modifier when it is let go;
  labels read "Ctrl+S" (super is "Cmd" on macOS). C: `bk_actions_set_pad` (0 for every pad), `bk_actions_pad`,
  `bk_actions_pad_lost`; chords are bindings text. Python: `Actions.pad` (settable) and `Actions.pad_lost`. The
  reference covers Players and Chords, the tutorial's section 12 has two players and shortcuts, and the demo's controls
  screen saves and loads with Ctrl+S / Ctrl+O (Cmd on a Mac) and notes how to give two players a pad each.
- Version 0.24.0 (`bk_version` 0x1800).

## 0.23.0

- **Sprites and transforms**, piece 1: the software renderer, from Rust. `Surface::blit_ex` draws an image, or part of
  it (`area`), scaled, rotated (degrees, clockwise on screen) and flipped about a pivot, with an opacity, using
  nearest-neighbour sampling. Which pixels are drawn is defined once in integers (`sprite` module: a pixel is drawn
  when its centre maps inside the image; the mapping back is 48.16 fixed point, rounded once; sines and cosines from
  an in-house series, exact at quarter turns), so the GPU renderer can match it pixel for pixel and the results are the
  same on every platform. The default options give exactly a plain blit at the nearest whole pixel. `Surface` has a
  **clip rectangle** (`set_clip`, `clip`) that limits every drawing call, including `fill`, blits and text. Tested
  against per-pixel models (quarter turns, flips, whole-number scales, areas and opacity are exact; whole-pixel moves
  shift the result exactly; the clip never moves a pixel), with property tests on any input and a golden image.
- Sprites and transforms, piece 2: the **GPU renderer**. `Canvas::blit_ex` takes the same options and draws the same
  pixels as `Surface::blit_ex`: the CPU works out the covered row spans with the shared integer rule, and a second
  pipeline's fragment shader recomputes each pixel's texel from integers (fixed point modulo 2^32, exact), so no
  texture coordinate is interpolated; opacity uses the same 8-bit rounding. `Canvas` has the same **clip rectangle**
  (`set_clip`, `clip`), applied to every quad on the CPU; `clear` under a clip fills only the clip, without blending,
  like `Surface::fill`. Tested in `gpu_golden`: opaque transforms (quarter turns, odd angles, flips, pivots, areas,
  fractional positions, extreme scales, a 3000-texel-wide image) match software exactly, translucent and faded ones
  within the usual rounding, default options equal a plain blit, every drawing call honours the clip, and random
  scenes mixing transforms, clips, fills and clears match exactly.
- Sprites and transforms, piece 3: **C and Python**. C: `BkBlitOptions` (area, pivot, scale, angle, flags
  `BK_BLIT_FLIP_X` / `BK_BLIT_FLIP_Y` / `BK_BLIT_AREA`, alpha; `bk_blit_options_init` fills the defaults, `NULL` means
  them), `bk_surface_blit_ex`, `bk_gpu_canvas_blit_ex`, and clip functions for both (`bk_surface_set_clip`,
  `bk_surface_reset_clip`, `bk_surface_clip`, and the `bk_gpu_canvas_` versions); the scale and position limits are
  public as `BK_MIN_SCALE`, `BK_MAX_SCALE`, `BK_MAX_COORD`. Unknown flag bits are `BK_ERR_INVALID`; options that cannot
  be drawn draw nothing. Python: `Surface.blit` and `gpu.Canvas.blit` take `area`, `scale`, `angle`, `flip`, `pivot`
  (a point or `"center"`) and `alpha` (without them, `blit` behaves exactly as before), and both have `set_clip` and
  `get_clip`. Tested in the C smoke tests (including GPU vs software, pixel for pixel), the C ABI property tests, and
  Python tests (including random opaque transforms matching between `Surface` and `Canvas`).
- Sprites and transforms, piece 4: **docs and a demo**. `python/sprite_demo.py` animates a 4-frame sprite-sheet
  walker (frames picked with `area`, turned round with `flip`, feet kept on the ground with `pivot`, resized with the
  arrow keys), a spinning, pulsing copy, a fading ring of copies and a clipped scrolling panel, in a software window or
  a GPU window (`--gpu`), with either main loop (`--poll`); the demo tests run all four ways, and check that its scene
  draws the same on a GPU `Canvas` as on a `Surface`. The tutorial has a new section, "Sprites and transforms"
  (sprite sheets, the pivot, clipping, an animated walker), the reference has runnable sprite and clip examples, and
  the README lists the limits (nearest-neighbour sampling only, the scale limits, translucent GPU sprites within 2 per
  channel).
- Sprites and transforms, piece 5: **sprite sheets, animations and render to texture**. `SpriteSheet` (new `anim`
  module) cuts an image into a grid of equal frames, with an optional margin and spacing, and gives each frame's
  rectangle for `area`; `Animation` is a sequence of frame numbers, each shown for its own time, played in a loop,
  once (`is_finished`) or back and forth without repeating the end frames (`Playback::PingPong`). Time is kept in whole
  microseconds, so the same updates always give the same frames on every platform. Neither holds an image, so both
  work with a `Surface` and a GPU image. `Canvas::to_image` copies a canvas into a new `GpuImage` on the GPU (render to
  texture): a snapshot that draws exactly the pixels the canvas read back would, and that can be drawn onto the same
  canvas. C: `BkSpriteSheet` (`bk_sprite_sheet_init`, `bk_sprite_sheet_frame`), `BkAnimation` (`bk_animation_new`
  with `BK_ANIM_LOOP` / `BK_ANIM_ONCE` / `BK_ANIM_PINGPONG`, `_update`, `_frame`, `_step`, `_time`, `_set_time`,
  `_finished`, `_free`), `bk_gpu_canvas_to_image`, and `bk_gpu_window_context` for offscreen canvases a window can
  draw. Python: `bk.SpriteSheet` (`sheet[n]`, `len`, iteration), `bk.Animation` (`update(dt)` returns the frame),
  `gpu.Canvas.to_image()`, `gpu.Window.context`. `sprite_demo.py` now uses them and adds a render-to-texture badge.
  Tested with unit tests (grids with gaps, every playback mode, uneven times, bad input), a Python property test
  against a plain model, C ABI tests and smoke tests, and `gpu_golden` (a copied canvas draws exactly like its pixels
  read back and uploaded, and feeding a canvas back onto itself matches software). Documented in the reference, the
  tutorial (section 11) and the C API guide.
- Version 0.23.0 (`bk_version` 0x1700).

## 0.22.0

- **Gamepads** (`gamepad`), piece 1: the core, from Rust. `Gamepads` gives game-style polling (`button_down`, `axis`,
  `pads`, `info`) plus events (`update` then `poll_event`: added, removed, button down/up, axis), independent of any
  window; the polling answers change as events are delivered. Pads use a standard layout (buttons named by position,
  sticks -1..1 with y down, triggers 0..1) built from each device's raw buttons, axes and hats by a `Mapping`; the raw
  controls stay readable. Radial stick and trigger deadzones (0.15 and 0.05 by default, per pad), ids never reused,
  player slots, a press and release between two updates both reported, axis events coalesced per update, held controls
  released before a pad's removal, a bounded queue that keeps the state right when it overflows, and rumble. Virtual
  pads (`add_virtual`) are fed by the program, for tests, replays and bots.
- Gamepads, piece 2: the **macOS backend** (IOKit HID), so `Gamepads::new()` sees real pads on a Mac. A thread of its
  own runs an `IOHIDManager` on its run loop, matching only joysticks, gamepads and multi-axis controllers (so no Input
  Monitoring permission is asked for); pads present at the start and plugged in later both appear, and unplugging
  removes them. HID elements become raw buttons, axes and hats in a fixed order by usage, and mappings are written in
  HID usages. The **Xbox Wireless Controller over Bluetooth** (045e:02fd) is mapped from a recording of a real pad and
  marked known; other Microsoft pads get the same table as a guess, other devices a guess from the usual meaning of
  the usages. Triggers rest released until the pad first reports them. Waiting events stay bounded if nobody polls
  (only the latest value of each axis is kept; every button change is). Apple's functions are declared in-house; a
  fake IOKit tests the backend on any platform (including a replay of the recorded pad, hot-plug, shutdown and leaks),
  and `scripts/check_iokit_decls.sh` checks the declarations against the SDK headers on a Mac.
- Gamepads, piece 3: from **C and Python**. The C API (`bk_gamepads_*`, following the audio API's conventions: checked
  handles never reused, any thread, 1/0 for "is it there") covers creating, updating, taking events, the pads and their
  info, standard and raw controls, deadzones, rumble and virtual pads; `BK_ERR_HANDLE` moved out of the audio feature,
  handle numbers are shared by every kind, and `BK_ERR_UNSUPPORTED` is new (a pad that cannot rumble).
  `tests/c/gamepad_smoke.c` exercises it with virtual pads. The Python module `brightkiln.gamepad` (`Gamepads`, whose
  `update()` returns the frame's events, and `VirtualPad`) is tested with virtual pads, so it runs without hardware.
  Documented in the README, the Python reference and the C API guide; `python/gamepad_demo.py` shows the connected pads
  and their live state (`--virtual` adds a pad that plays by itself). The core's `Backend` is now `Send`, so
  `Gamepads` is too.
- Gamepads, piece 4: the **Linux and Windows backends**, with **rumble** on both.
  - **Linux (evdev)**: every `/dev/input/event*` node that has a gamepad or joystick button is a pad (keyboards, mice
    and motion sensors are closed again at once); an inotify watch on the directory brings pads plugged in later, and
    nodes udev grants access to only after creating them (without inotify, the directory is looked at every 2 s). No
    thread: `update` reads what is waiting. Keys and absolute axes become raw controls in code order, each
    `ABS_HATnX`/`Y` pair one hat; a pad opened mid-press, and one whose events the kernel dropped (`SYN_DROPPED`),
    reports its whole state. Mappings are in event codes: Xbox pads as `xpad` (USB) and the HID driver (Bluetooth)
    present them, other gamepads by the kernel's positional layout, joysticks by button order; none is checked on a
    real pad yet, so all are marked not known. Rumble uploads one `FF_RUMBLE` effect per pad (needs write access to
    the node, which desktop sessions grant for pads). No new dependency: the kernel's structures and requests are
    declared in-house, and `scripts/check_evdev_decls.sh` checks them, and every constant, against `linux/input.h`.
  - **Windows (XInput)**: the four XInput slots, loaded from `xinput1_4.dll` (else `xinput1_3.dll`,
    `xinput9_1_0.dll`) at start, so nothing new is linked. XInput's fixed layout is the mapping (marked known); pads
    have no name or USB ids from XInput, so they are named by slot, and the Guide button is not reported. Connected
    slots are read every update (skipped when the packet number did not move), empty ones once a second. Rumble sets
    the motors and `update` stops them when the time is up. `scripts/check_xinput_decls.sh` checks the declarations
    against the MinGW-w64 headers.
  - Both are tested on any platform against fakes: a fake `/dev/input` (request encodings and sizes, per-reader queues,
    hang-ups, inotify, permissions, open files) and a fake XInput (four slots, calls per slot, the library let go),
    with devices described as the kernel's drivers present them. Neither has run on real hardware yet.
- Gamepads, piece 5:
  - **macOS rumble** for the Xbox Wireless Controller over Bluetooth: its HID output report (the report id read from
    the device's DC Enable Actuators output), sent with `IOHIDDeviceSetReport`. A report lasts at most 2.55 s, so
    `update` sends longer rumbles again every 2 s for what is left. Tested against the fake IOKit, which now records
    reports and catches a device used after it is let go; `check_iokit_decls.sh` checks the two new functions.
  - **More mappings**: on macOS, tables for the DualShock 4 (054c:05c4, 09cc, 0ba0), DualSense (0ce6) and DualSense
    Edge (0df2), written from their HID usages (cross is south, analog L2/R2 the triggers, touchpad click and mute
    mapped), and the Switch Pro Controller (057e:2009; digital ZL/ZR as triggers). On Linux, these pads follow the
    kernel's layout already; a trigger now uses its digital button only when it has no axis (a DualSense's L2 button
    made the trigger jump to 1 early in the pull). All marked not known until checked on a pad.
  - **Mapping text**: a pad's mapping written in brightkiln's own format (`pad 054c:09cc playstation`, then lines such
    as `south = b1`, `left_y = ~a1`, `dpad_up = h0.up, b11`; `keep` to change only some controls of the built-in
    mapping), read by `Gamepads::add_mappings` (Rust), `bk_gamepads_add_mappings` (C) and `Gamepads.add_mappings`
    (Python). It applies at once to connected pads (with events) and to later ones; errors name the line. A pad's
    current mapping comes out in the same form (`mapping_text`, `bk_gamepads_mapping`, `Gamepads.mapping`).
- Fixed a broken rustdoc link in `audio::mixer`.

## 0.21.0

- **Streaming** (`audio::stream`): play a file as it is read, so memory use does not grow with its length.
  - `StreamDecoder` reads any file the decoder handles (WAV including ADPCM, AIFF, AIFF-C, CAF, FLAC, Ogg Vorbis, MP3) in
    pieces of any size and seeks to any frame, giving exactly the samples a whole decode gives.
  - `Mixer::play_stream` plays it as a voice that does everything a voice does (stop, pause, volume, pan, pitch, loops and
    loop points, fades, effects, buses), and sounds the same as loading the whole file, whatever the block sizes. New
    `Mixer::seek` works on every voice. Reading happens off the audio thread: a reader thread (`StreamReading::Thread`, the
    default) or your own `pump()` calls (`StreamReading::Manual`); `StreamOptions::buffer_seconds` (0.05 to 30) sets the
    read-ahead. `AudioOutput::play_stream` (and `Mixer::prepare_stream` / `add_prepared_stream`) read the start of the
    stream without holding the mixer. A dry ring is an underrun (the voice holds its place, silent, and it is counted);
    a damaged or cut-short file plays to the damage and says why.
  - From C: `BkAudioStream` (`bk_audio_stream_open`, `_open_memory`, `_free`, `_info`, `_format`, `_read`, `_seek`,
    `_error`, `_status`, `_pump`), `BkStreamOptions`, `BkStreamStatus` (`BK_STREAM_DECODER`, `_PLAYING`, `_CLOSED`),
    `bk_mixer_play_stream` and `bk_mixer_seek`. Refused options leave the stream a decoder; a failure after it was handed
    over (every voice busy with something more important) leaves it closed with the reason. From Python:
    `audio.AudioStream`, `Mixer.play_stream`, `Mixer.seek`. `bk_version` is `0x1500`.
- **Checked** against the Rust API bit for bit (C streams decode and render like Rust streams, seeks included, in
  `tests/ffi_audio.rs`; Python against new `examples/audio_reference.rs` scenarios), against code that is not ours (a
  streamed WAV against values read by hand in C and against Python's `wave`), and for misuse: refused options, playing
  twice, reading a played stream, unpumped manual streams running dry, a voice the mixer refuses after hand-over, damaged
  and cut-short files, and four streams played from four threads through an output. Broken on purpose in 30 ways (the C
  layer, the mixer's checks and the Python layer): all caught, 2 of them only after tests were added for them. Not
  verified: streaming through a real sound card, running on macOS or Windows (both are linted for those targets), and CI
  (not run for this release).

## 0.20.0

- **Audio from C and Python.** Everything in the Rust audio layer now has a C interface (`bk_audio_*`, `bk_mixer_*`,
  `bk_soundboard_*`, `bk_audio_output_*`; declarations behind `BK_AUDIO` in `include/brightkiln.h`) and a Python module,
  `brightkiln.audio`, that wraps it: buffers and their editing, decoding (every format), WAV writing, synthesis, the mixer
  (voices, buses, the limiter, effects on voices and buses), the soundboard (pads, keys, layouts) and `AudioOutput`, whose
  mixer is what you hear.
  - Handles are checked: they are numbers looked up in a table and never reused, so a freed handle, a double free or a
    handle of the wrong kind is the new `BK_ERR_HANDLE`, with a message, not a crash. Also new: `BK_ERR_DEVICE` (the sound
    card) and `BK_ERR_IO` (files). Every audio function leaves a message for `bk_last_error_message` when it fails, and no
    panic crosses the boundary.
  - Handles can be used from any thread: each call locks the object it works on, never two of a kind at once. Freeing a
    handle while another thread is using it is safe. The last-error message belongs to the calling thread.
  - Sounds, voices and effects are 64-bit ids (never 0); stale or made-up ids are harmless. Structures (`BkPlayOptions`,
    `BkEffect`, `BkPad`) are filled with defaults by the library first. `bk_audio_live_handles` counts live handles.
  - `bk_version` is `0x1400`.
- **Checked** three ways. Against the Rust API, bit for bit: `tests/ffi_audio.rs` (C functions and Rust side by side) and
  `python/tests/test_audio.py` against `examples/audio_reference.rs`, for synthesis, buffer editing, WAV bytes, a mixer with
  buses, effects, the limiter, looping, pitch and pan, and a soundboard. Against code that is not ours: a sine against libm
  and Python's `math`, WAV files read by hand in C and written and read with Python's `wave`, the pan law against its
  formula, and the mixer's low-pass against `scipy.signal` (to 1e-4; scipy is used only by the tests). Misuse: null, freed,
  forged and wrong-kind handles, double frees, stale ids, bad enums and unterminated strings, one mixer from four threads in
  Rust, C and Python, a free during a render, random call sequences, leaks. Broken on purpose in 30 ways (handles, ids, options, effects, pads, events, reading, the output, and the Python layer): all caught, 6 of them only after tests were added for them. Not verified: the
  new interfaces with a real sound card, and running them on macOS or Windows (both are linted for those targets; CI runs
  the Python tests there).

## 0.19.0

- **Effects in the mixer** (`audio::effects`, Rust API): on any voice or bus, up to 16 each, in order.
  - Filters: low-pass, high-pass, band-pass, notch, peak, low shelf and high shelf (the cookbook responses, run as a
    trapezoidal state-variable filter so they can move while they play).
  - Delay with feedback, damping and ping-pong; a reverb (eight-line feedback delay network, diffusion, pre-delay,
    damping, width); a compressor (soft knee, peak-sensing, stereo-linked, makeup gain); distortion (soft clip, hard
    clip, foldback or your own curve); chorus and flanger.
  - Every change of setting glides over 20 ms, a filter can change kind while it plays, and delay times crossfade instead
    of bending the pitch. Inserting fades in, removing fades out, bypassing crossfades. Every effect has a wet/dry `mix`.
  - Rendering stays independent of block size, to the bit, even while effects change.
  - A voice's effects run before its volume, pan and fades; when its sound ends it rings out until quiet (at most 30 s,
    then a fade). A bus's effects run before its volume; the master's before the limiter.
  - New calls on `Mixer`: `add_effect`, `insert_effect`, `set_effect`, `effect`, `set_effect_bypassed`,
    `effect_bypassed`, `remove_effect`, `effects`, with `EffectTarget::Voice` or `EffectTarget::Bus`. The limits are in
    the C header as `BK_EFFECT_MAX_PER_TARGET`, `BK_EFFECT_MAX_DELAY_SECONDS` and `BK_EFFECT_MAX_CURVE_POINTS`.
- **Checked against scipy**: `scripts/gen_filter_reference.py` designs 16 filters with scipy (`butter`, `iirpeak`,
  `iirnotch`, and the analog prototypes through `bilinear`), cross-checks the routes, and stores impulse, step and
  magnitude responses; ours match to 1e-6 and 0.001 dB. Also checked against each filter's transfer function computed
  separately (to 2e-6 in magnitude and phase), exact echoes and chorus delays, the compressor's curve and time constants,
  the reverb's decay time (Schroeder integration, within 5%), extreme settings and random changes (always finite), and
  clicks. Broken on purpose in 56 ways: 55 caught; the other one (still running an effect that is fully bypassed) gives
  the same sound and only wastes work. Not verified: how the reverb sounds, or anything by ear on real hardware.

## 0.18.0

- **Sound output on Linux** (ALSA): `AudioOutput::start_default()` now opens ALSA's `default` device. `libasound.so.2` is
  looked up when an output is opened, so building needs no ALSA development files. Float samples (16-bit if the device
  refuses float), stereo, 48 kHz (44.1 kHz if refused); underruns and resumes recovered; the output keeps to real time even on
  devices that take sound instantly. Tested against the real libasound (`null` device, and `file` device read back: exactly
  the mixer's sound, and a true sine) and a fake for every error path. Not yet run on a real sound card.
- **Sound output on Windows** (WASAPI): the default endpoint in shared, event-driven mode, fed float at its own rate. Tested
  on every platform against a fake WASAPI that checks call order, format, buffer handling and that every COM object is
  released; type-checked and linted for `x86_64-pc-windows-gnu`. Not yet run on Windows.
- **CoreAudio checked on real hardware**: on a Mac's built-in output, 48 kHz, stereo, 512-frame blocks at real-time pace,
  no lost blocks, pan correct. Not yet checked: headphones plugged in mid-play, devices at 44.1 or 96 kHz.
- `scripts/check_alsa_decls.sh` and `scripts/check_wasapi_decls.sh` compile our declarations against ALSA's header and the
  MinGW-w64 headers (run by `test_all.sh` and CI).

## 0.17.0

- **Mixer** (`audio::mixer`): voices with volume, pan (constant-power for mono sounds, balance for stereo), pitch (cubic
  interpolation), looping (forever, a number of times, or a region), delays, fades, pause and resume, and priorities with
  voice stealing; a tree of buses ending at the master; a limiter that never lets the output past its ceiling. All changes
  are smoothed, so nothing clicks. It renders to a buffer on request, so it is exactly testable and ready for a sound-output
  backend.
- **Soundboard** (`audio::soundboard`): pads with one-shot, loop and hold modes, polyphony limits, choke groups and key
  bindings; layouts saved to and loaded from JSON files, with validation, forward-compatible reading and restricted file paths.
  A small strict JSON reader and writer is written for it (no dependencies).
- **Sound output** (`audio::output`): `AudioOutput` runs a mixer against a sound device on the device's audio thread, which only
  *tries* the mixer's lock (a busy moment costs one silent block, never a stall) and survives panics. CoreAudio on macOS,
  written from Apple's documented interface with no dependency; `start_silent` for no device. The macOS glue is tested on
  every platform against a fake CoreAudio, its declarations were compared with bindings generated from Apple's headers, and the
  macOS build is type-checked and linted from Linux when the target is installed. `examples/sound_demo.rs` plays something.
- The audio guide gains sections for all of it, with examples that `cargo test` runs.

## 0.16.1

- Documentation: a new [audio guide](docs/audio.md) whose examples `cargo test` compiles and runs; the README brought up to
  date (what the library does now, an audio section, the scripts and generated files, known limits); a README for the audio
  test files; notes in the reference and C API pages about what is not available from Python and C yet.
- The audio module's own docs now list Ogg Vorbis and MP3, and `audio::mp3` is public like `audio::vorbis`.
- Removed a stray file from the MP3 test files; the fixture script now cleans up after a failed encode.

## 0.16.0

- **MP3 decoding** (MPEG-1, 2 and 2.5 Layer III, all nine sample rates), written in this crate. Matches ffmpeg's decode to
  about 2e-6 on 17 encoder-made files; handles ID3 tags, junk between frames, the bit reservoir, CRC-protected frames and
  gapless trimming from the Xing/LAME header. Mixed blocks and intensity stereo are written from the standard but not
  checked against any file. Layers I and II and free-format streams are refused.
- The Huffman tables and synthesis window MP3 needs are generated by `scripts/gen_mp3_tables.py` and `gen_mp3_window.py`
  from the public domain (CC0) minimp3, and checked; no code from it is used.
- Project icons in `assets/icon/`.

## 0.15.0

- **Ogg Vorbis decoding** (and the Ogg container reader). Matches ffmpeg to 5e-7 on nine files and the true tones they
  were made from; floor type 0, chained streams, and Opus, FLAC or Speex in Ogg are not read.

## 0.14.0 and earlier

Built up in this order: the software 2D core (surfaces, drawing, PNG and JPEG, text); windows and events; the test and CI
foundation (golden images, property tests, FFI abuse, fuzz targets, C smoke tests, Miri, sanitizers); the GPU backend
(`wgpu`) and its Python API; the callback main loop; the full input system (194 keys, text, mouse, wheel, focus, drops);
timers; the audio foundation (buffers, synthesis, analysis, resampling; WAV, AIFF, CAF and FLAC decoding); and the
documentation (tutorial, reference, key list, C API page).
