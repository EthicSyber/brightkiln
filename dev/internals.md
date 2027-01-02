# Internals worth reusing

Where things are, so a piece builds on what exists instead of writing it again. Update this when a piece adds a
module others will reuse.

## Shared pieces

- `compress`: inflate / deflate, zlib and gzip, zip archives (`compress::zip`, below), Huffman tables (`compress::huffman::canon` is the shared
  canonical-code count, used by `Table::build` and VP8L), `Limits`. `Inflater::decompress` never drops output:
  a call that wrote bytes and then hit an error returns them (`Status::OutputFull`) and keeps the error in
  `failed` for the next call and `finish` (4j1); `inflate_with` checks `failed` before growing its buffer. A
  streaming decoder built on it sees the same bytes before an error however its input is cut, but must report a
  held error (`Inflater::error`, crate-private) before it checks anything later in its own input: the PNG
  decoder's `Rows::feed` does so at the end of every call (else a bad chunk CRC after the data came first when
  fed whole).
- `png`: `ImageMeta`, `Decoded`, the decoder and encoder conventions, palette and grey handling.
- `jpeg`: EXIF orientation and density (`jpeg::meta` helpers), `soft` warnings.
- `bmp`, `qoi`, `tiff`: the encoder shape and options, `soft` warnings, partial decoding.
- `imaging::file`: `Format` (`detect`, `can_decode`, `can_encode`), `decode` / `encode` dispatch, `OpenOptions`.
- `imaging::meta`, `orient`.
- `Raster`: `shell`, `with_tiles`, `put_row`, `from_bytes`, `set_palette`, `convert`, `read_rect`, `write_rect`;
  `raster::alloc_zeroed` for fallible buffers.
- `Runner`: `bands`, crate-private `items`.
- LZW (`imaging/lzw.rs`): one string table for TIFF and GIF; `Decoder::new(Variant)`, `Encoder::new()` (TIFF) and
  `Encoder::gif(min_code_size)` (LSB first, no early change, a clear code when the table reaches 4096).
- `quantize::quantize_with(count, pixels, opts)`: one palette over several images (frames), given one at a time as
  8-bit RGBA; `quantize` is the one-image case (results unchanged).

## Layered documents (`imaging/doc/`, 0.34 1a)

- `Document` (mod.rs): the layer tree, ids (`next_id`, never reused; `normalize` gives new ids to every layer
  added, and in `edit` keeps those of the layer's own subtree, each once), format conversion on the way in, and the
  change records: one stamp per change from a process-wide counter (`STAMPS`), written into `tile_rev` for every
  canvas tile (`TILE` square) the change touches. Because stamps are unique across documents, a clone and its
  original never give one tile the same stamp for different pixels, which is what lets one `Renderer` serve every
  state of a history. What a change touches is `affected`: the layer's extent (a pixel layer's rectangle, a group's
  bounding box of its layers, an adjustment the whole canvas) plus the clipped run above it, before and after.
- render.rs: `Ctx` draws one region (a canvas tile, or its part inside the rectangle asked for): every layer is cut
  to the region (`crop` copies, `mask` builds the region's coverage with the outside value), composited at region
  coordinates with one thread and no dither, so a region's bytes are that region of the whole. `Document::render`
  runs one region per canvas tile on a `Runner`; `assemble` takes the regions' tiles as they are when they are the
  result's own tiles (a rectangle starting on tile boundaries), else copies. `Renderer` keeps whole canvas tiles
  with their stamps.
- Opacity times mask (pass-through mixes, adjustments) is a float grey coverage raster (`coverage`), linear-tagged
  so composite reads it as stored.
- Tests: `tests/imaging_doc.rs` holds a whole-canvas reference of the rules (`Ref`) checked against `flatten` on
  random documents of every kind of layer, and region renders against the whole.
- C (`src/ffi_imaging_doc.rs`): documents in a handle table, drawn on a copy (cheap) so the handle is locked only
  to copy it; adding a layer takes a `BkImgNewLayer` (place and name) to stay under clippy's seven arguments.
  Python (`python/brightkiln/_imaging_doc.py`): imported at the end of `imaging.py` (it needs `imaging`'s names).

## Render caches and the tile pyramid (`imaging/doc/cache.rs`, `render.rs`, 0.34 3a1)

- `RenderCache` (`Arc<Mutex<Inner>>`: a `HashMap<Key, Entry>` and a `BTreeMap` by last use, bytes counted as
  `w · h · bpp`; the lock held only to look up and insert). `Key::Tile` is (canvas size, depth, level, column, row,
  newest stamp under it): stamps come from one counter and every pixel change takes a new one, so any document whose
  covered tiles have that newest stamp descends from the state right after that change with no later change there:
  the key names the pixels exactly, across clones, undo and preview copies, and nothing needs invalidating.
  `Key::Group` is (size, depth, group id, canvas tile, hash of the fingerprint); the entry keeps the whole `Fp` list
  and is used only when it compares equal.
- `Fp`: per layer of the subtree its settings and place (`LayerFp`), then for visible ones the raster, mask and
  drawn-text tiles meeting the region as `Weak` (compared by `Weak::ptr_eq`; a held weak makes `Arc::make_mut` move
  the data, so a changed tile always has a new address), `Up` after a group's children. Hidden layers name no tiles.
- `render.rs`: `Ctx::groups` is set only by `Document::draw_tile` (a whole canvas tile for a cached renderer);
  `Ctx::composed` is the isolated branch of `draw_one` (also the group a clipping base becomes in `clip_result`).
  `Document::merged` is what the tools read the merged image with (`select.rs` wand and colour range, `paint.rs`
  clone source and picking): through `Document::cache` (set by `History::new`, kept by `adopt`, dropped by
  `into_document`) or `render`.
- `Pyramid` (`cache.rs`): `tiles(list)` of one level gives the cached ones, draws the rest on the options' threads;
  with fewer missing than threads it first makes the level below (the children of the missing ones, together),
  recursively, so a coarse level of a huge canvas still uses every thread; `one` draws a tile on this thread
  (children recursively), so memory is a few tiles per thread whatever the budget. `halve` is box_mean's rule
  (alpha `(2a + n) / 2n`, colour `(2s + a) / 2a`, 0 where `a` is 0) with `n` the pixels present.
- Tests: `tests/imaging_doc_cache.rs` (`stamp_under` finds each tile's stamp through `changed_since` alone), the
  halving reference `tests/support/pyramid_ref.rs` (also the fuzz target's), fuzz `render_cache`.

## The canvas view (`imaging/doc/view.rs`, 0.34 3a2)

- `View` holds no document: `update(&doc)` clones it into a job (`Job`: cancel flag, `Shared` with the `Made` chunks
  under a mutex, an end slot and a condvar; dropping or stopping joins), the tasks being every chunk of `visible(1)`
  whose `BaseKey` (a `Look`: zoom, scale and the settings that are part of a chunk; size, depth, newest stamp of
  `canvas_under`) or `OutKey` (zoom, scale, size, selection stamp or 0) differs from the one kept. `install` puts
  finished chunks in whole; `complete` compares every wanted key.
- `Geo` is the geometry of a job (`zs`, zoom, scale, canvas size): `extent` (plane pixels showing the canvas),
  `pixel` (nearest), `plane` (first plane pixel at or past a canvas coordinate), `line` (one logical pixel), `level`
  (the pyramid level below 100%: integer doubling, no logs, so the Mac and x86 agree). `taps` gives each plane
  pixel's level pixels and 4096ths; `canvas_under` must name every canvas tile a chunk reads (the stamp key), so it
  uses the same taps.
- `base` draws a chunk: background and edge, then the canvas from `Renderer::render` (nearest) or
  `render_level` (box) through the view's cache with one thread (the job's `Runner` spreads chunks), then `grids`;
  `outline` gives a chunk's outline mask from the selection with a margin of the line width. `compose` copies
  chunks, fills missing ones from `old_pixel` (the zoom before) or the background, then the outline colours and the
  `rects` (bounds, guides). `draw_gpu` keeps a `GpuChunk` per shown chunk (keyed by the chunk buffer's `Arc`
  address, the outline's with the phase).
- Tests: `tests/imaging_doc_view.rs` (`Ref`: the rule pixel by pixel from the flattened document and
  `pyramid_ref::levels`), fuzz `canvas_view` (a fuzzed view against a fresh one at the same zoom and origin).

## Canvas views and render caches in C and Python (`src/ffi_imaging_doc_view.rs`, 0.34 3a3a)

- `VIEWS` holds `View`s, `CACHES` `RenderCache`s (an `Arc` inside, so a handle is a clone: freeing one never ends
  the cache). Calls taking a document copy it with `ffi_imaging_doc::doc` before they lock the view.
- Waiting without holding the view: `View::waiter` (crate-private) clones the job's `Shared` into a `ViewWaiter`;
  `wait_then` takes it under the view's lock, lets go of the handle (the table's `Arc` too, so a free drops the view
  and its job's `stop` wakes the wait), waits, then finds the handle again (a freed one is a handle error).
  `bk_img_view_render` is update, `wait_then`, then `state`: anything but `Current` after the wait is a cut-off
  render (`ImagingError::cancelled`). `view::live_threads` counts running drawing threads (incremented before the
  spawn, decremented as the thread ends).
- Settings text: `imaging/batch/text/view.rs` (`ViewText`: settings and guides; `Maybe<T>` reads `null` as `None`
  for fields whose default is `Some`; `Outline` and `Guide` through `variant`). `view_to_text` leaves defaults out.
- `bk_img_view_show` draws into a `Surface` under the view's lock, then calls `ffi_ui::with` (never both locks at
  once); `bk_img_view_draw_gpu` maps errors with `ffi_gpu::failed` (crate-private now).
- Python: the "canvas views and render caches (3a3)" part of `_imaging_doc.py` (`View`, `RenderCache`,
  `VIEW_DEFAULTS`, which `View.settings` fills in: keep it equal to `ViewSettings::default()`; `Renderer.__init__` and
  `render_level` and `Document.render_cache` / `level_count` / `level_size` are patched onto the classes there).
  `_HAS_VIEW_GPU` says whether the library has `bk_img_view_draw_gpu`.
- Docs and demo (3a3b): `docs/editor.md` "The canvas view", `docs/tutorial.md` "A document in a viewport", and
  editor_lab's `canvas_view` in each language writing `view/`.
- Tests: `tests/ffi_imaging_doc_view.rs` (C against Rust views, `case` gives settings as text and as structs),
  `python/tests/test_imaging_doc_view.py`, `examples/imaging_ffi_reference.rs` `views` (documents as `.bkimage`,
  expected renders) for `test_imaging_rust.py`; fuzz `view_ffi_calls`.

## Menus, commands and shortcuts (`ui/menus.rs`, `ui/shortcuts.rs`, 0.34 3b1)

- Menus, items and separators are `Content::Menu` / `MenuItem` / `MenuSeparator` nodes, children of their bar,
  menu or container (so `remove`, `set_text`, `set_enabled`, styles work), but `layout::kids` leaves `Menu` children
  out everywhere and gives bars and menus no laid-out children: they are never in `order`, never hit by `hit`.
  `is_container` is false for all four, so `add_*` refuses them as parents.
- `MenuSys` (`Ui::menus`) holds the commands (index = id - 1; each with its `binds`), the popup stack (`Popup`: the
  menu, its `Place` (`Point`, `Below` a bar title, `Side(row)` of the popup below it), the highlighted row, scroll,
  rows with logical tops, column positions, `rect` and `view`), the bar reached from keys (`bar_kb`), context menus
  by widget, scope names, the platform, and the Alt-tap and press bookkeeping. `layout::run` ends with
  `layout_popups` (which also drops popups whose menu went away or hid); `draw::build` ends with `draw_popups`.
- Input order: `pointer_moved` / `pointer_button` ask `menu_pointer_*` first unless a capture or drag is on (a press
  on a bar title opens, a right press opens a context menu, and while popups are open everything is theirs);
  `pointer_wheel` asks `menu_wheel`; `key` asks `menu_key_down` (open popups, the bar reached from keys, F10,
  Shift+F10, the Menu key, Ctrl+F2 on a Mac), then `shortcut_key`, then `menu_mnemonic` (Alt+letter), then the
  focus keys; a key's release goes through `menu_key_up` (the Alt tap). `type_text` goes nowhere while menus are
  active. `remove_raw` calls `menus_forget` for each removed widget (context menus, scope names and the shortcuts in
  that scope, popups, targets, saved focus).
- `modal_top` (none until 3b2's dialogs) limits the active scopes to the top dialog.
- The labels: `Chord::label` builds on `actions::label::key_label` (now `pub(crate)`); chord text on
  `actions::text::key_of`, `key_name` and `MOD_NAMES`.
- Tests: `tests/ui_menus.rs` (goldens `tests/golden/ui_menus*_*.png`, scene in `tests/support/ui_menu_scene.rs`),
  `tests/ui_shortcuts.rs`, `tests/ffi_ui_menus.rs` (the scene built through C against Rust, events and pixels),
  `tests/c/ui_menus_smoke.c`, `python/tests/test_ui_menus.py`; fuzz `shortcut_text`, `ui_events`.

## Modal dialogs (`ui/dialogs.rs`, 0.34 3b2a)

- `Content::Dialog(Box<DialogState>)`: title, `body` (a `Scroll`), `buttons` (a `Row`), `results` (button, result),
  `default`, `cancel`, `hold`, `built_in`. The node's parent is `ROOT` but it is not in the root's `children`; its
  `children` are `[body, buttons]`. `WidgetKind::Dialog` is not `is_container` (so `add` refuses it); layout and
  drawing treat it as one by kind (`layout::arrange` and `draw::build` check `Content::Dialog`).
- `DialogSys` (`Ui::dialogs`): `stack` of (dialog, saved focus), bottom first; `restore` carries the focus to give
  back across a `remove_raw`. `modal_top` is the stack's last. `layout::preorder` lays out the tree, then each open
  shown dialog's subtree; `run` sets a dialog's `lrect` from `dialog_place` (fit size capped to the viewport less
  `DIALOG_MARGIN`, centred, floored to whole logical pixels) before arranging it, and `dialog_arrange` puts the
  buttons bottom right and gives the body the rest. `draw::build` walks the root, then each dialog, pushing the dim
  rectangle before the top one; popups are drawn last.
- Input: `live_order` is `order` from the top dialog on (empty when it is hidden), used by `hit`, `focus_order`,
  `deepest_at` and `first_bar`; `consumes` is true while a dialog is open; `pointer_button` returns early for a press
  outside (`over_modal`); `pointer_wheel` takes a wheel that hits nothing. `key` runs `dialog_key` (Escape, Enter)
  after `shortcut_key`; `back` (the actions' back) answers the cancel result; `activate` of a dialog button calls
  `dialog_button_pressed` after queuing `Clicked`. `close_dialog` pops (a lower dialog's saved focus passes to the
  one above), queues the event and removes a built-in dialog with `remove_raw`.
- Theme: `dialog`, `dialog_title` styles and `dim` (theme text writes `dim` after `selection`; the C `BkUiTheme`
  has the two styles after `menu_item` and `dim` last).
- Tests: `tests/ui_dialogs.rs` (goldens `tests/golden/ui_dialogs*_*.png`, scene in `tests/support/ui_dialog_scene.rs`),
  `tests/ffi_ui_dialogs.rs` (the scene built through C against Rust, random ops including dialogs opened, stacked and
  closed), `tests/c/ui_dialogs_smoke.c`, `python/tests/test_ui_dialogs.py`; fuzz `ui_events`.

## Colour pickers and the UI's own images (`ui/picker.rs`, `ui/owned.rs`, 0.34 3b2b)

- `OwnedImage` slots in `Ui::owned` (index = id - `OWNED_BASE`, `0x8000_0000`) with `owned_free` (a `BTreeSet`, the
  lowest first); `image()` (crate-private) and `owned::image_in` look either kind up, and the software and GPU
  renderers take both tables (an owned slot keeps its own `GpuSlot`, dropped when its pixels change).
  `free_owned_images` runs at the end of each `remove_raw` (owners that are gone); the table shrinks from its end.
- `Content::ColorPicker(Box<PickerState>)`: laid out as a column (`layout::measure` and `arrange` treat it as one;
  `is_container` is false so `add` refuses it, and `in_picker` refuses adding to or removing its parts). `Ui::pickers`
  lists them; `pickers_sync` (before a layout) rebuilds recent rows whose `recent_gen` is old, `pickers_paint` (in
  `prepare`) redraws images whose key (physical size, hue bits, colour, checker cell) changed, and `picker_overlay`
  (a `Visit::Over`) draws the frames and markers.
- Input: picker images are `interactive` and hit (`picker_hit_part`); the square and strips focus
  (`picker_focus_part`), capture a press and follow the pointer (`picker_pointer`), take arrows (`picker_key`); a
  swatch's release activates it (`picker_click`). Its widgets' events are swallowed in `push_event` (`picker_event`):
  a field's `Submitted` commits it (`picker_commit`), as does the focus leaving it (`picker_focus_check`, from
  `focus_changing`). The picker queues `Changed` itself.
- The model: codes (`rgba`, at `bits`) and `hsv` (f64). `codes_to_hsv` keeps the old hue for greys and the old
  saturation for black; `hsv_to_codes` rounds; field commits compare the text with what the field shows and do
  nothing when equal. `convert` between depths (×257, or `(v * 255 + 32767) / 65535`).
- Tests: `tests/ui_picker.rs` (goldens `tests/golden/ui_picker*_*.png`, scene in `tests/support/ui_picker_scene.rs`),
  `tests/ffi_ui_picker.rs`, `tests/c/ui_picker_smoke.c`, `python/tests/test_ui_picker.py`, the lib tests in
  `ui/picker.rs` (every 8-bit colour through the model, hex and the HSV fields in release builds; 16-bit per channel
  and a seeded million); fuzz `color_text`, `ui_events`.

## Thumbnail grids (`ui/views/thumbs.rs`, 0.34 3b3)

- A child module of `views` (so it reads `ViewState`'s private fields and calls `fill`, `move_to`, `Pick`):
  `Content::View` with kind `Thumbnails` and `ViewState::grid: Option<Box<Grid>>`. `ViewState::cols` / `pitch` let
  `move_to` scroll by row; `view_measure`, `view_arrange`, `view_key` (arrows and pages; Home, End, Space, Enter,
  Ctrl+A shared), `view_nav` and `views::draw` hand grids to `grid_measure`, `grid_arrange`, `grid_key`, `grid_nav`
  and `thumbs::draw`. `WidgetKind::is_view` (crate-private) names the four view kinds for focus, keys, dialogs'
  Enter and presses.
- `Grid`: box `size` (logical), `budget`, `copies` (key -> owned image, bytes, when last shown) with `lru`
  ((used, key)), `bytes`, a `tick` per layout or set, `shown` and `asked` (keys), `side` (the physical side the copies
  were made for: `grid_restale` drops all when it differs, from `set_thumbnail` and each arrange), and the item
  metrics of the last layout (`cell`, `gap`, `text_h`, `pad`). `grid_arrange` ends with `grid_shown`, which marks
  shown copies used, pushes missing keys to `Ui::grid_wants` (queued by `Ui::layout` after the layout, as
  `ThumbnailWanted`) and evicts; `grid_evict` drops the oldest copies not shown (all of them when the grid is hidden)
  until under the budget.
- `shrink`: the box fits as is, else `(w * side + m / 2) / m` per axis; each output pixel sums its source overlaps
  (per-axis integer weights in units of 1/out of a source pixel) premultiplied in `u64` and rounds once; checked
  against a floating-point area average in the lib tests.
- Context menus: `menu_pointer_button` calls `view_context_press` on the deepest widget before `open_context`;
  the Menu key and Shift+F10 place the menu by `view_cursor_rect` (the cursor row's part) before `focus_rect`.
- Tests: `tests/ui_thumbs.rs` (goldens `tests/golden/ui_thumbs*_*.png`, scene in `tests/support/ui_thumb_scene.rs`),
  `tests/ffi_ui_thumbs.rs` (the scene through C: random ops against Rust, events, usage and pixels; every call),
  `tests/c/ui_thumbs_smoke.c`, `python/tests/test_ui_thumbs.py`, the `shrink` lib test; fuzz `ui_events`.

## Type-ahead, rubber bands and moved rows (`ui/views/gesture.rs`, 0.34 4b2a)

- A child module of `views` beside `thumbs`, reading `ViewState`'s private fields and `Grid::metrics`. A press on a
  view (`view_press`, which now takes `ly` too) returns `Drag::View { view }` when it may become a drag: empty space
  (no part) in `Multi` mode (`begin_band`, `clear` for a plain press), a movable row (`begin_move`), or a row past
  its first cell's text (`row_text_end` rebuilds the arrange's x: indent, expander slot, check, icon) in lists,
  trees and tables in `Multi` mode. The state is `ViewState::gesture` (`Gesture`: kind, the press on the screen and
  in content coordinates, where it is now, `started` once 3 logical pixels away, the selection before the press).
- `view_drag_to` (from `drag_to`) recomputes a band's selection from scratch (`band_flats`: rows by y in lists,
  rows by columns in grids, from the item spans) or a move's gap (`gap_at`); `view_drag_end` (from the drag's
  release in `pointer_button`) moves the cursor (`Pick::Only`), clears after a plain click or queues `RowMoved`;
  `cancel_view_drag` (Escape in `key`, after `cancel_dock_drag`) restores `before`; `view_autoscroll` runs in
  `Ui::step`. `overlay` draws inside the view's clip, from `views::draw` and `thumbs::draw`, only while `ui.drag`
  is this view's.
- Type-ahead: `type_text` sends text to `view_type` when no editor has focus and a view does; `shortcut_key`
  skips plain codes 32 to 126 while a view has focus; `view_key` returns used for Space inside a search and clears
  `typed` after any key it uses (split into `view_key_used`).
- Tests: `tests/ui_view_gestures.rs`, `tests/ffi_ui_gestures.rs`, `python/tests/test_ui_gestures.py`; fuzz
  `ui_events`.

## Turned views and overlays (`imaging/doc/view.rs`, `overlay.rs`, 0.34 3c1)

- `View` keeps `turn` (degrees in [0, 360)) and `flip`; `to_plane` / `onto_view` map between view and plane pixels
  (physical) about `centre()` (`(w / 2, h / 2)` rounded down) with `Affine::rotate` (exact at quarter turns), and
  return their input untouched when not turned, so every unturned path is bit for bit what it was. `plane_box`
  gives the plane box a view box shows (grown by a pixel when turned); `visible` uses it.
- `compose_box(a)` puts together any view box: unturned, `plane_pixels` (the old compose cut to the box) and the
  bounds and guides as rectangles; turned, `plane_pixels` of the plane box sampled at each pixel's turned-back centre
  (weights in 1/256, so a whole-pixel centre copies), then the bounds and guides as overlay lines (`turned_rects`).
  The overlay goes on last. `draw_gpu` shows a turned view as one uploaded picture and, unturned, uploads the
  overlay's box (`Draw::bounds`) composed the same way over the chunks.
- `overlay.rs`: `Overlay` and `Draw` (the canvas-to-screen map, the line width `e`, the scale and phase). Points go on
  pixel centres (odd `e`) or corners; lines are cut to the area grown by 4096 pixels (Liang-Barsky per segment,
  Sutherland-Hodgman for shading), stroked with `Path::stroked` (square ends; ants in butt-ended dashes split by
  distance, an open line's ends pushed out half a width first) and filled with `path::rows`; colours mixed with
  weights in 1/256. Handles are filled rectangles (squares) or two discs (round), `round(7 · scale)` made odd.

## The tool controller (`imaging/doc/tools/`, 0.34 3c1)

- `mod.rs`: the public types, `Tools` (the chosen tool, a temporary one with what holds it and whether its key was
  released mid-gesture, settings, platform, current layer, modifiers, Space, the `Gesture` under way, the hover
  point, the last press for double clicks, the event queue, cursor, last status, the selection's bounds cached by
  stamp, the overlay last set), `event` (check, follow the modifiers, dispatch, then `refresh`: overlay, cursor and
  status, each queued only when it changed), `down` / `moved` / `drag_to` / `release` dispatching on `Gesture`,
  `cancel` / `finish`, keys (Space, Escape, Enter, Backspace, arrows), commands (`COMMANDS`, `install`,
  `run_command`), `change` (a named step around one call: `StepMade` when `state_of` changed, `Refused` and a
  cancelled step on an error).
- `nav.rs` (pan, zoom, rotate, wheel), `select.rs` (marquee, lassos, wand, the overlay each gesture shows),
  `moving.rs` (move: `what_moves`, `apply` in a step held open, cancelled and done again whenever the whole-pixel
  delta changes; guides; nudges; `pick_layer` walking visible layers top down by alpha and mask).
- `xform.rs` (3c2): free transform (`Xf`: target, the box, the quad, pivot, angle, the drag with what it started
  from, the preview) and crop (`Cropping`: centre, size, turn, the drag) as sessions; `hit_box` tests handles in
  screen distance then the quad (convex) in canvas coordinates; corner drags solve the pointer in the box's axes
  (`solve`) and rebuild every corner from its coefficients; `carry` moves the pivot with the box; `crop_commit` maps
  the box's centre through the turn `rotate` makes (`Affine::rotate_about` then the bounds' shift) before cropping.
  `drag_end` ends a session's drag only; `interrupt` puts it back (`session_undrag`).
- `options.rs`: the option structs, `ToolSettings` and its text (`keys` writes a group, `set` reads one key with its
  limits; `ToolOptions::check` runs every value through `set`).
- 3c3: `brush.rs` (`Live` in `Gesture::Stroke`: `stroke_down` begins the history's live stroke, `stroke_to` runs
  every sample of an event through the `Smoother` and gives the points in one `stroke_add`, `stroke_up` adds the
  tail and ends it; `paint` ends the stroke when the history refuses points; `brush_overlay`; `size_step`),
  `smooth.rs` (`Smoother`: the string's end, the control points and the segments drawn; `catmull` by the
  Barry-Goldman pyramid; `monotone` for `PressureCurve::apply`), `fills.rs` (`Gesture::Pick` and `pick_at`;
  `fill_click`; `Grad` in `Gesture::Gradient`, its `redraw` cancelling the open step and drawing again, `regrad`
  after colour and opacity changes, `grad_undrag` for interruptions, `grad_commit` ending the step; `text_down`
  reusing `Gesture::Moving` with `text: true`, `text_wanted`, `set_text` / `put_text` against `TextFor`).
  `mod.rs` keeps the colours, the mask flag, the last stroke's end and points, the pending digit, the fill group's
  last tool, the text target and the last sample's pressure (after the curve; `pressure_of`, `device` for the pen's
  eraser end, `Hold::Alt` / `Hold::PenEraser`, `digit_key`, `paint_target`). Moves with a stroke under way go to
  `stroke_to` with all their samples at once (one `stroke_add` per event); other gestures take them one by one.
- Tests: `tests/imaging_doc_tools.rs` (a `Rig` holds the controller, the history, a second history the expected
  commands go to, and the view; `check` compares the documents and undoes and redoes; the turned-view reference
  renders an unturned view of the plane with a margin and samples it by the rule); `tests/imaging_doc_tools_paint.rs`
  (3c3: its own `Rig` noting the canvas points sent; strokes compared through `Tools::last_stroke` and given to the
  second history; `reference` writes the stabiliser and curves again with Neville's form of the curve, `fc` the
  monotone cubic); `tests/imaging_doc_tools_bench.rs` (`stroke_latency`, ignored); fuzz `tool_events`.

## The tool controller in C and Python (`src/ffi_imaging_doc_tools.rs`, 0.34 3c4)

- `TOOLS` holds `Held` (the `Tools` and the text of the event last polled, NUL-ended, which `BkImgToolEvent::text`
  points at). `with_all` finds the three handles, then locks the controller, the document (refusing an untracked
  history) and the view, in that order (`ffi_imaging_doc_view::VIEWS` is crate-wide now); no other call locks two of
  them. `input_of` turns a `BkImgToolInput` into an `Input`, checking only the fields its kind reads; `event_of`
  writes an event (`status_into` for the status's optional fields).
- The view's new calls are in `ffi_imaging_doc_view.rs`; the overlay text (`overlay_from_text`,
  `overlay_to_text`) is in `imaging/batch/text/view.rs` (`ShapeT` holds every kind's fields; `read_root` /
  `write_root` in `batch/text/doc.rs` are `pub(super)` now).
- Python: the end of `_imaging_doc.py` (`View.rotation`, `flipped`, `overlay` appended to `View`; `Tools`,
  `ToolEvent`, `_ToolInput`, `_ToolEvent`, `_ToolSample`); exported from `imaging.py`.
- Tests: `tests/ffi_imaging_doc_tools.rs` (a scripted `session` of `Act`s given to both sides, events compared as
  text, overlays through the C text, the documents through `.bkimage`), `python/tests/test_imaging_doc_tools.py`,
  editor_lab's `tools` section in three languages (`ToolRun` in Rust and Python, the `t*` helpers in C); fuzz
  `tools_ffi_calls`.

## Guides, rulers and snapping (`imaging/doc/guides.rs`, `ruler.rs`, `tools/snap.rs`, 0.34 5a1)

- `guides.rs`: `Guide` (moved from `view.rs`), `Document::guides` / `set_guides` (`check_guides`: `MAX_GUIDES`,
  `GUIDE_REACH`), and the maps the geometry calls (`guides_shifted` in `reframe`, `guides_oriented` in `orient`,
  `guides_scaled` in `image_size_with`; a map taking a guide past the reach drops it). History: `exec` wraps
  `exec_cmd`, comparing the guides before and after any command and putting a `Rec::Guides` of the old ones first
  in the step's records, so undo puts them back after the canvas (the undo paths `shift_to`, `swap_all` and the
  orientation's inverse do not need to know); `Command::SetGuides` sets them and lets the wrapper record.
  `.bkimage`: `GUID` chunk (`REQUIRED`), version 4 only with guides; `guides_of` reads it. PSD: resource 1032
  (`RES_GRID_GUIDES`) in `doc/psd/read.rs` (`put_guides`) and `write.rs`. Text: `batch/text/view.rs`'s
  `guides_from_text` / `guides_to_text` (C and Python), the session's `"guides"` command.
- `ruler.rs`: `View::ruler_marks`; the step is `m · 10^k` made by `step_of` (a product, or one division by an
  exact power of ten), majors counted as whole multiples of it, minors as `i · m · 10^k / n`, so labels print
  exactly and every machine agrees; `at` is `to_screen` of the value, so flips come out right without a case.
- `tools/snap.rs`: `snap_value` (one coordinate to the nearest line in reach), `snap_point`, `snap_span` (a move of
  a span: the nearest of its ends and middle), lines from `snap_lines` (guides, canvas edges and centre, as the
  options allow); reach is `snap_distance / zoom` canvas pixels. Gestures call them where they take the pointer:
  `select.rs` (marquee corners), `moving.rs` (`span` of what moves, found on the first drag before the step opens;
  guides), `xform.rs` (crop and free transform). `Gesture::Guide` holds `before` and its step open; `guide_put`
  cancels and applies again, as moves do.
- Tests: `tests/imaging_doc_guides.rs` (geometry each undone and redone, files, scripts, rulers, the controller's
  snapping, numbers, ratio and sampling), `tests/ffi_imaging_doc_guides.rs` (C against Rust),
  `python/tests/test_imaging_doc_guides.py` (psd-tools reads resource 1032); `doc_fix::command` makes `SetGuides`.

## The editor app (`editor/`, 0.34 5a2, 5a3)

- `App` (`editor/mod.rs`) owns the `Ui`, the documents (`Doc`: dock panel, viewport and its registered image, `History`,
  `View`, `Tools`, path and save format, the export path and format index, the saved `History::state`, flags
  `dirty` (update the view), `show` (copy its pixels into the image), `fit`), the three `FileDialog`s, the shared
  `Thumbnailer` and the settings. Viewport images of closed documents are reused (`free_images`: a `Ui` cannot
  drop an image).
- Input: the app's calls mirror the `Ui`'s and give what the `Ui` did not take to the tools: a press on a canvas
  (`Ui::viewport_point`) starts `held` (document, buttons), whose moves and releases go to that document wherever the
  pointer is; positions are the viewport rectangle's offset divided by the scale (the view's logical pixels). Keys go
  to the tools when the `Ui` did not take them and the canvas has the focus; releases always (a held Space ends).
  Nothing reaches a canvas while `Ui::dialogs` is not empty; opening a dialog sends `ModalOpened` first.
- `frame`: the file dialogs' `update`, every `Ui` event (the open file dialog sees each first; its result ends it),
  the tools' events, `layout`, then `update_views` (size each shown view to its viewport, fit once, `View::update`
  when dirty, show while drawing or once current); `draw` does the same waiting for each view.
- Commands: `menus.rs` makes the app's (bound globally) beside `Tools::install`'s (bound in the `documents`
  panel's scope) and the menus; Open Recent is ten hidden items with unnamed commands (`recent_index`). Enabling is
  done only when what it depends on changed (`Menus::last`).
- Closing (`files.rs`): `Closing { queue, quit }`, `advance` closes clean documents (quitting: closes nothing until
  the end), asks about the first unsaved one (its own dialog: Save 1, Don't Save 2, Cancel 3), `answered` moves on;
  Save on a document without a file opens Save As with `save_then_close`, whose cancel or failure ends the closing.
- Settings (`settings.rs`): `AppSettings` through the batch text's `Obj` (`text_names!` for `NewBackground` and
  `RulerUnits`); files written beside their names and renamed.
- `History::state` (`history.rs`): `STATES`, one atomic counter for every history; `Entry` keeps `before` and
  `after`; `keep` gives each change a new number (untracked histories too), `open_step` remembers `open_state` for
  `cancel`; `adopt` maps the played history's first state (`start`) to the target's.
- Closable tabs (`ui/panels.rs`, `layout.rs`, `draw.rs`): `Node::closable`; a closable header is wider by the mark
  (`close_mark`: the tab's text size, inside its right padding, after `CLOSE_GAP`), whose part `TabClose(page)` comes
  after `Tab(page)` so `part_at` finds it first; `press_panel` queues `CloseRequested` for it (left) or for a
  closable header (middle); the mark is drawn as two diagonals of small squares, filled on hover.
- Around the canvas (`canvas.rs`, 5a2b): a document's panel is a row (the units button, the top ruler image) over
  a row (the left ruler image, the viewport); the three images come from `free_images` first. Rulers redraw only
  when a key of what they show changes (`Rulers::drawn`). A left press on a shown ruler is taken before the `Ui`
  (image widgets consume presses): `guide_from_ruler` with the point in the view's logical pixels (outside the
  view), then `held` as for a canvas press. The toolbox marks the current tool with a style whose normal and hovered
  colours are the pressed ones, and the tool commands are radios (group 1; units group 2). The options bar is rebuilt
  when what it shows changes (`BarKind`: none, a tool, a free transform, a crop box) and filled every frame except
  the focused field; tool options go through `ToolSettings` text (the line replaced, read back whole).
- Tests: `tests/editor_app.rs`, `tests/ui_dock.rs` `closable_panels_ask_to_close`, `tests/imaging_doc_history.rs`
  `state_*`.
- Panels (`panels.rs`, `layers.rs`, 5a3): `Panels` holds every panel's widgets, what each last showed (a key per
  panel: the history's state, the document's stamp, the colours, the navigator's box and zoom) and `names` for
  `App::widget_named`. `refresh_panels` runs each frame after `update_views`; each panel rebuilds only when its key
  changed. The layers tree's source (`LayerRows`) is a snapshot of the document set again (`set_view_source`, which
  keeps the selection, cursor and expanded rows by key) when `(DocId, History::state, Document::stamp)` changes (an
  empty group draws nothing, so the stamp alone misses it); keys are layer ids; display index `d` among `n`
  siblings is the document's `n - 1 - d` (`n - d` for a `RowMovedTo`, the row not counted). Thumbnails are
  redrawn at most every 0.3 s while the document keeps changing (images kept per layer, spares reused). Layer
  settings change through `Command::SetSettings` in `apply_all` with a name of their own ("layer visibility",
  "blend mode", ...; `History::edit` would name them "edit layer"); opacity drags use `begin_merging` keyed by the
  layer. The navigator renders the smallest pyramid level still as large as its box through a `Renderer` on the
  history's render cache (cheap once the view has drawn), composites over a checkerboard and draws the view's four
  corners (`View::to_canvas`) as lines; a press on it is taken before the `Ui` (image widgets take presses), as the
  rulers' are.
- Dialogs (`adjust.rs`, `image.rs`, 5a3b): `adjust::Spec` tables (`ADJUST_SPECS`, `FILTER_SPECS`) give each step's
  fields as paths in its text (`master.gamma`, `shadows.0`, `kind.gaussian.sigma`); `StepDialog::text` builds the
  JSON from the values (`Tree`: names make objects, numbers arrays) and `Step::from_text` checks it, so the
  library's own rules refuse values (shown in the status line). Values of an existing step come from its
  `to_text` read back with `data` (`lookup`). A filter dialog (`Target::Filter`) restarts `History::preview` for
  the view's canvas rectangle on each change; `Doc::preview` holds the preview's document, shown by `update_views`
  instead of the tools' while set; OK uses `apply_preview` when the preview is of the same filter and current,
  else `History::filter`. An adjustment layer's dialog (`Target::Layer`) runs inside an open step (`begin` when it
  opens, `SetStep` on each change, `end` or `cancel` when it closes); a new adjustment layer's step opens before
  the layer is inserted, so Cancel removes it. Curves' graph is an image widget whose presses are taken before the
  `Ui` while the dialog is the top one (`step_graph_pointer`: 0 press, 1 move, 2 release). The geometry dialogs
  (`GeomDialog`) read their fields when closed. `App::dialog_widget` names the open dialog's parts.
- Merging (`imaging/doc/merge.rs`): `Document::roots` gives the layers given in drawing order without those inside
  a group given; `merged_pixels` draws them into a fresh document of the same size, depth, metadata and linear
  light (a clipped layer whose base is not given unclipped), over the union of their extents, then
  `ora::bake::trim` (now `pub(crate)`); `merge_with`, `group_with` and `ungroup_with` give what they took out and
  moved, so `History::exec_cmd` makes the records (`Take` of the new layer, `Put` of each removed one; `Move`s);
  undo plays them backwards. `script.rs` maps the ids of `Merge`'s and `Group`'s new layer like `Duplicate`'s.
- Rows moved anywhere (`ui/views/gesture.rs`, 5a3): `Kind::MoveTo` with a `Target` (parent, index, the line's y or
  the row it goes into); `target_at` takes the row under the pointer: the middle third of a row that holds rows is
  "into" (index 0), the upper half above it, the lower half below it (below an expanded row: its first child); a
  target under the dragged row (by `RowSource::parent`) is none. The same parent ends as `RowMoved`.
- Tests: `tests/editor_panels.rs`, `tests/editor_dialogs.rs` (rows found by `view_row_at_point`, which needs the
  rows cached by a layout: frame first), `tests/imaging_doc_merge.rs`.
- Scripts (`script.rs`, 5b1): `words` splits a line (strings read by `data`'s JSON reader, so escapes are JSON's);
  `step` does one line, then `run_script` runs a frame (a sixtieth of a second) and gathers the notes and any new
  dialog's labels. Targets: a widget's middle (or its corner plus a logical offset), `canvas X Y` through
  `App::canvas_to_window` (the view's `to_screen` times the scale, plus the viewport's corner), or window pixels.
  Keys resolve their chord on the app's platform (`Chord::resolve`, now `pub(crate)`). `wait` frames while
  `App::busy` (a view `Working`, a filter preview running or done but not yet shown, an open file dialog busy).
  The window (`run.rs`) uses `Display::run` at 60 frames a second with `BK_SURFACE_FOLLOW`, resizing the app on
  `BK_EV_RESIZED`; `draw_frame` draws without waiting for views (the screenshot path waits).
- C (`src/ffi_editor.rs`): `bk_editor_run` exists in every build (cbindgen sees it); without the window feature it
  fails `BK_ERR_UNSUPPORTED`.
- The guide's app chapter and the tutorial's chapter 23 are tested by `tests/editor_guide.rs` (5b2): the menus'
  tables are rows the test builds from the live menu bar (an item's text without its mnemonic, its command, the
  first shortcut's label on `Platform::Other` and `Mac`), so a renamed item, command or shortcut fails it
  (`BK_PRINT_MENUS=1` prints the tables to paste); every named command (`Ui::command_count`), every
  `App::widget_names` entry, the `dialog.*` parts and every script word (read from `script.rs`'s match arms) must
  be named in backquotes. `app-script` fenced blocks (rustdoc and `test_docs.py` both skip that tag) are run in
  the guide, and in the tutorial joined (comments and blanks dropped) must equal `demos/editor/image_editor.txt`. The
  tutorial's pictures in `docs/images/editor/` are the demo's screenshots compared byte for byte (`BK_BLESS=1`
  writes them); the software renderer and bk_sans make them the same on every machine.
- Fuzzing: `fuzz/seeds/editor_app`, `session_script` and `ui_events` hold seed inputs (0.34.0) for runs that
  start from an empty corpus; libFuzzer takes the folder after the corpus.
- Tool events: `ToolEvent::Sampled` (the colours panel's Pick, `Tools::sample_once`) sets the foreground colour,
  scaled from the document's depth (5b2; it was dropped before).

## Colour management (`imaging/color/`, 0.34 4a1)

- `mod.rs`: `Curve` (`eval` is the documented rule, shared by every path), `Primaries`, `Profile` (an `Arc` of the
  ICC bytes, name, version, `Colors` and the FNV-1a of the bytes; `PartialEq` compares `Colors`, so equal
  colours with other names or tags are equal), `ProfileInfo`, and the 3x3 helpers `invert` (adjugate over the
  determinant), `mul`, `mul_vec`, `bradford`, in the order the documentation gives (the reference repeats them
  operation for operation, so results agree bit for bit). Built profiles are written by `icc::write` and read back
  by `Profile::parse`: the fixed point is applied once, and `parse(icc())` always equals the profile. `D50` is the
  PCS white as 16.16 values.
- `icc.rs`: `header` (size, `acsp`), `tag` (first entry of a name, bounds checked; the table's length checked
  against the profile), `refusal` (version, class, space, PCS, lookup tables without matrix tags), `curve`,
  `xyz`, `name` (`desc` ASCII or `mluc`'s first record; never fails), `parse`, `info`; `write` (v4.4 `mntr`,
  equal tag data shared, MD5 profile ID through `imaging::md5`). Errors are `ImagingError::format` ("ICC
  profile: ...").
- `xform.rs`: `Transform` (`Map`: RGB to RGB `D⁻¹ · S`, grey to RGB `D⁻¹ · D50`, RGB to grey `S`'s second row,
  grey), `Tables` per depth in a `OnceLock` (8 bits for U8, 16 bits for U16 and encoded F32): input values per code
  and thresholds per curve (the running maximum of `eval((k - ½) / max)`), equal curves sharing one table; `run`
  converts packed pixels per depth (decode, `map`, `encode` = `partition_point` of the thresholds), `apply` maps
  the raster's tiles on the runner (`Raster::shell` / `with_tiles`), palettes through `run`. `COPIED` (cfg(test))
  counts the equal-profiles copy.
- Pipelines: `batch::ProfileConversion` (`apply` is the step), `Text for Profile` in `batch/text/steps.rs`
  (names of the built-ins, else `{"file": ...}` through `FileBytes`), `steps_version` 3.
- Documents (4a2): `imaging/doc/color.rs` (`profile_of`, `rgb_of_grey`, `tag`, `map_color`, `convert_layers`,
  `convert_image` for TIFF pages; `Document::profile` / `assign_profile` / `convert_profile`); history
  `Command::AssignProfile` (`Rec::Meta`) and `ConvertProfile` (`Rec::All` and `Rec::Meta`); `files.rs`
  `settle_profile` after every load path, `export_profile` / `encode_flat`'s transform; the view's `display` and
  `display_made` (`display_for` keys chunks by `BaseKey::display`, `base` maps the rendered raster before
  `codes`); the picker's `Shown` (`PickerState::display`, `over_checker` maps each row before the checkerboard).
- Tests: `tests/imaging_color.rs` with `tests/support/icc_ref.rs` (`IccFix` writes any profile, v2 or v4;
  `RTransform` the rule), the lib tests in `color/tests.rs`, `examples/color_reference.rs` and
  `python/tests/test_color_reference.py` (Little CMS), `tests/imaging_color_bench.rs`; fuzz `icc_profile` (with
  the reference) and `icc_roundtrip`.

## Linear light (`imaging/color/lin.rs`, `imaging/doc/render.rs`, 0.34 4a3)

- `Lin::of(profile)`: the three curves (a grey profile's one curve thrice), shared through `MADE` (the last 8 by
  equal curves); `key` is an FNV-1a of the curves (what `GroupKey::light` holds); `tables(depth)` builds
  `Tables` once per depth (`dec` f32, `dec64` f64, `thr`, equal curves sharing them; `inputs` / `thresholds` are
  `xform.rs`'s, so the rule is 4a1's exactly); `decode` / `encode` map whole rasters tile by tile (the tile grid is
  the same at every depth), `dec_px` / `enc_px` one pixel.
- `Document::light()` gives the `Lin` while `linear` is on; `relight` makes it from `profile()` (sRGB when that
  fails); `put_meta` is the one way metadata changes (set_meta, assign, convert, `Rec::Meta`) and marks every tile
  when the curves' key changes. `set_linear_light` marks every tile; history `Rec::Linear`.
- render.rs: `Ctx::fmt` is `LINEAR_F32` in linear light; `working` decodes a pixel or text layer's cut part (masks
  and coverage are never decoded); `finish` encodes a drawn region (`draw_tile`, `draw_region`, `draw_with`, so
  ORA's baking renders too); `adjust` runs the step on `finish(b)` and decodes the result.
- 4a3b: `Lin::composite_keeping(dst, src, o, runner)` (codes onto codes, or `LINEAR_F32` sources such as a
  gradient's), per output tile: bits equal to the decoded `dst` pixel give `dst`'s codes, to the decoded `src`
  pixel under it `src`'s, else the thresholds; `Painter::lin` is the document's `Lin` for pixel targets
  (`composite_area` uses it), `xform::lifted` too; `geom::in_light(lin, sampler, r, threads, f)` decodes, runs
  `f` (`mapped` / `mapped_by`) and encodes, or runs `f` on `r` (stored values, nearest).
- Tests: `tests/support/lin_ref.rs` (`LinRef` from `icc_ref::read` of the profile's bytes: its own curves and
  thresholds by bisection; `halve` / `levels`; `random_profile` with per-channel curves of every kind, falling
  samples too); the reference `Ref` in `tests/imaging_doc.rs` takes `lin` (layers decoded, adjustments on encoded
  backdrops, the result encoded); `imaging_doc_cache.rs`'s `levels_of` and the view's `Ref` use `LinRef::levels`.

## Colour management in C and Python (`src/ffi_imaging_color.rs`, `python/brightkiln/_imaging_color.py`, 0.34 4a4)

- `PROFILES` and `TRANSFORMS` tables of immutable values (a handle is a clone: `profile()` / `transform()` copy it
  out). `curve_in` checks a `BkImgCurve` (finite values, gamma above 0, 2 to 2^20 samples, functions 1 to 4);
  `curve_c` describes one (a sampled curve's samples copied by `bk_img_profile_curve`). `irun_value` runs a check
  outside `with_hist` so a bad profile handle fails before the document is locked. The picker's display wraps the
  transform as `Arc<dyn ColorMap>`.
- Python: `_imaging_color.py` is imported at the end of `imaging.py`, after `_imaging_doc` (it patches `Document`,
  `View` and `ui.Ui`); `imaging._json_value` turns objects with `_json` (a Profile) into JSON in every option text,
  `_Pictures.walk` likewise in steps.
- Tests: `tests/ffi_imaging_color.rs` (C against Rust), `python/tests/test_imaging_color.py`, editor_lab's `color`
  section (three languages, same bytes), the docs' examples; fuzz `profile_ffi_calls`.

## The browser's model and thumbnails (`imaging/browse/`, 0.34 4b1)

- `folder.rs`: `scan` (one `read_dir`, `entry` per item from `symlink_metadata` then `metadata` for links, the
  filter by extension, `max_entries`), `Listing` (entries in order, `index` key to place, `names` name to key,
  `used` keys; `new_key` is FNV-1a moved on past keys in use; `resort` sorts `(area, entry)` pairs by `compare`:
  folders first, the key (missing dates and dimensions last both ways), then `natural_cmp`, then the name's bytes),
  `change` (crate-private, the watcher's names to keys). `natural_cmp` is shared (places sort volumes with it).
- `watch.rs`: `Watcher` keeps a snapshot by name and a queue of `Change`s under one mutex, `rescan` (serialized by
  `scanning`) diffs a new `scan`; `Listing::apply` lives here.
- `pool.rs`: `Pool<T>` (crate-private): a `BTreeMap` queue by `(Priority, seq)`, `queued` key to place, slots per
  worker (`busy` with key, seq, generation and start; `abandoned`; `gone`), `dropped` seqs whose results are not
  wanted, `done`. `check` (from `request`, `poll`, `wait`) sets aside workers past `stuck_after`, answers their jobs
  and spawns others while fewer than `MAX_ABANDONED` are set aside; a set-aside worker that wakes rejoins only when
  the pool is short. Jobs run under `catch_unwind`. 4b1b's thumbnailer uses it as `Infos` does.
- `info.rs`: `Src` (the head read, the file for seeking or reading whole), `info` (`.bkimage` by
  `doc::bkimage_probe`, a zip by `ora_size` through `ZipReader::new` on the file, else `probe` and
  `orientation_of`: JPEG's first EXIF APP1 before SOS, PNG's first `eXIf`, WebP's first `EXIF`, a TIFF's own
  first directory).
- `places.rs`: `Env` (the system's by `Env::system`, tests give their own) and `places_in`; `xdg_dirs` reads
  `user-dirs.dirs`. `UserPlaces`'s text is in `batch/text/browse.rs`.
- `thumb.rs` (4b1b): `make` reads the head, then by kind: `.bkimage` (`preview::bkimage_preview`, else
  `document`), a zip (`ora_size`, `ora_entry` thumbnail then `mergedimage.png`, else `document`), PSD
  (`psd_thumbnail`), JPEG (`jpeg_exif` → `exif_thumbnail`, `same_shape`; else `jpeg_scale`), others
  `imaging::decode`; `take` applies `Embedded`; `finish` converts to RGBA8, `ui::shrink_rgba` to the bucket, then
  `to_srgb`. `Memory` is an LRU by bytes keyed by (path, bucket, `Stamp`); `Thumbnailer` answers memory hits into
  `ready` (polled before the pool's), `work` reads the stamp, the disk cache, else `thumbnail`, then keeps it in
  both; `prune_soon` runs one pruning at a time on a thread of its own.
- `disk.rs`: `DiskCache` (`file_for`, `get_kept` / `put_kept` with `Kept`: the size shown and the profile state
  as text keys, `prune`, `source_of` reads `bk:path` from `tEXt` / `iTXt` before `IDAT`), `Stamp`,
  `write_private` (0600, temporary name `.<name>.<pid>-<n>.tmp`), `make_dir` (0700). `preview.rs`: the embedded
  pictures, each read by seeking (`MAX_EMBEDDED`, 64 MiB), and `decode_small`.
- Tests: `tests/imaging_browse.rs`, `tests/imaging_browse_thumbs.rs` (its `shrink` and `reference` are the rule
  written again from public calls), the lib tests in `browse/tests.rs`; fuzz `browse_info` (details against
  decoding and loading, and the places' text), `browse_thumbnail`.

## The file dialogs and the browser panel (`imaging/browse/dialog/`, 0.34 4b2b)

- `Panel` (crate-private, `panel.rs`) is the browser: `new` builds a column (top row: back, forward, up, the path
  bar `[more, crumb_row, filler]`, the hidden path field, View; a split of places tree, a column holding the table,
  the grid and a message label, and the preview column), the menus (View with a Sort submenu, the entries' and the
  places' context menus, the crumbs' "..." menu made on first use with a pool of up to 64 commands) and the
  shortcuts in a scope (the dialog, or the panel's root). `go` reads a `Listing` (cleaned path; `~`), `show`
  swaps it in: cancels its own thumbnail requests, restarts `Infos` for every file at `Later`, starts a `Watcher`,
  copies the entries into the shared `Files`, invalidates both views, resets the bar and the preview.
- `update` takes the watcher's changes (`Listing::apply`, forgetting changed thumbnails), the details (dims; a
  dimension sort sorts again) and the thumbnails (`poll_where` by the panel's own request keys), then invalidates
  the views once and fits the path bar. `handle` maps the parts' events and commands and gives an `Activation`
  (`Entered`, `Files`) for the owner; `activate` is Enter, a double click and the menu's Open.
- `FileDialog` (`mod.rs`) adds the name field, the chooser button with its radio menu (filters or formats), the
  Options... dialog (an inspector over `save::OptionProps`, a copy kept only on OK; the dialog removed when
  closed) and the replace question; `Browser` (`browser.rs`) maps activations to `BrowserEvent`s.
- `doc::SaveFormat` (`doc/save_format.rs`) and its text (`batch/text/doc.rs`: `text_struct!` for the four
  option sets, a `FormatRec` of four `Option`s with exactly one set).
- 4b2c: `folder_thumbnail` and `Thumbnailer::request_folder` (`thumb.rs`); the panel's `NameAsk` (new folder and
  rename), `complete` / `open_completions` (Tab in the path field, a pool of commands) and `state` / `set_state`
  (`BrowserState`, text in `batch/text/browse.rs`); `TextEditor::completes` read in `focus.rs`'s `key_down`.
- Tests: `tests/imaging_browse_dialog.rs` (a `pump` that gives every event and updates until the workers are
  done), lib tests in `dialog/text.rs` and `dialog/save.rs`.
- 4b3a, C (`src/ffi_imaging_browse.rs`): `FolderH` (listing, watcher, dims given, last `Applied`), `InfosH` and
  `ThumbsH` (a queue so answers come one per poll; `ThumbsH::asked` the keys asked through the handle, so
  `poll_where` leaves a sharing dialog's answers alone), `DialogH` / `BrowserH` (the dialog or browser, the `BkUi`
  handle's address, the last result or event). Calls on a dialog lock the `BkUi` (`ffi_ui::with`) and then the
  dialog; `rust_event` (in `ffi_ui.rs`) maps a `BkUiEvent` back. Option texts in `batch/text/browse.rs`
  (`ListRec`, `ThumbRec`, `BrowserRec`, `DialogRec`, `FilterT`). Python: `python/brightkiln/browse.py`, the
  `_c_event` helper building a `_CUiEvent` from a `UiEvent`. Tests: `tests/ffi_imaging_browse.rs`,
  `tests/c/imaging_browse_smoke.c`, `python/tests/test_browse.py`; fuzz `browse_ffi_calls`.
- 4b3b, docs and demo: docs/editor.md's "The image browser" (Rust examples are doctests of `EditorGuide`; the C and
  Python ones run in a temporary current folder, so they use relative paths). editor_lab's `editor_browser` (Rust
  `InFolder` guard, Python `_browser` in a `try`/`finally`, C `chdir` back at the end) runs last and works in
  OUT_FOLDER/browser as the current folder: `pictures/` (formula pictures, `BROWSER_PICTURES`, dates from
  `BROWSER_DATE` a day apart), `cache/` (a `DiskCache` emptied first; the thumbnailers' `disk` with
  `disk_min_file` 0), then a save dialog given the folder's real path (canonicalize, realpath, getcwd) whose result
  is printed relative to it.

## A document's files (`imaging/doc/bkimage.rs`, `files.rs`, `batch/text/doc.rs`, 0.34 1b1)

- `bkimage.rs`: `write` walks the layers depth first giving each raster a number (pixels, then mask), writes the
  manifest from records (`batch::text_doc`: `Manifest`, `LayerRec`, `MetaRec`, ... read and written by the text
  form's `Obj` visitors, so manifest errors carry line, column and key; `ImageMeta` is destructured whole, so a
  new field fails to compile until it is written), the metadata's byte strings as `BLOB`s, the preview, and one
  `TILE` per raster tile that is not all zero (the raster's own tile storage, rows filtered with
  `png::filter::filter_row` by the smallest sum of absolute signed bytes, raw DEFLATE), compressed on a `Runner`
  in tile order. `read` frames every chunk first (`chunks`: CRCs, `max_chunk`, cut files), checks `HEAD`, the
  manifest's format and version before its keys (`manifest_version`), claims every raster for exactly one layer,
  checks sizes against the limits before allocating (`Raster::shell`), inflates tiles on a `Runner`, shares one
  zero buffer per tile size for tiles left out, and builds the document with `Document::assemble` (ids kept and
  checked, then `check` as `insert` does).
- `files.rs`: the option types, `load` (signature, then OpenRaster's `ora::detect`, else `Format::detect` and
  `Document::import`), import
  (`probe` first: `decode_animated` + `canvases` for animations, `tiff::pages` + `decode` per page), export
  (`flatten`, `encode_flat`: a background composite, PFM onto white, `EncodeOptions::with_threads`), layer export
  (`pick` the layers, `alone` draws a copy of one as visible, normal, unclipped and isolated in a fresh document,
  shifted by `shift` when trimmed; names from `parse_template` / `fill` / `safe` / `unique`, case folded with
  `to_lowercase`). `file::write_file` (temporary, then rename) for every file written.
- The option sets' text forms are in `batch/text/doc.rs` (`LoadOptions` reuses `batch::open_options`, so its keys
  are `OpenOptions::from_text`'s plus three). C: `src/ffi_imaging_doc_file.rs` (uses `ffi_imaging_doc::DOCS` and
  `doc`, `ffi_imaging::WARNINGS`; `FILES` holds exported layer files with NUL-terminated names). Python: the end of
  `_imaging_doc.py`.
- Tests: `tests/support/doc_fix.rs` makes random documents of every kind of layer, all 14 adjustment steps, Unicode
  names and full metadata (`tests/imaging_doc_file.rs`, `tests/ffi_imaging_doc_file.rs` and the
  `bkimage_roundtrip` fuzz target include it).

## History (`imaging/doc/history.rs`, 0.34 2a1)

- A child module of `doc` (as `script.rs` is, which reaches its `pub(super)` fields), so it uses the document's
  private fields and helpers (`find`, `affected`, `mark`,
  `normalize`, `stack_mut`) and adds three crate-private `Document` calls of its own: `put_back` (insert keeping the
  layer's ids), `replace` (a whole layer, keeping the ids no other layer has) and `swap_all` (tree and depth).
- `exec` applies a `Command` through the document's own methods and gives the `Rec`s that undo it (none when it
  changed nothing); a `Rec` is applied by `swap`, which gives the `Rec` that undoes that: undo runs a step's
  records backwards and keeps the results in order as the redo records, redo runs them forwards. Every swap goes
  through `edit`, `edit_pixels`, `edit_mask`, `insert`-like calls, so the marks are the document's own.
- `Rec::absorb` folds a later record of the same layer into the earlier one (rectangles grown, `None` once a size
  or mask shape changed): what keeps a stroke's raster once. `record` only absorbs records made since the step was
  (re)opened (`open_from`).
- `account` counts bytes: every tile pointer the document holds, then each step's (undo oldest first, then redo
  farthest first) tiles not in the document, each owned by the last step holding it; dropping steps in that order
  frees exactly their count. `held_exact` (tests only) is the true count.
- `History::edit` diffs the layer `f` gave against the old one (`diff`, `pixel_change`, `diff_rect` by tile
  pointer then bytes) into commands, applied as one step by `apply_all` (undone again if one fails).
- C (`ffi_imaging_doc.rs`): `DOCS` holds `History` (`History::untracked` for a document whose history is off;
  `track` / `untrack`); `with_doc` reads, `with_hist` changes; `new_doc` makes a handle (also for loaded files).
- Tests: `doc_fix::command` makes a random command of every kind for a document as it is (also for 2a2's scripts);
  `tests/imaging_doc_history.rs` checks undo and redo against kept states, the marks (`covered`: every tile whose
  flattened pixels differ is marked) and a renderer; `history_tests.rs` (lib) compares the count with
  `held_exact`.

## Session scripts (`imaging/doc/script.rs`, `imaging/batch/text/session.rs`, 0.34 2a2)

- `script.rs`: `Script` (canvas, limits, `Entry`s with their read positions), `Recorder` (the open step's
  commands, `pending` writes joined by bounding box, `next` / `open_next`: the `next_id` the script plays to, for
  `skip_ids`), and the history's recording calls: every change calls `flush` first (so a pending write is cropped
  from the raster as the last write left it), then `log` with `Logged` items (commands as the document now holds
  their results: inserted and replaced layers read back with their ids, `ids` depth first; writes by rectangle,
  from `pixel_bbox` for closures); `log_open` / `log_close` / `log_entry` mirror steps, undos and redos. `play`
  runs the entries in a private `History` of the script's limits (`remap` turns recorded ids into the document's
  through the map filled from each made layer's ids), then `adopt` moves its document and steps into the target.
- `session.rs`: the text form with `io`'s machinery (`header`, `read_with`, `write_with`, `variant`): `Pix`
  (`{"png": base64}` decoded with the open options, or `{"file": path}` through `Picture`; written as a file when
  the write `Sources` hold the raster's path, which `save` fills when writing `pixels/NNNN.png`), `LayerT` /
  `MaskT` / `PixelsT` / `GroupT` (a struct read from its `Default`, so defaults left out must be the `Default`'s:
  `MaskT::enabled` is true), commands through one field set `F` and `visit(o, kind, f)`, metadata through the
  `.bkimage` manifest's `MetaRec` (`bkimage::meta_rec` / `meta_of`) with `blobs`.
- C: `src/ffi_imaging_doc_script.rs` (`SCRIPTS`; play through `ffi_imaging_doc::with_hist`). Python: `Script` and
  the recording calls at the end of `_imaging_doc.py`.
- Tests: `tests/imaging_doc_script.rs` (random sessions on `doc_fix` documents, files, hostile text),
  `tests/ffi_imaging_doc_script.rs`, `python/tests/test_imaging_doc_script.py`; fuzz `session_script`.

## The coverage rasterizer (`imaging/path.rs`, 0.34 2b)

- `Path` flattens as it is built (f64 points, subpaths closed for filling; errors kept and given by `check`):
  quadratics and cubics by uniform steps from their second differences, ellipses through the rational
  parametrization of the circle (four quarters of `n` points, `n` from the sagitta bound). `rows(path, rect, aa,
  f)` (crate-private) gives a rectangle's coverage row by row: edges in the rectangle's coordinates, sorted by
  their tops and kept in an active list per band of 64 rows; antialiased, each edge cut at `x = 0` and `x = w`
  (left parts vertical at 0, right parts dropped) and its signed areas accumulated per row (the font-rs scheme),
  then a running sum, magnitude capped at 1; without, each edge's crossing of the pixel centres' row added at the
  first centre right of it, then a running sum. The work (rows crossed, summed) is checked first. `coverage` is
  the public form (a grey f32 raster).
- Tests: `tests/imaging_path.rs` (exact areas by Sutherland–Hodgman per pixel; a supersampled reference of the
  rule from sorted crossings per sample row, cheap enough at 128 x 128 samples); fuzz `path_coverage`.

## Selections (`imaging/doc/select.rs`, 0.34 2b)

- A child module of `doc` (private fields `sel`, `sel_stamp`): `SelectOp`, `Combine`, `Wand`, `ColorRange`,
  `Sample` (also for 2c's tools), `LayerSource`. `selected` computes the new selection (codes in `Codes`, a
  whole-canvas `u16` array, or straight from the rasterizer's rows into a `blank` raster whose tiles share one
  zero buffer); `combine` meets it with the old tile by tile, reusing tiles that do not change (so history records
  share them). `select_changed` puts it in when it differs (`set_selection`: a new stamp, no tile marks).
  `sampled(sample, threads)` reads a sample as RGBA codes (alpha 0 all zero). Grow and shrink: `spread` (shrink
  grows the complement), `grow_binary` (Felzenszwalb–Huttenlocher squared distances, only the finite points in
  the envelope) for values of 0 and the top only, else `grow_grey` (row maxima of each chord by van Herk / Gil–
  Werman `window_max`, inside the bounding box of what is above 0, grown by `r`). `locked` is the tools' lock
  check (2c reuses it).
- History: `Rec::Selection` (absorbs a later one), `Rec::All` carries the selection for depth changes,
  `Document::rasters` includes it (so its tiles count as held); `Command::SelectionToMask` / `ToAlpha` run
  `SetMask` / `SetPixels` through `exec`. Script text: `select` with `SelectOp`'s `Text` in `session.rs` (a
  variant: units `all`, `none`, `invert`, data ops as one-key objects; `set` holds a `Pix`); the wand's and
  colour range's fields in `batch/text/edit.rs` (also C's option text). `.bkimage`: `SELN` after the tiles, tiles
  through `pack` / `unpack` (shared with `TILE`).
- C: `src/ffi_imaging_doc_select.rs` (through `ffi_imaging_doc::with_hist`); Python: the "selections (2b)" part
  of `Document` in `_imaging_doc.py`.
- Tests: `tests/imaging_doc_select.rs` (`reference` applies each documented rule to the whole canvas with public
  calls; `disc` is the slow grow and shrink), `tests/ffi_imaging_doc_select.rs`,
  `python/tests/test_imaging_doc_select.py`; `doc_fix::select_op` makes random ops (and `command` uses it).

## Painting (`imaging/doc/paint.rs`, 0.34 2c1)

- A child module of `doc`: `Brush`, `Tip`, `StrokeTool`, `StrokePoint`, `Stroke`, and the crate-private `Engine`
  that both `Command::Stroke` (in `history.rs`'s `exec`) and the live calls use. `Engine::new` checks the layer
  (`select::locked`), brush and colour, keeps the target as it was (`base`, with its offset) and the source
  (`Source::Solid` one pixel, `Raster` a layer or mask as it was with its outside value, `Merged` a clone of the
  document, rendered per tile into `sources`). `add` first counts the dabs (`next_dab` over a `Gen`: the next
  point, the line being walked, the distance left; the same arithmetic however the points are split), checking
  the limits, then places them in batches of 2¹⁶ (`cover`: dabs binned by the canvas tiles their footprints touch,
  each tile's `f32` coverage updated in dab order on a `Runner`), grows the target (`grow`: by whole tiles of its
  own grid, old tiles reused when the grids meet, new ones sharing one fill buffer per size), and composites each
  touched tile from `base` (`composite_area`: one `composite` per area, coverage times the selection's codes as a
  linear-tagged float grey mask).
- The document's side: `Document::target` and `put_target` (raster and offset swapped, marks given as canvas
  rectangles, so growth marks nothing). History: `Rec::Paint` (raster, offset, marks; absorbs a later one of the
  same layer and target, keeping the first raster), the live engine in `History::live` (the document gives its
  raster up while `stroke_add` paints, so tiles are not copied twice), `idle` refusing changes while live;
  `stroke_end` keeps one `Rec::Paint` and logs one `Command::Stroke` (the points so far, `Engine::stroke`).
- Scripts: `Entry::Step::hash`, `Recorder::hashes` (a `TileHashes` cache by tile pointer, checked by `Weak`), set
  by `hash_last` when a step entry is pushed; `state_hash` hashes every raster's tiles (cached) and places;
  `Script::play` checks after each step. Text: `stroke` in `session.rs` (`F::stroke` / `tip` / `points`), the
  stroke's settings (`stroke_fields`, `brush_fields`, `ToolK`) and a pick's in `batch/text/edit.rs` (also C's
  option text); a raster of no pixels is `{"empty": [w, h]}` in `Pix`.
- C: `src/ffi_imaging_doc_paint.rs` (through `ffi_imaging_doc::with_hist`); hashed recording in
  `ffi_imaging_doc_script.rs`. Python: the "painting (2c1)" part of `Document` and `LiveStroke` in
  `_imaging_doc.py`.
- Tests: `tests/imaging_doc_paint.rs` (`check_stroke` applies the documented rule to the whole canvas with public
  calls: dab placing, tip values, coverage, one `composite`, the grown rectangle; live against one call with a
  renderer; sessions; hashes), `tests/ffi_imaging_doc_paint.rs`, `python/tests/test_imaging_doc_paint.py`;
  `doc_fix::stroke` / `brush` / `stroke_points` make random strokes (and `command` uses them).

## Fills, gradients and shapes (`imaging/doc/fill.rs`, `imaging/path.rs`, 0.34 2c2)

- `paint.rs`'s `Painter` is what every painting tool shares: the target as it was (`base`, `fmt`, `fill` its
  outside value), the selection and the canvas; `paint(target, cov, tiles, grows, src, how)` grows the target
  (`grow`) and composites each touched tile's area (`composite_area`: the base under `src(tile, area)` by the
  coverage times the selection, `how` = operator, blend mode, opacity) on the history's threads; `changed`,
  `mask_codes` (a mask as grey RGBA codes for the fill), `selected_tiles`, `path_cov` (a path's coverage by tile,
  for the tiles it reaches). `Engine` (strokes) holds a `Painter` (`e.p`) and calls `paint` with its own coverage.
- `fill.rs`: `Fill`, `Gradient` (`GradientKind`, `Spread`), `Shape` (`ShapeKind`) and the three `pub(super)`
  functions `history.rs`'s `exec` calls (`fill`, `gradient`, `shape`, each giving the painted target and marks, or
  none); `history::painted` turns that into a `Rec::Paint`. The fill's region is `select::region` (the wand's
  search, now shared); `gradient_color` is the documented rule.
- `path.rs`: `Path` now records which subpaths were closed (`closed`; filling still closes every subpath); the
  stroker (`stroked`, `corner`, `cap`, `arc`) builds one closed outline per open subpath (left side, end cap, right
  side back, start cap) and two loops per closed one (left forwards, right backwards), in f64, through `add_raw`;
  arcs are halved until their sagitta is at most `TOLERANCE` (only additions, multiplications, divisions and square
  roots). `LineStyle`, `Join`, `Cap` are public there.
- Text: `fill`, `gradient` and `shape` in `session.rs` (`F::fill`, `gradient`, `shape`), their fields in
  `batch/text/edit.rs` (`fill_fields`, `gradient_fields`, `shape_fields` with `ShapeSet::points_given` for C's
  point array; `*_from_text` for C). C: the end of `src/ffi_imaging_doc_paint.rs`. Python: `Document.fill`,
  `gradient`, `draw_*` in `_imaging_doc.py`.
- Tests: `tests/imaging_doc_fill.rs` (`check` applies a tool's passes, each a coverage over the canvas, its tiles,
  source and how, to the whole canvas with public calls; the fill's region, the gradient's colours and the shapes'
  coverage by tile written again), `tests/imaging_path_stroke.rs` (exact areas, the distance reference),
  `tests/ffi_imaging_doc_paint.rs`, `python/tests/test_imaging_doc_fill.py`; `doc_fix::fill` / `gradient` /
  `shape` (and `command` uses them); fuzz `stroke_outline`.

## Geometry (`imaging/doc/geom.rs`, 0.34 2d1)

- A child module of `doc`: `Resampling`, `check_canvas`, `quarter` (an angle that is a quarter turn), `inverse`
  (the orientation undoing one), `mapped` (a raster at `(x, y)` through an `Affine` into its fitted bounds, with
  `resample::transform` on stored values; empty rasters stay empty at the origin), `mask_edge` (a mask's outside
  value as the edge); for 2d2's layer transforms to reuse. `Document::reframe` (crop and canvas size: a `w` x `h`
  canvas holding the old one at `(dx, dy)`, layers shifted and with `delete` cut), `shifted_selection`
  (`copy_region` with a transparent edge), `set_canvas` (size, layers, selection, every tile stamped),
  `shift_to` (the undo of a shift), `orient` (`turn_layers`: each raster `Raster::orient`ed, its place from
  `turned_rect`), `image_size_with` / `rotate_with` / `remap` (every raster `mapped`, the selection into the new
  canvas's frame).
- History: `Rec::Shift` (size, offset, old selection: a crop or canvas size that dropped nothing), `Rec::Orient`
  (applied, gives its inverse), `Rec::All` now carries the canvas size (`swap_all` resizes `tile_rev`);
  `history::reframed`, `oriented`, `whole` build them. Scripts: `crop`, `canvas_size`, `image_size`, `orient`,
  `rotate` in `session.rs` (fields `w`, `h`, `delete`, `selection`, `anchor`, `sampler`, `orientation`,
  `degrees` in `F`); C's option text in `batch/text/edit.rs` (`canvas_from_text`, `resampling_from_text`).
- C: `src/ffi_imaging_doc_geom.rs` (through `ffi_imaging_doc::with_hist`, `with_doc`). Python: the "geometry
  (2d1)" part of `Document` in `_imaging_doc.py`.
- Tests: `tests/imaging_doc_geom.rs` (`ref_crop`, `ref_orient` with maps built from `Affine` turns and mirrors,
  `ref_map` through `transform` into `Affine::bounds`; flattenings turned and cut; sessions with `marked`, which
  takes a new canvas size as every tile marked), `tests/ffi_imaging_doc_geom.rs`,
  `python/tests/test_imaging_doc_geom.py`; `doc_fix::geometry` (and `command` uses it).

## Layer transforms and perspective (`imaging/doc/xform.rs`, `imaging/resample/project.rs`, 0.34 2d2)

- `resample/project.rs`: `Projective` (public fields `a`..`i`; `quad` by Heckbert's square-to-quad after the
  rectangle onto the unit square, a parallelogram built as an `Affine` exactly; `inverse` is the adjugate over the
  determinant, so its third coordinate at a mapped point is one over the forward `w`; `apply3` / `in_front` crate
  helpers) and `project`: affine maps go to `transform` (so they are its bytes); else `perspective` (crate-private,
  also run on affine maps by a lib test) with its own `nearest` (a closure-free copy of transform's pick) and
  `Sampling`: per tile, every pixel's `Px` first (edge, or the window: centre, `Footprint::of_at_least(J, 1/128)`,
  first and last rows and columns), then blocks read the union of their pixels' windows (split past `BLOCK` as
  transform's), weights as transform's 2D sampler (same order of sums). Wholly outside: transform's box test, or
  `misses` (the window's parallelogram mapped by `J` around the output centre against `pixel_quad`, by
  `separated`'s eight edge normals). transform.rs shares `empty_frame`, `pick_index` and its constants.
- `Footprint::of_at_least` (affine.rs) is `of` with the singular values held at a floor (a copy, so `transform`'s
  path is untouched). The `project` batch step (`Step::Project`, `steps::projective` reading `matrix` or `quad`);
  `text::header_up_to` and `steps_version` write a pipeline or batch holding it as version 2.
- `doc/xform.rs` (a child module of `doc`): `Parts`, the walk over a layer's rasters (`visit`: a pixel layer's
  pixels or a group's every raster, then the layer's own mask), `check_parts`, `check_unlocked`, `visible` (the box
  of what a raster shows, all-zero (or all-0xff for revealing masks) tiles skipped), `content_bounds`,
  `translate` / `shift_layer` (no checks, the undo), `transform_with` (a whole-pixel map becomes `shift_layer`,
  `Moved::Shifted`; else every raster `geom::mapped_by`, `Moved::Replaced(old)`), `orient_layer_with` /
  `turn_layer` (rasters turned inside a box `from`, the turned box's corner at `to`: what both doing and undoing
  use), `lifted` (lift and remainder by `select::sub_code`, the remainder written where the target is, the lifted
  part `mapped_by`, `paint::grow_to` only when it reaches outside, one `composite`), `mapped_selection` (the
  selection's bounds cropped and mapped onto the canvas). `geom::mapped_by` is `mapped` for affine maps, else
  `project` into `Projective::bounds`. `paint::grow_to` is `Painter::grow`'s body, shared.
- History: `Command::Translate`, `Transform`, `OrientLayer`, `MoveSelected` (run as `TransformSelected` with the
  move), `TransformSelected`; `Rec::Translate` and `Rec::OrientLayer` (values only), `Rec::Replace` for free
  transforms, `Rec::Paint` plus `Rec::Selection` for the contents. `SelectOp::Translate` (`shifted_selection`) and
  `SelectOp::Transform` go through `select`'s `selected`. Script text: `translate`, `transform`, `orient_layer`,
  `move_selected`, `transform_selected` in `session.rs` (fields `dx`, `dy`, `parts`, `matrix`, `on_mask` written as
  `mask`), selection ops `translate` / `transform` (`SelXformT`); `Parts`' names and `xform_from_text` (C's
  settings) in `batch/text/edit.rs`.
- C: `src/ffi_imaging_doc_xform.rs` (maps as nine doubles through `doubles` / `put`). Python: `imaging.Projective`
  in `imaging.py` (the step methods turn one into its nine numbers), the "layer transforms (2d2)" part of
  `Document` in `_imaging_doc.py`.
- Tests: `tests/imaging_doc_xform.rs` (`ref_translate`, `ref_transform`, `ref_orient`, `ref_lifted`: the rules with
  public calls; sessions; scripts; hostile values), `tests/imaging_project.rs`, `tests/ffi_imaging_doc_xform.rs`,
  `python/tests/test_imaging_doc_xform.py`, the per-pixel reference in `python/tests/test_resample_reference.py`
  (`project.json` from `examples/resample_reference.rs`); `doc_fix::projective`, `parts`, `layer_transform` (and
  `command` and `select_op` use them); fuzz `projective_transform`.

## Text layers (`imaging/doc/text.rs`, 0.34 2d3; rich text 0.35 6a)

- `TextFont` (an `Arc<Face>`: bytes, face, FNV hash, the `font::Face` read with `Face::for_text_layers` (lenient
  on damaged files), or bk_sans's standing in for a document's font it cannot read (`TextFont::from_document`,
  `stand_in`), metrics in font units, and a `Mutex<Cache>` of outlines as `Seg`s by (glyph, oblique bits, bold),
  4096; a glyph the reader cannot read draws nothing; `outline_with` emboldens, then shears, as
  `Synthesis::outline` does but through `outline_for_text_layers`). `TextLayer` (0.35 6a): `text: RichText`,
  `fonts: Vec<TextLayerFont>` (family name, font), `frame` (`Point` / `Area`), `align` (+ `Justify`),
  `placement`, `antialias`, plus private `drawn: Option<Arc<Drawn>>` and `set: Arc<Mutex<Option<LayerSet>>>`
  (the `FontSet` of bk_sans and the layer's fonts, rebuilt when `fonts` differ; `faces[k]` is the `TextFont` of
  `FaceId(k)`, bk_sans 0). `lay_out` runs `FontSet::layout` (width from an area), `TextLayout` is the `Layout`
  with its `offset` (point text: −0, −w/2 or −w) and `shown` (lines within an area's height). Helpers keep 0.34's
  shapes: `set_size`, `set_color`, `set_line_spacing` (normal for 1, else px of the main font), `set_font`
  (the only font and the root's family), `font` (the main one), `set_plain_text` (`RichText::replace_range` over
  the changed middle), `map_colors` (colour conversion), `from_v4` (0.34's settings: the placement moved by the
  half-leading so glyphs stay put).
  `TextLayer::sync(fmt)` draws unless the drawing held is of these settings at that format: `doc::check` calls it,
  so every `insert`, `edit`, `replace`, `put_back`, `assemble` and `set_depth` keeps text drawn; the geometry
  operations build their layer trees and call `sync_texts` before `set_canvas`. `draw`: `shapes` (underlines and
  overlines, glyphs, line-throughs: one `Path` each through the placement, f32 as `Path` takes them; decorations
  by `decoration_path`, unsnapped, dots as four cubics), runs of one colour as paints, then per raster tile
  `path::rows_of` per paint over the shapes whose bounds meet the tile, on a `Runner` of all cores: one paint is
  0.34's exact rule, several are composited source-over in f64; empty tiles share one zero buffer per size.
- `text/css.rs` (0.35 6a): `Style::to_css` / `from_css` / `is_valid` (a tokenizer of idents, strings with CSS
  escapes, numbers with units, hashes and functions; strict values; numbers written by `{}` of f32, the shortest
  that reads back); `RichText::set_root`, `replace_range` (span edges mapped by two monotone maps, so nesting
  holds).
- `Content::placed()` (pixels or a text layer's drawing) is what renders, selections from alpha, clone sources,
  picking, `extent`, `rasters` (counting tiles) and layer export read; `text::not_text` is the tools' refusal.
  `each_text`, `texts_in`, `sync_texts` walk text layers; `TextLayer::map` composes a canvas map after the
  placement (layer transforms in `xform.rs`'s `texts`, the canvas in `geom.rs`, `geom::orientation_map` the exact
  map of an orientation on a box).
- History: `Command::SetText` and `Rasterize` keep `Rec::Replace` (the layer as it was, its drawing shared);
  `Rec::Texts { inner, texts }` wraps a record whose change maps text (moves, turns, shifted crops and canvas
  sizes, orientations) with the text layers as they are to be once it is applied: `swap` saves the current ones,
  swaps the inner record, then `put_text`s the saved ones back (exact; marks old and new extents). `account`
  counts each font's bytes once by `Arc` address, as tiles. `History::diff` turns a changed `TextLayer` into
  `SetText`.
- Files: `.bkimage` writes `VERSION` (5, 0.35) when `texts_in` finds a text layer, else 4 (guides), 3 (linear
  light) or 1; fonts are `BLOB`s (each `Arc` once, after the metadata's), `KindRec::Text(TextKindRec { layer,
  fonts: Vec<FontRec>, v4 })` in `batch/text/doc.rs` (`FontRec.family` from version 5; a record with `font` is
  0.34's, kept as `V4Rec` and built by `FontSource::layer` with `TextLayer::from_v4` only in versions 2 to 4);
  reading refuses text in a version 1 manifest and reads each blob's font once (`FontSource`). OpenRaster and PSD:
  `Baker::untext` (pass 0) turns text into pixel layers with a warning. Scripts: `TextT` (`fonts` as
  `LayerFontT { family, font: FontT }`; 0.34's form, with `font`/`size`/`color`/`line_spacing` and none of the
  new keys, through `from_v4`) / `FontT` in `session.rs` (`Sources::bytes` gives a font's file), `set_text` /
  `rasterize`; `text_settings_fields` in `batch/text/edit.rs` (`style` and `spans` as `Css`, `frame`, `align`,
  `placement`, `antialias`) is shared by manifests, scripts and C's option text, which adds the read-only
  `text_shorthand_fields` (`size`, `color`, `line_spacing`).
- C: `src/ffi_imaging_doc_text.rs` (`BkImgTextFont`; `font_in` shares a font the document already uses; settings
  through `text_from_text` / `text_to_text` and the layout through `layout_to_text` in `batch/text/edit.rs`;
  `ffi_imaging_doc::add_layer` is crate-wide). Python: the "text layers (2d3)" part of `Document` in
  `_imaging_doc.py` (`_font`, `_text_settings`, `_TextFont`).
- Tests: `tests/imaging_doc_text.rs` (`ref_glyphs` / `ref_draw`: outlines from `font::Face`, swash's reading kept as
  `TEST_FONT_READING` and `tests/assets/fonts/ref/` (0.35 2a), flattened as `Path` does, each contour clipped to
  each pixel by Sutherland–Hodgman; `mapped_by` for transforms and geometry;
  `fresh` checks a layer holds its settings' drawing; since 6a the reference places the layout's glyphs and
  applies synthesis); `doc_fix::text_layer` and `test_font` (a `fontgen` font of 2048 units with overlapping
  strokes; since 6a spans, areas and justify from a second `Lcg` seeded by the first, so the main sequence is
  0.34's); `tests/assets/text_layers_034/` (0.34's files and a script with their flattened PNGs, written at
  d4d6863 by a throwaway example; `version_4_files_and_scripts_draw_where_0_34_drew_them`); fuzz `text_layer`,
  `text_style`; `tests/ffi_imaging_doc_text.rs`, `python/tests/test_imaging_doc_text.py`.

## Filters and previews (`imaging/doc/filter.rs`, 0.34 2e)

- `Filter` (layer, `mask`, a `Pipeline`), `FilterPreview`, `PreviewState`. `step_reach` gives each step's reach
  (`filter::gaussian_reach` / `window_reach`, crate helpers over `Line::reach` and `Window`; a kernel's larger side;
  1 for sharpen and edges; 0 for adjustments) or `Reach::Whole` (auto levels / contrast, equalize, diffusion dither,
  `Edge::Wrap`, settings a step refuses); `reach_of` sums them. `Job` holds a `Painter` (checks, the target as it
  was, its outside value, the tile grid), the selection, `E` (the target's rectangle united with the canvas) and the
  format the steps run in (a mask's grey tagged linear by `retag`: same tiles, another format).
- `Job::run` computes the canvas tiles `needed` (selected, meeting a region) that a `Done` lacks, in `bands` of
  `2 · ceil(reach / 256)` canvas tile rows (one band when whole): `run_band` cuts `E` to the band's tiles plus the
  reach, the crop's corner moved down onto `E`'s own 256-pixel tile grid so 0.33's filters cut it into the tiles
  they cut `E` into (their box sums restart per tile, ordered dithers keep their phase), runs `Pipeline::run_at`
  (add noise as if the crop sat at its place in `E`: `filter::add_noise_at`, origin 0 being `add_noise`), converts
  back if a step changed the format, and cuts out each tile; `mix` mixes a tile by the selection (a `Source`
  composite under the codes as a float grey mask, top codes then copied exactly) or gives none when nothing
  selected changes; changed tiles grow the target (`paint::grow_to`) and are written and marked. `BANDED` (tests
  only) counts crops smaller than `E`; the lib test compares bands with the whole image for every local step.
- Previews: `FilterPreview::start` checks at once (`Job::new`), keeps the `Key` (target raster and place by
  `Raster::same_storage`, selection, canvas, format) and runs `Job::run` on a thread of its own (`Shared`: cancel
  flag, done and total counts, the result under a mutex with a condvar; panics caught). `document` puts the
  computed target into a copy (`put_target`, so only those tiles are stamped); `take` gives a `Ready` that
  `History::apply_preview` hands to `exec` through `History::ready`, where `filter::filter` starts from its `Done`
  when the filter and key match, so only missing tiles are computed. `History::preview` keeps the newest preview's
  cancel flag (`previewing`) and sets the older one's. Dropping a preview cancels and joins.
- History: `Command::Filter` keeps a `Rec::Paint` (via `painted`); scripts: `filter` in `session.rs` (`id`, `mask`,
  `steps` as 0.33's step text). `doc_fix::filter` / `filter_step` / `filter_steps` (and `command`, two in 33).
- C: `src/ffi_imaging_doc_filter.rs` (`PREVIEWS` holds `Arc<FilterPreview>`, cloned out of the handle's lock so a
  wait does not hold it; `ffi_imaging_batch::pipe` is crate-wide for the pipeline handle). Python: the "filters and
  previews (2e)" part of `Document` and `FilterPreview` in `_imaging_doc.py` (`_pipeline_of`).
- Growth: a changed tile grows the target only when it reaches past its raster (`paint::grow_to` rounds a raster's
  sides out to its own tile grid whenever it is called, as painting does).
- Tests: `tests/imaging_doc_filter.rs` (`reference`: `E` built with public calls, `Pipeline::apply`, a `Source`
  composite by the selection over the canvas, top codes copied), `tests/imaging_doc_preview.rs`; the lib tests
  `doc::filter::tests`; fuzz `filter_preview`, and `session_script` with filters applied and previewed;
  `tests/ffi_imaging_doc_filter.rs`, `python/tests/test_imaging_doc_filter.py`.

## Zip archives (`compress/zip/`, 0.34 1b2a)

- `mod.rs`: the public types (`Method`, `Zip64`, `DosTime`, `Entry`, `EntryOptions`, `ZipLimits`) and the byte
  helpers shared by reading and writing (`fields` splits extra fields, `without` drops some by id, `decode_text`:
  UTF-8 flag, else a Unicode path/comment field with a matching CRC, else `cp437::decode`). The signatures and
  field ids are `pub(crate) const` (not exported to the header).
- `read.rs`: `ZipReader::new` finds the end record in the last 64 KiB + 22 bytes (from the end, the first whose
  comment fits), the ZIP64 locator and record (just before it, else at the locator's offset), computes how many
  bytes come before the archive (`shift`: where the central directory ends minus its size minus its recorded
  offset), parses the central directory, then reads every local header (`local`): a problem there is stored in the
  entry and given when its data is read; the spans (header to end of data) are sorted and checked for overlaps
  and against the central directory. `EntryReader` inflates in 64 KiB pieces with `max_output` set to the
  recorded size (a `Limit` from the inflater becomes "more data than its recorded size"), counts every byte into
  `max_total`, and checks size, CRC and a data descriptor's CRC at the end. `read` grows its buffer as data comes
  (a recorded size is only a claim).
- `write.rs`: `ZipWriter` keeps a `Rec` per entry for the central directory; the local header's ZIP64 field
  comes first among the extra fields (so `add_from` can seek to it), central ZIP64 fields hold size, compressed
  size and offset together (all three set to 0xFFFFFFFF in the fixed fields). `add_raw` drops 0x0001 (and 0x7075
  when renaming) and writes ZIP64 again as needed; it keeps a data descriptor only for encrypted entries.
  `add_from` streams through a `Deflater` (the same bytes as `deflate_with`, so the same archive as `add`).
- Text forms: `imaging/batch/text/zip.rs` (`EntryOptions::from_text`, `ZipLimits::from_text`, using the
  `read_obj` / `write_obj` of `doc.rs`). C: `src/ffi_compress.rs` (readers over `Box<dyn Read + Seek + Send>`
  with NUL-terminated names and comments; writers as `Option<ZipWriter<Vec<u8>>>`, taken by `finish`; errors
  recorded in `ZERR` for `bk_compress_error`). Python: `python/brightkiln/compress.py`.
- Tests: `tests/compress_zip.rs` has a hand builder of archives (`build`: entries with their own flags, methods,
  CRCs, sizes, extra fields, descriptors and local names, and offsets to override) for damaged and hostile cases;
  `python/tests/test_compress.py` checks against `zipfile`, `zip` and `unzip`.

## OpenRaster (`imaging/doc/ora/`, 0.34 1b2b)

- `bake.rs`: four passes over a copy of the tree (`Baker`): clipping runs drawn into one layer with
  `Document::draw_clip_run` (render.rs's `clip_result`, the `R` that `draw_clipped` blends down, so exact), tidying
  (hidden adjustments, disabled masks), masks (`multiply`, rounding; masked isolated groups drawn with
  `Document::draw_layers` first), backdrops (per isolated stack: `items` lists visible layers by path through
  pass-through groups at opacity 1 without a mask, the topmost that `needs` one decides, `below` / `above` cut the
  tree at a path, the prefix is drawn with `draw_layers` and `trim`med to its alpha's box). Baked layers drawn
  onto a transparent backdrop give back their own bytes (composite's over of an opaque or straight source onto
  nothing), which is why baking with a backdrop is exact. `hidden_in` keeps hidden layers swallowed by a bake.
- render.rs: `draw_with` (one closure per canvas region, assembled) serves `render`, `draw_layers` and
  `draw_clip_run`.
- `write.rs`: the baked tree to `data::Value` elements (top first), PNGs on a `Runner` (`OutputDepth::Sixteen` for
  16-bit documents), `mergedimage.png` RGBA unreduced without an added colour tag (so the metadata reads back
  equal), the thumbnail through `bkimage::shrink` (the `.bkimage` preview's code). `read.rs`: `stack.xml` to
  `Item`s, then the files (`Reader::file`, cached by name), then `Build` makes the layers in the document's
  format. `mod.rs`: `detect` (the spec's layout by its bytes, else the archive opened), `zerr`.
- Tests: `tests/imaging_doc_ora.rs` (round trips with `doc_fix::ora_doc` / `png_meta`, every baking against the
  document's flattened pixels, hand-made archives, limits, byte flips); `python/tests/test_imaging_ora.py`
  (`zipfile`, `ElementTree`, pyora). Fuzz: `decode_ora`, `ora_roundtrip`.

## PSD (`imaging/psd/`, `imaging/doc/psd/`, 0.34 1b3)

- `psd/parse.rs`: the layout as slices of the file with their offsets (`Span`): `header`, the colour mode data,
  `resources` (signature, id, padded Pascal name, padded data), the layer and mask section (`layer_info`: count,
  `Record`s with their channels' ids and lengths, the mask data block read as psd-tools does: rectangle, default,
  flags, then the real user mask's fields only when a -3 channel exists, then the parameters; the blending ranges,
  the name padded to 4, the tagged blocks), the global mask info and the global blocks (`Lr16` / `Lr32` hold the
  layer info in 16- and 32-bit files), and the flattened image's data. `Cur` never reads past its end. Tagged
  block lengths take 8 bytes in PSB for `long_key`s; after a block the reader skips up to 3 bytes of padding
  until a signature (layer blocks carry their padding in their length, global ones are aligned to 4). With
  `layers: false` (the flattened image) only the layer count and the global blocks are read (`File::layer_count`).
- `psd/pixels.rs`: `decode` one channel (or the first planes of the flattened image's stack, `(rows, total)`)
  to big-endian planes: raw, run-length (TIFF's `packbits` decoder, crate-shared; `fits` checks a row uses exactly
  its bytes), ZIP and ZIP with prediction (an `Inflater` into an exact buffer, then 8- or 16-bit row sums). A
  `Plane` carries `damage` (samples lost: an error unless `allow_partial`) and `soft` (data past the pixels: a
  warning unless `strict`) apart from hard errors.
- `psd/mod.rs`: `decode` (`Format::Psd`), `composite` (every colour mode; the white matte undone for RGB and
  grey), `transparency` (the layer count's sign, the merged-transparency blocks, the alpha identifiers, a file
  without layers), `meta` (ICC, resolution, EXIF, XMP; IPTC warned), `has_merged` (resource 1057).
- `doc/psd/read.rs`: records bottom up into a stack of frames (`lsct` 3 opens a group, 1 or 2 closes it with the
  group's own settings), `adjustment` maps `nvrt`, `post`, `thrs`, `levl`, `curv` (the `Crv ` extra section when
  present, it names each curve's channel) and `mixr`; `settings` takes the shared fields and the warnings;
  channels are decoded on a `Runner` (`Ctx::decode`, one record per item). `doc/psd/mod.rs` holds the blend key
  tables (both ways) and `flatten` (a file without a flattened image, for `imaging::decode`).
- `doc/psd/write.rs` (1b3b): `holds` (which steps PSD holds exactly, `grey` asking that they act on grey alike)
  is given to `ora::bake::Baker::for_psd`, whose passes then merge only clipping runs that see an unheld
  adjustment, leave out only hidden unheld ones, keep masks, and find backdrops only for unheld adjustments (and
  pass-through groups with a mask or opacity holding one); `Ctx::records` lays out records bottom first (a group:
  its `</Layer group>` divider, its layers, its own record with `lsct` 1 and its key); channels are compressed on
  a `Runner` (`encode`; run-length rows by TIFF's `pack_rows`, raw when a row's count would pass 65 535);
  `layer_info` writes the count negative (the composite's extra channel is its transparency), the records (mask
  data of 20 bytes, the default blending ranges, the Pascal name padded to 4, `luni` and the other blocks padded
  to 2) and the channels' data. 16-bit files put the layer info in `Lr16` after an empty one. `resources` writes
  version info (a real composite), resolution, ICC, EXIF, XMP and warns for the rest.
- Tests: `tests/support/psd_fix.rs` writes files part by part (compressions, PSB, `Lr16`, masks with real masks and
  parameters, tagged blocks, cuts); `tests/imaging_psd.rs`; `python/tests/test_imaging_psd.py` (psd-tools);
  fuzz `decode_psd`.

## Pipelines (`imaging/batch/`, 4g1)

- `step.rs`: `Step` and `run(step, raster, meta, &ApplyOptions)`, one arm per variant calling the public operation;
  `fo` / `ao` and the `with_base!` macro put the run's threads and cancel flag into a step's `base` options (nothing
  else changes). `Overlay::place` sizes and places an overlay; `pad_to` is `resample::crop::copy_region` (the same
  pixels as pad then crop). `MetaParts::strip` never touches `orientation`.
- `geometry.rs`: `Size::resolve` (f64, `round`, at least 1; Fit/Fill compare `a·h` with `b·w` in integers to
  pick the exact side), `Region::resolve`, `Anchor::place` (middle = `div_euclid(2)`, so negative offsets round
  down).
- `mod.rs`: `apply_at` / `apply_animated_at` return the step index (and frame) with the error, for 4g2's
  `ItemResult::step`; `step_error` makes `step i (name)[, frame f]: ...` (never for `Cancelled`, nor for errors
  before any step, index `usize::MAX`). Animations: all canvases held (`max_animation_bytes`), each step over all
  canvases in turn, so joint steps see every frame: `adjust::histogram::auto_many` / `equalize_many` (summed
  histograms; one image is exactly the old path) and `quantize_with` + `convert` with the palette (as
  `to_indexed` does); a montage would leak error diffusion and ordered dither across frames, so don't.
- `probe.rs`: `imaging::probe` over each format's own `probe` / `header` (`pnm::header` added); the
  probe_image fuzz target checks probed format and size against `decode` with `apply_orientation: false`.
- `orient.rs`: `auto_orient` = `orient(meta.orientation)`, orientation Normal, EXIF tag set to 1 (what the PNG,
  JPEG and WebP decoders do on load; TIFF clears the field).

## Batch runs (`imaging/batch/`, 4g2a)

- `input.rs`: `list(&[Input])` gives `Item`s (`Src::File` / `Bytes` / `Image` / `Anim`, name, folder part,
  `FileId`) in order; `scan` walks a folder with a stack (no recursion), sorts by the relative path's
  `as_encoded_bytes`; `file_id` is (dev, inode) on Unix, the canonical path elsewhere; `head` reads a file's start.
- `template.rs`: `Template::parse` keeps `Part`s; `fill(&Fields)` writes unknown `{width}` / `{height}` /
  `{frame}` as NUL, so the same call makes the collision key (`clean(.., key: true)`) and the final name;
  `Field::late` says which fields need the result.
- `run.rs`: `Run::plan` (per item, before any decoding: first 64 KiB, `Format::detect`, `choose` the encoder, the
  key against earlier keys, `target` for names known up front), `Run::make` (read, `probe` for animation, decode
  with `apply_orientation: false`, `apply_at` / `apply_animated_at`, encode; errors as `(step, frame, error)`),
  `Run::commit` (names filled in, `taken` final names, `target` again, `write`: temporary
  `.{name}.bktmp-{pid}-{index}-{frame}`, then `hard_link` for no-clobber or `rename` to replace, temporary
  always removed). 4g2a calls plan, make and commit in order on one thread; 4g2b keeps plan and commit on the
  calling thread in order and runs `make` on workers.
- `EncodeOptions::with_threads` (crate-private) sets an encoder's threads (TIFF, WebP, GIF's quantizer).

## Parallel batch runs (`imaging/batch/run.rs`, `sched.rs`, 4g2b)

- `Run::process_all`: planned items go into a `Sched` queue (none past the first planning failure with
  `stop_on_error`); `min(in_flight, queued)` scoped workers (`workers() == 1`: none, the calling thread makes each
  item when its turn comes, through the same `work`). The calling thread walks the items in order, waiting for
  each one's `Arrival` on an mpsc channel (later ones are parked in a slot vector), commits it (`finish` ->
  `commit`, with `taken` kept there), releases its charge and calls `emit`. Results for items never reached
  (stopped) come from a copy of the planned `ItemResult`, never from a worker, so they do not depend on timing.
- `Sched`: one mutex and condvar. `take` waits while `cap` (= workers) items are in flight, an item counting from
  take to release (commit), so workers never race ahead of a slow early item. `admit(seq, bytes)` waits for turn
  `seq` and room (`charged == 0` admits anything: an image larger than the budget alone); `pass` gives a turn up
  without charging (an item failing before its estimate); `halt` stops taking and admitting and wakes everyone.
  `Ticket` (per item) keeps the charge; `recharge` after making (bytes held for Memory / Sink, else 0).
- Estimates (`make`, before decoding): `3 x Probe::decoded_bytes` for stills, `3 x frames x canvas` (RGBA8, or
  RGBA16 when the probe's bytes per pixel is over 4) when read whole, with `sched::apng_frames` for APNG (`Probe`
  gives no count there); the whole budget when the probe fails or the count is unknown; `Input::Image` /
  `Animation` from their rasters.
- `work` wraps `make` in `catch_unwind`; `stage` writes folder outputs to `.bktmp-{pid}-{run}-{index}-{k}` in the
  output root (`RUNS` counts runs in the process, so two runs into one folder never share names); `place` links
  or renames into the final folder at commit, copying beside the target first if that fails (another disk).
  Temporary files are removed after every commit, and for every arrival thrown away (including those drained
  from the channel after the workers are joined).
- Panics: `Step::Custom`'s arm in `step.rs` catches (`panicked: ...`, so `step_error` adds the step); the sink and
  `on_item` calls are wrapped in `run.rs`. `sched::panic_message` reads `&str` / `String` payloads.
- With stop_on_error, items already in flight when the failure is committed run to the end (only cancel stops
  their operations): at most `in_flight` items of wasted work.

## The text form (`imaging/batch/text/`, 4g3)

- `io.rs`: `Ctx` (the path as `Seg`s, the first error, `Dir::Read(ReadEnv)` with base, files function, open
  options and the `Sources` being filled, or `Dir::Write(WriteEnv)` with base and the sources to look up); the
  `Text` trait (`get` from a node, `put` as a `data::Value`, `same` bit for bit) for primitives, arrays, pairs,
  `Vec`, `PathBuf` (joined on read, `relative` on write), `Picture` (an image by path, decoded once per path and
  recorded) and `FileBytes`. `Obj` visits a struct's fields with the same code both ways: `opt` (left out when
  `same` as the default), `req`, `some` (`Option`), `pick` (exactly one of several keys), `check` / `check_all`
  (a range check, the error at the key's node on read, at the path on write), `finish` (unknown and repeated
  keys). `text_struct!` makes `Text` from a field visitor over the type's `Default`; `text_names!` for unit
  enums; `variant` / `payload` / `put_one` for name-or-one-key-object enums.
- `steps.rs`: one visitor per options type and `step_fields` over every `Step` (`blank(name)` makes the variant
  with defaults, then the same visitor reads it). Range checks copy the operations' conditions and messages;
  shared ones are reused (`filter::window_check` = `Window::check`, split out of `Window::new`; `Level::valid`,
  `Curve::valid`, `Kernel::new` / `separable` / `with_anchor`, `PixelFormat::validate`, `tiff::check_options`).
  The lib test `refused_values_fail_when_run_too` keeps them no stricter than the operations: add a case for
  each new check.
- `batch.rs`: inputs, outputs, `OutputFormat` (`FormatMap` for `by_input`), every encoder's options (GIF's
  quantizer compared with the GIF default), `OpenOptions`; `open` is read first so the steps' pictures decode
  with it (page 0).
- `mod.rs`: the public API, `Sources` (matched by `Raster::same_storage`: every tile `Arc::ptr_eq`), the header
  check, and the layout (`inline` when it fits in 100 columns, arrays directly under the root always broken).
- Adding a `Step` variant fails to compile in `variant_index` (lib tests) until it has samples there and a name
  in `STEP_NAMES`, `blank` and `step_fields`. `STEP_NAMES` follows the variants' order (5c1 added its steps after
  `quantize`, before `meta`); C and Python list the steps from it, so a new step also needs a case in the 5c
  `STEPS` lists and in Python's `_STEPS`.

## The imaging C API (`src/ffi_imaging.rs`, 5a1)

- Handles are `ffi_ecs::add` / `find` / `free` table entries (`RASTERS`, `METAS`, `CONTROLS`). A call clones a
  raster out under its lock (`raster(h)`: tiles shared, so a moment) and works on the clone; only the mutating calls
  (`write`, `set_pixel`, `fill`, `set_palette`) hold the lock while they work (`with_raster`).
- `irun` wraps every body: it clears the data error (`ffi_data::clear_err`) and the imaging error, and catches
  panics. Frees use `free_keep` instead (no clearing; 5d1), as Python's `__del__` may free between a failing call
  and the reading of its error. `ierr(ImagingError)` maps the kind to the return code and records kind and offset for `bk_img_error`;
  `terr(DataError)` records `BK_IMG_E_TEXT` and the data error (`ffi_data::derr`), so `bk_data_error_*` place it;
  `bad(msg)` is an `ImagingError::invalid` (kind `BK_IMG_E_INVALID`). Argument errors through `fail` (null, dead
  handles) leave the kind `BK_IMG_E_NONE`.
- `ctl(h)` gives the control's threads and flag, and fails with `Cancelled` when the flag is already set. Threads go
  to `OpenOptions::threads`, `EncodeOptions::with_threads` and `ConvertOptions::threads`, never through the text.
- `format_num` / `format_in`: `BK_IMG_FORMAT_*` is the index in `Format::all()` plus 1 (0 is no format).
- Later sub-pieces reuse `pixel_format`, `pixel_format_c`, `format_num`, `format_in`, `ierr`, `terr` (crate-private)
  from their own `src/ffi_imaging_*.rs` files.

## Animations, pages and entries in C (`src/ffi_imaging_anim.rs`, 5b)

- `ANIMS` holds `AnimatedRaster`s; `anim(h)` clones one out (frames share tiles). Frame calls copy the raster
  handle's raster in and give new raster handles out; `bk_img_anim_set_frame` with a null raster keeps the frame's
  pixels.
- `bk_img_anim_canvases` makes every canvas before it hands out any handle, so an error or a cancel leaves none;
  it checks `cap` first. `bk_img_anim_compose` is `compose_frame` (replays from frame 0).
- `bk_img_tiff_encode_pages` takes only `{"tiff": ...}` encoding text (or none: the TIFF defaults) and applies the
  control's threads through `EncodeOptions::with_threads`.
- Entries are inserted at an index (the count appends), so C and Python can rebuild a list in order.
  `bk_img_meta_insert_chunk` wants four ASCII letters; `bk_img_meta_insert_segment` wants APP0 to APP15 and at most
  65 533 bytes; everything else (Latin-1 range, key length) is the encoders' to check, as in Rust.

## Python imaging (`python/brightkiln/imaging.py`, 5a2)

- `_sig` sets every `bk_img_*` signature; `_check` turns codes into exceptions: kind `BK_IMG_E_TEXT` becomes
  `data.DataError` (from `bk_data_error_*`), the other kinds the `ImagingError` subclass with `offset`.
- `_text(options)` is `json.dumps` with `allow_nan=False`: keyword arguments are the text's keys as given, so new
  option keys need no Python change. `_encode_text` writes `"qoi"` / `"pnm"` / `"pfm"` as names when no options
  are given, else `{key: options}`.
- `_buffer(data)` gives a pointer without copying for `bytes`, writable buffers (`from_buffer`) and contiguous numpy
  arrays; read-only or strided memoryviews are copied once. Rasters, metas and controls free their handle in
  `__del__` (`Raster.close` frees early).
- Later sub-pieces add their classes to this module (or `imaging_*.py` beside it) and their tests beside
  `test_imaging.py`; `examples/imaging_ffi_reference.rs` grows a section per sub-piece for `test_imaging_rust.py`.

## Operations in C and Python (`src/ffi_imaging_ops.rs`, 5c1)

- `bk_img_apply` reads one step with `Step::from_text` (pictures from a copy of the `BkImgSources` handle; files
  through `sources_only()`, whose file function always fails with the name, so one-off calls never read disk) and
  runs it with `batch::run_step` (`step::run`, re-exported crate-private) and an `ApplyOptions` of the control's
  threads and flag: no `step 0 (name): ` prefix (that is `Pipeline::apply`'s), so the error is the operation's.
  Results come as `BkImgImage { raster, meta }` (two new handles), which keeps `bk_img_apply` at 7 arguments.
- `SOURCES` holds `batch::Sources`; `ffi_imaging_ops::sources(h)` (null: none) and `step_text` are for 5c2 and 5d.
  `Sources::image` replaces what a name held, so adding twice keeps one entry.
- Cancelling inside convert and quantize: `Raster::convert_on(fmt, opts, &Runner)` (tiles through `Runner::items`,
  which checks the flag; error diffusion checks it per row), `Raster::to_indexed_on`, `quantize::quantize_raster_on`
  and `quantize_on` (between images, refinement passes and before the ordering); the public calls go through them
  with `Runner::new(threads)` (no flag), so their bytes are unchanged. `ApplyOptions::runner()` gives the run's
  runner; step and animated-quantize paths use it.
- Python: `_STEPS` (checked against `bk_img_step_name` by `test_imaging_ops.py`) makes a `Raster` method per step
  but `convert` (5a's) and `meta`; `_Pictures.walk` turns every `Raster` / bytes value in the options into a
  source named `@0`, `@1`, ... (a sources handle made only when needed, freed after the call).
- `tests/ffi_imaging_ops.rs` and `examples/imaging_ffi_reference.rs` (`operations`) hold the same `STEPS` list (one
  text per step name, pictures `logo`, `mask`, `grey`, bytes `icc`); add a case to both for a new step.

## Two images and data out in C and Python (`src/ffi_imaging_data.rs`, 5c2)

- Option text through crate-private `batch::text_options` functions (`blend_from_text`, `composite_from_text(text,
  &mut Sources)`, `histogram_from_text`, `edges_from_text`, `auto_levels_from_text`, `quantize_from_text` and their
  `_to_text`), each over the step visitor of the same keys (`steps::composite`, `detect_edges`, `auto_levels`,
  `quantize_step`, made `pub(crate)`); `options::read_in` / `write_in` read and write pictures through `Sources`,
  and `no_files` names the missing picture (one-off calls never read files).
- `HISTS` holds `adjust::Histogram`s; `bk_img_histogram_bins` uses `ffi_collide::list` (count with `cap` 0).
  Auto settings and other text out come back as `bk_buffer` bytes (one computation, no second call for the
  length). `bk_img_quantize` is `quantize_on` over the rasters converted to RGBA8 on the control's runner, which is
  `quantize` for one raster and the quantize step's palette for an animation's frames.
- `fuzz/fuzz_targets/imaging_ffi_calls.rs`: a byte picks a call on a pool of at most 8 rasters (results over 4 096
  pixels are freed at once); each result is compared with the public Rust call (steps through `Pipeline::apply`
  with its `step 0 (name): ` prefix taken off).

## Pipelines and batch runs in C (`src/ffi_imaging_batch.rs`, 5d1)

- `PIPES`, `BATCHES`, `REPORTS` (a `Held`: the report and its error and path texts made once, so the pointers in
  `BkImgItem` / `BkImgOutput` stay put while the handle lives). Every call clones its pipeline or batch out of the
  table first, so a batch run holds no lock while it runs and callbacks may call any `bk_` function.
- Reading with sources: `read_with` takes `(OpenOptions, Sources)`; `Pipeline::from_text_in` / `load_in` and
  `Batch::from_text_in` / `load_in` (crate-private) seed the sources (pictures by name first, then files).
  `Sources::take_from` copies one entry (`bk_img_pipeline_insert_step` records the names its step used).
- Custom steps: `CStep` (the C `run`, `release` and `user`; `Send` + `Sync` by the caller's contract; `Drop` calls
  `release`, so it runs once when the last `Arc` held by a pipeline, batch or clone goes). Each call makes a
  raster and metadata handle, calls `run`, takes the result's handles out of the tables (null: the inputs), frees
  what is left, and turns a non-zero return into the error `bk_img_set_error` left in `STEP_ERR` (thread-local)
  or "the custom step returned N".
- `bk_img_batch_run`: `RunOptions` from text, threads and the cancel flag and `Progress` from the control
  (`ffi_imaging::ctl_progress`; a control now holds an `Arc<Progress>`); `on_item` wraps the C function (`User`
  carries the pointer; the closure calls `u.ptr()` so it captures the `Send` wrapper, not the bare pointer).
- `Report::value(base)` builds `to_data`'s tree (no base) or the `brightkiln_report` document (header,
  `error_kind`, paths through `io::relative`), laid out with `text::layout`.

## Pipelines and batch runs in Python (`python/brightkiln/imaging.py`, 5d2)

- `_custom(fn, name)` makes the `BkImgCustomStep`: ctypes `run` and `release` callbacks kept in `_HELD` (a key per
  step) until the library calls `release`, so clones in other pipelines and batches keep them alive. `run` clones
  the input handles into its own `Raster` / `Meta` (the library frees its handles after the call) and clones the
  results' handles into the out struct; any exception goes to `bk_img_set_error` (an `ImagingError` keeps its kind,
  others are invalid with `Type: message`).
- `Batch.run` passes `on_item` as a `_ON_ITEM_FN` (null `_ON_ITEM_FN()` for none); an exception in it is kept and
  the run cancelled through the return value, then raised with `.report`. `Report._adopt` reads everything once
  (taking memory outputs' bytes), so the Python objects need no further C calls.

## The imaging docs (6a)

- `docs/imaging.md` is the guide for all three languages (as `docs/audio.md` is for sound): each section explains
  an idea once and shows it in Rust, Python and C; `docs/c-api.md`'s imaging section keeps only what is C's own
  (handles, bytes, text out, the error record, controls, callbacks, report lifetimes) above the reference list;
  `docs/reference.md`'s `imaging` section names every Python name. A new public Python name needs a line there
  (`test_docs.py` checks `imaging.__all__`, the classes' members and that records have written docstrings), a new
  `bk_img_` function a name in the reference list.

## The image_lab demo (6b)

- `demos/imaging/image_lab.rs` has `pub fn run(out, threads) -> Result<Vec<String>, String>` beside `main`, so
  `tests/image_lab.rs` includes it with `#[path]` (`#[allow(dead_code)]` on the module for `main` and `usage`).
  A change to what one demo does must be made in all three: `test_image_lab.py` compares every file (but
  `cancelled/`) and the file list (`FILES`).

## Option text on its own (`imaging/batch/text/options.rs`, 5a1)

- `read(text, f)` / `write(f)` run a `Text` value or an object visitor at the root, with no files (a visitor that
  asks for one gets an error) and no base folder; `write` gives `inline` JSON (one line). `read_obj` / `write_obj`
  take a field visitor (`batch::open_options` plus `apply_orientation`, `steps::convert_options`).
- `EncodeOptions` uses its `Text` impl (the `output_format` value). `ComposeOptions` (5b) is an object visitor with
  `text_names!` for `ComposeBackground` (`transparent`, `file_colour`) and `OverMath` (`exact`, `libwebp`). Later
  option types (steps, run options) are added the same way, and to the `options_text` fuzz target (kind = first
  byte modulo the number of kinds; 5c1 added kind 4, one step).

## Animations (`imaging/anim.rs`, 4f1)

- `AnimatedRaster` (canvas, `frames: Vec<AnimFrame>`, `plays` with 0 forever, `background`, `still`, `meta`);
  `AnimFrame` (raster in any format, `x`, `y`, `Delay { num, den }` with den 0 = 100, `Dispose`, `Blend`). Frames
  are kept as stored; `canvases(&ComposeOptions)` composes one canvas at a time (RGBA8 or RGBA16, transparent or
  the file's background, `OverMath::Exact` or `Libwebp`), holding one saved rectangle for `Previous`.
  `compose_frame`, `from_canvases(pictures, crop)`, `validate`, `still_image`.
- `frame_rgba8` / `frame_pixels`: a frame as RGBA bytes, with a palette fast path (test counter `INDEXED_FAST`);
  indices past a palette are clear. `over8` (rounded exact), `over8_libwebp` (libwebp's
  `BlendPixelRowNonPremult`, opaque pixels kept), `over16`. `changed(a, b)` (crate-private) is the rectangle
  that differs between two pictures.
- `OverMath::Libwebp` (4f2) also follows libwebp's `WebPAnimDecoderGetNext` (`demux/anim_decode.c`): a key frame
  (the first; a whole-canvas frame without alpha or drawn with `Source`; or one after a frame cleared to the
  background that covered the canvas or was itself a key frame) is not blended, and after a cleared frame the
  pixels inside its rectangle are not blended either (8-bit canvases on the transparent background only). Without
  this, a half-clear pixel over the clear canvas came out one level lower than libwebp's.
- `Limits::max_frames` and `max_animation_bytes` (decoded frame bytes as stored), checked with
  `Limits::check_frame(frames, total, bytes)`.
- `file.rs`: `decode_animated` / `open_animated` (GIF, PNG and WebP every frame, other formats one frame),
  `encode_animated` / `save_animated` (GIF, PNG, WebP; others take one frame as its canvas), `Format::can_animate`.

## APNG (`imaging/png/apng_dec.rs`, `apng_enc.rs`, 4f2)

- Reading is inside the streaming `PngDecoder` (`new_animated`, `finish_animated`; child module `decode::apng`):
  `acTL` / `fcTL` / `fdAT` arrive through the ancillary-chunk path (CRC already checked, bodies buffered under
  `max_chunk`); each frame after the default image gets its own `Rows` from `make_rows(w, h)` (the default image's
  layout: IHDR colour type, depth, interlacing, palette, tRNS key) and is fed the `fdAT` data as it comes; the
  frame ends at the next `fcTL` or at the end (`end_frame`: cut to the canvas, damage stops the animation).
  `png::decode_animated` builds the `AnimatedRaster` (default image as frame 0 or `still`, Previous on frame 0 as
  Background, `acTL` count against the frames seen). Plain `decode` is unchanged (it never sets `anim`).
- Writing reuses the still encoder, split for it into `write_head` (signature to the last chunk before IDAT, with
  an extra chunk after IHDR) and `rows_into` (filtered, compressed rows of one image into a sink); `choose` takes
  several rasters, so reduction (palette, grey, key, depth) is judged over every frame together (`raw_total`
  counts the palette once). `apng_enc.rs`: `unify` (one space, then one palette by `merge` or one widened mode and
  depth), frame 0 widened from `compose_frame(0)` when it is the default image and does not cover the canvas,
  `fraction` (delays to 16-bit parts: exact, reduced, or nearest by continued fractions), `Compression::Small` per
  frame with the plan of the smaller total.
- Reference behaviour (4f2 corpus): apngdis 2.9 matches our transparent-background canvases on every frame,
  exactly, except where partly transparent pixels are blended over others (its own rounding, within 1 for one
  blend, more when blends build up over noise frames). Pillow 12.3 draws `blend_op` OVER with paste-with-mask
  (partial alpha comes out squared: 140 over clear gives 77), so it is a reference only for frames without partly
  clear pixels drawn over; it also paints disposed areas opaque black in files whose IHDR has no alpha.

## Animated WebP (`imaging/webp/anim.rs`, 4f2)

- `parse` keeps every `ANMF` chunk (`File::anmf`, only for animated files) and the first `ANIM` chunk with a count
  (no new warnings in `decode`). `frame` reads one `ANMF` into an `AnimFrame` through the still paths (`lossless` /
  `lossy` with a one-frame `File`); a VP8L frame is RGBA when its hint or the VP8X alpha flag says so.
- The writer: `vp8l_stream` (split out of `encode_file`, output unchanged) per frame, `meta_chunks` for ICCP /
  EXIF / XMP. `direct` keeps the frames, widening odd offsets with `widen` (clear pixels for Over, the canvas
  before the frame for Source, which needs the composed canvases, built only when an offset is odd); it gives up
  (`None`) on Previous after frame 0, or when a widened frame is cleared over pixels that were not transparent
  black; then `composed` writes each canvas's changed rectangle (`changed`), Source and None, widened from the
  canvas before it. WebP's loop count is the number of plays (gif2webp adds one to GIF's).
- 4j1: wherever the writer composes (`composed`, and `direct`'s canvases for widening `Source` frames) it uses
  `libwebp()` (`OverMath::Libwebp`), so its files play in libwebp as the animation composed with `Libwebp`,
  whichever path was taken. `direct` first builds the frames as written (`written`: widened, Previous on frame 0
  as Background) and, when any frame has alpha, `plays_the_same` composes both with `Libwebp` and compares them
  (RGB under alpha 0 not counted); a difference sends the animation to `composed`. libwebp's key-frame rule
  reads the frames as written, so widening a cleared frame to cover the canvas, or Previous on frame 0 becoming
  Background, can stop it blending the next frame. Two extra compositions, only for animations with alpha.
- Reference behaviour: with `OverMath::Libwebp` our canvases match `anim_dump` (webp 1.3.2) and Pillow 12.3 on
  every frame of the 4f2 corpus (img2webp lossless / lossy / mixed / min_size, gif2webp over Pillow GIFs,
  webpmux-assembled files with mixed lossless and lossy frames, offsets, dispose and blend bits) and of our
  encoder's output.

## Frame layout (`imaging/layout.rs`, 4j3)

- `FrameLayout` (`Optimized`, the default; `AsGiven`) on `png::EncodeOptions` (4j3a) and
  `webp::EncodeOptions` (4j3b); text form `"frame_layout": "optimized" | "as_given"`. `Lookup` (layout.rs): RGBA
  to palette index in an open-addressing table of 1 024 slots.
- `rebuild(p, &Rules, &mut impl Target)`: `p` is the animation as the writer would write it (one format; APNG:
  after `prepare` and `unify`, frame 0 already widened). It composes `p`'s canvases once (`Exact`, 8- or 16-bit)
  and keeps two canvases besides the target: the canvas after the last frame chosen (`cur`) and before it was
  drawn (`before`, for Previous). For each frame after the first: the states after each disposal of the frame
  before (None, Background, Previous when `Rules::previous` and not after frame 0), then candidates in tie order:
  the frame as given (drawn on a state, compared with the target; the frame's own disposal tried first), then per
  state the rectangle that differs (`Canvas::diff`, both-clear pixels equal; snapped to even offsets with
  `Rules::even`) as `Source`, and as `Over` with unchanged pixels clear (`Rules::over`, every changed pixel
  opaque). `Target::fit` makes canvas pixels into the format (or refuses), `Target::estimate` ranks them; identical
  rasters are estimated once; strict `<` keeps the first on a tie. A frame with no candidate (a dead end) or every
  frame chosen as given gives `None`: the writer writes the frames as given. The last frame keeps its disposal.
- Test switches (lib tests only): `CHOSEN` (kinds: as given, Source, Over, 1 x 1), `WORST` (largest estimate,
  never the frame as given), `DEAD_ENDS`, `ALL_GIVEN`, `NARROW`, `UNESTIMATED`.
- 4k4c: the rebuild works inside rectangles. `Canvases::step` lends the composed canvas (no raster made); `target`
  copies only the rectangles the given frames change (the frame before's, for its disposal, and this one's).
  `cur` always shows the canvas before (equal under "both clear"), so every state and the target differ from it
  only inside `r` (that rectangle and the previous chosen frame's): `Board::diff_in` / `equal_in` look there, and
  give the whole-canvas answer (lib tests assert it on every call). States and candidates are drawn on one
  scratch canvas and taken back (`apply`: the disposal; `reset`: copy back from `cur`); `before` keeps only the
  chosen frame's rectangle. A frame whose candidates are all one raster is chosen without an estimate.
- 4k4c2 (WebP): writing the frames as given after the rebuilt animation reuses the rebuilt frames' chunks
  (`Memo`, by frame index) where `same_frame` holds: the same raster, or 8-bit sRGB RGB and RGBA of the same
  pixels (the encoders read both alike; a lib test checks it). Frames at odd offsets come out of the rebuild as
  the widened frames written as given, so this second pass no longer encodes them again (test counter `REUSED`).
- APNG (`apng_enc.rs`): `prepared` (checks, images in the order written, `prepare`, `unify`) and `write(anim,
  &Prepared, o, cap)` (the old body, bytes unchanged; `None` once the output passes `cap`) split the old writer.
  `optimized` builds the rebuild's input from the prepared images (sRGB only: other spaces compose converted) with
  `Apng` as the `Target` (exact lookups into the shared palette through `Lookup`, an open-addressing table of
  1 024 slots, since a `HashMap` per pixel cost the art bench 0.3 s; a clear pixel to the first clear entry;
  `Rgb` / `Grey` refuse clear pixels, grey modes need equal channels; estimate: `stream` with `direct_plan`,
  `Filter::Adaptive`, DEFLATE level 1). `encode_animated` writes the rebuilt file, then the frames as given with
  the cap at its length, and keeps the as-given file only when strictly smaller (test counters `STOPPED`,
  `AS_GIVEN_SMALLER`).
- WebP (`webp/anim.rs`, 4j3b): `Rules { even, libwebp, crop_first }`, no Previous. `rebuild` then draws every
  candidate as libwebp does (`how`: a key frame, the first or a whole-canvas frame without alpha or replacing, or
  one after a cleared frame that covered the canvas or was a key frame itself, is drawn without blending; after
  a cleared frame, pixels inside its rectangle are not blended) and keeps it only when it gives the canvas; frame 0
  is rebuilt too (cropped); a frame as given at an odd offset is not a candidate. `Webp` as the `Target`: indices
  into the frames' one shared palette when every pixel is there, else RGB (all opaque) or RGBA; refuses frames
  over 16 383 on a side; estimates by `vp8l_stream` at effort 0 or `vp8_stream` at lossy effort 0, the smaller of
  the frame's kinds; `over_ok` is false for lossy frames whose alpha quality is under 100. `optimized` allows
  `Over` only when the frames as given already set the file's alpha flag (a pixel not opaque, or frame 0 not
  covering the canvas), then compares the rebuilt animation with `plays_the_same` (test counter `GUARD`).
  `encode_animated`: `direct` / `composed` take a `Cap` (stream bytes plus 24 per frame) and stop once past it;
  `container` writes the file. The rebuilt animation goes through `direct`.
- Cross-checks (4j3a corpus, 41 inputs and each as whole canvases, 7 option sets): as given byte for byte the same
  as 4j2b2 (588 files); optimized 40.8% of the as-given bytes in total, canvases equal to the as-given file's on
  every file; apngdis and Pillow show the input's canvases, or exactly what they show for the as-given file
  where their own blending differs (apngdis within 1 for partly clear pixels drawn over, Pillow's squared alpha
  and black disposal in files without alpha). Rebuilt `Over` frames blend only opaque pixels, so every player
  agrees on them.
- 4j3b corpus (the same inputs, 6 WebP option sets: effort 6, 0, 3 exact, lossy q75, `Smaller`, lossy with alpha
  quality 50): WebP as given and APNG optimized byte for byte as in 4j3a (1 092 files); optimized WebP 40% of the
  as-given bytes for lossless frames, 60% for lossy; anim_dump and Pillow give exactly the input's canvases on all
  920 lossless frames.

## GIF (`imaging/gif/`, 4f1)

- `mod.rs`: `parse(bytes, opts, Pass)` walks the blocks once (`Count`: count images; `First`: decode the first,
  count the rest; `All`); `Blocks` reads LZW codes across sub-blocks; `chain_end` / `chain_data` walk sub-block
  chains. Frames stay indexed with their table, padded with opaque black only up to the largest index used, the
  transparent index as alpha 0; disposal 2/3 map to `Background`/`Previous`, everything is `Blend::Over`. Damage:
  a damaged first frame is an error (`allow_partial` keeps it), a later one ends the animation with a warning.
  `decode` places the first frame on the screen (indexed with a clear fill when it can, else RGBA8).
- `encode.rs`: frames are cut to binary alpha (`prep`), one global palette from all frames (`quantize_with`; an
  indexed palette shared by every frame is kept as it is, with its indices), `Tables::Auto` gives a frame an exact
  local table when the global one is not exact for it or when that is smaller; colours already in a table are
  mapped exactly, others with the dither laid on canvas coordinates. `needs_canvases` checks on transparency masks
  whether a `Blend::Source` frame clears what GIF would keep; then the composed canvases are written instead (full
  frames, disposed to background). The transparent index is written whenever the table has a clear entry.
- Reference behaviour (4f1 corpus): our transparent-background canvases match Pillow 12.3's frames (RGB zeroed
  under alpha 0) on every frame of gifsicle- and Pillow-made files; Pillow paints disposal 2 with the background
  colour only in files without transparency, so `ComposeBackground::FileColour` is not what Pillow does there.

## The JPEG encoder (`imaging/jpeg/encode.rs`, `entropy.rs`, 4h)

- `encode.rs`: `check_options` (shared with the text form), `tables` (annex K scaled the IJG way), `source` (alpha
  flattened / dropped / refused by hand at 8 bits, then `convert` to GREY8, RGB8 or CMYK8), `layout` (components:
  ids 1.. or 'R' 'G' 'B', sampling, table 0 luma / 1 chroma, `bw`/`bh` blocks as stored in whole MCUs, `cw`/`ch`
  blocks a one-component scan covers), `coefficients` (bands of `64 / (8 * vmax)` MCU rows through
  `Runner::items`: rows replicated past the edges to whole MCUs, full-size planes, rounded box averages for chroma,
  `fdct` then `quantize` into zigzag order, coefficients kept as `[i16; 64]` per block), `scans` (sequential, or
  libjpeg's simple progression), `walk` (one scan's blocks in order with restarts, into any `Sink`), `metadata`.
- The FDCT is a separable matrix DCT with 13-bit basis values (`BASIS`), the row pass rounded to 4 extra bits,
  output times 2^17; `quantize` rounds `|f| / (q * 2^17)` and clamps to 1023.
- Colour: Y = (19595 R + 38470 G + 7471 B + 2^15) >> 16; Cb and Cr with 32768-sum weights and `+ 128 << 16 +
  32767` (neutral grey exact, no 256). CMYK samples are stored inverted (Adobe); YCCK holds the YCbCr of the ink
  itself (the complement of the stored samples, as libjpeg converts), K inverted.
- `entropy.rs`: `Sink` (`Counter` counts, `Writer` writes with byte stuffing and RST markers), `Table::optimal`
  (annex K.2 with the reserved symbol, ties to the larger symbol, K.3 length limit), `State::block` for the four
  scan kinds (AC refinement buffers correction bits per block and per end-of-band run, written out at 32 767 runs
  or 937 pending bits, as libjpeg does). With `optimize` each scan is walked twice (count, then write); DHT before
  each scan with only the tables it uses; DRI written whenever the interval changes (Rows counts MCUs per row, or
  blocks per row in one-component scans).
- Reference behaviour (4h): against Pillow 12.3 (libjpeg-turbo) at the same quality, subsampling and progression
  with optimized tables, our files are 0.99 to 1.03 times the size with the same PSNR (within 0.06 dB); Pillow
  decodes them within 3 levels of our decoder (4:1:1 differs more: libjpeg-turbo repeats chroma samples there).

## 12-bit JPEG writing (`jpeg/encode.rs`, 4k2a)

- `coefficients::<T: Sample>`: `u8` for 8-bit frames, `u16` for 12-bit ones (`Sample::read` rounds the 16-bit
  source channel to 12 bits, `(v * 4095 + 32767) / 65535`, which gives back the decoder's widened values exactly);
  the colour conversion runs on `u32` samples with the precision's mid value (`luma_w`, `cb_w`, `cr_w`; the same
  arithmetic as before at 8 bits, so 8-bit files are unchanged). `source16` is `source` at 16 bits (alpha flattened
  with 16-bit rounding over the fill colour times 257). 12-bit blocks go through `fdct_wide` (the rows as `fdct`,
  the columns in `i64`, since `8 * 128 K * 4017` passes `i32`) and `quantize_wide` (AC kept to 16 383, DC to
  16 384). `Frame::precision` goes into SOF; 12-bit sequential files are SOF1. `scaled` keeps values up to
  32 767 at 12 bits; `dqt` writes a table with a value over 255 as 16-bit (Pq 1). `optimize` is forced at 12 bits.
- Reference behaviour (4k2a): libjpeg-turbo 3.2.1 (imagecodecs' `jpeg8`) decodes our 12-bit files within 1 to 4
  of 4 095 of our decoder; at the same quality and subsampling with optimized tables our files are 0.997 to 1.003
  times its size with the same PSNR (within 0.02 dB).

## Lossless JPEG writing (`jpeg/encode_ll.rs`, 4k2b)

- `encode` (called from `encode::encode` when `lossless` is set): the colour (grey, CMYK or RGB by default), the
  precision (the raster's 8 or 16 bits by default), `planes` (the samples through `encode::source`, 8 or 16-bit,
  rounded to the precision by `reduce`, which gives back exactly the samples the decoder widens, at every precision
  from 2 to 16; CMYK inverted as with an Adobe segment; shifted by the point transform), then `walk` twice (counts,
  then the data): the prediction exactly as `decode::ll_mcu` (half the range for the first sample of the scan and of
  each interval, the left sample for the rest of that row, the sample above for the first column), differences
  modulo 2^16 in -32 768..=32 767 (size 16 for -32 768, no extra bits). One optimized table per component (DHT ids
  0 to 3), components 'R' 'G' 'B' for RGB, 1.. otherwise, Tq 0. Restart intervals must be whole rows (the standard's
  rule; libjpeg-turbo refuses others; our decoder reads both).
- Reference behaviour (4k2b): libjpeg-turbo 3.2.1 (imagecodecs' `jpeg8`) decodes every file exactly as our decoder,
  as does `jpegsof3` (which reads no restart markers); sizes 0.99 to 1.01 times libjpeg-turbo's with the same
  predictor.

## Arithmetic-coded JPEG writing (`jpeg/arith_enc.rs`, 4k3a)

- `ArithWriter`: the encoder registers of the standard's annex D (`c` a 28-bit window with the byte forming above
  bit 19 and its carry at bit 27, `a` the interval, `ct` 11 at the start), the decoder's `TRANS` table
  (`arith::TRANS`, now crate-visible), conditional exchange for both decisions, byte output that holds the last
  byte and any 0xFF bytes after it for a carry and holds zero bytes until something else follows (so trailing
  zeros before a marker are dropped), `finish` (the value in the final interval with the most trailing zeros, the
  last bytes unless zero; then a fresh coder and every bin at 0, for the next scan or restart interval). The models
  mirror `arith.rs` / `decode.rs` call for call: `dc_diff` (S0 + context, sign, magnitude in X / M bins from 20),
  `ac_first` (EOB, zero run, fixed sign, the AC magnitude's extra decision at the same bin, X bins at 189 up to Kx
  5 and 217 past it), `ac_refine` (EOB only past the last coefficient already non-zero from index 1, as the decoder
  finds it; correction bits at +2), `ll_diff` (contexts from the left and upper classes in the same interval).
- `encode::walk_arith` codes a scan's units as `walk` orders them (restart markers after `finish`, predictions and
  contexts reset); `encode_ll::diffs` gives the lossless differences once for both `walk` (Huffman) and
  `walk_arith`. SOF9 / SOF10 / SOF11, no DHT, no DAC; `optimize` is not used.
- Reference behaviour (4k3a): for pictures of whole MCUs, the scan data of every 8-bit file (sequential,
  progressive, restarts, YCCK, quality 100; 45 files) is byte for byte that of `jpegtran -arithmetic` (with
  `-progressive`, `-restart nB`) on our Huffman file; djpeg and Pillow decode them as the Huffman twins, and
  libjpeg-turbo 3 the 12-bit ones. 4 to 9% smaller than optimized Huffman files at 8 bits (restart intervals of a
  few MCUs cost 6 to 8% more), 22 to 33% smaller for 16-bit lossless.

## Scan scripts and extended XMP (`jpeg/encode.rs`, `jpeg/meta.rs`, `imaging/md5.rs`, 4k3b)

- `ScanScript` is `Copy` (32 `Scan`s and a length: more would make `imaging::EncodeOptions::Jpeg` trip clippy's
  `large_enum_variant`, 488 bytes against TIFF's 176 at 64) so `EncodeOptions` keeps working with struct update syntax
  (`..o`) in callers that reuse `o`; `Scan::components` is a bit mask. `encode::script` checks a script against
  the frame (G.1.1.1, per component and coefficient the lowest bit sent so far) and for completeness, and turns it
  into the encoder's own `ScanJob`s (the internal `Scan` struct was renamed); errors say `scan N`.
- `jpeg::meta`: `XMP_EXT_ID` / `XMP_EXT_KEY` / `XMP_EXT_HEAD`, `extended_guid` (attribute or element form of
  `xmpNote:HasExtendedXMP`, 32 hex digits), `assemble_extended` (chunks of one GUID and full length, sorted by
  offset, covering it exactly, MD5 equal, UTF-8). The decoder runs it in `finish` and drops the segments it used
  from `jpeg_segments`; anything else leaves the segments raw, as before. The writer (`metadata`): a packet that
  fits is one segment as before; a longer one goes whole (`unwrapped`: without its `<?xpacket ...?>` lines) into
  chunks of up to 65 458 bytes under a `minimal_xmp` main packet; an extended entry is written as given with the
  main packet's GUID set to its MD5. Raw extended chunks in `jpeg_segments` are skipped when extended XMP is written.
- `md5::digest` / `hex_upper`: RFC 1321 with its table as literals (no floating point at run time).
- Reference behaviour (4k3c): Thomas Richter's libjpeg, the JPEG committee's reference implementation (pip
  `pylibjpeg-libjpeg` 2.5.0), decodes every arithmetic-coded lossless file of a sweep (all predictors, point
  transforms 0 to 3, precisions 2 to 16, grey, RGB and CMYK, every restart setting, 16-bit noise; 315 files) to
  exactly the samples it gives for the Huffman twin, and every arithmetic DCT file (24, 8 and 12-bit, sequential
  and progressive, restarts) to the twin's pixels; libjpeg-turbo gives exactly the expected samples for all 315
  Huffman files. With a point transform the reference starts each prediction from 2^(P - 1), not the standard's
  2^(P - Pt - 1) (H.1.2.1), which libjpeg-turbo and our decoder use: its output differs for such files in either
  coding alike, so the comparison is twin against twin.
- Reference behaviour (4k3b): `jpegtran -scans` with the same script gives our scan data byte for byte (Huffman
  with `-optimize`, and arithmetic); exiftool reads our extended XMP whole (`-validate` OK, 3 000 keywords).

## TIFF JPEG writing (`tiff/encode.rs`, `jpeg::Page`, 4k1)

- `jpeg/encode.rs`: `coefficients` takes a `Region` (a rectangle of the source raster, repeated past its right and
  bottom edges to fill the frame, and whether CMYK ink is stored inverted); the standalone encoder uses
  `Region::whole` (inverted, Adobe style), so its bytes are unchanged. The segment writers are split out (`dqt`,
  `sof`, `dht`, `sos`). `jpeg::Page` (crate-private): `new(raster, colour, &jpeg::EncodeOptions)` (the samples
  through `source`, the tables, a 1 x 1 `Frame` as the shape), `mcu`, `components`, `optimizes`, `unit(x0, y0, fw,
  fh)` (coefficients on one thread), `count`, `tables(counts)` (summed counts, or the standard tables),
  `tables_stream` (SOI DQT DHT EOI) and `stream` (SOI SOF0 SOS data EOI). Baseline, one interleaved scan, no
  restarts, no metadata; CMYK not inverted and no APP14 (our TIFF reader turns ink back only with APP14).
- `tiff/encode.rs`: `prepare_jpeg` (colour: grey, CMYK ink or `JpegOptions::color`, YCbCr by default; strips of
  whole MCU rows, at most 65 520 rows; tiles a whole number of MCUs wide, cut to the image rounded to `max(16,
  mcu)`), `jpeg_units` (every unit's coefficients on the Runner, then every unit's counts, one set of tables,
  every unit's stream; the coefficients of the whole page are held between the passes, about twice the 8-bit
  samples), the JPEGTables, YCbCrSubsampling, YCbCrPositioning (1) and ReferenceBlackWhite (0 255 128 255 128 255)
  tags. Strip frames are the strip's rows; tile frames are the whole tile.
- `tiff::JpegOptions::jpeg()` gives the `jpeg::EncodeOptions` it stands for; `check_options` refuses YCCK and 4:4:0
  (TIFF's vertical subsampling is never above the horizontal).
- Reference behaviour (4k1): libtiff (`tiff2rgba`), tifffile + imagecodecs and Pillow decode our files alike, within
  1 to 4 levels of our decoder (more for 4:1:1, where libjpeg repeats chroma samples); against `tiffcp -c jpeg:75`
  with the same strips our files are 0.95 to 0.98 times the size at the same PSNR (one optimized table set per
  page).

## WebP

- `webp/mod.rs`: `parse` sorts the chunks into a `File` (image chunk, the last `ALPH` before a `VP8 ` image, first
  ANMF frame, VP8X alpha flag, ICCP / EXIF / XMP, trailing bytes); VP8X flags that disagree with the chunks are
  `soft` warnings; `metadata` reads EXIF (orientation applied and density read with `jpeg::meta`'s helpers),
  ICC and XMP; `lossless` / `lossy` build the raster, `damaged` handles partial data; animated first frames go
  on a transparent RGBA canvas when they don't cover it.
- `vp8l::stream(data, at, width, height, limits, strict, warnings)` returns an `Image` (ARGB `px`, `steps` in
  stream order, complete `rows`, `damage`); `transform::render(img, Out, &Runner)` undoes the steps into tiles
  (`undo_whole` up to the last predictor, then `undo_row` by bands), `Out::Indexed` for palette images;
  `transform::plane` for alpha.
- `compress::huffman::canon` is the shared canonical-code count (`Table::build` and VP8L use it).
- 4e1's encoder: `webp/encode.rs` (`EncodeOptions`, `EncodeStats`, `TransformKind`, hidden `Force`, raster to
  ARGB or indices, container and metadata), `webp/vp8l_enc.rs` (bit writer, prefix codes with run-friendly
  smoothing, histograms, hash-chain `Finder` with `find_from` hints and `all(runner)` in fixed spans, greedy and
  cost-model `parse`, cache choice, `cluster`, `entropy_image`, transforms, `analyze` / `candidates`,
  `encode_kind`, `stream`); `transform::predict_any` is the decoder's predictors by runtime mode, which the encoder
  uses. `webp::encode_forced` + `Force` let tests force each feature; `EncodeStats` says what was written.
- The VP8L test writer (`webp_fix.rs`): `Img`, `Rng` (`next_u32`, `below`), `photo`, `palette_art`,
  `vp8l(&Img, &Opts) -> (stream, Stats)` (stream with its 5-byte header), `vp8l_indexed`, `Opts` / `T` / `Modes`
  / `Entropy` / `Lz` / `Groups` / `Form`, `BitW`, `write_code`, `put_lengths`, `riff`, `simple`, `vp8x`, `anmf`,
  `anim`, flag constants. In `decode_robust.rs` import names explicitly (it has its own `Rng`).
  `webp_libwebp.rs` holds `FILES` (lossless) and `LOSSY` (`#[allow(dead_code)]`): name, bytes, size, mode,
  FNV-1a of dwebp's RGBA with alpha 255 for RGB images, pulled in with `include!`.
- The VP8 test writer (`webp_vp8_fix.rs`, needs `mod webp_fix;` in the including crate): `BoolEnc`, `Frame` /
  `Mb` / `Luma` / `Segs` / `Filt` / `Deltas` / `Probs`, `write(&Frame) -> (payload, Recon, Stats)`, `rgb`,
  `rgb_rows`, `with_alpha`, `encode(&Img, &EncOpts)`, `alph`, `lossy`, `lossy_alpha`.
- 4e2's fast paths: `vp8l.rs` has per-group `root` (all codes fit the 8-bit root table) and `packed` (a 64-entry
  table of whole literal pixels in `Codes::packed`) flags, `leaf` / `sym::<ROOT_ONLY>`, and the test-only `fast`
  module (`PACKED` / `ROOT` / `GENERAL` counters, `set_slow`). `transform.rs` has the byte-lane predictors
  (`spread` / `gather` / `clamp_lanes` / `sad`, `run_lanes` for modes 11 to 13 with `Lanes` scratch), and a
  `reference` module (test-only) with the scalar predictors. `vp8_filter.rs` skips unchanged edges and transposes
  vertical edges with `transpose8`.
- The lib unit tests reach the VP8L test writer as `crate::imaging::webp::webp_fix` (`#[cfg(test)]`, `#[path]` in
  `webp/mod.rs`).
- 4i1's lossy encoder: `webp/encode.rs` holds `LossyOptions` / `AlphaOptions` / `AlphaFilter`, `check_options`
  (every range, used by `encode_file` before anything else), `vp8_frame` (raster to RGBA8, `csp::convert`, the VP8
  frame and the `ALPH` data, the alpha encoded on a scoped thread beside the frame when there is more than one) and
  `lossy_file` (the container). `webp/csp.rs`: libwebp's RGB to YUV (16-bit luma, chroma from 2 x 2 sums in its
  gamma-0.8 light, alpha-weighted with `(1 << 19) / a` where a block is partly clear; lone columns and rows count
  twice), the clean-up of clear areas (`exact` off: 8 x 8 blocks all clear flattened to the first of their run,
  others given the average luma of their visible pixels), padding by repetition to whole macroblocks.
  `webp/vp8_tables.rs` is made by a script (`LEVELS_FROM_DELTA` copied from libwebp's `filter_enc.c`, the gamma
  tables computed as `picture_csp_enc.c` does).
- `webp/vp8_enc.rs`: `Params` (quality in 1/256 steps), `Source`, `encode -> Encoded { data, rec }` (`rec`, the reconstruction, for tests).
  The analysis (DC and TM predictions from the source with the standard's 127 / 129 edges, a histogram of
  `|coeff| >> 3`, libwebp's alpha) runs by macroblock rows on the `Runner`; `assign_segments` is libwebp's k-means
  with its alpha / beta per centre; `base_compression` and `segment_quant` are libwebp's quality curve (cube root,
  SNS exponent) through `log2_q32` / `exp2_q32` (32 fraction bits, `isqrt` for the 2^(2^-k) factors), within one
  index of libwebp's doubles and equal for 99.5% of qualities and alphas. Equal segments are merged. `Seg::setup`
  takes the decoder's own dequantization factors (Y2 AC as the decoder computes it), libwebp's biases, sharpening
  and lambdas.
- The macroblock loop (`Enc::encode_mb`) keeps the decoder's work buffers (`BPS`, `ORG`, the 127 / 129 edges, the
  top-right copies for 4x4 modes) and reconstructs with the decoder's `pred16` / `pred8` / `pred4_px` /
  `transform` / `wht` (made `pub(crate)` in `vp8.rs`; `pred4` split into `pred4_px` and a write, and the filter
  parameters into `filter_info`, decoding unchanged), so its reconstruction is what any decoder gives (a lib test
  compares it with `vp8::decode` at every effort). Effort 0 to 2 choose by distortion and fixed mode costs
  (`Rd::None`, libwebp's `RefineUsingDistortion`: at 0 and 1 the analysis's texture test (`Found::i4`, the 4x4
  blocks' sums against `8 + 9 q / 100`, in u64 where libwebp's u32 wraps) picks 16x16 or 4x4, and at 0 the
  analysis's chroma mode is kept; 2 tries both), 3 to 6 by rate and distortion (`Score`, libwebp's `PickBestIntra16` / `4` / `UV` with its flatness
  rules); 5 requantizes the choice with `trellis`, 6 uses it while choosing and runs the loop twice (rates from the
  first pass's fitted probabilities). `trellis` is an exact search over levels {0, l, l + 1} per position with the
  next context as state. Rates come from `LevelCosts` (end-of-block bits and value bits per type, band, context and
  level up to 67, cat 6's extra bits on top), equal to walking `tokens` with `Coster` (lib test).
- One `tokens` walk serves writing (`Writer`), counting (`Counter`, for `fit_probs`: an update where it saves
  bits, as libwebp's `FinalizeTokenProbas`) and costing; `walk` replays the contexts as the decoder keeps them
  (they do not depend on skipping), so the skip probability (`skip_prob`, used under 250) is decided after the
  loop. The loop filter: `filter_strength` per segment as libwebp's `SetupFilterStrength`, raised after the loop by
  the largest DC step of blocky 16x16 macroblocks (`max_edge`, RD efforts only); `auto_filter` filters the
  reconstruction at levels 0, 3, ... 63 with `vp8_filter::row` and keeps each segment's smallest luma error. The
  frame level is the segments' highest (0 turns filtering off, as decoders read it). `write` emits partition 0
  (an error past VP8's 19-bit size), the token partitions by macroblock row, and the frame tag (profile 0 normal
  filter, 1 simple, 2 none).
- `webp/alpha_enc.rs`: level reduction by integer k-means over the histogram (`2 + q / 5` levels up to quality
  70, `16 + 8 (q - 70)` above; the pre-processing bit), the four filters (inverse of `alpha::unfilter`), "fast"
  as libwebp estimates (none for 16 levels or fewer; else the filter with the fewest sampled residual bins in
  steps of 16, plus none above 192 levels or above effort 3), raw or VP8L (green channel, our encoder at lossless
  effort 0, 1, 1, 1, 1, 3, 5 for lossy efforts 0 to 6; the 5-byte header dropped; at 5 and 6 also with the
  palette forced and no predictor, which our estimate undervalues for planes of few levels: 1 995 bytes against
  3 551 for a cut-out disc, as libwebp's 1 924). The smallest try is kept. Our VP8L encoder is slow on large
  alpha planes from effort 5 (2.3 s for 1.2 MP on the sandbox) and very slow at 9 (230 s): keep alpha below 7.
- Cross-checks: against Pillow 12.3 (libwebp 1.6.0) at qualities 30 to 95 and efforts 0 to 6, our files are 0.90
  to 1.01 times its size with PSNR within 0.32 dB, except at effort 0, where libwebp fits its token probabilities
  to the first quarter of the macroblocks only (0.67 times for a screenshot); Pillow decodes our files exactly as
  we do (`python/tests/test_encode_reference.py`). cwebp 1.3.2 gave the same picture. Speed on the
  sandbox: about 1.4 times cwebp at quality 75 effort 4, 2 to 3 times at quality 90 or effort 6 (no SIMD).
- 4i2: `lossy_file` converts once (`csp::convert`), encodes the frame and the alpha once (`frame_and_alpha`), then
  for a `Target` re-encodes only the frame: a bisection over quality in 1/256 steps between 0 and 100 starting at
  the options' quality (`lo` / `hi` move to the quality just tried by the side of the target), stopping after
  `passes` encodes or when the step vanishes; it keeps the largest file within a size, or the smallest reaching a
  PSNR (else the smallest file, or the smallest error per sample). `psnr_at_least` decodes the file and compares
  integer squared errors with `65025 n 10^(-dB / 10)` from `vp8_enc::log2_q32` / `exp2_q32`, so the choice is
  the same everywhere. `lossy_container` builds the file.
- `anim.rs`: `kinds(i, opts)` (from `FrameCoding`), `encode_frame(i, raster, opts)` gives a frame's image chunks
  (`VP8L`, or `ALPH` + `VP8 `), the smaller of its kinds, and checks its side (16 383 when lossy); `Out::stream`
  holds those chunks, copied into `ANMF` as they are. Lossy frames use `lossy` or the default `LossyOptions`, never
  a target.

## The lossy decode pipeline (`webp/lossy_dec.rs`, 4k4a)

- `vp8::Frame::open` reads the headers (and checks the limits). `Frame::read(mby, &mut Tokens)` reads one
  macroblock row's modes and tokens (`Tokens`: modes, transform codes, dequantized coefficients, `FInfo`s; its
  coefficients must be all zero, and `Recon::row` leaves them so); `Recon::row(mby, &mut Tokens, &mut MbRow)`
  reconstructs it into its own `MbRow` (16 luma rows, 8 of each chroma plane, the `FInfo`s); `Frame::row` does
  both with the frame's own `Recon`. `vp8::filter(type, strides, prev, cur)` loop-filters a row with the bottom 4
  rows of the row above (`vp8_filter::mb_row`; the macroblock top edge gathers its lines from both buffers,
  `top_edge` / `top_edge_uv`). A row is final once the row below it is filtered. `vp8_filter::row` (whole planes,
  the encoder's auto filter) splits the planes and runs the same code. `vp8::decode` (whole `Planes`) is test-only.
- `yuv::band(&impl Rows, &Layout, rows, alpha, (y0, bh))` converts one band of `TILE` rows straight into its tiles
  (`Rows` for `[MbRow]` and `[OnceLock<MbRow>]`; `convert::<3>` / `convert::<4>` per tile row), `yuv::assemble`
  makes the raster.
- `lossy_dec::decode`: frames under 1 024 macroblocks, or one thread, decode row after row and convert on the
  Runner (as before). Otherwise `pipelined`: the calling thread reads rows into a channel (4 ahead; spent `Tokens`
  come back on another channel); one thread reconstructs (`recon_stage`) and one filters (`Filt`), the same thread
  with fewer than 4; final rows go into `Vec<OnceLock<MbRow>>`, signalled by `State { done, ended, alpha, abandon }`
  through a mutex and condvar; the `ALPH` plane decodes on its own thread when one is left (else on the calling
  thread after its rows); the other threads, and the calling thread when done, take bands in order and wait until
  row `y0 + bh` is known (its chroma and whether it exists): `done * 16 > y0 + bh`, or the filter ended. `rows` is
  then `min(done * 16, height)`, the same answer for every row the band converts. Errors keep the one-thread order:
  a row's allocation (the reader's `Tokens` or the reconstruction's `MbRow`, by row), that row's damage, the alpha
  plane's warnings, error and damage, then the bands. When the result will be an error (`damaged` says so for the
  frame's or the plane's damage, or an allocation failed), `abandon` stops the bands from being converted, as one
  thread never converts them (a 16 383 x 16 383 header with no data took over a second without this). `Finish`
  guards mark a stage ended when it returns or panics, so no thread waits for ever.
- The filter's chroma: U and V of a macroblock go through one 16-lane kernel (`normal_uv`, `top_edge_uv`: U in
  lanes 0 to 7, V in 8 to 15); `map` and `lane` are plain loops (`array::from_fn` showed as a call in the profile).
- Test switch: `lossy_dec::PIPELINED` (thread-local count); the lib test compares 1 to 8 threads on whole, cut and
  alpha-damaged files; `vp8_filter`'s test compares the fused chroma with each plane alone.

## The lossy encoder's serial parts (4k4b)

- `csp::convert(&Raster, exact, runner)` reads 8-bit sRGB RGB or RGBA rows from the raster's tiles inside its bands
  (`raw_row`, RGB widened to opaque RGBA per row); the alpha plane comes out of the luma bands, and is kept only
  when a pixel is not opaque. Other formats are converted to RGBA8 first (`encode::csp_source`); the whole RGBA
  copy (`rgba`) is made only for a PSNR target.
- `alpha_enc::encode` runs its filter tries at once with the Runner's threads shared among them
  (`Runner::with_threads(threads / tries)`); `vp8l_enc::stream` shares them among its transform kinds the same
  way. Inside the VP8L encoder, on more than one thread: `choose_cache` counts each cache size on its own
  (`cache_histo`, the same histograms as the one-pass count; test counter `CACHE_BY_SIZE`), `references` costs its
  literal, match and run candidates at once, and `entropy_image` writes its symbols in pieces of 65 536 references,
  each into its own `BitW`, appended in order (`SYMBOLS_IN_PIECES`). One thread keeps the one-pass forms.
- `BoolEnc::put` renormalizes in one shift (`shift_out`: one `carry` per bit set that leaves the top of `bottom`,
  as RFC 6386's loop carries bit by bit; a byte out when `bit_count` runs out); a lib test compares it with the
  bit-by-bit writer (`BoolRef`, test-only) on streams of every kind, `finish` included.
- On more than one thread, `Enc::write_tokens_on_threads` walks the tokens of a group of rows (4 per walking
  thread) at once, each row from its top contexts (found by a walk without tokens), into lists of
  `prob << 1 | bit` (`Record`), and each partition's coder runs on a thread of its own over its rows' lists in
  order (test counter `TOKENS_ON_THREADS`). One thread walks and codes in one go as before.

## Reference material

- libwebp's C sources (for exact behaviour where the RFC leaves room, and its tables): see the setup job in
  `dev/checks.md`. `enc/vp8l_enc.c`, `enc/backward_references_enc.c`, `enc/histogram_enc.c`, `enc/predictor_enc.c`
  and `utils/huffman_encode_utils.c` show what cwebp does; `dec/` and `dsp/` what dwebp does. Ours is written
  in-house; tables are copied from them by script.

## Speed notes (4j2a)

- `convert::Nearest`: the exact faster `nearest` for palettes of 13 to 256 entries. Cells: 32 levels of R, G, B
  (5 bits) by five alpha bands (255; 1-64, 65-128, 129-192, 193-254); alpha 0 has one answer (`clear`). A cell's
  candidates are the entries whose least distance to the cell's box (premultiplied coordinates, `dist`'s space) is
  at most the smallest greatest distance of any entry; kept in palette order, so a strict `<` scan picks the full
  scan's entry, the first on a tie. Cells are `OnceLock`s inside a `OnceLock` table made after `WARM` (1 024) full
  scans, so a small conversion allocates nothing; the 1 024-entry cache in `Cache` still sits in front.
- `Converter::expand` (8-bit RGB to RGBA, one colour space, no dither) and `Converter::direct_index` (8-bit RGB or
  RGBA to indexed, no dither: the pixel's bytes are the colour looked up) are switched on in `Converter::new` only
  after running the per-pixel path over every value of every channel and comparing; `convert::tests` runs both
  against the same converter with them off.
- `quantize::KeyHasher::write_u32` folds the product's high half into the low bits: hashbrown picks buckets by the
  low bits, which of `key * odd` alone depend only on the key's low byte (alpha). `KeyMap` is crate-visible; the GIF
  writer's `exact` and `few_colours` use it in place of `std`'s SipHash.
- `vp8::coeffs` copies the `Bool` reader into a local for the block (`coeffs_in`, `large` inlined), so its state
  stays in registers; `transform` code 2 (positions up to 2: coefficients 0, 1 and 4) runs `idct::<true>`, the
  same arithmetic with the other coefficients known zero (shared with the encoder, whose `block_code` follows the
  same rule). The decoder's coefficient buffer stays all zeros between macroblocks: after `reconstruct` only the
  blocks with a non-zero code are cleared (a debug assertion in `residuals` checks).
- Tried and dropped (no gain on the sandbox): libwebp's per-position probability table (`bands_ptr`) in place of
  `BANDS[n]`.

## Speed notes (4j2b1)

- `webp/lanes.rs` holds the lossy encoder's vector kernels, each exact against the scalar code it replaced (kept
  under `cfg(test)` as the reference: `vp8_enc::fdct`, `dequant`, `block_code`, `Matrix::quantize`; the trellis
  keeps its own rounding): `fdct` (four 16-bit lanes, a block's rows then its columns with a 4 x 4 transpose between,
  multiplies widened to 32 bits), `idct_add` (the decoder's inverse transform with its wrapping, on four 32-bit
  lanes), `recon` (by the decoder's transform code: the prediction, plus the DC alone, or plus `idct_add`; doing
  the full transform for codes 0 and 1 made encoding 25% slower), `quantize` and `dequant` (sixteen lanes in raster
  order, the zigzag applied by a fixed permutation, `UNZIGZAG` for the coding positions), `sse::<W, H>` (fixed
  sizes, `u32` sums). The decoder's own `transform` is untouched.
- `vp8_enc::code_of` gives the decoder's code from OR reductions (3 with a level past position 2, 2 with one past
  0, else the DC); `block_rate` reads `LevelCosts::pmore` / `pos` (costs by coding position, values in `u16`) and
  takes each position's context from the level before it, so its terms have no chain; `trellis` reads the same
  tables and scores its three predecessors without branches (a dead one stays above `DEAD`).
- `encode_mb` predicts every 16x16 (and 8x8 chroma) mode into one copy of the work buffer (a prediction rewrites
  only the interior), keeps reconstructions as 16 x 16 / 8 x 8 / 4 x 4 arrays and writes the chosen one into the
  work buffer; the 4x4 source blocks are cut out once per macroblock; `luma4::<N>` reconstructs a block in `N`
  modes (`I4Modes`: levels, reconstructions, codes, squared errors).

## The lossy encoder's threads (4j2b2)

- `Enc::run` encodes the macroblocks as a wavefront on the Runner's threads: rows are taken in order from a
  counter by scoped threads (`Enc::wavefront`); row r encodes macroblock x once it has row r - 1's tops for x and
  x + 1 (`Top`: the bottom row of pixels, the non-zero contexts, the bottom 4x4 modes), which come over a
  `std::sync::mpsc` channel per row boundary. A row only waits on the row before it, which a running thread took
  earlier, so it cannot deadlock. Each row starts from a fresh `Row` (work buffers, left contexts and modes, its
  own `max_edge` per segment, its `MbOut` and levels) and writes its own slice of the reconstruction
  (`RowRec`, from `chunks_mut`), so its bytes do not depend on the thread or the order. Afterwards the rows'
  outputs are joined in order and each segment's `max_edge` is the maximum over rows. One thread runs the same
  `encode_row` with the tops in a `Vec`. On cancellation (checked per row) or when a row gives up because the row
  above dropped its sender, the remaining rows are taken and dropped, so every waiting row is released.
- `TOPS_SENT` (test-only) counts tops sent over channels; the lib test checks 1 to 8 threads give the same file
  and reconstruction at every effort and that the counter moved.
- `fit_probs` counts tokens in bands of rows (twice the thread count) on the Runner: a pass of `walk_rows`
  without tokens finds the contexts each band starts from; the counts are summed (any order gives the same).
- `auto_filter` tries its 22 levels on the Runner (each filters its own copy of the reconstruction, so up to one
  copy per thread at once) and compares them in level order.
- `csp::convert` computes Y, then U and V, in bands of 32 rows with `Runner::each` (disjoint `&mut` parts, one
  per item); the alpha cleanup and padding stay serial.

## UI text (`text.rs`, `gpu/text.rs`, 0.35 2b)

- `Font`: a `font::Face` (first face), an id (shared by `duplicate`, so C font handles share atlases) and a cache of
  `Glyph`s (size, left and top from the pen's whole pixel and the baseline, coverage bytes) keyed by
  `(glyph id, px bits, quarter)`, cleared past 16 MB of coverage. `rasterize` scales the outline by px/upem (y down),
  shifts it by quarter/4 px, takes `Path::bounds` clipped to 4 px-sizes around the pen (damaged fonts' far points)
  and fills it with `path::rows` (antialiased, nonzero), `round(v · 255)`. `layout` rounds the pen to quarters
  (`div_euclid` / `rem_euclid` by 4) and each line's baseline to a whole pixel; `measure` sums advances only (no
  rasterizing). Advances are `advance · (px / upem)` and line metrics scaled each, as swash scaled them.
- The GPU atlas (`gpu/text.rs`) keys slots by `(font id, glyph id, px bits, quarter)` and uploads `Font::coverage`.
- Tests: `text::tests`, the goldens (`tests/golden`, `docs/images/editor`); fuzz `font_raster` (sizes and quarters
  from damaged fonts).
- Since 0.35 4b2 the rasterizing is `text/raster.rs`'s `rasterize` (an outline, a scale, a quarter, an optional
  clip), shared with laid-out text, and `Font::id` comes from the face uid counter (`set::next_uid`).

## Unicode (`unicode/`, 0.35 3a)

- `tables.rs` is generated (`scripts/gen_unicode.py`): `STAGE1` (u8, 4352 entries, `c >> 8`), `STAGE2` (u16 blocks of
  32, `c >> 3 & 31`), `STAGE3` (u16 blocks of 8, `c & 7`) give the index of a `RECORDS` u32. `Props::of` reads it;
  its fields (`FIELDS` in the script): general category, East Asian width, grapheme break, InCB, the cell width
  (0, 1, 2, 3 for ambiguous), Extended_Pictographic, has emoji variation sequences, Default_Ignorable. The enums'
  orders are the script's lists, checked by `tests::enum_orders_match_the_generator`.
- `grapheme.rs`: `pair(a, b)` gives Break, Join or Context (GB9c, GB11, GB12/13); `State` keeps the context since
  the last boundary. Only joins need context, so a pair that breaks is a boundary whatever came before:
  `safe_start` steps back to one, which is how `prev_`, `next_` and `is_grapheme_boundary` start anywhere. Two ASCII
  bytes break (but CR LF) without a lookup; `cfg(test)` `FAST_STEPS` / `NO_FAST_PATH` check that path.
- `norm.rs` (0.36 3a0) and its generated `norm_tables.rs`: text in segments, each starting at a starter with
  NFC_QC=Yes (the generator asserts that nothing before one composes with it or moves past it); a segment is
  normalized only when its quick checks or its marks' order leave it in doubt, and `changed` gives only the segments
  that come out different, so `nfc` and `nfd` borrow text that is normal already. COMPOSE is searched only for
  NFC_QC=Maybe characters. Hangul by arithmetic.
- `find.rs` (0.36 3a1) and its generated `fold_tables.rs`: `cluster_key`, `Query` (key and KMP table; `Arc`ed by its
  `Matches`), `match_prefix` (type-ahead), `fold_case`. While nothing is matched, ASCII bytes alone in their cluster
  that are not the query's first character are skipped without making keys.
- `ui/text_find.rs` (0.36 3a2) is the UI's side: `TextEditor::find` holds the query and per-line matches
  (`Hits::Lines`; `Hits::Whole` for a query with a line break), `hits_in` gives drawing those that show, `hit_from` and
  `hit_to` the steps, `replace_all` one batched edit.
- `ui/find_bar.rs` (0.36 3a3): `bar_seen` is the one place that syncs a bar and its field (from `layout`, its own events
  and before each action); `Seen` is what it compares.
- `width.rs`: the per-code-point width is computed by the script (`cell_width`); `cluster_width` adds the cluster
  rules (controls 0, ignorables only 0, at least 1, FE0E / FE0F, flags).
- `word.rs` (4c1): elements are a code point and the Extend, Format and ZWJ after it (WB4; not after CR, LF,
  Newline or at the start). `Walk` steps from a boundary with the element before (WB7, WB7c, WB11), the pair, the
  element after (WB6, WB7b, WB12) and the regional indicators' parity; `joins` applies WB3 to WB999 in order (WB3c
  and WB3d on the code points at the boundary). `safe_start` steps back to a point the rules break at whatever came
  before and that no later rule looks back past (before Other but an Extended_Pictographic after ZWJ, before
  WSegSpace but after one or ZWJ, around CR, LF and Newline but CR LF); a long run of letters walks back to its
  start. No pair table: the rules are cheap and every case of `WordBreakTest.txt` passes through the one path.
- `line.rs`: elements are a code point and its marks and ZWJs (LB9; a lone one is AL, LB10), read by `read_el`.
  `decide(&Ctx)` applies LB4 to LB31 in order; `Ctx` leaves unknown (`None`) whatever lies beyond the two elements
  (the element before `a`, the last non-space and the one before it, two elements after `b`, the RI parity, LB25's
  number state, each element's flags), and a rule that needs it returns `None`. `pairs()` (a `OnceLock`) runs
  `decide` on every class pair with and without spaces between: 2 bits each, Join, Break, Mandatory or Context.
  The iterator uses the table unless it says Context or `a` ends with ZWJ, then calls `decide` with everything
  (`decide_slow`, two elements of look-ahead). `NO_FAST_PATH` sends every boundary there in tests.

## Rich text (`text/`, 0.35 4a)

- `text/mod.rs` is the old `text.rs` (UI `Font`) plus the module docs ("Styles", "Font sets"); `style.rs`:
  `Style` (all `Option`), `Style::compute(&parent) -> Computed` (decorations as an `Arc<[Decoration]>`, the
  parent's then the span's own), `RichText` (spans checked to nest when pushed), `style_runs` (spans sorted by start,
  outer first, then the order pushed; a stack of open spans; adjacent pieces of one `Arc` merged).
- `set.rs`: `FontSet` (faces with weight, `FaceStyle`, stretch from the width class and a uid for caches;
  families by name, ASCII case-insensitive; `generics`, `default_family`, `fallback`). `candidates(style)` gives
  one matched `(FaceId, Synthesis)` per family in order (the style's, the fallback list, bk_sans);
  `face_for_cluster` picks among them. `match_in` narrows by stretch, style, weight in that order.
- `runs.rs`: `FontSet::shape` walks grapheme clusters with `cluster_scripts` (Common and Inherited take the script
  before, else after), keeps the candidates per style `Arc`, and starts a run when the `RunKey` (face, synthesis,
  size and letter spacing bits, script) changes; one `Kerner` per run. Glyph per code point (no GSUB), none for
  controls and default ignorables, a tab as the space glyph, `.notdef` for a missing cluster.
- `font/synth.rs`: `Outline::embolden` works on every point of each contour (control points too), moving it along
  the bisector by FreeType's rule (miter `s / (1 + cos)`, capped at `s / sin` at sharp inner corners, none past a
  cosine of −0.9375), orientation from the whole outline's signed area; then everything right by `s`.
- `font/kern.rs`: `Want::Default` (latn, DFLT, first) or `Want::Tags` (the script's tags, DFLT); `Face` caches a
  `kern::Source` per script in a `Mutex<Vec<_>>`, handed out as a `Kerner`.
- `unicode`: `Script(u8)` indexes `SCRIPT_CODES`, `SCRIPT_NAMES`, `SCRIPT_TAGS`; `script(c)` is a binary search of
  `SCRIPT_RANGES` (`start << 8 | index`); `Props::wb` reads bits 25 to 29.
- Tests: `text/rich_tests.rs`, `font::tests::kerning_by_script`, `unicode::tests::{scripts, word_break_property}`;
  fuzz `text_layout`.

## Lines (`text/layout.rs`, 0.35 4b1)

- `Layout::new` shapes once and keeps a `Cl` per grapheme cluster (its run and glyph range, `raw` advance as shaped,
  letter spacing, white / tab / break / separator flags) and the break opportunity before each cluster
  (`line_breaks` offsets that are cluster boundaries; the end always mandatory). `run` (also `relayout`) does the
  rest with the set: `find_end` walks clusters from a line's start, measuring the fit at each opportunity (the last
  non-white cluster's end, less its letter spacing, less the kerning with the next cluster where the line would end
  there) and recording the fit at every cluster boundary for cutting a word too long; `place` sets each cluster's
  `x` and `w` from its line's start (tabs measured there), takes back the kerning pair across the line ends (`pair`:
  the run's `Kerner` asked again; the next line's first glyph loses its offset and advance from it) and the letter
  spacing of the last cluster that does not hang, and works out the visible and hanging widths. Then justification
  (`justify` adds to `w`), alignment (`Line::x`), line boxes (`edges` per style piece, the strut), glyphs (cluster
  `x` plus the glyphs' own advances and offsets) and decorations (style pieces grouped while they carry the same
  `Decoration` at the same list index).
- Cluster widths are clamped at 0 (negative letter spacing or kerning, damaged fonts), so carets never go back.
- Hit testing works on cluster indices: `snap_down` / `snap_up` to cluster starts, `line_of` (affinity at wrap
  points), `boundary_x`; `offset_at` returns a break cluster's start for a click past a line ending in one.
- Tests: `text/layout_tests.rs` (by hand, with bk_sans's round advances at 10 px; `check_invariants` also run on
  400 random texts); fuzz `text_layout`; bench `tests/text_bench.rs`.
- Drawing (4b2, `text/raster.rs`): `Pen::at` rounds as `Font::layout` does; `FontSet::glyph_bitmap` serves
  `Arc<Glyph>`s from the set's `GlyphCache` (a `Mutex` behind an `Arc`, so clones share it), or rasterizes uncached,
  clipped to the surface (`surface_clip`), above `MAX_CACHED_PX`. A glyph not cached yet whose outline's control bounds (scaled,
  with its quarter) miss the clip comes back empty and is not cached: off-surface glyphs cost an outline read. `decoration_shape` turns a `DecorationRect`
  into whole-pixel rectangles or an antialiased `Path`, only over the drawn width (dashes and dots keep their phase
  from the line's start); `path_coverage` fills a path for both renderers. The GPU atlas (`gpu/text.rs`) keys
  slots by `AtlasKey` (face uid, glyph, size, quarter, synthesis key), refuses bitmaps larger than a page, and
  `Canvas::blit_coverage` draws those (and decoration paths) through a one-off texture.


## Text editing (`ui/text_edit.rs`, 0.35 4c1)

- Positions stay character offsets (the public API's unit) in a `Vec<String>` of lines; grapheme and word work is
  done on one line's `&str` in bytes and converted back by counting characters. `next_cluster` / `prev_cluster`
  (a line break is one step), `backspace_start` (one code point, or the whole cluster when it holds a code point
  `goes_whole` names: ZWJ, U+20E3, variation selectors, skin tones, regional indicators, tags), `col_at` snaps
  clicks to cluster boundaries.
- Words: `word_end` / `word_start` skip white space segments, then take one word segment or a run of other
  segments (so ASCII sentences stop where 0.34's three character classes did); `word_right` / `word_left` cross
  lines through them. `word_at` (double click) is the segment there, or its run of white space or of other
  segments. `unit` keeps a double or triple click's word or line, which drag-selecting extends by whole units.

## Labels on layouts (`ui/label.rs`, 0.35 4c2a)

- A label's extra settings live in `Node::label` (`Option<Box<LabelText>>`, made by the first setter); its plain text
  stays in `Content::Label`. `needs_layout` (rich, wrapping, an ellipsis or a line limit) decides between
  `DrawCmd::Text` (aligned by moving x, when it fits) and `DrawCmd::Layout`. `Node::cut` records what the last draw
  left out (`is_truncated`).
- `shown(set, label, text, font, px, lh, width, fit)` lays a label out and caches up to four results on the label,
  keyed by font, px, line height, wrap width and the box (`fit`, kept only for an ellipsis or for aligning lines that
  do not wrap); any setter or text change clears the cache. Measuring and drawing at the same width hit the same
  entry, so the `Arc` drawn is the same from frame to frame.
- The root style (`ui_root`): the family `bk_sans` or `bk-ui-font-N` (the name `register_font` added the font under),
  the size, `line-height` as `Font`'s whole-pixel height in px, and `text::INHERIT` as the colour; a rich label's own
  root fields go over it (`with_ui_root`). `Layout::draw_items` paints `INHERIT` in the command's colour and scales
  other colours' alpha by it.
- Ellipsis (`lay_out`): lines kept are the line limit, and (with an ellipsis) those fitting the box's height. Lines
  wider than the space, and the last kept line when lines are left out, are cut (`cut_point`: the widest cluster
  boundary where the line's text plus the ellipsis fits, white space before it trimmed); `excerpt` rebuilds the rich
  text from the kept pieces (spans projected onto them; a span reaching a cut covers the ellipsis), which is laid out
  again and checked (each piece one line, ending where it should, no wider than the space); an offending cut steps
  back a cluster, up to 8 times.
- Height for width (`layout::run`): `passes` measures and arranges; `given_widths` then gives each wrapping label the
  content width it was arranged to (`content_box`, so the same width drawing uses), and if any label's height at it
  differs, `passes` runs once more. The label asks for its unwrapped width (`content_size`).
- `Layout::draw_items` is the one walk both renderers use (`draw_lines` for surfaces, `Canvas::draw_layout_lines`):
  lines in the range, skipped when their box with the glyph reach (four of the line's largest size, what
  rasterizing keeps around a pen) misses the target; within a line, the first glyph that can show is found by binary
  search on pen x, and the walk stops past the right edge.
- C (`ffi_ui.rs`): `c_cmds` expands each `DrawCmd::Layout` into one `BK_UI_DRAW_LAYOUT` per line drawn (x and y the
  line's top-left, rounded; font and px from the root style, `layout_font`); `c_text` finds a C index's text by
  counting through the Rust list.
- Tests: `ui/label_tests.rs`, `text::layout_tests::drawing_lines_and_skipping_what_cannot_show`,
  `ffi_ui::tests`, `gpu_golden::layouts_match_software` (the UI case).

## Text fields on layouts (`ui/text_geo.rs`, 0.35 4c2b1)

- `text_geo.rs` is `text_edit`'s child module `geo` (`#[path]`), so it reaches the editor's private fields. `Lines`
  holds each line's `(Arc<Layout>, last use)`, the bytes cached (`CACHE_TEXT`, 1 MB; eviction drops the least
  recently used down to three quarters, never this frame's lines, and layouts made only to find rows count as never
  used), the row arrays (`row_starts` per line, `row_offs` per row: the row's first byte in its line; `known` per
  line) and each line's unwrapped width. `splice` follows `raw_replace` (new lines get one placeholder row, unknown);
  `ensure_rows` rows unknown lines one by one, or all in one pass past `REBUILD_AT` (64) or after a width change.
  Without wrapping there are no row arrays (row = line).
- Conversions: `byte_of` / `col_of` count from the nearest of the line's ends and the two `Mark`s (caret, anchor;
  `raw_replace` sets both to the end of the inserted text, which is where the caret goes). Grapheme and word moves
  use them too.
- The composition: `lay` lays the caret's line out with it inserted (cached in `Lines::composed`), `lay_byte` /
  `line_byte` map bytes across it, and the line's rows are found from that layout (marked stale when it changes).
- `caret_at` gives the caret's x and row (the composition's cursor end while composing); `pos_at` asks the layout's
  `offset_at` at a row's middle; `row_edge` gives a row's start (downstream) or end (upstream unless the line's
  last); `shift` moves lines that do not wrap for End or Center alignment (wrapping layouts align themselves).
- Drawing (`draw_rows`): per line, its selection rectangles (the line break as `nl_w` more on the last row), one
  `DrawCmd::Layout` for consecutive rows at the line height (else one per row), the composition's underlines from
  `selection_rects`, then the caret. `label::baseline_fix` moves layouts down by the difference between `Font`'s
  rounded ascent and the layout's rounded first baseline (CSS puts half the extra line height above the ascent).
- Tests: `ui/text_geo_tests.rs` (rows, End/Home affinity, vertical moves, clicks, the composition, alignment, tabs,
  conversions, rows through random edits against rows found from scratch, the cache budget), `tests/ui_text.rs`;
  bench `text_bench`'s `editor_bench`.

## The caret, placeholders and estimated rows (`ui/text_edit.rs`, `ui/text_geo.rs`, 0.35 4c2b2)

- Blinking: `Ui::blink` holds the field the caret blinks in and when its blinking restarted (`edited` restarts it
  for the focused field, so every key, click, IME change and API move does). `caret_shown` restarts it for a field
  that took the focus since, and is false while `window_focus` is off; after `CARET_HOLD` (0.5 s) the phases go
  hidden, shown, and so on. `Ui::step` compares `caret_shown` before and after the clock moves and sets
  `draw_dirty` only on a flip. Drawing keeps the caret's rectangle (`caret_rect`, for `ime_rect`) and leaves its
  `DrawCmd::Rect` out when hidden (`Look::caret`).
- `caret_width(theme, scale)`: `(caret_width * scale).round().max(1)`, the same as the old `scale.round().max(1)` at
  the default width, so no golden moved.
- Placeholders: `TextEditor::placeholder` (control characters dropped; a text input's line breaks and tabs become
  spaces) and `ph_lay`, its layout keyed by font, size, line height, wrap width and alignment. `draw_placeholder`
  runs before the rows while the text is empty and nothing is composed, at the text's origin with `baseline_fix`;
  lines that do not wrap are shifted for End and Center the way `shift` places an empty line's caret.
- Estimated rows: a line's rows are `Rowed::Fresh` (one placeholder row: new or edited), `Guess` (placeholder rows,
  as many as `guess_rows` says) or `Exact`. Past `Lines::est_above` characters (`CACHE_TEXT`; tests lower it through
  `ESTIMATE_ABOVE`), `ensure_rows` goes to `ensure_estimated`: rebuild (or splice) the arrays with `cheap_rows`
  (exact from a cached layout, else a guess), then `exact_line` for the caret's line and `exact_rows` for the view
  plus `NEAR_ROWS` on each side, until nothing changes. `exact_line` moves `scroll.offset[1]` by the rows gained or
  lost when the line lies wholly above the view's first row. `vertical` makes the rows it crosses exact first;
  `text_pos_at` the clicked line; `text_arrange` rows and reveals up to four times (the caret's row moves as lines
  above it become exact). Drawing that moved the scrolling sets `layout_dirty` (the scrollbar follows next frame).
  Code reading a guessed line's row starts would get placeholders: everything that maps rows to bytes runs on the
  caret's line or on lines in or near the view, which are exact.
- `text_arrange` starts its three passes from `scroll.bars` (the bars shown last), so a steady area lays out at one
  width; starting without bars made `set_geo` see two widths each layout and mark every line's rows stale.
- `TextEditor::check` (behind `Ui::check_text_field`): starts and total, positions converting as counting does (lines
  up to 16 KB), the selection, the row arrays in order, the caret line's rows against its layout (when exact), the
  caret's row against its layout line, and `offset_at` at the caret giving the same caret (where the caret is a
  grapheme boundary and its line has an f32 middle). `rows_of_unrecorded` keeps the estimator's sums untouched.
- Tests: `text_geo_tests.rs` (blink phases and redraws, a newly focused field, the window's focus, the caret width
  and theme text, placeholders shown and hidden, aligned and wrapped, paragraph keys, Cmd+Left/Right on wrapped
  rows, estimated rows against exact ones through moves and edits, the view held still, random events with `check`).

## fontgen's composites and bk_sans's glyphs (`fontgen/`, `assets/fonts/bk_sans.glyphs`, 0.35 5a)

- `source.rs` parses `use` lines as written (`RawUse`) and resolves them at the end of `parse` (`resolve`, `place`):
  a depth-first walk, children first, the path kept for cycle messages; each glyph's ink box and anchors are worked
  out in `f64` (`Placed`), and each use's offset rounded once into `Use`. Errors carry the `use`'s line, so
  `to_glyphs` and `build_ttf` never meet a bad reference from source text.
- `ttf.rs`: glyph ids are the encoded glyphs by character, then the unencoded in source order (so adding glyphs
  after ASCII never moves ASCII's ids). `flatten` places components as the reader does (`mul_fix` on F2Dot14 scales
  times 4, then the integer offset; mirrored contours reversed) and is what bounding boxes, `hmtx`'s side bearings
  and the flattened glyphs come from, so a composite's header box and lsb match its outline exactly (the reader's
  `pp1` shift stays 0). `depths` refuses a path longer than 9 before walking it (a long chain or a cycle in
  hand-built glyphs fails fast).
- bk_sans's marks: lowercase marks are encoded combining characters (U+0300...) centred at x −290 with `_top −290
  520`; capital marks are `.xxx.cap` glyphs at x 0 with `_top 0 700`; the accented letters were written by a small
  script from Unicode's decompositions (base, then a lowercase or capital mark by the base's case or ascender, `ı`
  and `ȷ` for i and j, the comma below for Latvian letters, `.commaturn` for ģ, ’ after ď ľ Ľ ť). Base letters
  whose ink middle is off their bowl (a, g, C, G, J) and those taking an ogonek declare anchors.
- Greek and Cyrillic (5b): a letter shaped as an existing one is a single `use` of it (Α of A, Г of Γ, к of ĸ, Ё of
  Ë), so it draws exactly as its twin; `tests/fontgen.rs`'s `TWINS` lists them, and any other two characters that
  draw alike fail. Mirrors (`use N 700 0 -1 1`) are flattened. Capitals with tonos are `.tonos.left` and the letter
  moved right by a round `dx` (advance + `dx`); `.tonos` and `.dialytikatonos` are lowercase marks like U+0301.
  Diagonal strokes are `fill`s with horizontal ends whose half-width is `42 · length / height`. The glyph text was
  written by a small script (strokes per letter, `diag` for the fills); it is not kept.
- Tests: `fontgen::tests` (composites by hand, the flattened twin read and drawn the same, fontTools' reading),
  `tests/fontgen.rs` (coverage list, twins, whole code pages, line limits, size under 64 KB, ASCII hash).

## The web's encodings (`src/web/encoding/`, 0.37 3a)

- `scripts/gen_encoding.py <web-data>` writes `tables.rs` (names, labels sorted for a binary search, where each index starts)
  and `indexes.bin` (little-endian u16s, 0 for no character; Big5's characters of plane 2 are marked in a bit set after its
  index). `--check` says whether the files are what the data gives.
- Decoders are one function, `step`: what do the bytes from here start with? A character, two (four Big5 pointers), a malformed
  sequence of n bytes, or not enough to tell. The standard's "restore a byte" is then only a smaller n: gb18030's bad third or
  fourth byte takes 1, an unmatched UTF-16 lead 2, an ASCII trail 1 where any other takes 2. Cut off at the end is one error for
  all that is left. Only ISO-2022-JP has state (`State`).
- `Decoder` keeps the start of a cut sequence in `held` and feeds it a byte at a time until it is read, then goes on in the
  caller's slice without copying.
- Encoders look up inverse tables made on first use (`OnceLock`). Which pointer wins when a character has two is the standard's:
  the first, but Big5's from lead 0xA1 on and the last for six characters, and Shift_JIS's without 8272 to 8835.
- Tests: `tests/support/encoding_ref.rs` is the standard's text written out a byte at a time with its queue, sharing nothing with
  the library; the integration test and the fuzz target `web_encoding` both use it. `scripts/gen_wpt_fixtures.js` runs
  web-platform-tests' scripts in Node with a recording `TextDecoder` and writes what they expect as JSON.

## The HTML tokenizer (`src/data/html/`, 0.37 3b)

- `Tokenizer` is the standard's state machine on decoded text. `peek` shows the next character (a CR as LF; the LF after a CR
  is dropped by the next `peek`), `bump` takes it; not taking it is the standard's "reconsume". Input can end anywhere: a
  state that finds nothing returns `Flow::More` and is run again. Only three places look further ahead (`ahead`, for `--`,
  `DOCTYPE`, `[CDATA[`, `PUBLIC` and `SYSTEM`, and `find_reference`), and take nothing until they know.
- States the standard repeats per kind are one with a parameter: `RawLessThan`, `RawEndOpen` and `RawEndName` for title, style,
  script and escaped script text; `Escaped(n)` and `DoubleEscaped(n)` with the hyphens just seen; `DoctypeId(id, quote)`.
- `eof_state` answers for the states that say something about the input's end. The others get `char::MAX`, which is "anything
  else" to them, and none of them stores it.
- Runs of plain characters are copied whole (`text_run`, `field_run`); NUL and CR end every run, so only single characters need
  their rules.
- Errors are at `here`, the character looked at and not taken. That is html5lib's convention but for two that it puts at a
  character already taken: an end tag's `>` and the last `[` of `<![CDATA[`. Its columns count UTF-16 units, ours characters.
- A NUL in a processing instruction's data becomes U+FFFD with an error. The standard's text of 2026-12-28 has no rule for it there;
  web-platform-tests expects U+FFFD.
- `HtmlReader` has no tree, so `Foreign` follows only `svg`, `math` and the elements in them whose content is HTML, to know
  whether `<title>` is text and `<![CDATA[` a section.
- `entities.rs` (`scripts/gen_entities.py`): the names in byte order in one string. `find_reference` narrows the range of names
  that start with what was read, a character at a time.

## The HTML tree (`src/data/html/`, 0.37 3c)

- `page.rs` runs the tokenizer and hands each token to `rules.rs`, the standard's insertion modes as one `match` each, which
  changes the arena in `tree.rs`; `finish` copies the arena into a `Document` in document order. The rules need nodes that
  move (foster parents, the adoption agency), which linked nodes do at once and a `Document`'s lists do not.
- The stack of open elements comes with a count of open ones for each `Tag`, so "is there a `p` in scope" is a look at a number
  when there is none; hundreds of end tags of nothing on a deep stack stay cheap.
- `Tag` holds only the names some rule asks about; all others are `Tag::Other`, compared by their text.
- An attribute's namespace is not stored: `xlink:`, `xml:` and `xmlns` on an SVG or MathML element are the only ones HTML gives
  one, and `namespace.rs` tells it from the element and the name. The page's mode (`html_quirks`) comes from the DOCTYPE's text,
  which `doctype.rs` writes so that it reads as the same token.
- The tokenizer gives waiting text before `<![CDATA[` (`Flow::Text`): the text can change the current node (it opens an
  element again), and so whether that is a section.
- A `<meta>` past the first 1024 bytes that names another encoding stops the reading, which starts again once, with the
  encoding certain. A file is held whole for that.
- `to_html` is the standard's serializer but for the DOCTYPE, which it would cut to its name: that would change the mode a saved
  page is shown in. What a round trip loses is listed, with how often, in `tests/web_html_tree.rs` (`lost`).
- The node limit: a page of n bytes with k formatting elements left open makes k nodes for each `<p>`. 1,548 pages were read to
  set it (976 of web-platform-tests and the standards, 572 from the test data of article extractors, parsers and
  documentation tools on PyPI and npm, among them hundreds of saved news pages): of those over 5 KB, the densest made 0.13 nodes and attributes a
  byte, none more than 94,285 in all, and none was deeper than 256. Tags alone reach 0.5 (`<a b c d`). So: 50,000 and one a
  byte. A repeated element's attributes count for every 64 bytes of their text, which came to 9 on the worst real page.

## CSS and selectors (`src/web/css/`, 0.37 3d)

- `token.rs` is CSS Syntax 3's tokenizer on text whose newlines are made one as it goes, so that places are those of the source.
  `parse.rs` makes a tree of brackets from the tokens first, with a stack of its own, and finds rules and declarations in that
  tree: where the standard tries a declaration, fails and goes back, the tree is only looked at again (`value_length`), so nothing
  is read twice and the time stays in step. Brackets nest at most 1,000 deep whatever the limits say, as these are plain nested
  values that Rust drops by recursion.
- A custom property keeps its text as written (`Declaration::text`), as browsers do. If the input ended inside it, that text would
  take in what is written after it, so it is made from the components then.
- `write.rs` puts `/**/` between two tokens that would read as one, by the standard's table and a few pairs more (`Glue`). One thing
  cannot be written: a rule `b: {}` that is last in its block, which is a declaration by the time it is read again.
- A selector is made from components, so `Selector::parse` and one in a rule's prelude (`from_components`) are the same code.
  `:is()` and `:where()` keep what they could not read as text, as browsers write it back.
- `matching.rs`: a list's compounds get a bit each. One walk in document order keeps, for each element, the bits its parent, all it
  is in, and its siblings before it have; `:has()` is the same walk backwards. A list inside a pseudo-class is worked out for the
  whole document when it is first asked about, and kept; `:nth-child()` counts a parent's children once. So a search takes elements
  times compounds, not the product of the ways to match. `Matcher` answers its first 8 questions one by one, then for all at once.
- `:scope` and `&` make a selector `scoped`: what was kept is dropped when the element asked from changes.
- A template's contents are not in the page: the walk leaves them out, and starting in one makes the template's inside the page.
- Never matched, as a file has no state: `:hover`, `:focus`, `:visited`, `:target`, `:valid`, `:in-range`, `:indeterminate`,
  `:default` and the like (`STATES`). `:checked`, `:disabled`, `:required`, `:read-write`, `:placeholder-shown` and `:open` go by
  the markup.

## The cascade (`src/web/css/cascade/`, 0.38 9a)

- `rules.rs` flattens a sheet once: each rule's selectors (nested ones joined by `&`), its layer, and its declarations already read by
  property. Rules with equal selectors share them, so each is matched once. `Seen` lists the page's elements by name, class, id and
  attribute: `Selector::candidates` takes from it those that a selector's last part can be, and `Search::among` asks only them and what they
  are in. A selector with `+` or `~`, or one like `*` that leaves all, still goes over the whole page.
- `compute.rs` goes over the page in document order, a parent before its children. A property's declarations are sorted by `Rank`
  (origin and importance, layer, attribute, specificity, order); `revert` and `revert-layer` go down that list. Then `settle` applies
  what one value does to another (`display` in a flex box, `float`, `currentcolor`).
- `var()` is replaced when a value is needed, and a fallback counts only if it is used. Circles are found on the way. `Budget` bounds
  the text that variables make (4 million characters kept, 50 million read), so doubling chains end as invalid values.
- `props.rs` has a row per property: its grammar, first value and whether it is inherited. `known.txt` lists the properties that
  `@supports` says yes to, which are more. `shorthand.rs` reads shorthands and writes them back from the longhands.
- `html.css` is the HTML Standard's rendering section, `quirks.css` what is added in quirks mode, `hints.css` and `hints.rs` the old
  attributes, which sit between the browser's sheet and the author's.
- Nothing is laid out, so values are those Chrome gives for elements that are not: percentages stay, `auto` stays. Fonts are
  unknown: `ex` and `ch` are half an `em`, a `normal` line is 1.2 of the size.
- In C (`src/ffi_cascade.rs`), a call with a callback for sheets works on a copy with nothing locked, and puts it back if nobody changed the
  cascade meanwhile. Copies are cheap: the rules are shared until one changes. Styles know nodes by their ids, not the document.
- Elements under the same parent's values with the same rules share theirs (`alike`), if they have no `style` or old attributes.
- `rich.rs` collapses spaces by `white-space` over element borders and puts a line break between blocks.

## Pages made in code (`src/web/html.rs`, `src/web/template/`, 0.38 2)

- An `Element` is a plain nested value (so at most 512 deep) that becomes a `Document`; the first mistake waits in it until then.
  `to_html` there writes `Document::to_html_exact`: a line end that starts a `<textarea>` twice, a carriage return as `&#13;`.
- `check_html` writes, reads again and compares both trees as flat lists; it has no rules of its own.
- A template is read by the HTML parser with `max_errors: 1`, and any error refuses it: an unclosed or misplaced element would put
  directives where their author did not. `compile.rs` turns the tree into a flat list of steps with a stack of work, not by recursion;
  `render.rs` runs them with stacks for loops, components and names. Names are a list where each knows the one outside it: what is put
  in a slot sees its author's names, not the component's.
- `place.rs` decides what a value may be, from the element and attribute it is in: refused when the template is read if it could never be
  safe (`use_of`), else checked when filled in. An address is read against an HTTPS and an HTTP page, as `https:a` is relative in one only, and
  compared with the same address with nothing for its values, and with `x` if that is the same site as with `y`: scheme, host, port and user have to be the same.
- `is_code` is asked again when a value is written, as a component's slot can be in a `<style>` of an SVG.

## The sanitizer (`src/web/sanitize.rs`, 0.38 3)

- Only a list of what is kept: the standard's lists of what goes would let through what comes into HTML tomorrow. `NEVER`,
  `holds_raw_text` and `address::runs` are asked when something is put on the list, and `never` again for each element.
- `run` reads the text, copies what may stay into a new document (`Pass`, a stack of work), writes it and reads that. It ends when a
  round took nothing out and wrote what it read; the text given is one that the last round found clean, never one that was not read
  again. After `ROUNDS` a clean text is given though it still changes, and one that is not clean becomes its words alone.
- The standard cleans while it parses, so its tree can have a row without its table; ours is a text, which cannot say that. Those and
  the other differences are in `tests/web_sanitize.rs` (`OTHERWISE`).
- `address.rs` holds what templates and the sanitizer both know of addresses and of attributes that run something.

## Markdown (`src/web/markdown/`, 0.38 4)

- CommonMark's own way: `block.rs` makes blocks from lines, then `inline.rs` reads the text of each, as a definition can come after
  what uses it. `render.rs` writes HTML in the form of CommonMark's examples, so that they are compared as they are.
- `to_document` reads that HTML as a `<div>`'s: HTML in Markdown can open here what it closes there, so there is no tree before.
- What would take longer than its length is bounded: marks nest 100 deep (`MAX_NEST`: each line is held against every open block),
  short rows are filled up with 100,000 cells in all (`MAX_FILLED`), references give no more than the text's length or 100,000 bytes of
  addresses, a run of backquotes is looked up by its length, and a `<!--`, `<?` or `<![CDATA[` that nothing ends is looked for once.
  Emphasis is an arena of nodes and is written with a stack, so its depth has no bound.
- A paragraph of nothing but definitions stays, empty: whether a list is loose counts the gap before it.
- Choices where the specifications say nothing or readers differ: a `]` ends a bare link if nothing in the link opens it; a `%`
  that starts no escape is written `%25`; `[a][ ]` is a link for `[a]`, as a label needs a character.

## Sites (`src/web/site/`, 0.38 5)

- `make.rs`: a `Plan` holds what is known before the first page is laid out (texts with an `id` on each heading, which page is under
  which, what comes from which source), as links and menus need all pages. Then each page: source links become `site:` ones in its text
  alone, the layout is put around it, `site:` becomes the way from the page, and links and ids are collected from what will be written.
- `check.rs` reads each link with the URL Standard's reader from the page's whole address, and looks the path up.
- `output.rs`: `.brightkiln-site` lists what a build wrote. While one is writing, it lists the old and the new files, so that a build that was
  stopped is cleaned up by the next. Only names that are addresses of a site are ever taken from it.
- `404.html` is shown at any address, so its links start from the server's root (`Site::way`).
- A menu has only what is open (`PageView::menu`), so that large sites do not write every page's name on every page.

## Pictures for pages (`src/web/pictures/`, 0.38 5)

- The safe part of a "maskable" icon is a circle of four fifths; the icon is made to fit into it with its corners (288 of 512 pixels).
- Sprite sheets are packed in rows by height, at 16 widths, and the smallest is kept; places are multiples of the scale.

## Making web documents from C and Python (`src/ffi_html_make.rs`, `ffi_template.rs`, `ffi_markdown.rs`, `ffi_site.rs`, `ffi_pictures.rs`, 0.38 6)

- `BkDataDoc` is what all of them take and give. `web::html::add_child` adds to an element that is there, with the checks that `Element` has.
  A call that takes a document copies it first, so that two are never locked at once.
- Markdown readers and sites are `Arc`s in their tables. A call that runs callbacks takes the `Arc` and lets the lock go, so callbacks can use
  the same handle; a change makes a new one, which counts from the next call on. What a `User` belongs to is released with the last `Arc`.
- What a callback made is taken over whatever it returned (`given`), so that none is left alive.
- Python: `_web_make.py`. An element is a `data.Element`, and `el` has the library look at what HTML has no escapes for (`<script>`, comments,
  `<br>`), as `data.dumps_html` writes these as they are. An object holds its own callbacks (`_Held`): in a table of the module, a
  layout that uses its own site would keep it alive for ever. What a callback raises is kept for its thread and raised by the call.

## URLs and host names (`src/web/url/`, `src/web/idna/`, 0.37 3e)

- `parse.rs` is the URL Standard's basic parser, state for state and in its words, so that a change of the standard can be
  followed. The same function changes a part (`change`, the standard's "state override"). Queries and fragments are taken whole:
  an ISO-2022-JP encoder has to know what came before.
- `Url` keeps its parts and not its text. The path is one string with a `/` before each segment: taking a segment away is cutting
  it at its last `/`, and an empty list and a list of one empty segment (`` and `/`) stay apart. `opaque` tells a path that is no
  list.
- An error that stops the reading and one that does not are the same type (`UrlError`), by the standard's name. Errors are found
  in the text without its tabs and line ends; their places are put back in one walk at the end.
- An ASCII domain is let through though it is bad Punycode, as the standard says, and any other is checked as UTS #46 says, but
  without its rules on hyphens, length and ASCII signs. `Host::to_unicode` shows a domain in Unicode only if nothing is wrong.
- `scripts/gen_idna.py` writes `idna/tables.rs` (99 KB): a record for each character, with what it is replaced by, or, if it is
  good, its Bidi_Class and Joining_Type, which are asked of good characters only.
- Punycode as the RFC has it takes the square of the length, and browsers' limit of 63 characters is not the standard's. Encoder
  and decoder count with a Fenwick tree instead: the encoder how many characters are written before a place, the decoder, from
  the last character back, which place is still free.

## Web documents in C and Python (0.37 3f)

- Everything that is a tree comes out as a `BkDataDoc`: pages, their reports, CSS, a URL's path and query. So C and Python learn
  one way to walk, and Python makes plain objects of them through the binary form as it does of all data.
- `BkDataOptions` has no `struct_size` and is on programs' stacks, so HTML's own options are `BkHtmlOptions`, with one, in calls of
  their own; `bk_data_parse` and the like read HTML with the defaults. A page's elements are ordinary elements coming out, with the
  namespace in `BkDataValue.i`, which was 0. Going in they are a kind of their own (`BK_DATA_K_HTML_ELEMENT`), as programs of
  before 0.37 may have left anything in an element's `i`.
- `css/as_data.rs` makes the documents of CSS, with the places, without recursion. The components' kinds are named in the header, in
  `web.parse_css` and in `docs/reference.md`.
- The page_lab demo (3g): `demos/web/page_lab.{rs,c,py}` on `page.html`, which is windows-1252 with a `<meta>`. The same files from
  the three: `python/tests/test_page_lab.py`, with an odd page as well (no XML of it can be written); `tests/page_lab.rs`.
- The site_lab demo (0.38 10a): `demos/web/site_lab.{rs,c,py}` on the sources in `demos/web/cafe/`; `.hours` in its style sheet is too pale
  on purpose. `python/tests/test_site_lab.py` compares the three, `tests/site_lab.rs` runs it twice.
- The firing_lab demo (0.39 10a): `demos/num/firing_lab.{rs,c,py}` make up a kiln's log from a seed, then use only the readings. The same
  bits in all three need every number to take the same steps: sums go through arrays, and where C adds a product itself, the product
  has a `volatile` line of its own, as clang and gcc may join the two (`python/tests/test_firing_lab.py`, `tests/firing_lab.rs`).
- The kiln_design demo (0.40 13a): `demos/num/kiln_design.{rs,c,py}`, in the same way. It has many products in C, so that one is compiled with
  `-ffp-contract=off` instead (`python/tests/test_kiln_design.py`, `tests/kiln_design.rs`).
- Numbers of encodings (1 to 40, in the standard's order; 0 is none) and of a URL's parts are `repr(u32)` in Rust; the C constants
  are written out, and a unit test in each file holds them to Rust's.
- A `str` in Python is read as UTF-8 whatever the page's `<meta>` says.
