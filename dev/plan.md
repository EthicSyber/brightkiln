# The current version: 0.41

The versions after this one are in [ROADMAP.md](../ROADMAP.md). Each piece is one chat; its CHANGELOG bullet says what
it did.

The pieces of 0.40, 0.39, 0.38 and 0.37 are below 0.41's.

0.36.1 is released (v0.36.1, 8b21346). The pieces of 0.35 and 0.36 are in the CHANGELOG, grouped by area; their open points
are below.

## Pieces of 0.41, Terminal I

The proposal was approved 2027-01-02, with five additions (Markdown, charts, command-line options, small touches, apps of a few lines). Base: v0.40.0 (902a1cc). Everything is in `brightkiln::term`, always built, with no new
dependency. Decided: Ctrl+C ends a program unless it asks for the key (in a UI app it copies, and with nothing selected asks the app to quit); only terminals that understand xterm's codes, no terminfo;
over SSH the clipboard is written, never read; the image editor has to open and pass its scripts in a terminal, but gets no layout for small screens; terminals on Windows later.

1. **The terminal itself** (written): `term::Terminal`, on `src/platform/terminal/`. For piece 2: `wait_raw` gives bytes, and a `wait` that gives keys goes beside it. What is sent at the start and the end is fixed in a `Restore` that handlers
   read, so a mode asked for later (mouse, paste, kitty's keys) needs a new `Restore` put in place of the old one, which is freed only when no handler is at work (`BUSY`). kitty's keys send Ctrl+C as a sequence, not as a
   signal: with `signal_keys` it has to be raised by hand. Typed-ahead mouse reports have to be thrown away at the end (`tcflush`). For piece 8: Python has a SIGINT handler of its own, which stays.
2. **Input**, and asking the terminal what it can do, its light or dark background included.
3. **The screen of cells**, colours, sending only changes; apps of a few live lines; plain styled output and progress; links, title, notices.
4. **Pictures**: kitty, sixel, iTerm, half-blocks.
5. **Recordings** and playback.
6. **Command-line options and prompts**. The demos read their options by hand (`demos/common/demo_common.rs`).
7. **Markdown and charts** in the terminal, on `web::markdown` and `num::chart`'s plan.
8. **C and Python** for 1 to 7; then `test_all.sh` on the Mac.
9. **The UI toolkit in cells**: measuring, sizes as theme settings, terminal themes. A trial at 64 by 24 had layout, menus, lists and text fields right; about 25 sizes are fixed in pixels (`DIALOG_MARGIN`, `FIT_WIDTH`, ...), and `fontgen` maps
   nothing above U+FFFE, so widths have to come from `unicode::cluster_width`.
10. **The renderer for cells**, with marks for checkboxes, sliders and the rest; viewports as pictures.
11. **UI apps in a terminal**, with the same app scripts.
12. **The system clipboard** on macOS, Linux and Windows.
13. **C and Python** for 9 to 12; then `test_all.sh` on the Mac.
14. **Guide, tutorial chapter, demo** (a kiln monitor with a live chart), benches, the release.

## Pieces of 0.40, Numerics II

The proposal was approved 2027-01-01, with five additions (the last parts of 7, 8 and 10, and 9). Base: v0.39.0 (9e46ca4). Everything is in `brightkiln::num`, always built, with no new
dependency, but for the formulas, which are in `web::Markdown`. Decided: the same bits everywhere, as in 0.39; formulas are off by default, and a fixed list of TeX; hulls in
3D but no tetrahedra; audio's filters stay as they are; no linear programming, global search or clustering (a later version).

1. **Sparse matrices** (written): `num::sparse`, with the step-by-step solvers and SciPy's files. For piece 6: `Sparse` needs a form whose type is known only at run time, as
   `AnyArray` is; SciPy's names are `cg`, `gmres`, `bicgstab`, `lsqr`, `kron`, `block_array`, `save_npz`, `load_npz`; SciPy counts `gmres`'s `maxiter` in rounds, we in steps.
2. **Sparse Cholesky and LU** (written), with an ordering that keeps them sparse. For piece 6: SciPy's names are `spsolve`, `splu` (whose `L`, `U`, `perm_r`, `perm_c` are laid out another way: its
   `perm_r[i]` is where row `i` goes), and there is none for Cholesky.
3. **Automatic differentiation** (written): for a few unknowns (`Dual`) or thousands (`Var` on a `Tape`), and second slopes. Known slopes for every function of `num::math`, and `erf`. For piece 6: in Python a tape of
   plain numbers costs about 0.3 µs a step, 40 times the function itself, and a call into C another 0.25 µs; so there a step has to be able to hold a whole `num.Array`, and the tape is best written in Python itself.
   In C each step is a call on a tape.
4. **Fitting, and optimization within limits** (written): `fit`, `least_squares`, `minimize_within` and their `_exact` forms. For piece 6: Python's `num.optimize.fit(lambda t, a, k: …, times, temps, start=…, low=…, high=…)`
   with `fit.x` and `fit.errors`. The functions that stand in `Limits` are `Fn`, not `FnMut`, and a NaN is a step too far here, so a callback that raises has to be remembered and give NaN from then on.
5. **Differential equations** (written): `ode::solve`, which changes from the ordinary method to the stiff one by itself, `solve_exact`, `motion`; events; values between steps. For piece 6: SciPy's name is `solve_ivp(fun, t_span,
   y0, method, t_eval, dense_output, events, rtol, atol)`; ours are `within` and `least`, and its events have `terminal` and `direction` where ours have `stops`, `rising` and `falling`. The function is `FnMut` and the events are `Fn`; a
   callback that raises can give NaN from then on, which ends the search with an error.
6. **C and Python** for 1 to 5, in two: 6a, sparse matrices (written: `src/ffi_num_sparse.rs`, `_num_sparse.py`; four types only, whole numbers become `f64`); 6b, slopes, fitting, limits and differential
   equations (written: `src/ffi_num_fit.rs`, `src/ffi_num_ode.rs`, `_num_autodiff.py`, `_num_ode.py`); then `test_all.sh` on the Mac.
7. **Exact orientation and circle tests, convex hulls (2D, 3D), nearest neighbours**; evenly scattered random points (written: `num::geometry`). For piece 8: `exact::in_circle_of` is for triangles that are known to turn left. For
   piece 11: `near::Tree` takes any number of dimensions at run time, as Python needs, and `scatter` takes one to three; SciPy's names are `ConvexHull` (`vertices`, `simplices`, `volume`, `area`), `cKDTree` (`query`, `query_ball_point`,
   `query_pairs`) and `qmc.PoissonDisk`.
8. **Triangulation** of points and outlines with holes, Voronoi cells; surfaces from scattered points; contour lines and a contour chart (written: `geometry::triangulate`, `triangulate_with`, `triangulate_outlines`,
   `voronoi`, `contours`, `interpolate::Surface`, `Series::contours`). For piece 9: `triangulate_outlines` fills by odd and even and refuses outlines that cross. For piece 11: SciPy's names are `Delaunay` (`simplices`,
   `neighbors`, `find_simplex`), `Voronoi`, `LinearNDInterpolator`, `CloughTocher2DInterpolator`, `griddata`; `bk_chart` needs a kind for contours and their levels.
9. **Combining outlines** (join, subtract, overlap), and growing or shrinking them (written: `geometry::combine`, `untangle`, `grow`, `inside`, `area`). For piece 11: the enums have numbers; Shapely's names are `union`,
   `intersection`, `difference`, `symmetric_difference`, `buffer` (`join_style` round, mitre, bevel).
10. **Signals**: windows, filter design, filtering, spectrograms and back, power spectra, peaks; smoothing (Savitzky-Golay) and tracking (Kalman) (written: `num::signal`). For piece 11:
    SciPy's names are `butter`, `cheby1`, `cheby2`, `iirnotch`, `firwin`, `sosfilt` (`lfilter`), `sosfiltfilt` (`filtfilt`), `savgol_filter`, `welch`, `find_peaks`; a running filter and a `Kalman` are handles; the tests have no peaks of the same height nearer
    than `distance`, where SciPy's choice is by chance.
11. **C and Python** for 7 to 10 (written: `src/ffi_num_geometry.rs`, `src/ffi_num_signal.rs`, `_num_geometry.py`, `_num_signal.py`, `num.interpolate.Surface`, `Chart.contours`); then `test_all.sh` on the Mac.
12. **Formulas in Markdown** as MathML, in all three languages (written: `web::formula::mathml`, `Markdown::formulas`, `BK_MARKDOWN_FORMULAS`, `bk_formula_to_mathml`, `web.formula`). For piece 13: `scripts/build_site.py`'s
    `web.Markdown(...)` needs `formulas=True` for a guide with formulas; GitHub shows `$...$` too, but knows more commands than we do.
13. **Guide with formulas, tutorial chapter, demo, benches, the release**: 13a (written) is all but the release: seven new sections in `docs/numerics.md`, which the website shows with its formulas,
    chapter 25, `demos/num/kiln_design`, two more groups in `tests/num_bench.rs`. 13b (written) is the release: version 0.40.0, the CHANGELOG's section dated and summed up, README, ROADMAP and the home page. It goes on only after
    `test_all.sh` and CI have passed on 13a, and the tag `v0.40.0` only after CI has passed on 13b.

## Pieces of 0.39, Numerics I

The proposal was approved 2026-12-31. Base: v0.38.0 (d249554). Everything is in `brightkiln::num`, always built, with no new dependency.
Decided: our own basic functions, so results are the same bits everywhere; AVX2 at run time for large matrices; names and defaults
follow NumPy; integer overflow is an error, with separate wrapping calls; PCG64 (`rng::Rng` stays); audio's spectrum moves to the new FFT.

1. **Basic functions** (written): `num::math` and `num::special`, `f64` only (`f32` comes with the arrays, through these).
2. **Arrays** (written): 13 element types, slicing, broadcasting, arithmetic, reductions, sorting. Slices are copied when one side is
   changed (the user agreed 2026-12-31: NumPy's change the array they come from); C and Python do the same.
3. **`.npy` and `.npz`**, and C and Python for 1 to 3 (written). Python uses NumPy's names, Rust and C ours (`ln`, `running_sum`).
4. **Linear algebra** (written), small vectors and matrices, the AVX2 path. Matrices only: no stacks of them but in `matmul`. For piece 8: NumPy's `full_matrices`
   is on by default, ours is an argument that has to be given; a nearly singular matrix is an error where NumPy gives numbers.
5. **FFT and convolution** (written), with audio's spectrum on it. For piece 8: NumPy's `norm` is not there (its scales are a multiplication), nor `fft2` (two axes of
   `fftn`); `Mode::Same` is as long as the first array, as in SciPy, and NumPy's `convolve` as the longer one; NumPy's `correlate` is `Valid` by default.
6. **Random numbers and statistics** (written), seeded noise (Perlin-style and layered, 1 to 3 dimensions), running statistics. For piece 8: raw draws are NumPy's,
   but not the numbers of its distributions (other tables and ways); `Test`, `Correlation` and the like become named tuples or structs; SciPy's `chi2_contingency`
   has Yates' correction on by default, ours is an argument; the Kolmogorov-Smirnov tests have no one-sided form, and Mann-Whitney is exact also for a large
   second sample; `Summary::kurtosis` is the excess, as in SciPy.
7. **Numerical methods** (written): roots, minimization, integration, interpolation, splines, Bézier curves. For piece 8: the names of SciPy and NumPy are `brentq`, `newton`, `fsolve`,
   `minimize_scalar`, `minimize`, `quad`, `simpson`, `CubicSpline`, `PchipInterpolator`, `np.roots`, `np.interp` and `np.trapezoid`; a spline gets a handle, a Bézier curve can stay plain numbers;
   a function in C needs a pointer for its own data, and an exception in a Python function has to end the search and come out as itself (NaN ends it already).
8. **C and Python** for 4 to 7 (written). Python has NumPy's and SciPy's names where the result is the same kind of thing (`linalg`, `fft`, tests), else ours
   (`optimize`, `interpolate`, distributions).
9. **Charts** (written): smooth shapes in both renderers, five kinds, logarithmic axes, error bars, PNG and SVG, the UI widget, C and Python.
10. **Guide, tutorial chapter, demo, benches with charts in their report, the release**: 10a (written) is all but the release:
    `docs/numerics.md`, chapter 24, `demos/num/firing_lab`, `tests/num_bench.rs`. 10b (written) is the release:
    version 0.39.0, the CHANGELOG's section dated and summed up, README, ROADMAP and the home page. It goes on only after `test_all.sh`
    and CI have passed on 10a, and the tag `v0.39.0` only after CI has passed on 10b.

## Pieces of 0.38, Web Kiln II

The proposal was approved 2026-12-29. Base: v0.37.0. Everything is under the `html` feature, in `brightkiln::web`, and makes a
`Document`; no new dependency.

1. **The old C names out** (written): `BK_UI_MOD_*` gone, so `cbindgen.toml` has no trailer (0.37's shows how to keep names for one
   version); ROADMAP renumbered for two numerics versions.
2. **Building** (written): elements and style sheets as objects; templates and components. Loops and conditions are attributes (`bk-each`,
   `bk-if`), as HTML moves loose text out of a `<table>`. Values are always text; links need an allowed scheme; values in
   `<script>`, `<style>` and `on...` are refused.
3. **Sanitizer** (written): the HTML Standard's built-in safe default (no images, forms, `style`, `data-*`, comments), never scripts, event
   handlers or `javascript:`; beyond the standard, links only relative, http, https or mailto unless a scheme is added, and the
   result read again and checked, as the standard warns of what changes when parsed twice.
4. **Markdown** (written), public: CommonMark 0.31.2, and GitHub's tables, strikethrough, task lists and bare links. CommonMark's 652 examples
   are CC-BY-SA 4.0: never in the repository; the test fetches one fixed version, checks its hash, and skips with a message
   when offline.
5. **Site builder and pictures** (written): pages, navigation, checked links and anchors, sitemap, search index; `<picture>` sets, sprite
   sheets with CSS, favicons with `favicon.ico` and a manifest.
6. **C and Python** for 2 to 5 (written). In C a page is a document that `bk_html_add` adds to; in Python an element is a `data.Element`.
   Found on the way, not changed: some 20 older C calls that make something (`bk_img_meta_new`, `bk_url_clone` and others of the form
   `*out(o)? = add(..)`) leave one handle alive when their out-pointer is null, as Rust works out the right side first. Get `out` first.
7. **brightkiln's own site** on it (written), the script still in Python; the old and new sites compared page by page (addresses,
   anchors, links, text: `dev/sandbox.md` has the differences).
8. **Reports** in HTML (written): golden images, fuzz runs, benches, by `scripts/report.py`; the first two attached to CI runs that fail
   (CI runs no benches).
9. **The cascade** (CSS Cascade 5 with layers, `@media` against a described screen, custom properties) and computed values:
   9a in Rust (written), with `<a href>` onto rich text spans; 9b in C and Python (written): `src/ffi_cascade.rs`,
   `python/brightkiln/_web_cascade.py`. Nothing else waits for it.
10. **Guide, tutorial chapter, demo, benches, the release**: 10a (written) is all but the release: the guide's cascade section, chapter
   20 of the tutorials, `demos/web/site_lab`, new rows in `tests/web_bench.rs`, and the cascade 5 times as fast on a large page. 10b
   (written) is the release: version 0.38.0, the CHANGELOG's section dated and summed up, README, ROADMAP and the home page. It goes
   on only after `test_all.sh` and CI have passed on 10a, and the tag `v0.38.0` only after CI has passed on 10b.

Left out: layout, scripts, fetching, `@scope`, `@container`, a web server in the library, a public code colourer.

## Pieces of 0.37, Web Kiln I

Agreed 2026-12-27, from 8b21346:

1. **One set of modifier bits** (breaking), and the C names from before 0.36 gone: **written**, to check on the Mac with
   `scripts/test_all.sh`, then push. The window's numbers won (Shift 1, Ctrl 2, Alt 4, Super 8), as Python's `KMOD_*` and every
   event had them already. `BK_UI_MOD_*` stay as `#define`s of `BK_MOD_*` until 0.38: take them out of `cbindgen.toml`'s trailer
   then, with their lines in `docs/c-api.md`, `tests/c/abi_smoke.c` and `test_the_docs_use_no_old_c_names`.
2. **A newer winit** (0.29.15 to 0.30.13; the proposal was approved 2026-12-28). It passes on the title bar's fullscreen button,
   tried by hand on the Mac; one fix is allowed, and if that fails too, 0.37 stays on 0.29.15.
   - **2a** (passed on the Mac 2026-12-28: longest gap with `run()` 44 ms): the port. `run()` is winit's own loop (`run_app_on_demand`), not pumping, which is what
     broke the button in 0.36.1's try. On macOS brightkiln ends that loop itself (`src/platform/app.rs`), as winit's exit closes
     every window, and hides the windows from winit while a polling session ends before a `run()`. GPU windows draw nothing
     while macOS switches them (`src/platform/fullscreen.rs`): the one-second pause seen with the button is taken to be the wait
     for a picture to draw into, which was not measured. The hand check: the button 20 times with `run()` and 20 with `--poll`,
     and again after a `run()` has ended; every switch finishes and no gap with `run()` reaches 250 ms.
   - **2b** (written, to check on the Mac with `scripts/mac_check_5b2.py`, then `scripts/test_all.sh`): that script tests exclusive
     fullscreen in a polling loop after a `run()`, which it skipped. Those two cases failed at first (2026-12-28), as on 0.29:
     `run()` left `ControlFlow::Poll` set for the polling after it, and now sets it back (`dev/sandbox.md`).
     README's and ROADMAP's limits of winit 0.29 are gone.
     That a refused fullscreen entry no longer hangs is read from winit's source (0.29 took one lock twice there, 0.30 has no
     lock); macOS has not been made to refuse one.
   - Open: with `--poll` a switch still pauses the program (up to 1,017 ms, 2026-12-28; 600 ms on 0.29.15). Not looked into: the
     README names it as a limit, and `run()` does not have it.
3. **Web Kiln I** (the proposal was approved 2026-12-28), as data only: no layout, no scripts. The feature `html` is on by default,
   the encodings are written as well as read, host names use Unicode 17, and the license line gains BSD-3-Clause.
   - **3a** (e2c29ed, passed `test_all.sh` on the Mac 2026-12-28, CI green): encodings, `src/web/encoding/`.
   - **3b** (7658741, passed `test_all.sh` on the Mac 2026-12-28): the HTML tokenizer, character references, encoding sniffing, `HtmlReader`
     (`src/data/html/`).
   - **3c** (pushed with 3b 2026-12-28, CI green): tree building, fragments, the serializer, limits, the binary form
     (`src/data/html/`, `src/data/namespace.rs`).
   - **3d** (724ee3b; passed `test_all.sh` on the Mac with 3e, CI green, 2026-12-29): CSS syntax and selectors (`src/web/css/`).
   - **3e** (842e98c, passed `test_all.sh` on the Mac, CI green, 2026-12-29): URLs and international host names (`src/web/url/`, `src/web/idna/`).
   - **3f** (b4514c1; passed `test_all.sh` on the Mac, CI green, 2026-12-29): C (`src/ffi_html.rs`, `ffi_css.rs`, `ffi_url.rs`, HTML in `ffi_data.rs`) and Python
     (`python/brightkiln/web.py`, HTML in `data.py`).
   - **3g** (6b76549, with 3g2; passed `test_all.sh` on the Mac 2026-12-29): `docs/web.md`, chapter 19 of the tutorials, the page_lab demo in three languages,
     `tests/web_bench.rs`, and `text_content`, which the demo missed.
   - **3g2**: HTML's own default depth, 4,096, chosen by the coordinator 2026-12-29 (the user can
     still change it): `Limits::html_depth`, and selectors that ask what is around an element once.
   - **3h** (written): the release: version 0.37.0, the CHANGELOG's section dated and summed up, README, ROADMAP and the home page. It
     goes on only after `test_all.sh` and CI have passed on 3g, and the tag `v0.37.0` only after CI has passed on 3h. The tag
     sends the wheels to TestPyPI, installs them on five systems, and waits for the maintainer's approval before PyPI. Then
     `cargo clean` on the Mac.
   - The standards' data and test suites, fetched 2026-12-28 with `scripts/fetch_web_data.sh` on the Mac (the sandbox cannot
     reach the standards' sites): html5lib-tests c5495c539ca8, wpt 61c600e7c939, css-parsing-tests 203ce36bffd6. Stay on
     these for the whole of 0.37.
   - Found while planning, for 3b and 3c: the HTML Standard now has states for processing instructions and no "in select"
     insertion modes, the serializer escapes `<` and `>` in attributes, and html5lib's tree-construction tests live on in
     web-platform-tests (`html/syntax/parsing`).
   - Left out of 3c, as they are a live page's and not a file's: declarative shadow roots, `<template for>`, and the copy of the
     chosen option in `<selectedcontent>` (4 of the suite's tests).
   - Host names are of Unicode 17 like all text here. When the text tables move to 18, `scripts/gen_idna.py` takes its files too, and
     the 7 exceptions in `tests/web_url.rs` go.

## Between 0.36 and 0.37

Agreed 2026-12-24. v0.36.0 is released: `scripts/test_all.sh` passed on 5c2 (117 minutes, against 52 before; the four clippy
steps took about 12 each). The commits' author address was then changed over the whole history, which gave every commit a
new ID (the ones quoted in these notes and the CHANGELOG are the new ones), and v0.36.0 (a361601) was pushed to a new private
`EthicSyber/brightkiln`, with GitHub Actions off. `cargo clean` on the Mac then removed 492 GiB: run it after each release,
and see whether the next `test_all.sh` is faster.

### The order

1. The pre-site, before the repo is public (below).
2. Before going public: check that GitHub shows the rewritten history. (The icon, `assets/icon/original-leonardo.png`, is the
   maintainer's own, made on a paid Leonardo AI plan.)
3. Make the repo public; then Settings > Pages > Source: GitHub Actions; then turn on Actions (standard runners are free for
   public repos) and start the `pages` workflow by hand once (Actions > pages > Run workflow).
4. 0.36.1 (below), then 0.37.

### The pre-site

Since 0.38 it is built with `brightkiln.web`, at the same page addresses. The address assumed is
`https://ethicsyber.github.io/brightkiln/`.

- One Python script of our own, on `brightkiln.web`, building from `docs/*.md`: `scripts/build_site.py`, with `site/`
  holding the look, the behaviour and the home page.
- The home page's layout follows embercell's site (<https://ethicsyber.github.io/embercell/>), the maintainer's reference for a
  clean look, in brightkiln's colours, which come from `assets/banner` and `assets/icon`: dark slate, off-white, flame blue with orange highlights, bk_sans
  headings; a light version too.
- Pages: home, tutorials by chapter with a language switch, guides, Python and C references by area, the Rust reference from
  `cargo doc`, roadmap, changelog. A side menu, a contents list, previous and next, search, phones.
- **s1** (done, cef693f): the script, the look, the home page and one chapter.
- **s2** (done): everything else. Addresses, which 0.38 keeps (`test_the_addresses_stay` holds some):
  `tutorial/<language>/<chapter's title>/` without the chapter's number, so a chapter put in between moves none;
  `guides/<guide>/<section>/`; `reference/python/<area>/` (`PYTHON_AREAS` in the script), `reference/c/<section>/`,
  `reference/rust/`; `roadmap/`; `changelog/<version>/`. A heading's anchor is GitHub's. Changing a `##` heading of a tutorial,
  a guide or the C reference moves its page. A new file in `docs/` goes in the script's lists (a test says so).
- Every link is followed before anything is written, and `python/tests/test_site.py` follows them again in what was written;
  `.github/workflows/pages.yml` builds the library without a window or sound, then the site with `--rust`, and publishes on every push to main.
- Left out for now, for later: pictures of the demos on the home page (`dev/sandbox.md` says how to make them).

### 0.36.1 (no breaking changes)

1. CI: fix what the first run shows (the Windows code and the docs job have never run there), set the time limits, add what
   is missing: `header-and-c-abi` builds 7 of the C smoke tests `test_all.sh` runs (none of imaging, text, UI or platform),
   and the weekly `fuzz` list stops at 0.32's targets.
   - **1a** (done): the first run's failures. Clippy 1.101's two lints, `c_text` unused on Windows, the `__del__`s that needed
     their module at exit, `test_paths.py`'s probe on Windows, numpy for the docs job, and (found here) the case folding
     test, which took Rust's Unicode version for ours; and the tests run even when a lint
     fails, as the rust and gpu jobs had shown nothing past clippy. No macOS runner was free for two jobs.
   - **1b** (done): `scripts/c_smoke.sh headless|gpu` runs all 30 C smoke tests, the 7 with a GPU or window part in the `gpu`
     job, and fails when one is in neither list. The weekly `fuzz` jobs share out `cargo fuzz list`, each target with its
     seeds, `-O` and `-detect_leaks=0` as in the runs on the Mac. The actions are off Node 20.
   - **1c** (done): the second run's failures. Windows' library tests (relative paths written with `\`, a folder opened as a
     sound, and tests that took a path's text, 1 ns times and a 50 ms wait for granted), three test files' lints there,
     line ends kept by `.gitattributes`. The `rust` job took over an hour on Linux: it builds with `opt-level = 1` now,
     which halves it, and one run shows every failure (`--no-fail-fast`, `--keep-going`). Time limits about twice the times seen.
     Found while timing that: a race in `View` (its last chunks lost, and a waiter left waiting), fixed.
     `sound_demo` lost 14 blocks of 1159 on a Mac runner: item 3 below. Open: Mac runners,
     which GitHub often has none of. `test_all.sh` once CI is green.
   - **1d** (done): the third run's failures, all on Windows, where the integration tests ran for the first time (everything
     else passed): tests that took a name with a dot for hidden, a folder opened to set its date, paths put into JSON
     unescaped and `/` at the end of a completed folder for granted, two that still wanted `\` where files now have `/`,
     and `audit_api.py` reading its files in the system's own encoding. Nothing in the library.
   - **1e** (done): the first run of the weekly jobs. No fuzz target was built (the jobs lacked the X11 packages the window
     layer needs), so none has run on GitHub yet; `sanitizers` and `coverage` ran out of time (`opt-level = 1` now, and long
     limits until their real times are known); and a test of cancelling that a busy Mac could finish first.
   - **1f** (done): `miri` ran out of time too: the library's headless tests take 171 s on one thread without it, and it is
     often hundreds of times slower. For now it runs 602 tests (`scripts/miri.sh`): 593 of the library's 714 and the C
     interface's but the random calls. `scripts/miri_slow.txt` names the 122 left out; a new test runs unless named there.
   - **1g** (done): the first weekly run that got through (71 of 72 fuzz targets clean at 60 s each, coverage 54 minutes).
     `stroke_outline` found a bug in the library: a round join at a line turning straight back took its middle from the sum of
     two opposite normals, which is rounding alone, and could cancel what the line covers. The leak the sanitizers reported was
     a test's own. That job goes on after a failure now (`--no-fail-fast`).
   - **1h** (done): `scripts/miri.sh` read the test names with CI's colour codes in them, knew none, and ran nothing.
   - **1i** (done): the rest of the weekly run is green (72 of 72 fuzz targets, sanitizers 31 minutes, coverage 45). `miri`
     got through 343 of its 602 tests in 90 minutes and found no undefined behaviour, but 37 seconds of each were Miri
     starting: tests share a process now, in groups of 25. Its 4 failures were the tests' own (two waits too short for it, and a
     comparison with the platform's `exp`, which it blurs on purpose). Three tests of over 10 minutes join
     `scripts/miri_slow.txt`: 599 run, 125 are left out.
   - **1j** (done): `miri` is green (599 tests, 63 minutes, no undefined behaviour), and so are the sanitizers (31 to 42
     minutes) and coverage (27 to 54). The next fuzz run stopped two targets, both the targets' own faults: `probe_image` read
     with the default limits, so a GIF of 53 bytes asking for 244 million pixels took 2 GB; `ora_roundtrip` compared the
     stored colour of nearly clear pixels, which a mask's rounding moves by more than shows. Time limits set from the runs.
     Each sub-piece is pushed after `test_quick.sh`, since CI runs on a push.
2. PyPI (**done**; 0.36.1rc1 is there since 2026-12-26): `pip install brightkiln`, the GPU renderer included. The bindings are ctypes, so one py3-none wheel per platform:
   macOS arm64 and x86_64 (11.0 and later; tested from 15), Windows x86_64, Linux x86_64 and aarch64 (built in the
   `manylinux_2_28` container). No source package: a system without a wheel gets "no matching distribution".
   - **2a** (done): the wheel. `scripts/build_wheel.py` (also pip's build backend, through `pyproject.toml`), and X11's
     libraries loaded only when a window opens (softbuffer's `x11-dlopen`), a missing one named with its package.
   - **2b** (done; 0.36.1.dev3 is on TestPyPI, installed from there on all five): `.github/workflows/release.yml`, and version 0.36.1 everywhere. Builds the
     five wheels, installs each on clean machines (Python 3.9 and 3.15; Linux in containers with no X11, and once with a screen
     and a software GPU) and runs `scripts/check_wheel.py` there: all of `python/tests` but what needs the repository.
     Started by a pushed `v*` tag, which has to be on main and Cargo.toml's version or a pre-release of it: uploads to TestPyPI
     with no approval, installs from there on the five platforms, then waits for the maintainer's review before the same files
     go to PyPI. Started by hand: TestPyPI only, as `X.Y.Z.devN` (N the run's number). A push to main uploads nothing.
   - **2c** (done): `pip install brightkiln` in the README, the tutorial and the site, and the roadmap's terminal app. The tag
     `v0.36.1rc1` (5f0bf6e) made the first upload to PyPI, all five wheels, which took the name. Until a final version is
     there, `pip install brightkiln` installs the rc.
   - Trusted publishers (both in use): project `brightkiln`, repository `EthicSyber/brightkiln`,
     workflow `release.yml`, environment `pypi` on PyPI (since 2026-12-24) and `testpypi` on TestPyPI (2026-12-25). The
     upload jobs have to match all of it, with `id-token: write`. On GitHub the `pypi` environment has the maintainer as
     required reviewer; both environments leave "Deployment branches and tags" at "No restriction", as a rule for `v*` tags
     once blocked a release.
3. Sound dropouts, moved ahead of PyPI (**done**, option A): the audio thread waits up to a quarter of a block (2 ms at most)
   for the mixer, and the slow parts of soundboards and unloading are out of the lock. A hold of up to 1 ms costs nothing now
   (it lost up to all of the blocks); one of 10 ms still does, as does a program paused in the middle of a hold.
   Option C for later, if that is ever heard: no shared lock at all, the program's changes going to the audio thread as
   messages. `with_mixer` hands out the mixer itself, so it needs a version that may break things.
4. Small gaps between languages (**done**; noticed in 0.36 5b1 to 5b3), in three pieces:
   - **4a** (done): `BK_GRAB_*` for the cursor's grab modes in C; names of gamepad buttons and axes in C (Rust's tables were
     public already; `button_name` and `axis_name` are new). Drawing an emitter or a particle set in one call was there in C
     since 0.27 (`bk_surface_draw_emitter`, `bk_surface_draw_particle_set`, `bk_gpu_canvas_*`): only the demos did not use it.
   - **4b** (done): `audio::analysis` from C (`bk_audio_spectrum`, `bk_audio_goertzel`, `bk_audio_buffer_dominant_frequency`) and
     Python (`audio.spectrum`, `audio.goertzel`, `AudioBuffer.dominant_frequency()`); "Measuring sound" in the audio guide in
     three languages, with a warning in the Rust docs that the first two take one channel.
   - **4c** (done): `SaveFormat::write` from C (`bk_img_doc_save_as`) and Python (`doc.save_as`): the save dialog's format as it
     comes, or none for the path's extension. And a whole name typed in the save dialog over the selected stem (`sun.jpg` over
     `Untitled`) saves that name, not `sun.jpg.bkimage`: the extension offered goes when it was left as it was and the name typed
     has the extension of a format offered; one typed over the whole name stays.
   - The tag `v0.36.1rc2` (2dc1140) is on PyPI since 2026-12-26, all five wheels; CI, pages and release are green on it.
   - Fuzzed on the Mac, 30 minutes each: `game_ffi_calls` and `decode_audio` clean, `browse_ffi_calls` clean without the
     sanitizer (with it, it stops at libFuzzer's 2 GB: `dev/sandbox.md`).
5. A newer winit (0.29.15 to 0.30.13), alone and last: **moved to 0.37** (2026-12-26). The port passed every test here and
   on the Mac, but the title bar's fullscreen button left the switch half done there: a black desktop, the window neither
   full screen nor movable. Agreed beforehand: one fix, then 0.37. "A newer winit" under "Later" has what is known. winit 0.29's bindings (objc2 0.4.1) panic in debug builds on
   macOS 26 when screens are listed; `Cargo.toml` turns the check off here, but a program that depends on brightkiln has to
   do it too (0.36 5b2).

6. The release (**done**): the CHANGELOG's section dated, summed up and grouped by area; README, ROADMAP and the home page.
   After the tag and the approval on PyPI: `cargo clean` on the Mac.

### Later

- After 0.37: a command line, as two tools. `scripts/bk` for development, wrapping the scripts there are (apply a tarball,
  quick and full checks, CI's logs, C smoke tests, fuzzing). A `brightkiln` command for users: `info`, `convert`, `batch`,
  `edit`, `new`; it needs a proposal first, as its names are a promise. `build` (packaging a finished game) is a version of
  its own.
- A newer winit: under way as 0.37's piece 2 (above). What the try for 0.36.1 showed; its code is on the maintainer's local
  branch `winit-0.30`:
  - winit 0.30.13 asks for few changes, all in `src/display.rs`, and gives nothing away in our own API. Window opening keeps one
    deprecated call, which 0.31 drops; 0.37 may break things, so windows could be opened inside a running loop instead.
  - Since 0.30.10 a loop that exits closes every open window on macOS, and ours outlive a `run()`. The try built `run()` on
    `pump_app_events` to get round that, and the fullscreen switch broke: the same clicks on 0.29.15 work (2026-12-26, longest gap
    between frames 109 ms, against 1 s). `sample` showed the loop alive, its window hidden, and nothing of the switch. On 0.30.13
    with winit's own loop, and with `--poll`, the clicks work (2026-12-28, 30 seconds of each), with one pause of 1,045 ms.
  - winit 0.30 drops a size, scale or focus that changes between two pumps on macOS: the branch asks the window after each pump.
  - `tests/window_loop.rs`, on the branch, holds what polling and `run()` promise of each other. No test covers the title bar's
    fullscreen button: it has to be tried by hand, many times in a row, before anything else is built on a port.
- A piece of its own: cancelling inside image decoding and encoding.
- Not planned yet: wide colour in the Mac's software window. It is an sRGB window (macOS converts), so a P3 screen's extra
  colours show only in GPU windows. Showing them means replacing softbuffer's drawing there and converting the whole UI, not
  only the pictures.

### Decided

- Licensing stays as it is (MIT or Apache-2.0, Copyright (c) 2026 EthicSyber). No extra credit line for Claude: the
  Co-Authored-By lines cover it.

## How pieces go (from 0.33)

- One tarball per sub-piece, each on top of the one before, applied with `tar xmf`; each checked on the Mac with
  `scripts/test_quick.sh` (what `dev/quick.txt` lists) and committed locally; `scripts/test_all.sh` once when a
  piece is complete, then push.
- Library results stay byte for byte as they are unless a piece changes them on purpose; a bug found on the way is
  fixed with a test and its own CHANGELOG bullet. Tests use temporary folders only, and no two names differ only in
  case.

## Left open from 0.36

- Paths inside JSON documents (batches, pipelines, scripts, `{"file": ...}` inputs) are text, so UTF-8 only; a batch output
  template cannot name a file after an input whose name is not UTF-8 (the item fails, saying so).
- Without a control, as fast or already stepwise: `bk_zip_reader_from_bytes`, `bk_zip_writer_finish`, the data streaming
  readers, `bk_ecs_world_load_text`, `bk_audio_stream_read`. Inside decoding, encoding and conversion: "Later" above.
- `Ui::check_text_field` and `fontgen`'s calls give a `String` error; the GPU window calls that give `GpuError` keep it.
- Hypothesis once found a case where `python/tests/test_collide.py::test_slides_never_end_inside_anything` fails (a slide
  ending 0.0237 deep against the test's 0.02): for the collide area.
- Find and replace: no regular expressions, no replacements copying the original's case, no match marks in the scroll bar.
- The Text dialog: text typed over a selection that starts a line takes the style after it, so text typed over everything is
  in the root's style; alignment and line spacing of a layer already made are not in the app yet.
- Names of time zones on Windows are Windows' own. Renaming a parent of a watched folder is refused by Windows while it is
  watched.
- Monitor profiles: LUT profiles fall back to sRGB; Wayland's colour protocol is not read.
- Dragging files out: not on Wayland; no picture beside the pointer on X11; the editor's layers and documents cannot be
  dragged out as files yet.
- Rust's `EmitterConfig::colors` is a fixed array with `color_count` beside it: a constructor taking a slice would read better.
- C has no way to map data to a struct: a table of fields, as components have, would do both directions.

## Left open from 0.33

Carried as they were at the release; the imaging points are where the editor may run into them.

- Colour management stops at tags (0.33): ICC profiles, gamma and chromaticities are kept and written, not applied
  (taken up in 0.34's 4a).

- The C API (5a1): decoding and encoding check a control's cancel flag only before they start (the codecs take no
  cancel flag); conversion likewise. Reading and writing pixels converts with the default conversion options only
  (convert first for dithering or a background). Paths are UTF-8 (the system's bytes since 0.36 1b1). Python's `Meta`
  and `Animation` property setters write one field in one locked call since 0.36 1c3. 5b: `bk_img_anim_compose` checks
  the cancel flag only before it starts (`bk_img_anim_canvases` checks it before each canvas); Python's `Meta.text`,
  `png_chunks` and `jpeg_segments` setters replace every entry in one call since 0.36 1c3. 5c1: orient, crop, pad,
  `alpha_to_grey` and metadata steps check the cancel flag only before they start (tile copies); quantizing counts an
  image's colours without checking it (between images and refinement passes it does). A newer pipeline document using
  the 5c steps read by an older brightkiln gives "unknown step", not a version error (the document stays version 1).
  Python step methods take keyword arguments only (every step's text is an object), and their signatures are generic
  (`**options`). 5c2: `bk_img_auto_levels_settings` applied with the levels step differs from auto levels on CMYK
  images (auto levels measures and applies them as RGB); `BK_IMG_OPTIONS_COMPOSITE`'s normal form cannot read a mask
  (no sources there); `imaging_ffi_calls` compares quantizing up to three rasters (`imaging::quantize_all`, public
  since 0.36 1c3). 5d1: `on_item` cancels through the control's flag (or the run's own without a control), which stays
  set after the run (reset the control to use it again); a report's text pointers (`BkImgItem`, `BkImgOutput`) live as
  long as the report; the output sink stays Rust-only; a custom step's `run` gets fresh handles for every call (a copy
  of the image, tiles shared). 5d2: Python custom steps run one at a time (each call takes the GIL), and the library
  keeps their ctypes callbacks in `imaging._HELD` until it calls `release`; `on_item` gets each `Item` with the counts
  of its outputs and warnings (the report has the lists); memory outputs' bytes are moved into `Output.data` when the
  `Report` is made.
- image_lab (6b): the C demo is POSIX only (`mkdir`, `opendir`). (`EncodeOptions::with_threads` is public since
  0.36 1b1, and the Rust demo uses it.) The demos are run by the tests, not by
  `scripts/test_all.sh` on their own (`test_image_lab.py` builds and runs the C one).
- Docs (6a): a batch's `output_format`, `existing` and `open` options are set from C and Python with
  `bk_img_batch_set_settings` / `Batch.set_settings` since 0.36 1c3. The guide's examples show the calls, not every
  option: the Rust documentation of `imaging::batch` is the full list of steps and keys.
- TIFF JPEG (4k1) is written at 8 bits only and baseline only: our TIFF reader, default libtiff builds and Pillow
  read no 12-bit JPEG pages, and progressive or arithmetic strips are poorly supported by readers.
- JPEG writing: no DAC segment is written (the default conditioning only); scan scripts hold up to 32 scans; a
  long XMP packet goes whole into extended XMP (properties are not split between the main and extended packets).
  Pillow cannot read arithmetic-coded files over about 64 KB (its own limit, jpegtran's files too); the reference
  decoder (pylibjpeg-libjpeg) predicts the first sample differently from the standard when there is a point
  transform (its issue, noted in `dev/internals.md`).

- Lossy WebP token decoding: with the 4k4a pipeline the token reader alone sets the decode's time on files with
  many tokens (the bit reader is libwebp's own scalar form; 4k4a left it as it is). Files with several token
  partitions could be read in a wavefront of rows (each row needs only the contexts above it); not done, as
  cwebp and our encoder write one partition by default. Small frames (under 1 024 macroblocks) decode on one
  thread.
- The lossy encoder's serial parts after 4k4b: the boolean coder of each partition (one by default) still codes
  every token in order; the walk and the alpha plane run on threads. The alpha cleanup and padding stay serial.
- 4e2's instruction counts (callgrind, x86) fell 15 to 28%, but the M4 times only 1 to 16%: speed work is judged
  by the Mac's `sample` profiles and bench (`dev/checks.md`); the sandbox cannot build for aarch64. See
  `dev/sandbox.md`.
- `FrameLayout::Optimized` (4j3) chooses frame by frame (greedy, no look-ahead: a choice that helps one frame can
  cost the next), from a quick estimate (sampled rows, DEFLATE level 1 or effort 0), and keeps exact equality of
  pixels (no near-equal pixels as libwebp's lossy `-min_size` tolerates, no merging of frames that change nothing:
  the frame count is kept). APNG writes animations not in sRGB as given, and can reach a dead end in formats
  without a clear value (then writes the frames as given). Since 4k4c the rebuild works inside the rectangles
  that change, and WebP's as-given pass reuses the rebuilt frames' chunks (4k4c2); APNG's as-given pass still
  encodes again whenever a frame was rebuilt. What Optimized still costs over as given on frames already small is
  the candidates themselves (APNG: palette lookups in `fit` and the sampled DEFLATE estimates, about a third of
  the write on the sandbox). WebP `Over` frames need the frames as given to already make the
  file say it has alpha. GIF keeps its own writer (its frames are cropped by `needs_canvases` only).

## Left open from 0.35

- 4c: links in text. A link is not a style (CSS puts it in `<a>`), so `Style` stays one to one with CSS. When links
  come: a small tag on `RichText` spans that layout ignores and hit testing reports (`Layout::span_at`), shared by
  the UI and Web Kiln. UI links (hover, the hand cursor, an event, keyboard focus inside a label, theme colours) go
  with 0.36's library pass; `<a href>` maps onto span tags in Web Kiln I or II (0.37, 0.38).
- 4c: the UI's text API counts characters while `Layout` counts bytes; one unit for both is for 0.36's library pass
  (a C and Python API change). Done in 0.36 2a.
- 4c2: a text area reshapes a whole hard line on each edit (a keystroke in a 1 MB line takes 0.35 s on the sandbox,
  release); laying long lines out in chunks would bound it. (A width change in a big wrapped area rows only the
  lines near the view since 4c2b2.) The estimated rows make the scrollbar approximate in areas past a million
  characters. Chunks done in 0.36 2b3 (a keystroke shapes about 4 KiB; the first layout of a long line still shapes
  all of it).
- 4c2b2: a selection keeps its colour in an unfocused window (macOS greys it): an inactive selection colour in the
  theme is for 0.36's library pass (`set_window_focus` and `set_placeholder` reached C in 6b1). Done in 0.36 2a.
- 5a: bk_sans has no kerning (a kern table with Type II, when fontgen writes GPOS); combining marks are placed by
  their own outlines, centred over an average lowercase letter (mark attachment comes with Type III's shaping); a
  soft hyphen is drawn as a hyphen by fonts that show it, but layout treats it as ignorable (a hyphen at a break
  there is for later).
- 6a: rich text in the editor app is whole-layer (the root style from the options bar); styling a selection needs rich
  text areas in the UI (0.36). Done in 0.36 3b2 (the Text dialog). A 0.34 script recorded with hashes may fail them on
  text steps (a code here and there at glyph edges from 32-bit positions); play it `without_hashes`. Area text has no
  vertical alignment, and its box is resized by its frame's numbers, not by handles on the canvas.
- 6c1: Rust lacked glyph bitmaps and pens that C and Python had (the C API was built on crate-private functions;
  `FontSet::glyph_bitmap` and `PositionedGlyph::pen_at` added). 0.36's library pass should check Rust against C and
  Python for any other call only the C API reaches; `unicode::EastAsianWidth` has no abbreviation method in Rust
  (`"W"`, `"Na"`, as C and Python give it; text_lab matches on it).
- 5b: bk_sans has no localized forms (Bulgarian shapes, Serbian and Macedonian italic б п т ...: GSUB, with Type
  II), no historic Cyrillic (Ѣ Ѫ Ѧ Ѳ Ѵ, titlos) and no polytonic Greek (with Type III's mark attachment); a U+0301
  typed after a Greek capital draws over it, not at its left (Ά itself is precomposed). Box drawing and shade blocks
  (cp437, KOI8) are for bk_mono with the terminal (0.41, 0.42).

## Left open from 0.34

- 1a: the drawing rules are brightkiln's own (`imaging::doc`), close to the usual editors' but not copies of any:
  clipped layers blend with their base only (not with what is under the base), a pass-through group's opacity and mask
  mix inside the rectangle its layers cover, an adjustment layer is never a clipping base, and documents work on the
  stored sRGB values (no linear light). A group's extent is the bounding box of its layers' rectangles, so a change
  inside a group marks no more than that box; an adjustment layer marks the whole canvas. The renderer keeps only
  finished canvas tiles unless made with a `RenderCache` (3a1), which keeps isolated groups' tiles too. Two threads
  setting fields of one layer at once keep both through `bk_img_doc_layer_update` (0.36 1c3; Python's `Layer`
  properties use it); `_set_info` writes every field.
- 1b1: `.bkimage` files are read whole into memory (`open` reads the file, then parses it); tiles load all at once (no
  lazy loading of layers yet). A manifest key a newer version adds needs a version bump (version 1 readers refuse
  unknown keys, as made by a newer brightkiln). Importing an animation keeps each frame's composed canvas, not the
  frames as stored (their offsets, disposal and blending): exporting back to an animation is not done yet. Layer
  export names come from brightkiln's own template (not `batch::Template`), with no `{ext}` or folders. The preview is
  drawn by flattening the whole document again at save (no reuse of a renderer's tiles). Python's `export_layers_to`
  gives the paths, as Rust's does (`bk_img_doc_export_layers_to_files`, 0.36 1c3).
- 1b2a: reading checks a data descriptor's CRC only (not its sizes), and does not compare a local header's CRC and
  sizes with the central directory's (the central ones are used, as other readers do). Names differing only in
  case are not caught by `safe_path`. The archive comment is raw bytes (no encoding is defined for it). Archives
  are not changed in place: copy entries with `add_raw` into a new one. C and Python write archives in memory only
  (`bk_zip_writer_save` writes the finished bytes; no streaming entries, which are Rust's `add_from`), and their
  entry options have no raw extra fields; a C reader made from bytes copies them. Methods besides stored and
  deflated, and encryption, are for 0.53 (entries keep what they need). The option text of `EntryOptions` and
  `ZipLimits` lives in `imaging::batch::text::zip`, with the other option sets' text machinery.
- 1b2b: masks baked into alpha round once (the renderer multiplies coverage unrounded), so a file can draw one
  level away where a mask was; each baking with a backdrop merges everything below in its isolated stack, so an
  adjustment near the top of a big document becomes one layer (the topmost one decides; nothing finer is tried).
  Layers outside the canvas lose their outside parts only when baked. An empty (0 x 0) layer is written as one
  transparent pixel. Reading decodes `mergedimage.png` whole for its metadata and depth, and every layer file
  before building (each once, even if named twice); layer files are decoded on one thread each in turn (the
  codecs' own threads only). `strict` changes nothing for OpenRaster files. The ORA text element and
  `selected` are not kept; a stack's `x` / `y` (gone in 0.0.6) are ignored. The density read from `xres` /
  `yres` alone is in pixels per inch, which PNG writes as pixels per metre: saving such a document as OpenRaster
  again reads back in metres (the same within rounding).
- 1b3a: PSD files are read whole into memory, and every layer's channels are decoded before the document is
  built (on threads, one layer per item). Pascal names are read as MacRoman (Windows' Photoshop writes its own
  code page there, but also writes `luni`). A mask's "position relative to layer" flag is not used (psd-tools
  reads the rectangle as the canvas's too). The flattened image's white matte is undone in integers, so colour
  under small alpha is approximate (as in every reader). Only the main `Lr16` / `Lr32` layer info is read (one per
  file); `Layr` and the 32-bit layers are not. Adjustment layers' own pixels are ignored. ZIP with prediction at
  32 bits is refused (32-bit files are). IPTC, alpha channel names and saved selections have no place in
  `ImageMeta` or a document. Fill layers come in as their stored pixels (no fill is drawn from the `SoCo` /
  `GdFl` / `PtFl` settings), and Photoshop's own blend formulas are not matched (soft light, the hue modes' luma
  weights): blend modes map by name.
- 1b3b: PSD files are written in memory whole (as every brightkiln file), PSD only (no PSB: a side over 30 000
  pixels is refused). Photoshop's own reading of what is written could not be tried here: psd-tools reads every
  file, and Photoshop's formulas for curves, posterize, threshold and some blend modes differ from brightkiln's
  (each written with a note). Opacity is rounded to 1/255 (a warning when that changes it), so a document reads
  back a little different where its opacities were off the grid. The composite is stored over white, as
  Photoshop does, so its colour under small alpha is approximate when read back as an image (the layers are
  exact). A greyscale file (`grey`) holds grey layers only: colour pixels are made grey by luma, and a document's
  adjustments with parts per colour channel are baked first. No JPEG thumbnail, no layer ids (`lyid`), sheet
  colours or the other blocks Photoshop adds, and the blending ranges are the defaults. Masks are written at the
  document's depth with their colour outside them; disabled masks and hidden adjustments PSD holds are kept.
  A pass-through group that is clipped or a clipping base (drawn isolated, with its blend mode) is written
  isolated when its blend mode is not normal (a warning; PSD's pass-through key has no blend mode). Fuzzing
  `psd_roundtrip` found that case, and that the bake test must leave out pixels transparent in both (a baked layer
  is trimmed); `probe_image`'s 2 GB limit on a large GIF (older code, default limits) is noted in
  `dev/sandbox.md`.
- 2a1: a settings change of a group goes through `Document::edit`, which clones the group's subtree (nodes only,
  tiles shared): a change costs the layers in it, not their pixels. The bytes counted are the tiles the steps keep
  that the document does not hold (each once, for the newest step holding it in dropping order, so dropping frees
  exactly what is counted) plus fixed sizes for records (64 bytes) and layer nodes (256 bytes and the name), not
  their real sizes; an open step is counted when it ends, so it can pass the limit while open. Undo does not roll
  back the document's `next_id` (ids are never reused; documents still compare equal). A record that cannot be put
  back (only running out of memory can do that) drops the history. Inside a merged step opened again, the records
  from before it are not merged with the new ones (so `cancel` can give the step back as it was). A change of a
  layer's kind or of the layers in a group is kept as the whole layer (`Command::Replace`). Canvas commands
  (crop, canvas and image size, ...) come with 2d. C: `bk_img_doc_clone` copies the document without its history;
  Python `Layer` setters are a step each unless inside `with doc.step(...)`.
- 2a2: a script plays a session exactly onto the document it was recorded from; onto another document it names
  the layers it did not make by their recorded ids (an id that is free there keeps its layer, as when recorded),
  and the layers it makes get the document's ids. Its pictures are PNG files decoded whole when read (each under
  the open options' limits), and a whole raster is written for a `pixels` command, so a script of large layers is
  large: brush strokes (2c) are written as the pixels they changed, not as the stroke's points. Playing goes
  through a private history and copies the steps over (two passes over the steps' records, no pixels copied).
  Scripts record `apply` and the document-named calls; a history's `set_limits` is an entry, `clear` is not (a
  script plays its steps whatever the history held). C and Python scripts give no access to the entries one by one.
- 2b: the rasterizer has the nonzero rule only (no even-odd), and a pixel holding a crossing of a self-crossing
  outline gets the capped sum of its parts, not the area of their union. C and Python reach it only through the
  selection calls (a direct `bk_img_path_coverage` can come with 0.35's text engine, which can reuse it; PSD
  vector masks could now be rasterized too). Grow and shrink are exact and fast (a distance transform) for hard
  selections only; soft ones cost the canvas times the radius (max 500). The wand and colour range read the merged
  image through the history's render cache (3a1; a document outside a history flattens it each time), and their tolerances are 8-bit units at
  16 bits too. A selection is always a whole-canvas raster (tiles all zero or all selected share one buffer).
  The canvas commands crop, grow and transform the selection with the layers (2d1), and moving or transforming the
  selection's contents moves the selection with them (2d2). A `.bkimage` file with
  a selection read by a 0.34 build from before 2b warns that `SELN` was skipped. The tools' thread count is not
  recorded in scripts.
- 2c1: dabs go along straight lines between the points (no smoothing of the pen's path: the tool controller, 3c,
  may smooth); image tips do not rotate or follow the stroke, and have no scatter, jitter or texture; pressure
  changes only the size and the opacity (not flow or hardness), and tilt and speed are not read. Painting works on
  the stored values (linear light with 4a). Scripts hold a stroke's points (a long stroke makes a long script). Each
  `stroke_add` composites again every canvas tile it touches, from the layer as it was; a live stroke keeps a float
  coverage per canvas tile touched (256 KB each) until it ends. The clone stamp's merged source and picking from
  the merged image render the document as it was through the history's render cache (3a1). A hashed script's hashes
  count the whole document, so they hold only when it is played onto the document it was recorded from. An image
  tip is read whole once per stroke (up to 4096 x 4096).
- 2c2: shapes are rectangles, ellipses, polygons and lines (no rounded rectangles, curves or text yet; `Path` can
  stroke curves, the tools take none); strokes have no dashes, and a stroke's alignment is centred only. A stroke
  outline that overlaps itself (inner corners of sharp turns, a line crossing itself or shorter than its width)
  counts the parts' sum capped at 1 in pixels holding an overlap's edge (2b's rule), so such pixels can come out
  a little darker than the exact area; a closed polygon doubling back on itself can cancel its two sides there.
  Gradients have no dither (8-bit gradients band), no conical or diamond kinds, no colour spaces other than the
  stored one (linear light with 4a) and no hue interpolation. The fill matches colours by their largest sample
  difference only (no anti-aliased edge, no gap closing), and reads the merged image through the history's render
  cache (3a1). A gradient without a selection touches every canvas tile, so it grows a layer to the
  whole canvas.
- 2d1: a crop or canvas size without `delete` keeps every raster whole (a later crop that grows the canvas shows
  what was kept outside), so layers can lie far outside the canvas; resampled steps keep the old rasters (a large
  document's image size or rotation can pass the byte limit and be dropped as oversize). The per-step hash does
  not count the canvas size (as in 2c1: a crop of a document without layers or selection hashes the same). The
  selection after a resample is bilinear whatever the sampler but nearest. `doc_fix::command` now makes geometry
  commands too (two in 27), so the 2a to 2c random sessions run other sequences than before (still passing);
  their whole-canvas mark checks skip steps that change the canvas size (which mark every tile, checked in
  `imaging_doc_geom`). Image size scales about the canvas's corner, so layers off the canvas scale away from it.
  C and Python pass orientations as EXIF numbers and names; there is no C call for a canvas size by an offset
  (only an anchor; a crop takes any offset).
- 2d2: a perspective's window is stretched at most 128 times, so a part shrunk more than 128:1 (near the horizon)
  aliases; a pixel just outside a steep quad may still weigh the image through its stretched window. Each raster of
  a group is mapped on its own (edges where layers meet may soften differently than a flattened image would). The
  lifted part uses the document's sampler and the selection moved with it bilinear, so at soft edges the new
  selection and the moved alpha can differ slightly; the lifted and remaining alpha each round, so together they
  can be a code away from the original. Every transform commits at once (no floating selection: moving contents
  twice resamples twice; a live preview can come with the tool controller, 3c), and free transforms keep the old
  layer (a few of a big layer fill the byte limit). `content_bounds` scans the layer's tiles (all-transparent tiles
  skipped). Moved contents can grow a layer far off the canvas. Turning a layer back can land a pixel away when the
  box's sides differ by an odd number (undoing is exact). C and Python have no angle constructors for
  `Projective` (a turn by an angle is built in Rust, or as a quad), and reach `project` only through the `project`
  step. Noticed, not changed: painting (2c) grows a raster to its tile grid whenever the canvas tiles it touches
  reach past the raster's own grid line, even when the painted pixels lie inside the raster. Builds before 2d2
  refuse a version 2 pipeline as an unknown version (not "unknown step").
- 2d3a: text is laid out by advances only (no kerning, ligatures, shaping or bidi), unhinted, from a font's default
  instance (no variations), one font per layer, lines broken at `\n` only: 0.35's engine. Only bk_sans is built in
  (printable ASCII and a few symbols); other characters draw its glyph 0. CFF (cubic) outlines are drawn by the
  same rule but no CFF font was at hand to test with (bk_sans and the test font are TrueType). A glyph's flattened
  points are rounded to f32 before filling (as `Path` takes them). Each tile fills only the glyphs whose bounds
  reach it, so a pixel can differ by float noise (never past a rounding tie) from filling every glyph. A text
  layer is drawn on every settings change (no partial redraw, no glyph bitmap cache: outlines and advances are
  cached per font, 4096 each) on all cores; drawing a large text costs its area. A drawing is refused past 2²⁶
  pixels, 2²² flattened points, or 2²⁶ points visited by the tiles' fills (each glyph's points once per tile its
  bounds reach): limits found by fuzzing damaged fonts, whose glyphs can be huge and finely flattened. A redrawn turn or crop of the
  canvas can round a few pixels a code apart from turning the old pixels (two flattening checks allow 2 codes).
  `Document::orient` and other inverse maps outside a history may leave a placement a rounding (under 1e-9)
  apart; the history puts it back exactly. Fonts in scripts are written at every use (inline or a file each time
  the same file). The step hash counts a text layer's drawn tiles, so 0.35's redrawing will need a script version.
- 2d3b: C and Python give text and settings as JSON text (a dict in Python) and a font as a file's bytes each time
  (shared when the document already uses equal bytes and face; no font handles). `bk_img_doc_text` leaves out the
  font (`bk_img_doc_text_font` gives its bytes). Setting a text layer's offset through `bk_img_doc_layer_set_info`
  (Python's `Layer.offset`) changes nothing: its placement moves it (`bk_img_doc_translate`).
- 2e1: a filter changes only the canvas (with nothing selected the whole canvas, never the layer's parts outside
  it). Steps that measure the image (auto levels, auto contrast, equalize), diffusion dithers and wrapping edges
  run on all of `E` at once, so their cost is the layer's whole image however small the selection; others run in
  bands whose crops take the summed reach of the steps rounded out to `E`'s tile grid (up to about twice the band's
  area for large reaches). The banded crops match the whole image because 0.33's filters cut their input into
  tiles of the image's own grid; a filter that read across its tiles another way would need its reach rethought
  (the lib test compares every local step). A preview shows nothing until it is finished (no partial results),
  counts progress a band at a time, and runs on a thread of its own (no pool); it is stale once the target's tiles
  are copied, even to the same bytes. There is no `Document::filter` (filters are history commands, as the other
  tools are; C and Python use the handle's history). Scripts record filters as their steps, played by 0.33's code
  again (a later change to a step's results needs a script version, as for the tools).
- 2e2: C's `bk_img_doc_apply_preview` holds the document while it waits for the preview to finish (call
  `bk_img_preview_wait` first to keep the document free). Python's `FilterPreview.wait` gives the state only (its
  error comes when it is applied or drawn). A preview's progress is polled; there are no callbacks.
- 3a1: pass-through groups get no cached tiles (they draw onto what is below them), nor do groups of one layer;
  a group's tiles are kept only for whole canvas tiles a `Renderer` with a cache draws (`Document::render` and
  `flatten` keep nothing). The top stack is blended again on every changed canvas tile (only groups' insides are
  kept). Fingerprints hold a weak reference to each raster tile they name (its few bytes stay allocated until the
  entry goes) and compare an adjustment's step by value. `CacheStats` counts what the cache did, not per renderer
  (`Renderer::tiles_drawn` is the renderer's own). The `.bkimage` preview at save still flattens the document (no
  cache: 1b1). Levels are halved on the stored values (linear light with 4a), one thread per level tile; a level
  tile over many changed canvas tiles is made again whole.
- 3a2: no rotation (3c1 added it); guides belonged to the view (5a1 moved them to the document); the bounds outline a layer's rectangle as
  `extent` gives it (none for an adjustment, or a group holding one). The outline is found on the selection's value
  under each pixel's centre, so below 100% parts thinner than a screen pixel can vanish from it; ants march only as
  the caller moves the phase. Every `update` with something to draw starts a thread (no pool); chunks off the view
  and its next two rings are dropped, the zoom before's kept only until the current is complete. While a chunk is
  missing, the one before (another document) or the zoom before's scaled by nearest shows; a canvas size change
  shows the old chunks until new ones come. `show` copies the whole view into the UI image; the software path
  composes the whole view each call (no dirty rectangles). On a GPU error, `draw_gpu` returns early leaving the
  canvas's clip set to the view. The 16-bit colour of the box average is rounded to 8 bits from the exact sum
  (u128 per pixel), the 8-bit nearest path in integers.
- 3a3a: a C or Python wait ends when the drawing it waited on ends, which a newer update also does (it then gives
  `working`); a render whose drawing was cancelled or replaced meanwhile fails as cancelled rather than waiting for
  the newer one. `bk_img_view_show` copies the view into the UI image under the UI's lock after letting go of the
  view's; `draw_gpu` keeps the canvas's clip as Rust's does (left set to the view on a GPU error). A document
  handle's clone (`bk_img_doc_clone`) gets a cache of its own. Views from C cannot fit a rectangle reaching past the
  canvas's left or top edge (`BkImgRect` is unsigned). The view's settings text writes whole numbers given as
  floats with a `.0` (`"checker_size": 5.0`).
- 3b1: menus draw with the toolkit's draw list only (rectangles, text, images): the check mark is a filled square
  and the radio dot a square with its corners cut (bk_sans has no check or dot glyph), the submenu mark is "→".
  Submenus open as soon as the pointer is on their row (no delay, as there is no wall time; a diagonal move to a
  submenu over other rows switches it). A long menu scrolls by the wheel, the keys and presses on its arrow strips
  (no autoscroll while hovering them). Shortcut labels are words ("Ctrl", "Cmd", "Option"), not symbols. A scope is a
  widget the focus must be inside (a viewport under the pointer but not focused does not count); shortcuts in unnamed
  scopes and of unnamed commands are left out of the shortcuts text. Commands cannot be removed (a `Ui` holds up to
  2²⁰). The menus' popups are drawn after the tree, so an animation's offset or opacity on a widget does not move or
  fade its context menu. `Ui::text` of a menu is its title with its `&` marks.
- 3b2a: dialogs are centred and not movable, without Alt mnemonics on their buttons; a dialog's buttons sit in one
  right-aligned row (no other layouts) and its body is one scroll box (vertical). A hidden open dialog still holds
  input (nothing can be pressed until it shows or closes). `Ui::focus` refuses widgets outside the top dialog. Text with line breaks in
  built-in dialogs becomes one label per line (no wrapping). The dim is one colour over the whole viewport (no blur),
  drawn under the top dialog only. Opening a dialog closes open menus and drops a press held on a widget (its release
  clicks nothing).
- 3b2b: the picker's square is 160 logical pixels and its strips 16 (no option to size them); there is no wheel and no
  eyedropper (5a1: `Tools::sample_once` samples the canvas for an app's eyedropper button). The picker shows sRGB codes as they are (no display transform until 4a).
  Swatches take the pointer but not the focus; presets are 8-bit colours. Fields take text on Enter or when the focus
  leaves (not as typed). A colour dialog adds to the recent colours only on its OK (not `close_dialog(d, 1)` from
  code). The C and Python APIs have no call for the swatch widgets (`Ui::color_picker_swatch_widgets` is Rust's;
  `bk_ui_children` of the rows reaches them).
- 3b3: the grid keeps no original pictures, so a scale or size change asks again for every shown item (an app
  keeps its own cache, as 4b's browser will); copies are shrunk in the stored sRGB values (no linear light) and
  never enlarged; there is no rubber-band selection, no dragging items out (for later) and no type-ahead find;
  Right at a row's end goes on to the next row's first item (the items are one sequence); labels are one line only. A hidden grid keeps the copies that showed when it was last laid out until the budget
  next drops copies. `thumbnail_rect` gives a box for any cached row, also one cut off by the grid's edge.
- 3c1: a turned view samples its plane bilinearly (the selection's outline turns with it and softens; the bounds
  and guides are drawn as overlay lines instead), and on the GPU a turned view is put together on the CPU and
  uploaded whole each frame, as is the box an overlay draws on (no GPU drawing of turned chunks or shapes). Resizing a
  turned view keeps the canvas point at its centre; a new device scale while turned may move it a little. Overlays
  are drawn after the view is put together on every call (no cache). Moving what is selected twice composites twice
  (no floating selection, as 2d2), each arrow press a step of its own. Guides are dragged but not made (rulers, 5a),
  and nothing snaps to them or to the canvas (both done in 5a1). Gestures of two pointers (pinch to zoom or turn) cancel what is under
  way rather than doing anything. 3c2: a free transform's preview maps the whole layer again on every pointer move
  (no low-resolution or partial preview, no thread); there are no numeric fields (width, height, angle by number:
  5a's options bar; 5a1 added `TransformNumbers`), no warp, skew by edges or flip handles; a crop box has no fixed
  ratio or size option (5a1 added both) and a
  straightened canvas box keeps the transparent corners (no largest inner box); the crop is not previewed turned (the
  box turns on the screen). Left open for 3c and later (not built): clone and heal, smudge, warp and liquify,
  quick mask, editing text in place with an IME, rulers and snapping to guides (5a1), pinch and two-finger gestures
  (zoom and turn), image brush tips in the controller.
- 3c3: the controller paints round tips only (image tips need a brush library: 5a); pressure changes size and
  opacity only, tilt and speed are not read. The stabiliser has no catch-up over time (nothing reads the clock), so a
  pointer at rest leaves the string's length undrawn until it moves or lifts. A stroke's points are recorded as
  given (a long smoothed stroke makes a long script, as in 2c1). The eyedropper reads `Document::pick` once per
  move (the merged image through the render cache); it does not pick from outside the canvas or the app's other
  windows. A gradient's stops come from the two colours only (no gradient editor), and an open gradient holds a step
  open: the app finishes or cancels it before changing the history itself. Text is placed, edited as a whole string
  through the app's field and moved; editing in place (a caret, IME) waits for 0.35. Shift+click lines join strokes
  on one layer only and only from the last stroke this controller made. The bench's 500-pixel rows place a dab only
  every 125 pixels, so most of their events paint nothing (read their mean).
- 3c4: C and Python tools need the document's history on (no painting into an untracked document through the
  controller; the document's own calls still work). C has no call listing the commands with their shortcuts
  (`Tools::commands` is Rust's; `bk_img_tools_install` binds them on a `BkUi`, which lists them). Python events
  are polled one C call each (`events` loops). The C fuzz target compares event counts and the final documents,
  not each event's fields (the C test does, on a scripted session).
- 4a1: one intent (relative colorimetric: matrix/TRC profiles have no perceptual tables; absolute colorimetric
  and black-point compensation are not done); profiles built on lookup tables (`A2B` / `B2A`, `mAB` / `mft`),
  CMYK, Lab, device links, named colours and ICC version 5 are refused (CMYK rasters keep the plain ink formula);
  `chad` and `wtpt` are not read (colorants are taken as adapted to D50, as both versions require); a sampled
  output curve is inverted through its rising envelope (flat or falling parts give the first code reaching the
  value). 8-bit transforms go through float64 matrices and a bisection of 255 thresholds per sample (no 3D lookup
  table); 16-bit tables take about 2 MB per transform and are built once on first use. TIFF's own colour tags
  (`WhitePoint`, `PrimaryChromaticities`, `TransferFunction`) and BMP's calibrated endpoints are not read into
  `ImageMeta`, so `Profile::from_meta` sees only what it holds. A `convert_profile` step's warnings have no
  place in a batch report (an unsupported profile fails the step, or is kept silently with `keep_unsupported`).
- 4a2: the view's display transform runs per chunk on the job's thread (8-bit tables per transform, kept while the
  two profiles stay); the UI's own colours (checkerboard, chrome, overlays) are not colour-managed; between pyramid
  levels the view averages transformed pixels; the monitor's profile is the app's to give (no OS query). Converting
  a document converts each layer on its own (blending in the new profile can differ from converting the flattened
  image); masks are coverage and are left alone, as are adjustment layers' settings (their effect in the new
  profile differs). A grey profile kept on import is stored as an RGB profile of its curve, so exporting writes
  that RGB profile, not the grey one. A TIFF file's pages with other profiles keep page 1's unless converted.
- 4a3a: the view's mix between pyramid levels (below 100% between levels) stays on stored values, as does the
  display transform's; text layers are drawn (anti-aliased) on stored values and composited in linear light (0.35
  redraws text); a filter's `Light::Linear` decodes sRGB's curve, not the working profile's; an adjustment layer
  rounds what is below it to the document's depth; OpenRaster and PSD keep no linear option (and their readers
  give stored documents); a document in linear light flattens about 2 to 3 times slower than on stored values
  (floats throughout; the bench rows are reported, not tuned); a profile whose curve is flat or falls somewhere
  does not give every code back after decoding and encoding (the first code of a flat run is given).
- 4a3b: fills, shapes and strokes round their colour to the document's codes before decoding it (gradients decode
  their stops unrounded); the fill matches colours, the wand selects and the eyedropper picks on stored values; the
  clone stamp's merged source is the encoded merged image decoded again; resampled pixel layers in linear light
  are encoded once per operation (repeated transforms round each time, as on stored values); a filter's selection
  mix stays on stored values.
- 4a4: the monitor's profile is the app's to read (brightkiln asks no system); the Mac advice in docs/editor.md
  comes from wgpu 30's and softbuffer 0.4.6's sources and Apple's documentation (device RGB treated as sRGB is
  observed, not documented): not checked on a Mac's screen here. Python's `Curve` has no `from_bytes`; C has no
  call writing a profile into metadata (`bk_img_meta_set_icc` with `bk_img_profile_icc` and `_name` does it); the
  picker's display map in C and Python takes a transform only (Rust takes any `ColorMap`).
- 3a3b: the demo's view lines count chunks as `progress` does (a chunk's base and its outline are drawn apart, so
  a change of settings that leaves the outline alone redraws only bases); the guide's examples poll with short
  waits rather than a frame loop.
- 4b1a: folders are watched by reading them again (every second by default), so a file changed twice within the
  interval, or changed without its size or date changing, may be missed; native watchers, the local time zone and
  dragging files out to other apps are 0.36's platform services. A folder over `max_entries` lists the first
  entries the system gives (not the first by the sort). Keys are FNV-1a hashes of names: two names whose hashes
  collide get keys by name-byte order, so a collision met while watching may give a name another key than a fresh
  listing would. `file_info` reads a file's first 256 KiB (more only for headers that go past it, up to 16 MiB);
  a PSD's EXIF orientation is not applied (as its reader does not), and TIFF's is its first directory's. A hanging
  worker stays a blocked thread until the system answers (at most 4 at once; more hanging files wait their turn).
  Dimensions sort by area only. Python and C reach the browser with 4b3; until 0.36, paths that are not UTF-8 are
  reached from C and Python by entry, not by name.
- 4b1b: previews (`.bkimage`'s, OpenRaster's thumbnail, PSD's, EXIF's) carry no profile and are taken as sRGB, so
  a document in another profile shows unconverted colours in the buckets its preview serves. Thumbnails are 8-bit,
  shrunk on stored values (no linear light) and converted after shrinking (a code away, at most, from converting
  first). A decode cannot be stopped once started (a cancel waits for the file to finish), and each worker may
  hold a large image decoded whole (JPEG is decoded scaled; other formats up to the 100-megapixel limit, on up to
  4 workers at once). Animations give their first frame, TIFF its first page. The disk cache is keyed by the path
  as given (one file reached by two paths is kept twice); on Windows, entries for paths that are not UTF-8 are
  pruned for room only. `file_info` (4b1a) sees a PNG's `eXIf` only within the first 256 KiB. Video and audio
  thumbnails wait for 0.57; an encrypted cache for 0.53.
- 4b2a: type-ahead compares the first cell only, as typed (no search across columns, no accents folded beyond
  `char::to_lowercase`), and a large source without `find_prefix` (all of C and Python's) fills its rows in turn
  on each key; the search resets only by time when the app calls `Ui::step`. A band starts from empty space or a
  row past its first cell's text (other columns of a table count as past it), selects by whole rows in lists and
  tables, and computes the keys of every row it covers on each move (a band over a million rows is slow). A row
  moves among its own siblings only (not into another parent, not between views); the dragged row is not drawn
  under the pointer (only the line). Rows are not dragged out to other apps (0.36).
- 4b2b: a dialog's size is fixed (the user cannot resize it, as 3b2a's dialogs do not move); the path bar's
  parts are buttons of the theme's style (no separators), the "..." menu holds at most 64 parts; folders show an
  icon (thumbnails of folders: 4b2c); the table's columns other than the name have fixed widths; dimensions come
  from `file_info` (the stored size turned by EXIF), a file that cannot be read shows none; the save dialog lists
  images and documents whatever format is chosen; the options shown are each format's main ones (the rest kept as
  the app gave them); the watcher reads the folder every second unless told otherwise, and F5 reads it whole again;
  a typed path is cleaned without asking the system (`a/../b` is `b` even when `a` is a link).
- 4b2c: a folder's thumbnail is kept in memory only, by the folder's own date, so a picture inside it written again
  (which leaves the folder's date alone) shows the old one until F5 or the memory cache drops it; it holds images
  only (no documents) and tries at most 12 files. Renaming moves within the folder only (a slash is refused); there
  is no delete (0.36's Trash) and no undo of a rename. Completion lists one folder level per Tab, ignores names that
  are not UTF-8, and its menu shows at most 32 matches. `BrowserState` holds no dialog size (the dialogs are of a
  fixed size) and no bookmarks (`UserPlaces` has its own text).
- 4b3a: C and Python get the dialogs' and panel's results and events after the fact (no callbacks); a folder
  handle's sort by dimensions uses only the sizes given with `bk_img_folder_set_dims`; paths not UTF-8 work on Unix
  only (elsewhere they are refused or come back with replacements); the disk cache handle and a thumbnailer may use
  the same folder at once (each writes whole files through a temporary name). `bk_img_browser_event_path` gives the
  last event's paths only.
- 4b3b: the guide's browser section is kept lean for 0.36's documentation pass, which also writes the tutorial's
  "File dialogs" and ends with a review by CI tests on GitHub; the guide's dialog examples drive the dialogs by keys
  headless (no window), and its Rust examples are doctests of `EditorGuide`. editor_lab's `browser` section is
  POSIX in C (chdir, getcwd, utime, as the demo's mkdir and opendir), and on Windows its paths would be written
  with `\`, so the disk cache's names (and the lines naming them) would differ there; it changes the process's
  current folder for the section, so a program running it beside other threads that use relative paths would see
  them move (the test runs it alone).
- 5a1: guides are positions only (no colour, lock or name of their own; the view's `guide_color` for all); a turn by
  an angle that is not a quarter leaves them where they are; PSD keeps them to 1/32 pixel and writes Photoshop's
  default grid (`576`), OpenRaster drops them. Rulers are marks for the app to draw (the view draws none) and have
  none on a turned view; their units come from the density alone (no percent, points or picas). Snapping reaches
  guides and the canvas only (not layers' edges, the grid or the selection), stays off while Shift holds a move to
  an axis, snaps a turned crop box or a turned or distorted free transform's handles not at all (a moved box's
  bounds still snap), and a gradient's ends, lassos and a text layer's place never; nothing shows which line it
  snapped to. `set_transform_numbers` always makes a rectangle (no skew fields), a crop's ratio keeps whole pixels
  (so it holds to within a pixel), and a crop box has no fixed-size option beyond `set_crop_box`. `sample_once`
  samples on the canvas only (not from the app's other windows or the screen).
- 5a3: merging draws the layers given over transparency, so a layer that blended in another mode with layers not
  merged may look different afterwards, and merged pixels are stored at the document's depth (drawn again, they
  may differ from before by one level); pixels outside the canvas are dropped; groups holding a layer merged (but
  not merged themselves) do not apply their opacity, blend mode or mask to it. Ungrouping drops the group's
  opacity, blend mode and mask. The layers panel's thumbnails are square, drawn at the row's text size (no mask
  thumbnail: the row's text says "mask"); they show the layer's own pixels, not its opacity, mask or blend mode.
  The navigator ignores the display profile. The history panel cannot go past the oldest step kept ("Start" is
  then that step's state). Filter dialogs offer no convolution kernel; Curves edits points only (no pencil, no
  presets); Levels edits the master channel only; a dialog's OK waits for the filter to finish (no progress
  then). The info panel's colour is the merged image's stored codes (no display transform), and samples one pixel.
  The toolbox is text buttons (icons with 0.36).
- 5b1: the window runs the software renderer only (no GPU path for the app yet) and redraws every frame at 60 a
  second; the window's position is not kept. App scripts set fields without the events a user's typing makes (use
  `type` for that), answer file dialogs by path (the dialog's own browsing is not driven), and cannot drive
  native windows; `wait` gives up after `max_frames`. A script's `open` paths are relative to its base folder and
  `answer file` paths to the output folder. `bk_editor_run` and `editor.run` block until the app quits.
- 5b2: the tutorial's screenshots are compared byte for byte, so a change to what the app draws (a theme, a font, a
  panel's layout) fails `tests/editor_guide.rs` until they are written again with `BK_BLESS=1` (and the change
  looked at). The options bar's Blend field shows its text cut at the left (the screenshots show "ormal"
  for "normal"), left for 0.36's pass.
