# brightkiln: notes for Claude

brightkiln is one library for games, the tools to make them and media processing: a Rust core written in-house,
reachable from Rust, from C (a stable C ABI, header made by cbindgen) and from Python (ctypes bindings in
`python/brightkiln`). See [README.md](README.md) for what is in, [ROADMAP.md](ROADMAP.md) for the versions ahead and
[CHANGELOG.md](CHANGELOG.md) for every piece done.

Read these too before starting a piece:

- [dev/plan.md](dev/plan.md): the current version's pieces, what is done, what is next.
- [dev/rules.md](dev/rules.md): the rules every piece follows (API, results, safety, tests, lints, delivery).
- [dev/checks.md](dev/checks.md): the checks before delivery and the sandbox setup job.
- [dev/sandbox.md](dev/sandbox.md): lessons from earlier chats about working in the Linux build sandbox.
- [dev/internals.md](dev/internals.md): internals worth reusing, and notes on the codecs written so far.

A piece's prompt says what is new (goal, scope, anything that overrides these files); these files hold the rest.

## How a piece goes

- The maintainer sends a tarball of the repo at a commit, and the piece's prompt. Start with a short proposal when the
  prompt asks for one, and write code only after it is approved.
- Lean mode: short messages, no restating, long work in background jobs, few polls.
- Deliver one tarball of changed and new files against the base commit (say which files are deleted), applied with
  `cd ~/Developer/brightkiln && tar xmf ~/Downloads/<name>.tar.gz` (`m`: files get the time they are
  unpacked, so cargo rebuilds them), plus one CHANGELOG bullet for the piece.
- The maintainer runs `scripts/test_all.sh` and the benches on an M4 Pro Mac, then commits.
- Add what a piece teaches to `dev/sandbox.md` (or the other `dev/` files) in the same delivery.

## Layout

- `src/lib.rs`; engine modules (`surface`, `sprite`, `window_size`, `ui/`, `ecs/`, `collide/`, `tiles`,
  `particles`, `audio/`, `data/`, `gpu/`, ...); `src/ffi_*.rs` are the C API.
- `src/compress/`: inflate, deflate, zlib, gzip, Huffman tables, `Limits`.
- `src/imaging/`: `Raster`, `Runner` and the codecs (`png/`, `jpeg/`, `bmp.rs`, `qoi.rs`, `tiff/`, `webp/`, `pnm.rs`),
  `file.rs` (`Format`, `decode` / `encode`), `filter/`, `resample/`, `adjust/`, `composite/`, `meta.rs`, `orient.rs`.
- `src/num/`: numerics: `math.rs`, the basic functions, and `special.rs`, the error, gamma and beta functions, both on `dd.rs` (pairs of `f64`s) and the generated `tables.rs`; `element.rs`, the types that arrays hold, and `array/`, `Array`; `any.rs`, `AnyArray`, whose type is known at run time, for files, C and Python; `npy.rs`, NumPy's files; `linalg/`, linear algebra: `product.rs`, products (with the only code there that asks for AVX2), `mat.rs`, what the factorizations share, and one file for each kind; `small.rs`, `Vec2` to `Mat4`; `sparse/`, sparse matrices: `mod.rs`, the type, `ops.rs`, arithmetic and products, `iterate.rs`, the solvers, `incomplete.rs`, what helps them, `file.rs`, SciPy's files, `direct/`, elimination: `order.rs`, the order that keeps it sparse, `cholesky.rs`, `lu.rs`; `autodiff/`, exact slopes: `mod.rs`, the functions and their slopes, `dual.rs`, forward, `tape.rs`, backward; `fft/`, Fourier transforms: `plan.rs`, one line of complex numbers of any length, `mod.rs`, the rest, `convolve.rs`; `random.rs`, the generator and its draws; `stats/`: `distribution.rs`, `compare.rs` (the tests), `kolmogorov.rs`, `regression.rs`, `running.rs`, `mod.rs` (summaries, histograms); `noise.rs`; `optimize/`: `root.rs`, `minimize.rs`, `fit.rs`, curves through values, `within.rs`, the search within limits, on `quadratic.rs`, its step; `ode/`, differential equations: `mod.rs`, the way through with its events, `steps.rs`, the ordinary method, `stiff.rs`, the one for stiff equations, `numbers.rs`, their coefficients, `motion.rs`, the one that keeps energy; `geometry/`, points: `exact.rs`, questions of sides without rounding, `hull.rs`, `near.rs`, the tree for nearest neighbours, `scatter.rs`, `triangulate.rs`, `voronoi.rs`, `contour.rs`, `outline.rs`, shapes combined and grown (on `boxes.rs`, a tree of boxes); `signal/`: `design.rs`, filters from what they are to do, `filter.rs`, filters at work, `window.rs`, `spectrum.rs`, `peaks.rs`, `smooth.rs`, `track.rs` (Kalman); `integrate.rs`; `interpolate/`: `mod.rs` (straight lines), `spline.rs`, `bezier.rs`, `surface.rs`, through scattered points; `chart/`, charts: `mod.rs`, what is shown and how, `axis.rs`, ranges and marks, `look.rs`, the colours, `plan.rs`, the layout as a list of marks, which `draw.rs` (pixels) and `svg.rs` draw (the widget is `src/ui/chart.rs`). In C it is `src/ffi_num.rs` (functions, arrays, files), `ffi_num_linalg.rs` (with transforms), `ffi_num_stats.rs` (with random numbers), `ffi_num_methods.rs`, `ffi_num_fit.rs` (tapes, fitting, limits), `ffi_num_geometry.rs` (with surfaces through scattered points), `ffi_num_ode.rs`, `ffi_num_signal.rs`, `ffi_num_sparse.rs` and `ffi_num_chart.rs`; in Python `num.py` and `_num_*.py`, one for each part (`num.linalg` is `_num_linalg.py`; `_num_autodiff.py` is a tape of its own, for whole arrays).
- `src/term/`: programs in a terminal: `mod.rs`, `Terminal`. What it asks of the system is in `src/platform/terminal/`: `unix.rs`, modes, size and signals, with the numbers of each system in `linux.rs` and `macos.rs`; `none.rs`, where there is none yet.
- `src/web/`: web documents (feature `html`): `encoding/`, the WHATWG encodings; `html.rs`, elements and pages made in code; `template/`, templates; `sanitize.rs`, the sanitizer; `markdown/`, Markdown to HTML; `formula.rs`, TeX's notation to MathML; `site/`, whole sites; `pictures/`, pictures, sprite sheets and icons for pages; `address.rs`, addresses in attributes; `css/`, CSS as data and made in code, and `css/selector/`, selectors on `data` documents; `url/`, URLs; `idna/`, international host names. HTML itself is in `src/data/html/`: tokens, the tree, writing. In C it is `src/ffi_html.rs`, `ffi_css.rs` and `ffi_url.rs`, and for what makes pages `ffi_html_make.rs`, `ffi_template.rs`, `ffi_markdown.rs`, `ffi_site.rs` and `ffi_pictures.rs`; in Python `data.py`, `web.py` and `_web_make.py`.
- `site/`: the website's look, behaviour, home page and page template (`scripts/build_site.py` builds the site from `docs/` with `brightkiln.web`).
- `include/`: the generated C header (`scripts/gen_header.sh`, checked by `scripts/check_header.sh`).
- `tests/`: integration tests (`tests/support/` holds the test writers); `fuzz/`: cargo-fuzz targets;
  `python/tests/`: pytest, including the reference tests; `docs/`: the guides; `demos/<area>/`: the demos, each in Rust,
  C and Python (`demos/README.md`); `examples/`: the bench and the reference writers.
