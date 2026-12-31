#![forbid(unsafe_code)]
//! brightkiln's own GUI toolkit: a retained widget tree, laid out in logical pixels and drawn by brightkiln itself
//! through a renderer-independent draw list (on a [`Surface`], on a GPU `Canvas`, or by your own code).
//!
//! A [`Ui`] owns every widget. Widgets are named by [`WidgetId`]s, numbered from 1 and never reused; the root (id 1)
//! is made by [`Ui::new`] and always fills the viewport. Removing a widget removes its whole subtree, and a removed
//! id fails every check afterwards (`None` or [`UiError::NoSuchWidget`]).
//!
//! **Layout** works in logical pixels (`f32`); [`Ui::set_scale`] maps them to physical pixels (the viewport, the draw
//! list and pointer positions are physical), rounding every edge (not every size) so that neighbours share edges
//! exactly. Each axis of a widget has a [`Size`]: `Fixed(px)`, `Fit` (its content) or `Fill(weight)` (a share of the
//! space left), limited by a minimum and maximum, with padding inside and a margin outside. Containers place their
//! children: a row or column (with a gap and a cross-axis [`Align`]), a grid (columns of `Fixed`, `Fit` or `Fill`
//! tracks) or an anchor box (each child pinned to one of nine [`Anchor`] points plus an offset, overlapping, later
//! children on top; the root is one). Layout runs in two passes, measure (bottom-up) and arrange (top-down), and only
//! when something changed.
//!
//! **Input**: `Ui::handle_event` (with the `window` feature; or the plain [`Ui::pointer_moved`] / [`Ui::pointer_button`]) returns whether the
//! UI consumed the event, so the game can skip it. The topmost widget under the pointer gets it; a press on a button
//! captures the pointer, and the button is clicked when the press is released inside it. Results are polled:
//! [`Ui::poll`] returns [`UiEvent`]s in order, [`Ui::clicked`] says whether a widget was clicked this frame and
//! [`Ui::submitted`] whether a text input was.
//!
//! **Controls**: checkboxes ([`Ui::add_checkbox`]), sliders ([`Ui::add_slider`]), single-line text inputs
//! ([`Ui::add_text_input`]) and viewports ([`Ui::add_viewport`], a render target shown inside the UI, with input
//! passing through to the game) report what the user changed as [`UiEventKind::Changed`] and
//! [`UiEventKind::Submitted`] events; changes made by your own calls queue nothing.
//!
//! **Labels** show their text as given ([`Ui::add_label`]), or wrap at a width of their own
//! ([`Ui::set_wrap_width`]) or at the width the layout gives them, their height following
//! ([`Ui::set_wrap`]), align ([`Ui::set_text_align`]), cut with an ellipsis ([`Ui::set_text_overflow`]) or after
//! some lines ([`Ui::set_max_lines`]), and show rich text ([`Ui::add_rich_label`]); those lay out through the text
//! engine ([`crate::text`]) and draw as [`DrawCmd::Layout`].
//!
//! **Focus and navigation**: enabled, shown buttons, checkboxes, sliders, text inputs and viewports take focus (a click
//! focuses; [`Ui::focus`]). Keys come in through `Ui::handle_event` or plain [`Ui::key`] and [`Ui::type_text`] calls:
//! Tab and Shift+Tab go through the focusable widgets in tree order, the arrow keys move to the nearest one in that
//! direction (or step a slider, or move a text input's caret), Enter or Space presses the focused widget and Escape
//! queues [`UiEventKind::Back`]. Gamepads (and any other input) work through the actions layer:
//! [`Ui::handle_actions`] reads the app's own [`UiNav`] actions. The focused widget is outlined in the theme's focus
//! colour.
//!
//! **Panels** for tools and editors: a split ([`Ui::add_split`]) lays its children out as panes side by side or one
//! under another, with bars between them that the user drags (or moves with the arrow keys) to share the space
//! differently, by weight ([`Ui::set_pane_weight`]) and never below a pane's minimum size. Tabs ([`Ui::add_tabs`])
//! show one of their children (pages) under a bar of headers ([`Ui::set_tab_title`]); a click picks a page, dragging a
//! header reorders them, and Ctrl+Tab switches pages from inside. A scroll box ([`Ui::add_scroll`]) shows part of a
//! column of children that may be larger than it: the mouse wheel ([`Ui::pointer_wheel`]), dragging the content,
//! scrollbars and Page Up / Page Down scroll it, and moving the focus with keys or the gamepad scrolls the focused
//! widget into view. Along a `Fill` axis these three ask only for their children's minimum sizes, so they can be
//! smaller than their content (which is clipped). What the user did comes back as [`UiEventKind::Changed`] (a bar
//! moved, a page picked), [`UiEventKind::Reordered`] and [`UiEventKind::Scrolled`] events.
//!
//! **Docking** for editor layouts: a dock ([`Ui::add_dock`]) holds named panels ([`Ui::add_dock_panel`]) in a tree
//! of splits and stacks of tabs that it manages, plus floating windows over it. The user drags a panel's tab out of
//! its strip and drops it on a target (join a stack, split one on a side, or take an edge of the dock), or anywhere
//! else to float it; floating windows move by their title bar, resize by their edges and come to the top when
//! pressed. Code moves panels with [`Ui::dock_move`]. The arrangement is saved and restored as text, by panel name
//! ([`Ui::dock_layout_text`], [`Ui::set_dock_layout_text`], [`Ui::save_dock_layout`], [`Ui::load_dock_layout`]),
//! and each change the user makes queues [`UiEventKind::Docked`].
//!
//! ```
//! use brightkiln::ui::{DockSide, DockTarget, Size, Ui};
//! let mut ui = Ui::new(800, 500);
//! let dock = ui.add_dock(ui.root()).unwrap();
//! ui.set_size(dock, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
//! let viewport = ui.add_dock_panel(dock, "viewport", "Viewport").unwrap();
//! let outliner = ui.add_dock_panel(dock, "outliner", "Outliner").unwrap();
//! ui.add_label(outliner, "Cube").unwrap();
//! // The outliner along the dock's left edge, a quarter of its width.
//! ui.dock_move(outliner, DockTarget::Split { node: dock, side: DockSide::Left }).unwrap();
//! let saved = ui.dock_layout_text(dock).unwrap();
//! assert_eq!(saved, "brightkiln dock 1\nsplit horizontal\n  1 tabs *outliner\n  3 tabs *viewport\n");
//!
//! // Later: put it back the way it was saved.
//! ui.dock_move(outliner, DockTarget::Float { rect: (100.0, 100.0, 200.0, 150.0) }).unwrap();
//! ui.set_dock_layout_text(dock, &saved).unwrap();
//! ui.layout();
//! assert!(ui.rect(outliner).unwrap().x < ui.rect(viewport).unwrap().x);
//! ```
//!
//! ```
//! use brightkiln::ui::{Orientation, Size, Ui};
//! let mut ui = Ui::new(640, 360);
//! let split = ui.add_split(ui.root(), Orientation::Horizontal).unwrap();
//! ui.set_size(split, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
//! let outliner = ui.add_scroll(split).unwrap(); // pane 1: a long list
//! for i in 0..50 {
//!     ui.add_button(outliner, &format!("Object {i}")).unwrap();
//! }
//! let tabs = ui.add_tabs(split).unwrap(); // pane 2: pages under tab headers
//! ui.set_pane_weight(tabs, 3.0).unwrap();
//! for title in ["Scene", "Settings"] {
//!     let page = ui.add_column(tabs).unwrap();
//!     ui.set_tab_title(page, title).unwrap();
//! }
//! ui.layout();
//! assert_eq!(ui.rect(outliner).unwrap().w, 159); // (640 - 6) / 4 = 158.5, edges rounded
//! ```
//!
//! **Views** for large data: a list ([`Ui::add_list`]), tree ([`Ui::add_tree`]) or table ([`Ui::add_table`]) gets
//! its rows from the app's [`RowSource`] ([`Ui::set_view_source`]), which it asks only for the rows that show (and
//! the counts of expanded rows' children), keeping them in a cache that recycles their buffers as it scrolls; call
//! [`Ui::view_invalidate`] when the data changes. Rows are named by keys the source gives, so the selection
//! ([`Ui::selection`], by [`SelectionMode`]), the cursor ([`Ui::view_cursor`]) and expanded rows
//! ([`Ui::set_expanded`]) survive sorting and reloading. Views scroll themselves and take focus: clicks (with Ctrl or
//! Shift), the arrow keys, Home, End, Page Up and Page Down, Space and Enter work as in a file manager, Left and Right
//! collapse and expand tree rows, and the gamepad's directions move through them. Tables have columns
//! ([`Ui::add_table_column`]) that the user resizes by dragging their headers' edges and sorts by clicking a header.
//! What the user did comes back as [`UiEventKind::Changed`] (the selection), [`UiEventKind::Submitted`] (Enter or a
//! double click, timed by [`Ui::step`]), [`UiEventKind::Expanded`], [`UiEventKind::Collapsed`],
//! [`UiEventKind::Toggled`] (a row's check box), [`UiEventKind::Sorted`] and [`UiEventKind::ColumnResized`] events.
//!
//! **Text editing**: a text input ([`Ui::add_text_input`], one line) and a text area ([`Ui::add_text_area`], many
//! lines, optionally wrapped with [`Ui::set_wrap`]) share one editor: a selection ([`Ui::text_selection`], positions in
//! bytes, as the text engine counts), word and line moves, mouse selection with double and triple clicks, undo and redo
//! in steps ([`Ui::undo`], [`Ui::set_undo_limit`]), copy, cut and paste through a [`Clipboard`]
//! ([`Ui::set_clipboard`]), and IME composition ([`Ui::ime_preedit`], [`Ui::ime_commit`], [`Ui::ime_rect`] for the
//! candidate window). A text area measures and draws only the lines that show, so it holds long texts. Edits queue
//! [`UiEventKind::Changed`]; Enter in a text input or Ctrl+Enter in a text area queues [`UiEventKind::Submitted`].
//! [`Ui::set_find`] looks for text in a field: its matches are underlaid with the theme's `find_match` colour as the
//! text changes, and [`Ui::find_next`], [`Ui::replace_match`] and [`Ui::replace_all`] go through them (0.36).
//! [`Ui::add_find_bar`] is a ready-made bar over these, opened with Ctrl+F (Command+F) in its field.
//! Selected text is underlaid with the theme's `selection` colour (`selection_inactive` while the window is unfocused).
//! The caret blinks on [`Ui::step`]'s clock (the theme's `caret_blink` and `caret_width`) and hides while the window is
//! unfocused ([`Ui::set_window_focus`]); an empty field shows its placeholder ([`Ui::set_placeholder`]).
//!
//! **Property inspectors** for editors: an inspector ([`Ui::add_inspector`]) shows the properties of a
//! [`PropertySource`] (your data: a key, name, [`PropValue`], depth and read-only flag per row) in a name column and
//! an editor column: a checkbox for a bool, a slider for a number with finite bounds (a text input for an unbounded
//! one), a text input for text, a button cycling the options of a choice (Left and Right too), a swatch and a
//! `#rrggbbaa` input for a colour, 2 to 4 number inputs for a vector, and a foldable header for a group (deeper rows
//! after it belong to it; folded rows are not built). Text commits on Enter or when the input loses focus; text
//! that does not parse goes back to the value. Each edit calls [`PropertySource::set`], which may refuse it; the
//! row is read again either way, and an accepted edit queues [`UiEventKind::Edited`] with the key. The source is
//! read only on [`Ui::inspector_refresh`] (call it after your data changes); rows are matched by key, so widgets,
//! focus and hover carry over, and [`Ui::inspector_widget`] gives a row's editor for styling or focus.
//!
//! **Animation**: [`Ui::animate`] moves a property of a widget ([`AnimProp`]: a draw-time offset, opacity or
//! background tint, a fixed size, a scroll offset or a slider's value) from where it is to [`Anim::to`] over a
//! duration, after an optional delay, along an [`Ease`]. Animations advance only with [`Ui::step`] (no wall time):
//! each value is a closed form of the time stepped since it started, so the same steps give bit-identical results.
//! A new animation of the same property replaces the old one from the current value; [`Ui::cancel_anim`] stops
//! one where it is, [`Ui::finish_anims`] jumps to the ends, [`Ui::animating`] asks, and [`Ui::anim_value`] reads a
//! property. Each that reaches its end queues [`UiEventKind::AnimDone`] with its [`AnimId`]. Offset and opacity
//! apply to the widget and everything inside it when drawn (hit tests stay with the layout). The theme's opt-in
//! transitions (durations in seconds, 0 by default): `hover_fade` blends state colours when a widget's state
//! changes, `tab_slide` slides a newly shown tab page in from the side, `float_fade` fades a new floating window
//! in. In immediate style, [`Ui::imm_animate`] animates the last call's widget once per new target.
//!
//! **Immediate style**: for panels rebuilt from game state each frame (debug overlays, quick tools), the
//! `imm_*` calls describe the panel as code instead: between [`Ui::imm_begin`] and [`Ui::imm_end`], `if
//! ui.imm_button("Play")? { .. }`, `ui.imm_checkbox("Sound", &mut sound)?`, `ui.imm_slider(0.0, 1.0, &mut volume)?`,
//! labels, text inputs and images, with rows, columns and grids as nested scopes ([`Ui::imm_begin_row`] ..
//! [`Ui::imm_end_scope`]). They reconcile into ordinary retained widgets: a call reuses last frame's widget with
//! the same kind and place in its scope (or the same [`Ui::imm_id`]), so ids, focus and hover carry over, and widgets
//! not called are removed. What the user did comes back from the next frame's call (a click, or a new value written
//! into your variable). Everything else in this module still applies to those widgets ([`Ui::imm_last`] names
//! the last one), and retained and immediate panels mix freely in one `Ui`. Panels work the same way:
//! [`Ui::imm_begin_split`] (with [`Ui::imm_pane_weight`] for first weights), [`Ui::imm_begin_scroll`] and
//! [`Ui::imm_begin_tabs`] with [`Ui::imm_begin_tab`] pages, whose state (bar positions, scroll offsets, the shown
//! page and the user's tab order) stays in the widgets; for docked tools, run one immediate frame per dock panel.
//!
//! **Menus, context menus and shortcuts**: a menu bar ([`Ui::add_menu_bar`]) holds menus ([`Ui::add_menu`]), which
//! hold items ([`Ui::add_menu_item`]), separators and submenus; a menu added to any other container is a context
//! menu, opened by a right click, the Menu key or Shift+F10 on the widget given it ([`Ui::set_context_menu`]) or from
//! code ([`Ui::open_menu`]). Open menus are popups over everything, kept inside the viewport (flipped, moved, and
//! scrolled when taller than it). Every item runs a **command** ([`Ui::add_command`]), whose state its items show:
//! enabled, checkable ([`CommandCheck::Check`]) or one of a radio group, checked. The same command runs from
//! **shortcuts** ([`Ui::bind_shortcut`], a [`Chord`] in a [`Scope`]: global, or while the focus is inside a widget),
//! and an item shows its command's shortcut. Choosing an item or pressing a shortcut flips a checkable command and
//! queues [`UiEventKind::Command`]. Menus work from the keyboard as desktop menus do: F10 (or a tap of Alt, or
//! Alt+letter for a mnemonic, `&File`) reaches the bar, the arrow keys move, Enter chooses, Escape closes one level.
//! [`Ui::set_platform`] picks the conventions: on a Mac the primary modifier is Cmd and Alt types characters. A
//! focused text input keeps the keys it uses (letters, and Ctrl+C, Ctrl+Z and the like). Shortcuts are saved and
//! read as text for user settings ([`Ui::shortcuts_text`], [`Ui::set_shortcuts_text`]).
//!
//! ```
//! use brightkiln::actions::Mods;
//! use brightkiln::keys::{BK_K_DOWN, BK_K_F, BK_K_RETURN, BK_K_S};
//! use brightkiln::ui::{Chord, Platform, Scope, Size, Ui, UiEventKind};
//!
//! let mut ui = Ui::new(640, 400);
//! ui.set_platform(Platform::Other); // Ctrl is primary, Alt+letter opens menus
//! let bar = ui.add_menu_bar(ui.root()).unwrap();
//! ui.set_size(bar, Size::Fill(1.0), Size::Fit).unwrap();
//! let save = ui.add_command(Some("file.save")).unwrap();
//! ui.bind_shortcut(save, Chord::primary(BK_K_S, Mods::NONE), Scope::Global).unwrap();
//! let file = ui.add_menu(bar, "&File").unwrap();
//! let open = ui.add_menu_item(file, "&Open...", None).unwrap(); // a command of its own
//! ui.add_menu_item(file, "&Save", Some(save)).unwrap();        // shows "Ctrl+S"
//!
//! // Alt+F opens File with Open highlighted; Down and Enter choose Save.
//! ui.key(BK_K_F, true, Mods::ALT);
//! assert_eq!(ui.menu_highlight(), Some(open));
//! ui.key(BK_K_DOWN, true, Mods::NONE);
//! ui.key(BK_K_RETURN, true, Mods::NONE);
//! // The shortcut runs the same command.
//! ui.key(BK_K_S, true, Mods::CTRL);
//! let ran: Vec<_> = std::iter::from_fn(|| ui.poll())
//!     .filter_map(|e| match e.kind {
//!         UiEventKind::Command { command } => Some(command),
//!         _ => None,
//!     })
//!     .collect();
//! assert_eq!(ran, vec![save, save]);
//! assert_eq!(ui.shortcuts_text(), "brightkiln shortcuts 1\nfile.save = primary+s\n");
//! ```
//!
//! **Modal dialogs**: a dialog ([`Ui::add_dialog`]) is a window over the UI that holds the keyboard and the pointer
//! while open ([`Ui::open_dialog`]): a title bar, a body for your widgets ([`Ui::dialog_body`], a scroll box) and a
//! row of buttons ([`Ui::add_dialog_button`]), each answering a `u32` result. Dialogs stack, centred, with the
//! theme's `dim` drawn under the top one. Presses outside it reach nothing, Tab and the arrows stay inside, only
//! shortcuts scoped inside it run and menu bars outside cannot be reached (its context menus work); the focus moves
//! inside and comes back when it closes. A button, Enter (the default, [`Ui::set_dialog_default`]) or Escape (the
//! cancel result, [`Ui::set_dialog_cancel`]) closes it, queuing [`UiEventKind::DialogClosed`] with the result; a
//! holding dialog ([`Ui::set_dialog_hold`]) queues [`UiEventKind::DialogResponse`] instead and waits for
//! [`Ui::close_dialog`]. [`Ui::message_dialog`] and [`Ui::question_dialog`] are built in.
//!
//! ```
//! use brightkiln::actions::Mods;
//! use brightkiln::keys::{BK_K_END, BK_K_RETURN};
//! use brightkiln::ui::{Ui, UiEventKind};
//!
//! let mut ui = Ui::new(640, 400);
//! let rename_button = ui.add_button(ui.root(), "Rename...").unwrap();
//! let rename = ui.add_dialog("Rename layer").unwrap();
//! let body = ui.dialog_body(rename).unwrap();
//! let name = ui.add_text_input(body, "Layer 1").unwrap();
//! let ok = ui.add_dialog_button(rename, "OK", 1).unwrap();
//! ui.add_dialog_button(rename, "Cancel", 0).unwrap();
//! ui.set_dialog_default(rename, Some(ok)).unwrap();
//! ui.set_dialog_cancel(rename, Some(0)).unwrap();
//!
//! ui.focus(rename_button).unwrap();
//! ui.open_dialog(rename).unwrap();
//! assert_eq!(ui.focused(), Some(name)); // the first focusable widget inside
//! ui.key(BK_K_END, true, Mods::NONE);
//! ui.type_text(" copy");
//! ui.key(BK_K_RETURN, true, Mods::NONE); // submits the input, then presses OK
//! let closed: Vec<u32> = std::iter::from_fn(|| ui.poll())
//!     .filter_map(|e| match e.kind {
//!         UiEventKind::DialogClosed { result } if e.widget == rename => Some(result),
//!         _ => None,
//!     })
//!     .collect();
//! assert_eq!(closed, vec![1]);
//! assert_eq!(ui.text(name), Some("Layer 1 copy"));
//! assert_eq!(ui.focused(), Some(rename_button)); // given back
//! ```
//!
//! **Colour pickers**: a picker ([`Ui::add_color_picker`]) holds a colour as codes at 8 or 16 bits (a document's
//! depths) exactly: an HSV square with hue and alpha strips, the old and new colours, preset swatches
//! ([`Ui::set_color_picker_swatches`]) and recent colours ([`Ui::recent_colors`], shared by every picker), and R, G,
//! B, A, H, S, V and hex fields whose text, typed back as shown, gives the same codes. [`Ui::color_picker_f32`] gives
//! the colour as floats for a document's tools; each change the user makes queues [`UiEventKind::Changed`] on the
//! picker. [`Ui::color_dialog`] puts one in a dialog with OK and Cancel. The picker's pictures are images the UI owns
//! (ids from `0x8000_0000`, freed with their widget), which [`Ui::image_pixels`] reads like registered ones for apps
//! drawing the draw list themselves.
//!
//! **Thumbnail grids**: a grid ([`Ui::add_thumbnail_grid`]) is a view whose items, from a [`RowSource`], show as
//! square thumbnails with labels in rows that wrap to its width; only the rows that show are asked for and drawn, and
//! the selection, cursor and events are a list's (the arrows move by item and row). It asks for pictures by event:
//! an item that comes into view without one queues [`UiEventKind::ThumbnailWanted`], and [`Ui::set_thumbnail`] keeps
//! a copy shrunk to the box at the physical size, as an image the UI owns. The copies stay under a byte budget
//! ([`Ui::set_thumbnail_budget`]), the least recently shown dropped first and those that show kept. A right press on
//! an item (or a row of any view) moves the cursor there before the context menu opens.
//!
//! ```
//! use brightkiln::ui::{RowSource, Size, Ui, UiEventKind, ViewRow};
//! use brightkiln::Surface;
//! struct Files;
//! impl RowSource for Files {
//!     fn count(&mut self, _parent: Option<u64>) -> usize {
//!         1_000_000
//!     }
//!     fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
//!         row.cell(&format!("IMG_{index:06}.png"));
//!     }
//! }
//! let mut ui = Ui::new(640, 400);
//! let grid = ui.add_thumbnail_grid(ui.root()).unwrap();
//! ui.set_size(grid, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
//! ui.set_view_source(grid, Box::new(Files)).unwrap();
//! ui.layout();
//! while let Some(e) = ui.poll() {
//!     if let UiEventKind::ThumbnailWanted { key } = e.kind {
//!         ui.set_thumbnail(grid, key, &Surface::new(300, 200)).unwrap(); // load the file's picture here
//!     }
//! }
//! assert_eq!(ui.thumbnail_count(grid), Some(15)); // 5 across, 3 rows: only what shows
//! ```
//!
//! **Themes as text**: [`Theme::to_text`] / [`Theme::from_text`] (and [`Theme::save`] / [`Theme::load`] for files)
//! keep a look in a small text format of brightkiln's own, one `name = value` per line:
//!
//! ```text
//! brightkiln theme 1
//! # Everything left out keeps the default (dark) theme's value.
//! button.normal.background = 120 60 40
//! button.hovered.background = 150 80 50 255   # R G B, or R G B A
//! button.padding = 12 6                       # all sides, X Y, or left top right bottom
//! button.text_px = 18
//! focus = 255 196 64
//! slider_length = 140
//! ```
//!
//! The first line that is not blank or a comment is `brightkiln theme 1`; `#` starts a comment that runs to the end of
//! the line. Each setting may come at most once, in any order. Styles are `panel`, `label`, `button`, `image`,
//! `checkbox`, `slider`, `text_input`, `viewport`, `split`, `tabs`, `tab`, `scroll`, `scrollbar`, `dock`, `float`,
//! `dock_preview`, `view`, `row`, `column_header`, `menu_bar`, `menu`, `menu_item`, `dialog`, `dialog_title`,
//! `color_picker` and `thumbnail`, each with `STYLE.STATE.PART` colours (states `normal`, `hovered`, `pressed`,
//! `disabled`; parts `background`, `border`, `text`), `STYLE.padding`, `STYLE.text_px` and `STYLE.border_width`;
//! theme-wide are `focus`, `slider_length`, `text_input_length`, `split_width`, `scrollbar_width`, `dock_tear`,
//! `float_border`, `dock_target`, `tree_indent`, `selection`, `selection_inactive`, `find_match`,
//! `find_current`, `link`, `link_hover`, `dim`,
//! `placeholder`, `thumbnail_gap`, `hover_fade`, `tab_slide`, `float_fade`, `caret_blink` and `caret_width`. A colour
//! is 3 or 4 whole numbers from 0 to 255 (3 is opaque); other numbers are decimal (`2`, `0.5`, `1e3`). Values must be
//! within the limits [`Theme`] and [`WidgetStyle`] list. Reading is all or nothing: a wrong line gives
//! [`ThemeError::Parse`] with its line number (from 1). [`Theme::to_text`] writes every setting in a fixed order with
//! numbers that read back exactly.
//!
//! The same toolkit is in C (`bk_ui_*`, docs/c-api.md, section "UI") and Python (`brightkiln.ui`, docs/reference.md
//! and the tutorial's section 16, "User interface"); `demos/ui/ui_demo.py` shows every part of it.
//!
//! ```
//! use brightkiln::ui::{Align, Anchor, Size, Ui};
//! use brightkiln::{Color, Surface};
//!
//! let mut ui = Ui::new(320, 240);
//! let menu = ui.add_column(ui.root()).unwrap();
//! ui.set_anchor(menu, Anchor::Center, (0.0, 0.0)).unwrap();
//! ui.set_gap(menu, 8.0).unwrap();
//! ui.set_align(menu, Align::Stretch).unwrap();
//! ui.add_label(menu, "Main menu").unwrap();
//! let play = ui.add_button(menu, "Play").unwrap();
//! let quit = ui.add_button(menu, "Quit").unwrap();
//! ui.set_size(quit, Size::Fixed(120.0), Size::Fit).unwrap();
//!
//! // A click: press and release inside the button.
//! ui.layout();
//! let r = ui.rect(play).unwrap();
//! let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
//! assert!(ui.pointer_button(1, true, x, y)); // consumed: the game should not see it
//! assert!(ui.pointer_button(1, false, x, y));
//! assert!(ui.clicked(play) && !ui.clicked(quit));
//! assert_eq!(ui.poll().map(|e| e.widget), Some(play));
//!
//! let mut screen = Surface::new(320, 240);
//! screen.fill(Color::new(10, 10, 20, 255));
//! ui.draw(&mut screen); // also ends the frame: clicked() is false again until the next click
//! assert!(!ui.clicked(play));
//! ```

mod anim;
mod chart;
mod cursor;
mod dialogs;
mod dock;
mod draw;
mod find_bar;
mod focus;
mod imm;
mod inspector;
mod label;
#[cfg(test)]
mod label_tests;
mod layout;
mod menus;
mod owned;
mod panels;
mod picker;
mod shortcuts;
#[cfg(test)]
mod tests;
mod text_edit;
mod theme;
mod theme_text;
mod views;
pub(crate) use views::shrink_rgba;
mod widgets;

pub use crate::unicode::FindOptions;
pub use anim::{Anim, AnimId, AnimProp, Ease};
pub use dialogs::{Answer, Buttons};
pub use dock::{DockLayoutError, DockSide, DockTarget};
pub use draw::DrawCmd;
pub use find_bar::FindBarPart;
pub use focus::UiNav;
pub use inspector::{PropValue, Property, PropertySource};
pub use label::layout_font;
pub(crate) use label::layout_font_num;
pub use label::TextOverflow;
pub use menus::{CommandCheck, CommandId, Platform};
pub use panels::Orientation;
pub use picker::{parse_color_text, ColorMap, PickerPart};
pub use shortcuts::{Chord, Scope, ShortcutError};
#[doc(hidden)]
pub use text_edit::set_text_chunks;
pub use text_edit::{Clipboard, FindStatus};
pub use theme::{StateColors, Theme, WidgetStyle};
pub use theme_text::ThemeError;
pub use views::{starts_with_folded, RowSource, SelectionMode, ViewRow};

use crate::surface::{Color, Rect, Surface};
use crate::text::Font;
use std::collections::VecDeque;

/// Largest length (logical pixels) any size, padding, margin, gap or offset may have.
const MAX_LEN: f32 = 1_000_000.0;
/// Most events [`Ui::poll`] keeps waiting; older ones are dropped first.
const MAX_QUEUED: usize = 4096;

/// A widget of a [`Ui`]: a number from 1, never reused. The root is `WidgetId(1)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WidgetId(pub u32);

/// A font registered with [`Ui::register_font`]; `FontId(1)` is the built-in font, [`Font::builtin`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontId(pub u32);

/// An image registered with [`Ui::register_image`], numbered from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageId(pub u32);

/// How long a widget is along one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// Exactly this many logical pixels (padding included).
    Fixed(f32),
    /// Just big enough for its content (the default).
    Fit,
    /// A share of the space its row or column has left, by weight (in grids and anchor boxes, all of the cell or box);
    /// never less than its content while there is room.
    Fill(f32),
}

/// Where a child goes across a row or column (or inside a grid cell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Top (in a row) or left (in a column).
    Start,
    /// Centred.
    Center,
    /// Bottom or right.
    End,
    /// The whole cross size (the default). Children with a `Fixed` size keep it, at the start.
    Stretch,
}

/// One of the nine points of an anchor box a child is pinned to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// The top-left corner.
    TopLeft,
    /// The top edge, centred across.
    Top,
    /// The top-right corner.
    TopRight,
    /// The left edge, centred down.
    Left,
    /// The centre.
    Center,
    /// The right edge, centred down.
    Right,
    /// The bottom-left corner.
    BottomLeft,
    /// The bottom edge, centred across.
    Bottom,
    /// The bottom-right corner.
    BottomRight,
}

impl Anchor {
    /// Horizontal and vertical placement.
    fn aligns(self) -> [Align; 2] {
        use Align::{Center as C, End as E, Start as S};
        match self {
            Anchor::TopLeft => [S, S],
            Anchor::Top => [C, S],
            Anchor::TopRight => [E, S],
            Anchor::Left => [S, C],
            Anchor::Center => [C, C],
            Anchor::Right => [E, C],
            Anchor::BottomLeft => [S, E],
            Anchor::Bottom => [C, E],
            Anchor::BottomRight => [E, E],
        }
    }
}

/// Space on each side, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    /// Space on the left.
    pub left: f32,
    /// Space at the top.
    pub top: f32,
    /// Space on the right.
    pub right: f32,
    /// Space at the bottom.
    pub bottom: f32,
}

impl Edges {
    /// No space on any side.
    pub const ZERO: Edges = Edges { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 };

    /// Space on each side, in the order left, top, right, bottom.
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self { left, top, right, bottom }
    }

    /// The same on every side.
    pub const fn all(v: f32) -> Self {
        Self::new(v, v, v, v)
    }

    /// `x` left and right, `y` top and bottom.
    pub const fn xy(x: f32, y: f32) -> Self {
        Self::new(x, y, x, y)
    }

    fn lo(&self, axis: usize) -> f32 {
        if axis == 0 {
            self.left
        } else {
            self.top
        }
    }

    fn hi(&self, axis: usize) -> f32 {
        if axis == 0 {
            self.right
        } else {
            self.bottom
        }
    }

    fn sum(&self, axis: usize) -> f32 {
        self.lo(axis) + self.hi(axis)
    }

    fn valid(&self) -> bool {
        [self.left, self.top, self.right, self.bottom].iter().all(|&v| len_ok(v))
    }
}

/// What a widget is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetKind {
    /// Children side by side, left to right.
    Row,
    /// Children one under another.
    Column,
    /// Children in cells, row by row.
    Grid,
    /// Children pinned to anchor points, overlapping (the root is one).
    AnchorBox,
    /// A line of text.
    Label,
    /// A button with a text label.
    Button,
    /// A registered image.
    Image,
    /// A box that is checked or not, with a label.
    Checkbox,
    /// A value from a range, picked along a horizontal track.
    Slider,
    /// One line of editable text.
    TextInput,
    /// A render target (an image redrawn by the app) shown inside the UI; input passes through it to the game.
    Viewport,
    /// Panes with draggable bars between them ([`Ui::add_split`]).
    Split,
    /// Pages with a bar of headers that picks the one shown ([`Ui::add_tabs`]).
    Tabs,
    /// Children in a column that may be larger than the box, which scrolls ([`Ui::add_scroll`]).
    Scroll,
    /// Named panels in a tree of splits and stacks of tabs it manages, plus floating windows ([`Ui::add_dock`]).
    Dock,
    /// A dock's floating window: a title bar over its own tree of splits and stacks ([`Ui::add_dock`]).
    Float,
    /// Rows from a [`RowSource`], only those that show made ([`Ui::add_list`]).
    List,
    /// Rows with children shown indented under them while expanded ([`Ui::add_tree`]).
    Tree,
    /// A tree whose rows show cells in resizable columns under a header ([`Ui::add_table`]).
    Table,
    /// Many lines of editable text, scrolled or wrapped ([`Ui::add_text_area`]).
    TextArea,
    /// Named values from a [`PropertySource`], each with an editor for its type ([`Ui::add_inspector`]).
    Inspector,
    /// A row of menu titles, each opening its menu ([`Ui::add_menu_bar`]).
    MenuBar,
    /// A menu: items, separators and submenus, shown only while open ([`Ui::add_menu`]).
    Menu,
    /// A menu's item, running a command ([`Ui::add_menu_item`]).
    MenuItem,
    /// A line between a menu's items ([`Ui::add_menu_separator`]).
    MenuSeparator,
    /// A modal window over the UI: a title, a body and a row of buttons ([`Ui::add_dialog`]).
    Dialog,
    /// An HSV square, hue and alpha strips, swatches and fields picking a colour ([`Ui::add_color_picker`]).
    ColorPicker,
    /// Items from a [`RowSource`] as thumbnails with labels in a scrolling grid, only those that show made
    /// ([`Ui::add_thumbnail_grid`]).
    Thumbnails,
    /// Fields and buttons that find and replace text in a text field ([`Ui::add_find_bar`]; 0.36).
    FindBar,
    /// A [`Chart`](crate::num::chart::Chart) ([`Ui::add_chart`]; 0.39).
    Chart,
}

impl WidgetKind {
    /// Whether widgets of this kind hold children.
    pub fn is_container(self) -> bool {
        matches!(
            self,
            WidgetKind::Row
                | WidgetKind::Column
                | WidgetKind::Grid
                | WidgetKind::AnchorBox
                | WidgetKind::Split
                | WidgetKind::Tabs
                | WidgetKind::Scroll
                | WidgetKind::Dock
                | WidgetKind::Float
                | WidgetKind::Inspector
        )
    }

    /// Whether widgets of this kind scroll their content: scroll boxes, lists, trees and tables.
    fn scrolls(self) -> bool {
        matches!(
            self,
            WidgetKind::Scroll
                | WidgetKind::List
                | WidgetKind::Tree
                | WidgetKind::Table
                | WidgetKind::Thumbnails
                | WidgetKind::TextArea
        )
    }

    /// Whether widgets of this kind are views (lists, trees, tables and thumbnail grids).
    fn is_view(self) -> bool {
        matches!(self, WidgetKind::List | WidgetKind::Tree | WidgetKind::Table | WidgetKind::Thumbnails)
    }
}

/// Something that happened to a widget, from [`Ui::poll`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiEvent {
    /// The widget it happened to.
    pub widget: WidgetId,
    /// What happened.
    pub kind: UiEventKind,
}

/// The kinds of [`UiEvent`] (more come with more widgets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UiEventKind {
    /// A button was pressed and released inside it, or pressed through the keyboard or the accept action.
    Clicked,
    /// The user changed a checkbox, a slider's value or a text input's text, moved a split's bar, picked a tab or
    /// changed a view's selection (read the new value from the widget).
    Changed,
    /// Enter (or the accept action) in a text input, or Enter, the accept action or a double click on a view's row
    /// (read [`Ui::view_cursor`]).
    Submitted,
    /// Escape or the back action; the widget is the focused one, or the root when nothing has focus.
    Back,
    /// The user scrolled a scroll box (read [`Ui::scroll_offset`]).
    Scrolled,
    /// The user moved a tab to another place (read the order from [`Ui::children`]).
    Reordered,
    /// The user changed a dock's arrangement: moved a panel, or moved, resized or raised a floating window (read it
    /// with [`Ui::dock_layout_text`]). The widget is the dock.
    Docked,
    /// The user expanded a tree's (or table's) row with this key: load its children now if they are not yet.
    Expanded {
        /// The row's key.
        key: u64,
    },
    /// The user collapsed the row with this key.
    Collapsed {
        /// The row's key.
        key: u64,
    },
    /// The user clicked the check box of the row with this key (or pressed Space on it): change your data and call
    /// [`Ui::view_invalidate`].
    Toggled {
        /// The row's key.
        key: u64,
    },
    /// The user clicked a table's column header: sort your data by it and call [`Ui::view_invalidate`]. The header
    /// shows the arrow already ([`Ui::sort_indicator`]).
    Sorted {
        /// The column.
        column: u32,
        /// True to sort ascending.
        ascending: bool,
    },
    /// The user resized a table's column by dragging its edge (read [`Ui::column_width`]).
    ColumnResized {
        /// The column.
        column: u32,
    },
    /// The user edited the inspector's property with this key and its [`PropertySource`] took the new value (an
    /// inspector queues this instead of its editors' own events).
    Edited {
        /// The property's key.
        key: u64,
    },
    /// An animation of this widget reached its end ([`Ui::animate`]; not when it was cancelled or replaced).
    AnimDone {
        /// The animation.
        anim: AnimId,
    },
    /// The user ran a command: chose a menu item (the widget is the item) or pressed a shortcut (the widget is the
    /// focused one, or the root). A checkable command has already flipped ([`Ui::command_checked`]).
    Command {
        /// The command.
        command: CommandId,
    },
    /// The user opened this menu (from its bar, as a submenu or as a context menu: [`Ui::menu_target`]).
    MenuOpened,
    /// This menu closed (the user chose an item, pressed Escape or clicked elsewhere).
    MenuClosed,
    /// The dialog closed with this result: a button's ([`Ui::add_dialog_button`]), the cancel result on Escape, or
    /// the one given to [`Ui::close_dialog`]. A built-in dialog is gone by now.
    DialogClosed {
        /// The result.
        result: u32,
    },
    /// The user answered a dialog that holds ([`Ui::set_dialog_hold`]): it stays open until you close it.
    DialogResponse {
        /// The result of the button pressed (or the cancel result on Escape).
        result: u32,
    },
    /// The item with this key shows in a thumbnail grid without a thumbnail: give it one with
    /// [`Ui::set_thumbnail`] (now or later, from another thread's work). Asked once each time the item comes into
    /// view, and again after its copy was forgotten, dropped by the budget or made stale by a new scale or size.
    ThumbnailWanted {
        /// The item's key.
        key: u64,
    },
    /// The user dragged a movable row ([`ViewRow::movable`]) to another place among its siblings (0.34): move
    /// it in the source's data so that it is the parent's row `index` (counted with it taken out), then call
    /// [`Ui::view_invalidate`]. The view changes nothing itself.
    RowMoved {
        /// The row's key.
        key: u64,
        /// Its new index among its siblings.
        index: u32,
    },
    /// The user dragged a movable row into another parent (0.34), in a tree whose rows may move anywhere
    /// ([`Ui::set_rows_move_anywhere`]): move it in the source's data so that it is row `index` of `parent`
    /// (`None`: the top level), then call [`Ui::view_invalidate`]. A move among its own siblings still queues
    /// [`UiEventKind::RowMoved`].
    RowMovedTo {
        /// The row's key.
        key: u64,
        /// The key of its new parent (`None`: the top level).
        parent: Option<u64>,
        /// Its index among the new parent's rows.
        index: u32,
    },
    /// The user dragged rows of a view that lets them be dragged out ([`Ui::set_rows_drag_out`], 0.36): the rows
    /// dragged are the view's selection now, and the press is over for the `Ui`. While the button is held, give what
    /// they stand for to the system (`Display::drag_files` for files).
    DragOut {
        /// The key of the row under the press.
        key: u64,
    },
    /// Tab was pressed in a text input that completes ([`Ui::set_tab_completes`]; 0.34): complete its text.
    Complete,
    /// The user opened a link of a rich label (0.36): clicked it (pressed and released on the same link) or pressed
    /// Enter, Space or the accept action while it had the keyboard focus; or a link of a rich text area (0.36):
    /// clicked it with Ctrl (Command on a Mac) held, or pressed Ctrl+Enter (Command+Enter) with the caret in it. The
    /// widget is the label or text area; `tag` is the link's span's tag
    /// ([`RichText::push_tagged_span`](crate::text::RichText::push_tagged_span)).
    LinkActivated {
        /// The link's tag.
        tag: u64,
    },
    /// The user asked to close this tab page, made closable with [`Ui::set_tab_closable`] (0.34): its close
    /// mark was clicked, or its header middle-clicked. The page stays: remove it, or keep it (after asking, say).
    CloseRequested,
}

/// Why a [`Ui`] call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiError {
    /// The id is not a live widget (removed, or never made).
    NoSuchWidget,
    /// Children can only be added to rows, columns, grids, anchor boxes, splits, tabs and scroll boxes.
    NotAContainer,
    /// The call does not apply to this kind of widget (such as setting the text of a row).
    WrongKind,
    /// The root cannot be removed, resized or moved: it always fills the viewport.
    Root,
    /// A value is out of range (named in the message).
    InvalidValue(&'static str),
    /// The font id is not registered.
    NoSuchFont,
    /// The image id is not registered.
    NoSuchImage,
    /// No widget ids are left (about four billion were made).
    TooManyWidgets,
    /// An immediate-style call out of place (named in the message), such as one outside `imm_begin` / `imm_end`.
    Immediate(&'static str),
    /// A change a dock does not allow (named in the message), such as adding children to its splits or stacks.
    Dock(&'static str),
    /// A shortcut that cannot be bound (named in the message): a bad key, or keys already bound in that scope.
    Shortcut(String),
}

impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UiError::NoSuchWidget => write!(f, "no such widget (it was removed, or never made)"),
            UiError::NotAContainer => write!(
                f,
                "only containers (rows, columns, grids, anchor boxes, splits, tabs, scroll boxes) hold children"
            ),
            UiError::WrongKind => write!(f, "that does not apply to this kind of widget"),
            UiError::Root => write!(f, "the root widget always fills the viewport"),
            UiError::InvalidValue(what) => write!(f, "invalid value: {what}"),
            UiError::NoSuchFont => write!(f, "no such font"),
            UiError::NoSuchImage => write!(f, "no such image"),
            UiError::TooManyWidgets => write!(f, "no widget ids left"),
            UiError::Immediate(what) | UiError::Dock(what) => write!(f, "{what}"),
            UiError::Shortcut(what) => write!(f, "{what}"),
        }
    }
}

impl std::error::Error for UiError {}

/// What a widget holds, by kind.
#[derive(Clone, Debug)]
enum Content {
    Row,
    Column,
    Grid(Vec<Size>),
    AnchorBox,
    Label(String),
    Button(String),
    Image(ImageId, Color),
    Checkbox(String, bool),
    Slider(widgets::SliderState),
    Text(Box<text_edit::TextEditor>),
    Viewport(ImageId),
    Split(panels::SplitState),
    Tabs(panels::TabsState),
    Scroll(panels::ScrollState),
    Dock(dock::DockState),
    Float(dock::FloatState),
    View(Box<views::ViewState>),
    Inspector(Vec<Size>),
    MenuBar(Vec<(WidgetId, [f32; 4])>),
    Menu(String),
    MenuItem(Box<menus::ItemState>),
    MenuSeparator,
    Dialog(Box<dialogs::DialogState>),
    ColorPicker(Box<picker::PickerState>),
    FindBar(Box<find_bar::FindBar>),
    Chart(Box<chart::ChartState>),
}

impl Content {
    fn kind(&self) -> WidgetKind {
        match self {
            Content::Row => WidgetKind::Row,
            Content::Column => WidgetKind::Column,
            Content::Grid(_) => WidgetKind::Grid,
            Content::AnchorBox => WidgetKind::AnchorBox,
            Content::Label(_) => WidgetKind::Label,
            Content::Button(_) => WidgetKind::Button,
            Content::Image(..) => WidgetKind::Image,
            Content::Checkbox(..) => WidgetKind::Checkbox,
            Content::Slider(_) => WidgetKind::Slider,
            Content::Text(e) if e.multi => WidgetKind::TextArea,
            Content::Text(_) => WidgetKind::TextInput,
            Content::Viewport(_) => WidgetKind::Viewport,
            Content::Split(_) => WidgetKind::Split,
            Content::Tabs(_) => WidgetKind::Tabs,
            Content::Scroll(_) => WidgetKind::Scroll,
            Content::Dock(_) => WidgetKind::Dock,
            Content::Float(_) => WidgetKind::Float,
            Content::View(v) => v.kind,
            Content::Inspector(_) => WidgetKind::Inspector,
            Content::MenuBar(_) => WidgetKind::MenuBar,
            Content::Menu(_) => WidgetKind::Menu,
            Content::MenuItem(_) => WidgetKind::MenuItem,
            Content::MenuSeparator => WidgetKind::MenuSeparator,
            Content::Dialog(_) => WidgetKind::Dialog,
            Content::ColorPicker(_) => WidgetKind::ColorPicker,
            Content::FindBar(_) => WidgetKind::FindBar,
            Content::Chart(_) => WidgetKind::Chart,
        }
    }
}

/// Layout settings of one widget. Axis 0 is x, axis 1 is y.
#[derive(Clone, Debug)]
struct Props {
    size: [Size; 2],
    min: [f32; 2],
    max: [f32; 2],
    padding: Option<Edges>,
    margin: Edges,
    gap: f32,
    align: Align,
    anchor: Anchor,
    offset: [f32; 2],
}

impl Default for Props {
    fn default() -> Self {
        Self {
            size: [Size::Fit; 2],
            min: [0.0; 2],
            max: [f32::INFINITY; 2],
            padding: None,
            margin: Edges::ZERO,
            gap: 0.0,
            align: Align::Stretch,
            anchor: Anchor::TopLeft,
            offset: [0.0; 2],
        }
    }
}

#[derive(Clone, Debug)]
struct Node {
    parent: Option<WidgetId>,
    children: Vec<WidgetId>,
    content: Content,
    props: Props,
    style: Option<WidgetStyle>,
    font: FontId,
    visible: bool,
    enabled: bool,
    weight: f32,                          // share of its split, as a pane
    title: String,                        // tab title, as a page
    closable: bool,                       // a close mark on its tab header, as a page
    fit_scale: f32, // share of the theme's length a slider or text input asks for (inspector editors)
    label: Option<Box<label::LabelText>>, // a label's wrapping, alignment, cutting and rich text (0.35)
    cut: bool,      // a label's text was not all shown at the last draw
    // Layout results.
    shown: bool,
    fit: [f32; 2],
    lrect: [f32; 4],  // logical x0, y0, x1, y1
    rect: Rect,       // physical
    clip: Rect,       // physical: what the ancestors let it show in
    child_clip: Rect, // physical: what it lets its children show in
    parts: Vec<panels::Part>,
}

impl Node {
    fn new(parent: Option<WidgetId>, content: Content) -> Self {
        Self {
            parent,
            children: Vec::new(),
            content,
            props: Props::default(),
            style: None,
            font: FontId(1),
            visible: true,
            enabled: true,
            weight: 1.0,
            title: String::new(),
            closable: false,
            fit_scale: 1.0,
            label: None,
            cut: false,
            shown: false,
            fit: [0.0; 2],
            lrect: [0.0; 4],
            rect: Rect { x: 0, y: 0, w: 0, h: 0 },
            clip: Rect { x: 0, y: 0, w: 0, h: 0 },
            child_clip: Rect { x: 0, y: 0, w: 0, h: 0 },
            parts: Vec::new(),
        }
    }
}

fn len_ok(v: f32) -> bool {
    (0.0..=MAX_LEN).contains(&v)
}

fn size_ok(s: Size) -> bool {
    match s {
        Size::Fixed(v) => len_ok(v),
        Size::Fit => true,
        Size::Fill(w) => w.is_finite() && w > 0.0 && w <= MAX_LEN,
    }
}

fn check(ok: bool, what: &'static str) -> Result<(), UiError> {
    if ok {
        Ok(())
    } else {
        Err(UiError::InvalidValue(what))
    }
}

pub(crate) fn intersect(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let x1 = (a.x as i64 + a.w as i64).min(b.x as i64 + b.w as i64);
    let y1 = (a.y as i64 + a.h as i64).min(b.y as i64 + b.h as i64);
    Rect { x: x0, y: y0, w: (x1 - x0 as i64).max(0) as i32, h: (y1 - y0 as i64).max(0) as i32 }
}

pub(crate) fn contains(r: Rect, x: i32, y: i32) -> bool {
    let (x, y) = (x as i64, y as i64);
    x >= r.x as i64 && y >= r.y as i64 && x < r.x as i64 + r.w as i64 && y < r.y as i64 + r.h as i64
}

/// A GPU copy of a registered image: made on first use by `draw_canvas`, or given by `set_gpu_image` (pinned: never
/// replaced by an upload).
#[cfg(feature = "gpu")]
struct GpuSlot {
    image: crate::gpu::GpuImage,
    pinned: bool,
}

#[cfg(feature = "gpu")]
type GpuImages = Vec<Option<GpuSlot>>;

/// A tree of widgets, its layout, its look and its input state. See the [module docs](self).
pub struct Ui {
    nodes: Vec<Option<Node>>, // index = id - 1
    next_id: u32,
    viewport: (u32, u32),
    scale: f32,
    theme: Theme,
    fonts: Vec<Font>,
    /// The fonts as a font set for laid-out text: bk_sans, then each registered font as a family of its own.
    set: crate::text::FontSet,
    images: Vec<Surface>,
    #[cfg(feature = "gpu")]
    gpu_images: GpuImages,
    layout_dirty: bool,
    draw_dirty: bool,
    order: Vec<WidgetId>, // shown widgets, in drawing order
    cmds: Vec<DrawCmd>,
    // Input.
    pointer: Option<(i32, i32)>,
    hovered: Option<WidgetId>,
    capture: Option<WidgetId>,
    queue: VecDeque<UiEvent>,
    clicks: Vec<WidgetId>,
    focus: Option<WidgetId>,
    keys_held: Vec<i32>, // key presses the UI consumed, so their releases are consumed too
    key_nav: bool,
    submits: Vec<WidgetId>,
    imm: imm::ImmState,
    drag: Option<panels::Drag>,
    hover_part: Option<(WidgetId, panels::PartKind)>,
    hot_link: Option<(WidgetId, u64)>, // the label link under the pointer (`hovered_link`)
    link_press: Option<(WidgetId, u64)>, // the link (a label's, a text area's) a left press went down on
    rich_clip: Option<(String, text_edit::ClipRuns)>, // the text a rich text area last copied, with its runs
    reveal: bool,                      // scroll the focused widget into view at the next layout
    view_sources: std::collections::BTreeMap<WidgetId, Box<dyn RowSource>>,
    mods: crate::actions::Mods, // modifier keys held, as of the last key
    time: f64,                  // seconds stepped
    stepped: bool,
    clipboard: Box<dyn Clipboard>,
    text_click: Option<(WidgetId, f64, u8, (i32, i32))>, // the last press on text: when, which click, where
    blink: (Option<WidgetId>, f64), // the text field the caret blinks in, and when its blinking last restarted
    window_focus: bool,             // whether the window has the keyboard focus (`set_window_focus`)
    inspectors: std::collections::BTreeMap<WidgetId, inspector::Inspector>,
    insp_focus: Option<WidgetId>, // the inspector text input that had focus when last checked
    cursors: std::collections::BTreeMap<WidgetId, u32>, // widgets' own cursor shapes
    anim: anim::AnimState,
    menus: menus::MenuSys,
    dialogs: dialogs::DialogSys,
    owned: Vec<Option<OwnedImage>>, // index = id - OWNED_BASE
    owned_free: std::collections::BTreeSet<u32>,
    find_bars: std::collections::BTreeSet<WidgetId>,
    pickers: std::collections::BTreeSet<WidgetId>,
    /// Chart widgets.
    charts: std::collections::BTreeSet<WidgetId>,
    picker_focus: Option<WidgetId>, // the picker field that had focus when last checked
    recent_colors: Vec<[u16; 4]>,   // 16-bit codes, newest first
    recent_gen: u64,
    grid_wants: Vec<(WidgetId, u64)>, // thumbnails asked for during a layout, queued after it
}

/// The font set every `Ui` starts from, built once: clones share its glyph cache.
fn base_set() -> crate::text::FontSet {
    static SET: std::sync::OnceLock<crate::text::FontSet> = std::sync::OnceLock::new();
    SET.get_or_init(crate::text::FontSet::new).clone()
}

/// The first id of the images the UI owns (a colour picker's, a thumbnail grid's).
const OWNED_BASE: u32 = 0x8000_0000;

/// An image the UI made for one of its widgets, freed with it.
struct OwnedImage {
    surface: Surface,
    owner: WidgetId,
    #[cfg(feature = "gpu")]
    gpu: Option<GpuSlot>,
}

const ROOT: WidgetId = WidgetId(1);

impl Ui {
    /// A UI for a `width` x `height` viewport in physical pixels, at scale 1, with the default [`Theme`]. It has just
    /// the root (an anchor box filling the viewport) and the built-in font as `FontId(1)`.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            nodes: vec![Some(Node::new(None, Content::AnchorBox))],
            next_id: 2,
            viewport: (width, height),
            scale: 1.0,
            theme: Theme::default(),
            fonts: vec![Font::builtin()],
            set: base_set(),
            images: Vec::new(),
            #[cfg(feature = "gpu")]
            gpu_images: Vec::new(),
            layout_dirty: true,
            draw_dirty: true,
            order: Vec::new(),
            cmds: Vec::new(),
            pointer: None,
            hovered: None,
            capture: None,
            queue: VecDeque::new(),
            clicks: Vec::new(),
            focus: None,
            keys_held: Vec::new(),
            key_nav: true,
            submits: Vec::new(),
            imm: imm::ImmState::default(),
            drag: None,
            hover_part: None,
            hot_link: None,
            link_press: None,
            rich_clip: None,
            reveal: false,
            view_sources: std::collections::BTreeMap::new(),
            mods: crate::actions::Mods::NONE,
            time: 0.0,
            stepped: false,
            clipboard: Box::new(text_edit::LocalClipboard::default()),
            text_click: None,
            blink: (None, 0.0),
            window_focus: true,
            inspectors: std::collections::BTreeMap::new(),
            insp_focus: None,
            cursors: std::collections::BTreeMap::new(),
            anim: anim::AnimState::default(),
            menus: menus::MenuSys::default(),
            dialogs: dialogs::DialogSys::default(),
            owned: Vec::new(),
            owned_free: std::collections::BTreeSet::new(),
            find_bars: std::collections::BTreeSet::new(),
            pickers: std::collections::BTreeSet::new(),
            charts: std::collections::BTreeSet::new(),
            picker_focus: None,
            recent_colors: Vec::new(),
            recent_gen: 0,
            grid_wants: Vec::new(),
        }
    }

    /// The root widget, `WidgetId(1)`.
    pub fn root(&self) -> WidgetId {
        ROOT
    }

    /// Change the viewport size (physical pixels), for example when the window is resized.
    pub fn set_viewport(&mut self, width: u32, height: u32) {
        if self.viewport != (width, height) {
            self.viewport = (width, height);
            self.layout_dirty = true;
        }
    }

    /// The viewport size in physical pixels.
    pub fn viewport(&self) -> (u32, u32) {
        self.viewport
    }

    /// Physical pixels per logical pixel (2.0 on most high-DPI screens), from 0.25 to 16.
    ///
    /// ```
    /// let mut ui = brightkiln::ui::Ui::new(400, 300);
    /// ui.set_scale(2.0).unwrap(); // the root is now 200 x 150 logical pixels
    /// assert!(ui.set_scale(0.0).is_err());
    /// ```
    pub fn set_scale(&mut self, scale: f32) -> Result<(), UiError> {
        check((0.25..=16.0).contains(&scale), "scale must be from 0.25 to 16")?;
        if scale != self.scale {
            self.scale = scale;
            self.layout_dirty = true;
            self.grids_restale();
        }
        Ok(())
    }

    /// Physical pixels per logical pixel.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Whether `id` is a live widget.
    pub fn contains(&self, id: WidgetId) -> bool {
        self.node(id).is_ok()
    }

    fn node(&self, id: WidgetId) -> Result<&Node, UiError> {
        let i = (id.0 as usize).wrapping_sub(1);
        self.nodes.get(i).and_then(|n| n.as_ref()).ok_or(UiError::NoSuchWidget)
    }

    fn node_mut(&mut self, id: WidgetId) -> Result<&mut Node, UiError> {
        let i = (id.0 as usize).wrapping_sub(1);
        self.nodes.get_mut(i).and_then(|n| n.as_mut()).ok_or(UiError::NoSuchWidget)
    }

    /// Change a layout setting (anything but the root) and mark the layout for a rerun.
    fn edit_props(&mut self, id: WidgetId, f: impl FnOnce(&mut Props)) -> Result<(), UiError> {
        if id == ROOT {
            self.node(id)?;
            return Err(UiError::Root);
        }
        f(&mut self.node_mut(id)?.props);
        self.layout_dirty = true;
        Ok(())
    }

    fn add(&mut self, parent: WidgetId, content: Content) -> Result<WidgetId, UiError> {
        let made = self.in_inspector(parent) || self.in_picker(parent) || self.in_find_bar(parent);
        if !self.node(parent)?.content.kind().is_container() || made {
            return Err(UiError::NotAContainer);
        }
        if self.arranged_by_dock(parent) {
            return Err(UiError::Dock(
                "a dock arranges its splits, stacks and floating windows: add panels with add_dock_panel",
            ));
        }
        let id = self.new_node(parent, content)?;
        let p = self.node_mut(parent)?;
        p.children.push(id);
        if let Content::Tabs(t) = &mut p.content {
            t.selected.get_or_insert(id);
        }
        self.layout_dirty = true;
        Ok(id)
    }

    /// Whether `id` is an inspector or a widget an inspector made (which users cannot add children to or remove).
    fn in_inspector(&self, id: WidgetId) -> bool {
        let inspector = |w: Option<WidgetId>| w.is_some_and(|w| self.inspectors.contains_key(&w));
        let p = self.parent(id);
        inspector(Some(id)) || inspector(p) || inspector(p.and_then(|p| self.parent(p)))
    }

    /// A new widget whose parent is `parent` (not yet among its children).
    fn new_node(&mut self, parent: WidgetId, content: Content) -> Result<WidgetId, UiError> {
        if self.next_id == u32::MAX {
            return Err(UiError::TooManyWidgets);
        }
        let id = WidgetId(self.next_id);
        self.next_id += 1;
        self.nodes.push(Some(Node::new(Some(parent), content)));
        self.layout_dirty = true;
        Ok(id)
    }

    /// Add a row (children side by side, left to right) as the last child of `parent`.
    pub fn add_row(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Row)
    }

    /// Add a column (children one under another).
    pub fn add_column(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Column)
    }

    /// Add a grid with one column per track (at least one): children fill its cells row by row. Rows are as tall as
    /// their tallest cell.
    ///
    /// ```
    /// use brightkiln::ui::{Size, Ui};
    /// let mut ui = Ui::new(300, 100);
    /// let form = ui.add_grid(ui.root(), &[Size::Fit, Size::Fill(1.0)]).unwrap();
    /// ui.set_size(form, Size::Fill(1.0), Size::Fit).unwrap();
    /// ui.add_label(form, "Name").unwrap();
    /// let value = ui.add_button(form, "Ada").unwrap();
    /// ui.layout();
    /// assert_eq!(ui.rect(value).unwrap().x + ui.rect(value).unwrap().w, 300); // the Fill column takes the rest
    /// ```
    pub fn add_grid(&mut self, parent: WidgetId, columns: &[Size]) -> Result<WidgetId, UiError> {
        Self::check_columns(columns)?;
        self.add(parent, Content::Grid(columns.to_vec()))
    }

    fn check_columns(columns: &[Size]) -> Result<(), UiError> {
        check(!columns.is_empty() && columns.len() <= 1024, "a grid has 1 to 1024 columns")?;
        check(columns.iter().all(|&s| size_ok(s)), "column size")
    }

    /// Add an anchor box: each child pinned to an [`Anchor`] point plus an offset ([`Ui::set_anchor`]),
    /// overlapping, later children on top. Good for HUDs.
    pub fn add_anchor_box(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add(parent, Content::AnchorBox)
    }

    /// Add a text label.
    pub fn add_label(&mut self, parent: WidgetId, text: &str) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Label(text.to_string()))
    }

    /// Add a button showing `text` (centred). It is clicked by a left press released inside it.
    pub fn add_button(&mut self, parent: WidgetId, text: &str) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Button(text.to_string()))
    }

    /// Add an image widget showing a registered image, stretched to fill its content box. Its natural size is the
    /// image's size in pixels, taken as logical pixels; along a [`Size::Fill`] axis it asks for no room (so an image
    /// redrawn at its own [`Ui::rect`] cannot hold or grow the layout).
    pub fn add_image(&mut self, parent: WidgetId, image: ImageId) -> Result<WidgetId, UiError> {
        self.image(image)?;
        self.add(parent, Content::Image(image, crate::sprite::WHITE))
    }

    /// Remove `id` and everything under it. Their ids are never used again. The root cannot be removed. Inside a
    /// dock (a panel, or a stack, split or floating window with its panels) the dock's tree is then normalized.
    pub fn remove(&mut self, id: WidgetId) -> Result<(), UiError> {
        let parent = self.node(id)?.parent.ok_or(UiError::Root)?;
        let made = self.in_picker(id) || self.in_find_bar(id);
        if (!self.inspectors.contains_key(&id) && self.in_inspector(id)) || self.dialog_part(id) || made {
            return Err(UiError::WrongKind);
        }
        let dock = self.up_from(parent).find(|&w| self.kind(w) == Some(WidgetKind::Dock));
        self.remove_raw(id)?;
        if let Some(d) = dock {
            self.dock_normalize(d);
        }
        Ok(())
    }

    fn remove_raw(&mut self, id: WidgetId) -> Result<(), UiError> {
        let parent = self.node(id)?.parent.ok_or(UiError::Root)?;
        self.node_mut(parent)?.children.retain(|&c| c != id);
        let mut stack = vec![id];
        while let Some(w) = stack.pop() {
            if let Some(n) = self.nodes[w.0 as usize - 1].take() {
                stack.extend(n.children);
            }
            self.view_sources.remove(&w);
            self.inspectors.remove(&w);
            self.cursors.remove(&w);
            self.anim.forget(w);
            self.menus_forget(w);
            self.dialogs_forget(w);
            self.pickers_forget(w);
            self.charts.remove(&w);
            self.find_bars_forget(w);
            for slot in [&mut self.hovered, &mut self.capture, &mut self.focus] {
                if *slot == Some(w) {
                    *slot = None;
                }
            }
            if self.drag.is_some_and(|d| d.widget() == w) {
                self.drag = None;
            }
            if self.hover_part.is_some_and(|(h, _)| h == w) {
                self.hover_part = None;
            }
        }
        // The hit order is as of the last layout: keep it to live widgets, so hit tests made before the next layout
        // (the cursor, say) never meet a removed one.
        let nodes = &self.nodes;
        self.order.retain(|w| nodes.get(w.0 as usize - 1).is_some_and(|n| n.is_some()));
        self.free_owned_images();
        self.dialogs_removed();
        self.layout_dirty = true;
        Ok(())
    }

    /// The widget's parent (`None` for the root or a removed widget).
    pub fn parent(&self, id: WidgetId) -> Option<WidgetId> {
        self.node(id).ok()?.parent
    }

    /// The widget's children, in order (first drawn first).
    pub fn children(&self, id: WidgetId) -> Option<&[WidgetId]> {
        self.node(id).ok().map(|n| n.children.as_slice())
    }

    /// What kind of widget `id` is.
    pub fn kind(&self, id: WidgetId) -> Option<WidgetKind> {
        self.node(id).ok().map(|n| n.content.kind())
    }

    /// The text of a label, button, checkbox, text input or text area (whose lines are joined with "\n").
    pub fn text(&self, id: WidgetId) -> Option<&str> {
        match &self.node(id).ok()?.content {
            Content::Label(t) | Content::Button(t) | Content::Checkbox(t, _) | Content::Menu(t) => Some(t),
            Content::MenuItem(s) => Some(&s.text),
            Content::Dialog(s) => Some(&s.title),
            Content::Text(e) => Some(e.text()),
            _ => None,
        }
    }

    /// Change the text of a label, button, checkbox, text input or text area. A text input drops control characters
    /// (such as line breaks; a text area keeps line breaks), keeps at most its maximum number of characters, puts the
    /// caret at the end and clears its undo history; no event is queued. A rich label becomes plain; a rich text area
    /// stays rich, its new text unstyled (0.36).
    pub fn set_text(&mut self, id: WidgetId, text: &str) -> Result<(), UiError> {
        let n = self.node_mut(id)?;
        if let (Content::Label(t), Some(l)) = (&n.content, n.label.as_mut()) {
            if l.rich.is_some() || t != text {
                l.rich = None;
                l.clear();
                self.layout_dirty = true;
            }
        }
        match &mut self.node_mut(id)?.content {
            Content::Label(t) | Content::Button(t) | Content::Checkbox(t, _) | Content::Menu(t) => {
                if t != text {
                    *t = text.to_string();
                    self.layout_dirty = true;
                }
                Ok(())
            }
            Content::Text(e) => {
                e.set(text);
                self.layout_dirty |= e.multi;
                self.draw_dirty = true;
                Ok(())
            }
            Content::MenuItem(s) => {
                if s.text != text {
                    s.text = text.to_string();
                    self.layout_dirty = true;
                }
                Ok(())
            }
            Content::Dialog(s) => {
                if s.title != text {
                    s.title = text.to_string();
                    self.layout_dirty = true;
                }
                Ok(())
            }
            _ => Err(UiError::WrongKind),
        }
    }

    /// Width and height rules (see [`Size`]); both `Fit` at first.
    pub fn set_size(&mut self, id: WidgetId, width: Size, height: Size) -> Result<(), UiError> {
        check(size_ok(width) && size_ok(height), "Fixed sizes from 0 to 1e6, Fill weights above 0")?;
        self.edit_props(id, |p| p.size = [width, height])
    }

    /// The width and height rules.
    pub fn size(&self, id: WidgetId) -> Option<(Size, Size)> {
        self.node(id).ok().map(|n| (n.props.size[0], n.props.size[1]))
    }

    /// Smallest and largest size, in logical pixels (padding included; the minimum wins if they cross). By default
    /// 0 and infinity: pass `f32::INFINITY` for no maximum.
    pub fn set_min_max(&mut self, id: WidgetId, min: (f32, f32), max: (f32, f32)) -> Result<(), UiError> {
        let max_ok = |v: f32| v == f32::INFINITY || len_ok(v);
        check(len_ok(min.0) && len_ok(min.1) && max_ok(max.0) && max_ok(max.1), "min and max sizes")?;
        self.edit_props(id, |p| {
            p.min = [min.0, min.1];
            p.max = [max.0, max.1];
        })
    }

    /// Space inside the widget, around its content or children. `None` uses the theme's padding for its kind.
    pub fn set_padding(&mut self, id: WidgetId, padding: Option<Edges>) -> Result<(), UiError> {
        check(padding.is_none_or(|e| e.valid()), "padding from 0 to 1e6")?;
        self.node_mut(id)?.props.padding = padding;
        self.layout_dirty = true;
        Ok(())
    }

    /// Space outside the widget, kept free by its container.
    pub fn set_margin(&mut self, id: WidgetId, margin: Edges) -> Result<(), UiError> {
        check(margin.valid(), "margin from 0 to 1e6")?;
        self.edit_props(id, |p| p.margin = margin)
    }

    /// Space between the children of a row, column or grid.
    pub fn set_gap(&mut self, id: WidgetId, gap: f32) -> Result<(), UiError> {
        check(len_ok(gap), "gap from 0 to 1e6")?;
        self.container(id)?;
        self.node_mut(id)?.props.gap = gap;
        self.layout_dirty = true;
        Ok(())
    }

    /// Where the children of a row or column go across it (and inside their cells, in a grid). `Stretch` by default.
    pub fn set_align(&mut self, id: WidgetId, align: Align) -> Result<(), UiError> {
        self.container(id)?;
        self.node_mut(id)?.props.align = align;
        self.layout_dirty = true;
        Ok(())
    }

    /// Change a grid's column tracks.
    pub fn set_columns(&mut self, id: WidgetId, columns: &[Size]) -> Result<(), UiError> {
        Self::check_columns(columns)?;
        match &mut self.node_mut(id)?.content {
            Content::Grid(c) => *c = columns.to_vec(),
            _ => return Err(UiError::WrongKind),
        }
        self.layout_dirty = true;
        Ok(())
    }

    /// Pin a child of an anchor box (the root is one) to `anchor`, moved by `offset` logical pixels (right and down;
    /// either may be negative). `TopLeft` and `(0, 0)` by default. Has no effect in other containers.
    pub fn set_anchor(&mut self, id: WidgetId, anchor: Anchor, offset: (f32, f32)) -> Result<(), UiError> {
        check(offset.0.abs() <= MAX_LEN && offset.1.abs() <= MAX_LEN, "offset within 1e6")?;
        self.edit_props(id, |p| {
            p.anchor = anchor;
            p.offset = [offset.0, offset.1];
        })
    }

    fn container(&self, id: WidgetId) -> Result<(), UiError> {
        if self.node(id)?.content.kind().is_container() {
            Ok(())
        } else {
            Err(UiError::NotAContainer)
        }
    }

    /// Show or hide a widget and everything under it. Hidden widgets take no space and get no input.
    pub fn set_visible(&mut self, id: WidgetId, visible: bool) -> Result<(), UiError> {
        let n = self.node_mut(id)?;
        if n.visible != visible {
            n.visible = visible;
            self.layout_dirty = true;
        }
        Ok(())
    }

    /// Whether the widget is set visible (it may still be inside a hidden container).
    pub fn is_visible(&self, id: WidgetId) -> bool {
        self.node(id).is_ok_and(|n| n.visible)
    }

    /// Enable or disable a widget. Disabled widgets are drawn in the disabled style, cannot be used and do not take
    /// focus (a press already held is dropped without a click, and a focused widget loses focus).
    pub fn set_enabled(&mut self, id: WidgetId, enabled: bool) -> Result<(), UiError> {
        let n = self.node_mut(id)?;
        if n.enabled != enabled {
            n.enabled = enabled;
            if !enabled && self.capture == Some(id) {
                self.capture = None;
                self.drag = None;
            }
            if !enabled && self.focus == Some(id) {
                self.focus = None;
                self.focus_changing();
            }
            self.draw_dirty = true;
        }
        Ok(())
    }

    /// Whether the widget is enabled.
    pub fn is_enabled(&self, id: WidgetId) -> bool {
        self.node(id).is_ok_and(|n| n.enabled)
    }

    /// Whether the pointer is over this button, checkbox, slider or text input (topmost), or over the widget it
    /// pressed.
    pub fn is_hovered(&self, id: WidgetId) -> bool {
        self.hovered == Some(id)
    }

    /// Whether this button or checkbox is held down by the pointer with the pointer inside it, or this slider is being
    /// dragged.
    pub fn is_pressed(&self, id: WidgetId) -> bool {
        self.capture == Some(id)
            && self.interactive(id)
            && (self.hovered == Some(id) || self.kind(id) == Some(WidgetKind::Slider))
    }

    /// Replace the theme's style for this one widget (`None` goes back to the theme).
    pub fn set_style(&mut self, id: WidgetId, style: Option<WidgetStyle>) -> Result<(), UiError> {
        if let Some(s) = &style {
            s.check()?;
        }
        self.node_mut(id)?.style = style;
        self.layout_dirty = true;
        Ok(())
    }

    /// The style this widget is drawn with: its own, or the theme's for its kind.
    pub fn style(&self, id: WidgetId) -> Option<WidgetStyle> {
        let n = self.node(id).ok()?;
        Some(n.style.unwrap_or(*self.theme.for_kind(n.content.kind())))
    }

    /// Replace the theme (checked: text sizes 1 to 512, border widths 0 to 64, padding and lengths 0 to 1e6).
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), UiError> {
        theme.check()?;
        self.theme = theme;
        self.layout_dirty = true;
        Ok(())
    }

    /// The UI's fonts as a font set, for drawing [`DrawCmd::Layout`] commands ([`DrawCmd::draw_layout`]): bk_sans,
    /// then each registered font as a family of its own (with bk_sans as the fallback).
    pub fn font_set(&self) -> &crate::text::FontSet {
        &self.set
    }

    /// The current theme.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Register a font for [`Ui::set_font`].
    pub fn register_font(&mut self, font: Font) -> Result<FontId, UiError> {
        check(self.fonts.len() < u32::MAX as usize - 1, "too many fonts")?;
        let family = label::family_name(FontId(self.fonts.len() as u32 + 1));
        self.set.add_as(font.face().clone(), &family).map_err(|_| UiError::InvalidValue("too many fonts"))?;
        self.fonts.push(font);
        Ok(FontId(self.fonts.len() as u32))
    }

    /// Add fonts for a while (0.36; the editor app's Text dialog shows a document's fonts): faces under names starting
    /// with `prefix`, which rich text can name, until [`Ui::drop_fonts`].
    pub(crate) fn lend_fonts(&mut self, prefix: &str, fonts: impl IntoIterator<Item = (crate::font::Face, String)>) {
        for (face, name) in fonts {
            let _ = self.set.add_as(face, &format!("{prefix}{name}"));
        }
    }

    /// Take the fonts under names starting with `prefix` out again: nothing laid out may use them any more.
    pub(crate) fn drop_fonts(&mut self, prefix: &str) {
        self.set.drop_families(prefix);
        self.draw_dirty = true;
    }

    /// The font a label or button is drawn with (`FontId(1)`, the built-in font, by default).
    pub fn set_font(&mut self, id: WidgetId, font: FontId) -> Result<(), UiError> {
        if font.0 == 0 || font.0 as usize > self.fonts.len() {
            return Err(UiError::NoSuchFont);
        }
        self.node_mut(id)?.font = font;
        self.layout_dirty = true;
        Ok(())
    }

    /// Register an image (copied) for image widgets.
    pub fn register_image(&mut self, image: &Surface) -> Result<ImageId, UiError> {
        check(self.images.len() < OWNED_BASE as usize - 1, "too many images")?;
        self.images.push(image.clone());
        #[cfg(feature = "gpu")]
        self.gpu_images.push(None);
        Ok(ImageId(self.images.len() as u32))
    }

    /// Change the image an image widget or viewport shows.
    pub fn set_image(&mut self, id: WidgetId, image: ImageId) -> Result<(), UiError> {
        self.image(image)?;
        match &mut self.node_mut(id)?.content {
            Content::Image(i, _) | Content::Viewport(i) => *i = image,
            _ => return Err(UiError::WrongKind),
        }
        self.layout_dirty = true;
        Ok(())
    }

    /// A colour multiplied into an image widget's pixels (white, the default, changes nothing).
    pub fn set_tint(&mut self, id: WidgetId, tint: Color) -> Result<(), UiError> {
        match &mut self.node_mut(id)?.content {
            Content::Image(_, t) => *t = tint,
            _ => return Err(UiError::WrongKind),
        }
        self.draw_dirty = true;
        Ok(())
    }

    /// Bring the layout up to date (it only reruns after a change). Drawing and input do this themselves.
    pub fn layout(&mut self) {
        if !self.inspectors.is_empty() {
            self.insp_focus_check();
        }
        if !self.pickers.is_empty() {
            self.pickers_sync();
        }
        if !self.find_bars.is_empty() {
            self.find_bars_sync();
        }
        if self.layout_dirty {
            layout::run(self);
            self.layout_dirty = false;
            self.draw_dirty = true;
            // A focused widget that is now hidden loses focus.
            if self.focus.is_some_and(|f| !self.focusable(f)) {
                self.focus = None;
            }
            // Scroll a focused widget that keys moved to into view.
            if std::mem::take(&mut self.reveal) && self.focus.is_some_and(|f| self.reveal_widget(f)) {
                layout::run(self);
            }
            if !self.grid_wants.is_empty() {
                self.grid_wants_flush();
            }
            // Widgets may have moved under a still pointer.
            if let Some((x, y)) = self.pointer {
                self.update_hover(x, y);
            }
            // The UI's own images follow their widgets' new sizes.
            if !self.pickers.is_empty() {
                self.pickers_paint();
            }
            if !self.charts.is_empty() {
                self.charts_paint();
            }
        }
    }

    /// Where the widget is, in physical pixels, as of the last layout ([`Ui::layout`]); `None` if it is hidden (or
    /// inside something hidden) or not a widget.
    pub fn rect(&self, id: WidgetId) -> Option<Rect> {
        self.node(id).ok().filter(|n| n.shown).map(|n| n.rect)
    }

    // ---- input ----

    /// The topmost widget at (x, y) that takes the pointer: a button, checkbox, slider, text input or viewport, or any
    /// widget with a visible background. Viewports are found but do not consume the pointer.
    fn hit(&self, x: i32, y: i32) -> Option<WidgetId> {
        self.live_order().iter().rev().copied().find(|&id| {
            let n = self.node(id).expect("the order holds live widgets");
            let blocks = match n.content {
                Content::Button(_)
                | Content::Checkbox(..)
                | Content::Slider(_)
                | Content::Text(_)
                | Content::Viewport(_)
                | Content::Scroll(_)
                | Content::View(_)
                | Content::MenuBar(_)
                | Content::Float(_)
                | Content::Dialog(_) => true,
                Content::Image(..) if self.picker_hit_part(id) => true,
                Content::Label(_) if self.link_at(id, x, y).is_some() => true,
                Content::Split(_) | Content::Tabs(_) if self.part_at(id, x, y).is_some() => true,
                Content::Split(_) => false,
                _ => id != ROOT && n.style.unwrap_or(*self.theme.for_kind(n.content.kind())).normal.background.a > 0,
            };
            blocks && contains(intersect(n.rect, n.clip), x, y)
        })
    }

    /// Whether the pointer at a widget is the UI's (everything the pointer hits but a viewport).
    fn consumes(&self, hit: Option<WidgetId>) -> bool {
        self.modal_top().is_some() || hit.is_some_and(|h| self.kind(h) != Some(WidgetKind::Viewport))
    }

    /// Buttons, checkboxes, sliders and text inputs: widgets that hover and press.
    fn interactive(&self, id: WidgetId) -> bool {
        matches!(
            self.kind(id),
            Some(
                WidgetKind::Button
                    | WidgetKind::Checkbox
                    | WidgetKind::Slider
                    | WidgetKind::TextInput
                    | WidgetKind::TextArea
            )
        ) || self.picker_hit_part(id)
    }

    fn update_hover(&mut self, x: i32, y: i32) -> Option<WidgetId> {
        let hit = self.hit(x, y);
        let hovered = match self.capture {
            Some(c) => (hit == Some(c) && self.interactive(c)).then_some(c),
            None => hit.filter(|&h| self.interactive(h)),
        };
        if hovered != self.hovered {
            self.hovered = hovered;
            self.draw_dirty = true;
        }
        let part = match self.capture {
            Some(_) => None,
            None => hit.and_then(|h| self.part_at(h, x, y).map(|p| (h, p))),
        };
        if part != self.hover_part {
            self.hover_part = part;
            self.draw_dirty = true;
        }
        let link = match self.capture {
            Some(_) => None,
            None => hit.and_then(|h| self.link_at(h, x, y).map(|t| (h, t))),
        };
        if link != self.hot_link {
            self.hot_link = link;
            self.draw_dirty = true;
        }
        hit
    }

    /// The pointer moved to (x, y), in physical pixels. Returns whether the UI consumed it (it is over a widget that
    /// takes the pointer, other than a viewport, or a widget holds the pointer). A dragged slider follows it.
    pub fn pointer_moved(&mut self, x: i32, y: i32) -> bool {
        self.layout();
        self.pointer = Some((x, y));
        if self.capture.is_none() && self.drag.is_none() {
            if let Some(used) = self.menu_pointer_moved(x, y) {
                return used;
            }
        }
        let hit = self.update_hover(x, y);
        if let Some(c) = self.capture.filter(|&c| self.kind(c) == Some(WidgetKind::Slider)) {
            self.slider_to_pointer(c, x);
        }
        if let Some(c) = self.capture.filter(|&c| self.picker_focus_part(c)) {
            self.picker_pointer(c, x, y);
        }
        if self.drag.is_some() {
            self.drag_to(x, y);
        }
        self.consumes(hit) || self.capture.is_some()
    }

    /// A pointer button (1 left, 2 middle, 3 right, ...) went down or up at (x, y). Returns whether the UI consumed
    /// it (a press over a viewport is not consumed). A left press focuses the focusable widget under it (or clears the
    /// focus); on an enabled button or checkbox it captures the pointer, and releasing it inside clicks the button or
    /// toggles the checkbox. A press on a slider jumps there and drags; a press on a text input places the caret.
    pub fn pointer_button(&mut self, button: i32, down: bool, x: i32, y: i32) -> bool {
        self.layout();
        self.pointer = Some((x, y));
        if self.capture.is_none() && self.drag.is_none() {
            if let Some(used) = self.menu_pointer_button(button, down, x, y) {
                self.layout();
                return used;
            }
        }
        if down && self.capture.is_none() && self.drag.is_none() && self.modal_top().is_some() && !self.over_modal(x, y)
        {
            return true; // outside the open dialog: taken, and nothing under it hears of it
        }
        let hit = self.update_hover(x, y);
        if let Some(d) = self.drag.filter(|d| !down && d.button() == button) {
            self.drag = None;
            if self.capture == Some(d.widget()) {
                self.capture = None;
            }
            self.finish_dock_drag(d, x, y);
            if let panels::Drag::View { view } = d {
                self.view_drag_end(view);
            }
            self.layout();
            self.update_hover(x, y);
            self.draw_dirty = true;
            return true;
        }
        if button == 2 && down && self.capture.is_none() && self.press_panel(2, hit, x, y) {
            return true;
        }
        if down && matches!(self.drag, Some(panels::Drag::Text { .. })) {
            self.drag = None;
        }
        if button == 1 && down && self.capture.is_none() {
            self.raise_around(hit);
            let target = hit.filter(|&h| self.focusable(h));
            if target != self.focus {
                self.focus_changing();
                self.focus = target;
                self.focus_changing();
                self.draw_dirty = true;
            }
            let area = |ui: &Ui, w: WidgetId| ui.kind(w) == Some(WidgetKind::TextArea);
            if let Some((w, tag)) =
                self.hot_link.filter(|&(w, _)| hit == Some(w) && (!area(self, w) || self.link_mod()))
            {
                // A press on a label's link (or a text area's with Ctrl or Command held): a label takes the focus
                // there, and releasing on the same link opens it.
                if !area(self, w) {
                    self.link_enter(w, false, Some(tag));
                }
                self.link_press = Some((w, tag));
                self.draw_dirty = true;
                return true;
            }
            if let Some(h) = hit.filter(|&h| self.interactive(h) && self.is_enabled(h)) {
                match self.kind(h) {
                    Some(WidgetKind::TextInput | WidgetKind::TextArea) => {
                        if matches!(
                            self.part_at(h, x, y),
                            Some(panels::PartKind::Thumb(_) | panels::PartKind::Track(_))
                        ) {
                            self.press_panel(1, hit, x, y);
                        } else {
                            self.text_press(h, x, y);
                        }
                    }
                    Some(WidgetKind::Slider) => {
                        self.capture = Some(h);
                        self.slider_to_pointer(h, x);
                    }
                    Some(WidgetKind::Image) => {
                        self.capture = Some(h);
                        self.picker_pointer(h, x, y);
                    }
                    _ => self.capture = Some(h),
                }
                self.update_hover(x, y);
                self.draw_dirty = true;
            } else if self.press_panel(1, hit, x, y) {
                self.update_hover(x, y);
                return true;
            }
        } else if button == 1 && !down {
            if let Some(p) = self.link_press.take() {
                if self.hot_link == Some(p) {
                    self.push_event(UiEvent { widget: p.0, kind: UiEventKind::LinkActivated { tag: p.1 } });
                }
                return true;
            }
            if let Some(c) = self.capture.take() {
                if hit == Some(c) && self.is_enabled(c) {
                    self.activate(c);
                }
                self.update_hover(x, y);
                self.draw_dirty = true;
                return true;
            }
        }
        self.consumes(hit) || self.capture.is_some()
    }

    /// The pointer left the viewport (or the window lost focus): nothing is hovered, and a held press is dropped
    /// without a click.
    pub fn pointer_left(&mut self) {
        self.pointer = None;
        let (hovered, capture) = (self.hovered.take(), self.capture.take());
        self.drag = None;
        self.link_press = None;
        if hovered.is_some() || capture.is_some() || self.hover_part.take().is_some() || self.hot_link.take().is_some()
        {
            self.draw_dirty = true;
        }
    }

    /// Take a window event into account: pointer motion, buttons, the wheel, leaving, focus, keys
    /// ([`Ui::key`]) and typed text ([`Ui::type_text`]). Returns whether the UI consumed it, so the game should skip
    /// it.
    #[cfg(feature = "window")]
    pub fn handle_event(&mut self, e: &crate::InputEvent) -> bool {
        use crate::actions::Mods;
        use crate::{BK_EV_FOCUSLOST, BK_EV_MOUSEDOWN, BK_EV_MOUSELEAVE, BK_EV_MOUSEMOTION, BK_EV_MOUSEUP};
        let mods = e.modifiers();
        match e.kind {
            BK_EV_MOUSEMOTION => self.pointer_moved(e.a, e.b),
            BK_EV_MOUSEDOWN => self.pointer_button(e.a, true, e.b, e.c),
            BK_EV_MOUSEUP => self.pointer_button(e.a, false, e.b, e.c),
            crate::BK_EV_MOUSEWHEEL => {
                let (dx, dy) = if mods.contains(Mods::SHIFT) && e.fx == 0.0 { (-e.fy, 0.0) } else { (e.fx, e.fy) };
                self.pointer_wheel(dx, dy, e.a, e.b)
            }
            crate::BK_EV_KEYDOWN => self.key(e.a, true, mods),
            crate::BK_EV_KEYUP => self.key(e.a, false, mods),
            crate::BK_EV_TEXTINPUT => self.type_text(e.text_str()),
            BK_EV_MOUSELEAVE => {
                self.pointer_left();
                false
            }
            BK_EV_FOCUSLOST => {
                self.pointer_left();
                self.keys_held.clear();
                self.set_window_focus(false);
                false
            }
            crate::BK_EV_FOCUSGAINED => {
                self.set_window_focus(true);
                false
            }
            _ => false,
        }
    }

    /// Around a change of focus: an inspector's text input commits when it loses focus.
    fn focus_changing(&mut self) {
        if !self.inspectors.is_empty() {
            self.insp_focus_check();
        }
        if !self.pickers.is_empty() {
            self.picker_focus_check();
        }
    }

    fn push_event(&mut self, e: UiEvent) {
        self.anim_user(&e);
        if !self.pickers.is_empty() && self.picker_event(e) {
            return;
        }
        if !self.find_bars.is_empty() && self.find_bar_event(e) {
            return;
        }
        if !self.inspectors.is_empty() {
            self.insp_focus_check();
            if self.insp_event(e) {
                return;
            }
        }
        if self.queue.len() >= MAX_QUEUED {
            self.queue.pop_front();
        }
        self.queue.push_back(e);
    }

    /// The next event, oldest first (at most 4096 wait; older ones are dropped).
    pub fn poll(&mut self) -> Option<UiEvent> {
        if !self.inspectors.is_empty() {
            self.insp_focus_check();
        }
        self.queue.pop_front()
    }

    /// Whether `id` was clicked this frame: since the last [`Ui::draw`], [`Ui::draw_list`] or `draw_canvas`.
    pub fn clicked(&self, id: WidgetId) -> bool {
        self.clicks.contains(&id)
    }

    /// Whether the text input `id` was submitted (Enter, or the accept action) this frame: since the last draw.
    pub fn submitted(&self, id: WidgetId) -> bool {
        self.submits.contains(&id)
    }

    // ---- drawing ----

    fn prepare(&mut self) {
        self.layout();
        if !self.pickers.is_empty() {
            self.pickers_paint();
        }
        self.anim_watch();
        if self.draw_dirty {
            draw::build(self);
            self.draw_dirty = false;
        }
        self.clicks.clear();
        self.submits.clear();
    }

    /// The commands that draw the UI, in order, in physical pixels (for your own renderer). Ends the frame.
    ///
    /// ```
    /// use brightkiln::ui::{DrawCmd, Ui};
    /// let mut ui = Ui::new(200, 100);
    /// ui.add_button(ui.root(), "OK").unwrap();
    /// let cmds = ui.draw_list();
    /// assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Text { text, .. } if text == "OK")));
    /// ```
    pub fn draw_list(&mut self) -> &[DrawCmd] {
        self.prepare();
        &self.cmds
    }

    /// The draw list as last built (by [`Ui::draw_list`], [`Ui::draw`] or `draw_canvas`), without ending the frame
    /// or building it again: for a renderer that reads the list more than once in a frame (C's renderers copy it
    /// again with it when a buffer was too small).
    ///
    /// ```
    /// use brightkiln::ui::Ui;
    /// let mut ui = Ui::new(200, 100);
    /// ui.add_button(ui.root(), "OK").unwrap();
    /// assert!(ui.last_draw_list().is_empty()); // nothing built yet
    /// let n = ui.draw_list().len();
    /// assert_eq!(ui.last_draw_list().len(), n);
    /// ```
    pub fn last_draw_list(&self) -> &[DrawCmd] {
        &self.cmds
    }

    /// Draw the UI onto `dst` (within its clip rectangle, which is left as it was). Ends the frame.
    pub fn draw(&mut self, dst: &mut Surface) {
        self.prepare();
        draw::render_surface(&self.cmds, &mut self.fonts, &self.set, &self.images, &self.owned, dst);
    }

    /// Draw the UI onto a GPU canvas: the same pixels as [`Ui::draw`], within 2 per channel. Images are uploaded to
    /// the canvas's GPU on first use. Ends the frame.
    ///
    /// ```
    /// use brightkiln::gpu::{Canvas, GpuContext};
    /// use brightkiln::ui::Ui;
    /// use brightkiln::Color;
    ///
    /// let Ok(ctx) = GpuContext::new_headless() else { return }; // no GPU here
    /// let mut ui = Ui::new(160, 90);
    /// ui.add_button(ui.root(), "Start").unwrap();
    /// let mut canvas = Canvas::new(&ctx, 160, 90).unwrap();
    /// canvas.clear(Color::new(0, 0, 0, 255));
    /// ui.draw_canvas(&mut canvas);
    /// let r = ui.rect(ui.children(ui.root()).unwrap()[0]).unwrap();
    /// let pixels = canvas.read_pixels().unwrap();
    /// assert_eq!(pixels.get(r.x + 2, r.y + 2), Some(ui.theme().button.normal.background));
    /// ```
    #[cfg(feature = "gpu")]
    pub fn draw_canvas(&mut self, dst: &mut crate::gpu::Canvas) {
        self.prepare();
        draw::render_canvas(
            &self.cmds,
            &mut self.fonts,
            &self.set,
            &self.images,
            &mut self.owned,
            &mut self.gpu_images,
            dst,
        );
    }
}
