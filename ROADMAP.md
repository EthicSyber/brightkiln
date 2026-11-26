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
  fullscreen on the current desktop to keep clear of a winit 0.29 deadlock; moving to winit 0.30 is the complete fix,
  after which borderless can use the system's own fullscreen again.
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

## Next, in order

Each version is about five pieces, agreed at its start; the order can change as needs show up.

- **0.34.0, image editor**: an image editing app in its own window, built on the UI, over a library usable without
  a window from Rust, C and Python: 1 layered documents (layers, groups, masks, clipping, adjustment layers,
  drawing only what changed), their own file format, zip and OpenRaster, and PSD (layers in and out, its flattened
  image through `imaging::decode`); 2 the editing core: commands and history on copy-on-write tiles, scripted
  sessions, selections, brushes and shapes, geometry (crop, resize, transform) and text layers, 0.33's filters
  with previews, threads and cancel; 3 the canvas view (zoom, pan, high-DPI, big images) and the UI it needs
  (menus, shortcuts, dialogs, a colour picker, thumbnail grids); 4 colour management (ICC matrix/TRC profiles
  applied) and the image browser; 5 the app, its demo in the three languages, and the release.
- **0.35.0, Type I**: brightkiln's own text engine: an in-house TrueType/OpenType reader and rasterizer replacing the
  outside one, kerning, line breaking and wrapping, rich text (runs of fonts, sizes, colours and styles), and the same
  pixels on the software and GPU renderers; bk_sans gains accented Latin, Greek, Cyrillic and symbols.
- **0.36.0, consolidation**: a pass over the whole library after the editor and the text engine: every guide, the
  tutorial and the references brought up to date, and older APIs brought into line with the conventions set since
  (naming, options as text, controls, errors), with the demos refreshed.
- **0.37.0, curves, timelines and node graphs**: editable curves (keyframes, tangents), a multi-track timeline, and node
  graph editing, as widgets and as data, shared by animation, video, materials and effects.
- **0.38.0, Type II**: the bk_sans family grows (weights, italic) and gains a monospaced companion, bk_mono; fontgen
  learns kerning, ligatures and a variable weight axis; signed-distance-field text for sharp text at any scale and in
  3D scenes; WOFF and WOFF2 fonts, with Brotli in `compress`.
- **0.39.0, 3D core** (GPU only, tested on a software Vulkan): 3D math, cameras, meshes, the depth buffer, primitives,
  picking, `Transform3D` and 3D drawing in the ECS, 3D in a UI viewport.
- **0.40.0, 3D look**: materials and textures, lights and shadows, environment lighting, transparency, basic
  post-processing.
- **0.41.0, 3D assets**: glTF in and out (on 0.32's JSON), instancing, level of detail, an asset catalogue.
- **0.42.0, animation**: skeletons and skinning, keyframe clips on 0.37's curves, blending and layers, root motion,
  inverse kinematics (limbs, look-at, feet and hands on surfaces), animation state machines.
- **0.43.0 and 0.44.0, modeling**: an editable mesh structure; primitives; vertex, edge and face selection; edit tools
  (extrude, inset, bevel, loop cut, merge); then modifiers (mirror, array, subdivision, booleans), UV unwrapping and
  editing, weight painting for skeletons, and export.
- **0.45.0, 3D physics**: rigid bodies, shapes and joints, ray and shape casts, triggers, and a character controller
  (slopes, steps, ledges) with a collision-aware follow camera.
- **0.46.0, compression, encryption and signatures**: more compression methods (bzip2, LZMA/xz, Zstandard; Brotli
  comes with 0.38) as codecs of their own and as zip methods; in-house cryptographic building blocks (SHA-2, and
  SHA-1 only where old formats need it; AES-GCM and ChaCha20-Poly1305; PBKDF2 and Argon2; X25519 and Ed25519),
  written to run in constant time and checked against the standard test vectors (NIST, RFCs, Wycheproof); encrypted
  zip archives (WinZip AES, and reading the old ZipCrypto); and signatures in use: signed asset packs, save games and
  updates, refusing anything altered.
- **0.47.0 to 0.49.0, gameplay systems**: pathfinding (grids, navigation meshes, flow fields for crowds); AI (state
  machines, behaviour trees, utility scoring); line of sight and cover; terrain; world streaming and level of detail for
  large open worlds; 3D positional audio and an audio sync for the ECS; a save-game layer on 0.32's data formats
  (versioned saves with migration from older versions, save slots, autosave, and saving only what changed since the last
  save) and saves for very large worlds; dialogue, quests, inventory and stats as data-driven systems; fog of war and
  box selection for many units; networking (deterministic lockstep, which brightkiln's bit-identical rule already suits,
  and client-server replication of ECS state).
- **0.50.0 and 0.51.0, video**: in-house decoding and encoding of image sequences, GIF, APNG and an open video codec
  (patented formats only through an optional external encoder program at run time); clips, cutting, compositing,
  text, transitions, effects and audio on 0.37's timeline, as a scriptable pipeline; then a video editor in its own
  window.
- **0.52.0, data stores**: an embedded in-house SQL database (tables, indexes, transactions, a practical SQL subset)
  for saves, game data and asset catalogues, mapped to ECS components and Python objects.
- **0.53.0, Type III**: complex-script shaping, bidirectional text, colour emoji, and font fallback across several
  fonts.
- **0.54.0, font editor**: a font editing app reusing the image editor's canvas, editing fontgen's `.glyphs` sources
  live (outlines, metrics, kerning, the weight axis) with instant previews in real text.
- **0.55.0, Web Kiln**: web documents as another kind of media: parsing HTML and querying it with CSS selectors,
  building pages and whole sites from code objects instead of writing HTML by hand, CSS as objects, and assets made
  through imaging; later JavaScript, and perhaps rendering pages. Its placement is still open: HTML as a data format
  (behind a feature) with the rest in `brightkiln::web`, or all of it in `brightkiln::web` on data's `Document` and
  `Event`.

## Then

- **Editors**: a game editor (scenes, prefabs, an asset browser, play mode, the inspector and outliner of 0.30) and a
  modeling and animation app, both built from the layers above.
- Together these cover third-person action-adventure, turn-based tactics, open-world role-playing and real-time
  strategy games, as well as 2D games, tools and media work.

Done versions are in [CHANGELOG.md](CHANGELOG.md).

CI on GitHub Actions is off until next month (usage limit); until then, `scripts/test_all.sh` passing on the
maintainer's Mac is the bar for every piece.
