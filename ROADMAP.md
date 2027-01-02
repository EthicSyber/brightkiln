# Roadmap

brightkiln is meant to be a kiln: one library, from Rust, C and Python, that turns raw material into finished work:
2D and 3D games of every scale, the tools to make them (scene editors, a modeling and animation app, image and video
editors) and media processing (images, video, audio, data). Each capability is designed and written here, in-house,
with no other project's code and no new licensed dependencies. Every version ships from Rust, C and Python with tests,
docs and a demo.

## Done

- **0.25.0, 2D collision and physics**: 1 shapes and narrow phase, 2 spatial grid + move-and-slide, 3 C API + Python,
  4 docs + demo, 5 stretch: rigid bodies, layers/masks.
- **0.26.0, 2D camera and tilemaps**: 1 camera (scroll, zoom, follow, shake), 2 tile layers on both renderers,
  3 C + Python, 4 docs + demo, 5 stretch: tile collision with 0.25, parallax.
- **0.27.0, particles** (done): 1 emitters core, 2 GPU/software drawing, 3 C + Python, 4 docs + demo, 5 stretch in
  three parts: 5a presets as text, like bindings text (done); 5b particles colliding with a spatial grid or tile
  collider (dying or bouncing; done); 5c round-to-nearest software blending, then the version bump (done).
- **0.28.0, UI core** (done): brightkiln's own GUI toolkit, drawn by brightkiln on every target (game HUDs and menus, over
  2D or 3D scenes, tool and editor panels). A retained widget tree as the core; widgets emit a renderer-independent
  draw list (shapes, text, images) that a Surface, a GPU Canvas or later a 3D scene draws. 1 core: widget tree, draw
  list, layout (rows, columns, grids, anchors) with DPI scaling, button and label, preceded by 1a: an in-house
  TrueType font maker (`fontgen`) and brightkiln's own font, bk_sans, built in; 2 slider, checkbox, text input,
  focus and keyboard/mouse/gamepad navigation through the actions layer, a viewport widget that shows a
  render-to-texture target and passes input through; 3 C + Python; 4 docs + demo, and rework the actions demo's
  controls screen with the widgets; 5 stretch: themes as text (like presets and bindings; done), an immediate-style helper
  (`if ui.button(...)`) over the retained core, then the version bump (done).
- **0.29.0, UI advanced** (done): docking and splittable panels, tabs, floating windows; virtualized trees, lists and tables
  (outliners, asset browsers); full text editing (selection, clipboard, undo, IME); property inspectors bound to data;
  widget animation and transitions for game menus.
- **0.30.0, ECS** (done): entities with generations, sparse-set components (Rust types and runtime ones), queries
  with change detection, commands, ordered systems on the fixed step, events, a hierarchy with transform propagation,
  world text, built-in components with syncs to physics, animation, particles and the camera, sprite drawing, and an
  entity inspector and outliner for editors; with an ECS demo game and the editor demo rebuilt on it.
- **0.31.0, display fundamentals** (done): 1 software surfaces that follow the window's size at its real pixel
  density, size limits; 2 the same for GPU canvases, window modes (borderless, maximized, exclusive fullscreen with
  video modes), monitors and vsync, and the built-in font from C and Python; 3 more than one window, polled or all
  driven by one `run()`; 4 stretch: cursor shapes and dropped files; 5 the UI and editor demos on following windows,
  a window demo, mode changes that are never lost, then the version bump. On macOS, borderless is instant
  fullscreen on the current desktop, first to keep clear of a winit 0.29 deadlock; 0.37's newer winit does not have it,
  and borderless stays the instant kind.
- **0.32.0, data formats** (done): 1 one value tree (`Document`) with positions and exact numbers, and JSON; 2 XML
  (everything kept: comments, CDATA, instructions, doctypes, whitespace) and CSV; 3 brightkiln's binary form, pull
  readers and checked streaming writers for every format with one `Event` type, limits for untrusted input, and
  mapping between documents and Rust types and ECS components; 4 C (`bk_data_*`) and Python (`brightkiln.data`, with
  mapping to dataclasses, enums and annotated classes); 5 stretch: prefabs in world text (variants, instances written
  as differences, redefinition updating instances), the world as JSON, XML and the binary form, worlds of any
  hierarchy depth in linear time, a level-data browser demo, and every guide brought up to date (data and
  sound-and-music tutorial chapters with an audio demo, a complete C API guide, the whole crate documented, the
  README rewritten).
- **0.33.0, image processing** (done): 1 the raster (every mode and depth, sRGB or linear, copy-on-write tiles),
  threads that never change a result, edges, dithering and quantizing; 2 in-house inflate and deflate, PNG, and JPEG
  decoding of every non-hierarchical process; 3 filters, resampling and transforms, colour adjustments and
  histograms, blend modes and compositing; 4 one way in and out (`Format`) with BMP, QOI, TIFF, lossless and lossy
  WebP, GIF and APNG, one animation type, pipelines and batch runs over folders with their documents, JPEG and lossy
  WebP writing, smaller animations, and speed work; then TIFF with JPEG, 12-bit, lossless and arithmetic-coded JPEG
  and scan scripts; 5 C (`bk_img_*`) and Python (`brightkiln.imaging`) for all of it, byte for byte; 6 a guide for
  the three languages, a tutorial chapter and the image_lab demo in each.
- **0.34.0, image editor** (done): 1 layered documents (layers, groups, masks, clipping, adjustment layers,
  drawing only what changed), the `.bkimage` format, zip archives and OpenRaster, and PSD (layers in and out, its
  flattened image through `imaging::decode`); 2 the editing core: commands and history on copy-on-write tiles,
  session scripts, selections, painting (brushes, fills, gradients, shapes), geometry (crop, sizes, turns, layer
  transforms) and text layers, 0.33's filters inside the selection with threaded previews; 3 the canvas view (zoom,
  pan, turn, high-DPI, big images) and the UI it needs (menus, shortcuts, dialogs, a colour picker, thumbnail
  grids), and the tool controller; 4 colour management (ICC matrix/TRC profiles applied, a display transform,
  linear light) and the image browser (folders, thumbnails, open and save dialogs); 5 the app (a dock of panels,
  documents in tabs, rulers and guides, every menu), its demo in the three languages, scripted with no window, a
  guide chapter and a tutorial chapter.
- **0.35.0, Type I** (done): brightkiln's own text engine. 1 a TrueType/OpenType reader (`glyf` and CFF outlines,
  collections, kerning from GPOS and `kern`); 2 glyphs on brightkiln's own coverage rasterizer at quarter-pixel
  positions, the outside font library removed; 3 Unicode 17.0's tables: grapheme clusters, words, line breaks, cell
  widths, scripts; 4 rich text styled one property to one CSS property, font sets matched as CSS matches them with
  synthesized bold and oblique, layouts (wrapping, alignment, CSS line boxes, decorations, hit testing) drawn alike
  by the software and GPU renderers, and the UI's labels and text fields on it; 5 bk_sans grown to Latin, Greek,
  Cyrillic and symbols with composite glyphs from fontgen; 6 rich text layers in the image editor, the whole engine
  from C and Python, a guide and the text_lab demo in the three languages.
- **0.36.0, consolidation** (done): 1 one set of conventions over the whole library (checked C handles, statuses,
  errors with a kind, one control for long calls, paths as the system's bytes, modes as enums and words, options as text,
  setters that cannot lose a change); 2 byte offsets in the UI's text, span tags and links, rich text areas, long lines
  laid out in chunks; 3 Unicode normalization and case folding, find and replace with a ready-made bar, and the editor's
  Text dialog styling any part of a text layer; 4 platform services (time zones, folder watchers, monitors' colour
  profiles, files dragged out); 5 a tutorial in each language, every guide and demo in Rust, C and Python, and a CI job
  reviewing the documentation.
- **0.36.1, wheels and a website** (done): `pip install brightkiln` on macOS, Windows and Linux, the GPU renderer included;
  the documentation as a website; CI on the three systems, and the faults it found; fewer dropped sound blocks; small gaps
  between the languages closed (measuring sound, saving as a save dialog says, names for grab modes and controllers).
- **0.37.0, Web Kiln I** (done): HTML, CSS and URLs as data, and before them 1 one set of modifier bits and 2 windows on winit
  0.30. 3 web documents: the WHATWG's 40 encodings; HTML's tokenizer and tree construction to the letter of the standard, as a
  data format on `Document` and as a stream, with fragments, the standard serializer and limits; CSS Syntax 3 as data and Selectors
  4 for `query` and `query_all`; URLs, and host names by UTS #46; all of it proven by html5lib-tests, web-platform-tests,
  css-parsing-tests and Unicode's own tests, and fuzzed; C and Python; a guide, a tutorial chapter and the page_lab demo in the
  three languages.
- **0.38.0, Web Kiln II: pages and sites from code** (done): elements, style sheets and templates with components; an allowlist
  HTML sanitizer, on the HTML Standard's own rules; Markdown (CommonMark and GitHub's tables, strikethrough, task lists and
  links); a site builder (menus, checked links, a sitemap, a search index) with assets made through imaging (responsive image
  sets, sprite sheets with their CSS, icons); the cascade (origins, layers, specificity, custom properties, `@media`, computed values)
  and a page's text as rich text with its links; brightkiln's own site built with it, with the page addresses it had; HTML reports of
  golden-image failures, fuzz runs and benches; C and Python; a guide, a tutorial chapter and the site_lab demo in the three languages.
- **0.39.0, Numerics I: arrays and statistics** (done): `num`, brightkiln's own numerical library, with no dependency and the same bits on
  every system: functions; n-dimensional arrays by NumPy's rules, as values; `.npy` and `.npz` files; linear algebra, with small
  vectors and matrices that 0.46's 3D math builds on; transforms of any length and convolution, which audio uses; random
  numbers and layered noise; distributions, summaries, regression, tests and running statistics; roots, minimization, integrals,
  splines and Bézier paths, which 0.43's curves use; charts of five kinds with logarithmic axes and error bars, on both renderers,
  in the UI, as SVG and PNG. Checked against NumPy, SciPy and exact values. C and Python; a guide, a tutorial chapter and the
  firing_lab demo in the three languages. On the way, bodies and characters stopped sticking to what they touch.
- **0.40.0, Numerics II: solvers, geometry and signals** (done): what later versions build on, with the same bits on every system as
  Numerics I. Sparse matrices with solvers at once and step by step; exact slopes of functions written as ordinary code; fitting,
  with outliers, and least values within limits; differential equations, with events, stiff ones, and motion that keeps its energy.
  Geometry: exact orientation tests, convex hulls, nearest neighbours, evenly scattered points, triangulation of points and outlines,
  Voronoi cells, outlines combined and grown, surfaces from scattered points and contour lines. Signals: filters, windows, spectra and
  spectrograms, peaks, smoothing and tracking. Checked against NumPy, SciPy, NIST's fitting problems and exact values. Formulas in Markdown,
  in TeX's notation, as MathML. C and Python; a guide with formulas, a tutorial chapter and the kiln_design demo in the three languages.

## Next, in order

Each version is about five pieces, agreed at its start; the order can change as needs show up.

- **0.41.0, Terminal I: terminal apps**: brightkiln's own low-level terminal layer, doing what curses and blessed do
  and more: raw mode, the alternate screen, resizing, suspend and resume, and the terminal always restored, after a
  panic, a crash signal or Ctrl+C too; keys with their modifiers (legacy sequences and modern keyboard protocols such
  as kitty's), the mouse, bracketed paste and focus; 16, 256 and true colour, detected with fallback; a screen of
  cells redrawn by sending only what changed; Unicode widths and grapheme clusters from 0.35's text engine; pictures
  in terminals with kitty, sixel or iTerm graphics; and recording a session to brightkiln's own text format and
  playing it back. Then the UI toolkit draws to a terminal through it, in a cell mode: layout units are columns and
  rows with every rectangle snapped to whole cells, text measured in cells, the draw list turned into cells by a third
  renderer beside the software and GPU ones (fills as cell backgrounds, outlines as joined box-drawing characters,
  text with bold, italic and underline as cell attributes, colours blended per cell then reduced to what the terminal
  shows, images as terminal pictures or half-blocks), mouse events at cell centres and terminal colour themes; so
  menus, shortcuts, commands, dialogs, focus, lists, tables, tabs and the dock work in a terminal with the same code
  and the same app scripts, and viewports show as pictures. macOS and Linux first; the platform part (terminal modes,
  signals, size) is one module beside 0.36's platform services, so Windows (console, ConPTY) is added there alone.
  And the system clipboard as a platform service (with the primary selection on Linux), so that copy and paste work in
  every app without a clipboard hook of its own. What command-line tools need comes with it: options with their
  `--help`, prompts, styled output and live progress, programs of a few live lines under the prompt, links, titles and
  notices, and Markdown and charts drawn with characters.
- **0.42.0, Terminal II: embedded terminal**: a terminal emulator inside brightkiln apps: a VT/xterm parser (the
  ECMA-48 state machine; CSI, OSC and DCS sequences; SGR; modes; the alternate screen), a screen with scrollback that
  reflows on resize, selection and copy, and a pseudo-terminal running a shell or a program (resizing, signals, exit
  status), shown as a widget, such as a console panel in the editor. It shares 0.41's key and mouse encoding (run the
  other way), colour model, widths and recordings, and runs brightkiln's own terminal apps through a pseudo-terminal
  so the two test each other. bk_mono, brightkiln's monospaced font, comes here in its regular weight for the widget
  (box-drawing and block characters drawn by code, aligned across cells); Type II adds its other weights and italic.
  macOS and Linux first, Windows (ConPTY) later in the same platform module. Built for speed from the start: output
  read and parsed on a thread of its own, at most one redraw a frame, only changed rows sent to the renderer, and cells
  drawn on the GPU as one grid (backgrounds, glyphs from 0.35's atlas, decorations) instead of as laid-out text; benches
  for throughput (large output, scrolling), key-to-screen latency and memory per line of scrollback, with targets agreed
  at the start. Untrusted output kept in bounds: limits on the length of sequences and on stored data, clipboard reads
  (OSC 52) refused unless allowed, and a warning before pasting text that would run commands. The core (parser, screen,
  encoding) works with no window or UI, from Rust, C and Python. Checked with vttest and esctest, by feeding the same
  bytes to other terminals and comparing screens (all of them references for the tests only), and with a fuzz target for
  the parser and the screen.
- **0.43.0, curves, timelines and node graphs**: editable curves (keyframes, tangents), a multi-track timeline, and node
  graph editing, as widgets and as data, shared by animation, video, materials and effects.
- **0.44.0, Type II**: the bk_sans family grows (weights, italic), and so does bk_mono (from 0.42); fontgen
  learns kerning, ligatures and a variable weight axis, and the text engine applies them (ligatures from GSUB, in text
  and in terminal cells); signed-distance-field text for sharp text at any scale and in
  3D scenes; WOFF and WOFF2 fonts, with Brotli in `compress`.
- **0.45.0, Terminal III: the terminal app**: first, colour glyphs (COLR/CPAL, sbix, CBDT) read and drawn on both
  renderers and in terminal cells, joined emoji through 0.44's ligatures, and the fonts installed on the system, found
  through platform services and matched by `FontSet`, with fallback to them. Then a standalone terminal on 0.42's widget:
  windows, tabs and splits on the dock, restored between runs; settings as text, reloaded when saved, with checked
  errors; colour themes, light and dark following the system; key bindings and a command palette; search through the
  scrollback; pictures sent by programs (kitty, sixel and iTerm graphics, 0.41's protocols read the other way) stored,
  placed, scrolled and freed under a memory limit; hyperlinks (OSC 8) and plain URLs found in the text, opened with a
  modifier click; shell integration for zsh, bash and fish (prompt marks, jumping between prompts, selecting a command's
  output, the current folder kept for new tabs and splits, a notice when a long command ends); cursor styles, padding,
  opacity and the bell; a terminfo entry of its own; and packaging as a Mac app, designed together with the planned
  `brightkiln build`. macOS and Linux first, Windows after ConPTY.
- **0.46.0, 3D core** (GPU only, tested on a software Vulkan): 3D math, cameras, meshes, the depth buffer, primitives,
  picking, `Transform3D` and 3D drawing in the ECS, 3D in a UI viewport.
- **0.47.0, 3D look**: materials and textures, lights and shadows, environment lighting, transparency, basic
  post-processing.
- **0.48.0, 3D assets**: glTF in and out (on 0.32's JSON), instancing, level of detail, an asset catalogue.
- **0.49.0, animation**: skeletons and skinning, keyframe clips on 0.43's curves, blending and layers, root motion,
  inverse kinematics (limbs, look-at, feet and hands on surfaces), animation state machines.
- **0.50.0 and 0.51.0, modeling**: an editable mesh structure; primitives; vertex, edge and face selection; edit tools
  (extrude, inset, bevel, loop cut, merge); then modifiers (mirror, array, subdivision, booleans), UV unwrapping and
  editing, weight painting for skeletons, and export.
- **0.52.0, 3D physics**: rigid bodies, shapes and joints, ray and shape casts, triggers, and a character controller
  (slopes, steps, ledges) with a collision-aware follow camera. Tetrahedra that fill a shape, for soft bodies and things that
  break; and heat, waves and fluids worked out over a grid or a shape, on 0.40's sparse equations, for effects and simulation.
- **0.53.0, compression, encryption and signatures**: more compression methods (bzip2, LZMA/xz, Zstandard; Brotli
  comes with 0.44) as codecs of their own and as zip methods; in-house cryptographic building blocks (SHA-2, and
  SHA-1 only where old formats need it; AES-GCM and ChaCha20-Poly1305; PBKDF2 and Argon2; X25519 and Ed25519),
  written to run in constant time and checked against the standard test vectors (NIST, RFCs, Wycheproof); encrypted
  zip archives (WinZip AES, and reading the old ZipCrypto); and signatures in use: signed asset packs, save games and
  updates, refusing anything altered.
- **0.54.0, Numerics III: planning, patterns and learning**: the best plan within limits (linear programming, with whole-number
  answers too: budgets, schedules, packing); global search, for the least of all valleys and not only the nearest; patterns in data:
  clustering and principal components (PCA), for palettes, image tools and statistics; and small models that learn from examples, trained
  with 0.40's exact slopes, which the AI of the gameplay systems after it can use. The same bits on every system, in the three languages,
  with a guide, as in Numerics I and II.
- **0.55.0 to 0.57.0, gameplay systems**: pathfinding (grids, navigation meshes, flow fields for crowds); AI (state
  machines, behaviour trees, utility scoring); line of sight and cover; terrain; world streaming and level of detail for
  large open worlds; 3D positional audio and an audio sync for the ECS; a save-game layer on 0.32's data formats
  (versioned saves with migration from older versions, save slots, autosave, and saving only what changed since the last
  save) and saves for very large worlds; dialogue, quests, inventory and stats as data-driven systems; fog of war and
  box selection for many units; networking (deterministic lockstep, which brightkiln's bit-identical rule already suits,
  and client-server replication of ECS state).
- **0.58.0 and 0.59.0, video**: in-house decoding and encoding of image sequences, GIF, APNG and an open video codec
  (patented formats only through an optional external encoder program at run time); clips, cutting, compositing,
  text, transitions, effects and audio on 0.43's timeline, as a scriptable pipeline; then a video editor in its own
  window.
- **0.60.0, data stores**: an embedded in-house SQL database (tables, indexes, transactions, a practical SQL subset)
  for saves, game data and asset catalogues, mapped to ECS components and Python objects; and data tables in memory
  (named columns; filter, group and join; from CSV and the database).
- **0.61.0, Type III**: complex-script shaping, bidirectional text, font fallback across several
  fonts, and maths typesetting (TeX-style layout of fractions, roots, sub- and superscripts, large operators and
  matrices, written as TeX-like text or MathML), which Web Kiln III uses to draw MathML.
- **0.62.0, font editor**: a font editing app reusing the image editor's canvas, editing fontgen's `.glyphs` sources
  live (outlines, metrics, kerning, the weight axis) with instant previews in real text.
- **0.63.0, Web Kiln III: layout and rendering**: the CSS box model, block and inline layout, flexbox and grid, text
  through brightkiln's own engine (complex scripts and bidi from 0.61's Type III), pages drawn to surfaces and shown in
  a UI viewport.
- **0.64.0, Web Kiln IV: JavaScript**: an in-house ECMAScript engine with the DOM and events bound to Web Kiln's tree.

## Then

- **Web Kiln V: fetching** (optional): an HTTP client with TLS on 0.53's in-house crypto, so pages can load what they
  link to.
- **Large arrays on the GPU**: products, transforms and the like of very large arrays, for programs that can do without the same bits
  on every system, which are hard to keep there: graphics processors and their drivers round in ways of their own.
- **Editors**: a game editor (scenes, prefabs, an asset browser, play mode, the inspector and outliner of 0.30) and a
  modeling and animation app, both built from the layers above.
- Together these cover third-person action-adventure, turn-based tactics, open-world role-playing and real-time
  strategy games, as well as 2D games, tools and media work.
- **Mobile dev kit, I to III** (kept last: versions added later go before it): brightkiln apps for iPhone and iPad
  (iOS/iPadOS) and Android from the same Rust, C and Python code, through the platforms' system frameworks only and
  their own command-line tools. I: the iOS/iPadOS platform layer (UIKit through the Objective-C runtime; app
  lifecycle, windows and safe areas, touch and gestures, Apple Pencil pressure and tilt, keyboards, rotation, the GPU
  through Metal) and packaging, signing and running on simulators and devices with `xcodebuild`, `codesign` and
  `simctl`. II: the same for Android (a native activity through the NDK, stylus pressure, the GPU through Vulkan or
  GLES; the SDK's build-tools, `apksigner` and `adb`). III: the UI toolkit and the editor adapted to touch. Built on
  0.36's platform services (one layer per system, replacing winit and softbuffer on phones and tablets), the GPU
  renderer's Metal, Vulkan and GLES backends, 0.35's text input and the editor's pen pressure. How Python apps run on
  devices (a bundled CPython runtime or not) is decided when the series starts. Late on purpose: test devices (an iPad,
  an iPhone, an Android phone) come first.

Done versions are in [CHANGELOG.md](CHANGELOG.md).

GitHub Actions checks every push on macOS, Windows and Linux; `scripts/test_all.sh` passing on the maintainer's Mac is
the bar for every piece.
