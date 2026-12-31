"""brightkiln's own GUI toolkit: a retained widget tree, laid out in logical pixels and drawn by brightkiln itself (on
a `Surface`, a gpu `Canvas`, or by your own code from its draw list). A thin layer over the C UI API (``bk_ui_*``).

    from brightkiln import ui

    menu_ui = ui.Ui(320, 240)
    menu = menu_ui.add_column(menu_ui.root)
    menu_ui.set_anchor(menu, "center")
    menu_ui.set_gap(menu, 8)
    play = menu_ui.add_button(menu, "Play")
    ...
    for event in bk.event.get():
        if not menu_ui.handle_event(event):   # consumed by the UI: the game skips it
            game.handle(event)
    while (e := menu_ui.poll()) is not None:
        if e.widget == play and e.kind == "clicked":
            start()
    menu_ui.draw(screen)                      # also ends the frame

A `Ui` owns every widget. Widgets are ints from 1, never reused; the root (`ROOT`, 1) is an anchor box that fills the
viewport. A removed or never-made id raises `NoSuchWidget` (a ``ValueError``); a call that does not apply to a
widget's kind, or a bad value, raises ``ValueError``; a wrong type raises ``TypeError``.

Sizes are `Size` values (``ui.FIT``, ``ui.Size.fixed(px)``, ``ui.Size.fill(weight)``; a plain number means fixed);
alignments, anchors, widget kinds and event kinds are strings (``"center"``, ``"bottom_right"``, ``"slider"``,
``"clicked"``); colours are ``(r, g, b[, a])`` tuples; looks are `StateColors`, `WidgetStyle` and `Theme` values.
A theme can be kept in a text file (`Theme.load`, `Theme.save`, `Theme.from_text`, `Theme.to_text`; the format is in
the tutorial's section 16); wrong text raises `ThemeParseError` (a ``ValueError``) with the line number.
"""
import ctypes
from ctypes import CFUNCTYPE as _CFUNCTYPE
from ctypes import POINTER, Structure, c_char_p, c_double, c_float, c_int32, c_size_t, c_uint16, c_uint32, c_uint64
from ctypes import c_void_p

from . import BrightkilnError, Event, Surface, _CEvent, _L, _last_error, _rgba
from ._paths import fspath as _fspath
from . import CursorShape as _CursorShape
from . import _cursor_shape
from . import Font as _Font
from . import actions as _actions
from . import gpu as _gpu
from . import text as _textmod

ROOT = 1
BUILTIN_FONT = 1

_INVALID = -4
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle"}
_P = c_void_p
_U32_MAX = 2**32 - 1
_INF = float("inf")

ALIGNS = ("start", "center", "end", "stretch")
ANCHORS = ("top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right")
KINDS = ("row", "column", "grid", "anchor_box", "label", "button", "image", "checkbox", "slider", "text_input",
         "viewport", "split", "tabs", "scroll", "dock", "float", "list", "tree", "table", "text_area", "inspector",
         "menu_bar", "menu", "menu_item", "menu_separator", "dialog", "color_picker", "thumbnails",
         "find_bar", "chart")
EVENT_KINDS = ("clicked", "changed", "submitted", "back", "scrolled", "reordered", "docked", "expanded", "collapsed",
               "toggled", "sorted", "column_resized", "edited", "anim_done", "command", "menu_opened", "menu_closed",
               "dialog_closed", "dialog_response", "thumbnail_wanted", "row_moved", "complete",
               "close_requested", "row_moved_to", "link", "drag_out")
BUTTONS = ("ok", "ok_cancel", "yes_no", "yes_no_cancel")
PICKER_PARTS = ("square", "hue", "alpha", "old", "new", "red", "green", "blue", "opacity", "hue_field", "saturation",
                "value", "hex")
# The parts of a find bar (`Ui.find_bar_part`).
FIND_BAR_PARTS = ("query", "count", "previous", "next", "close", "match_case", "whole_word", "in_selection",
                  "replacement", "replace", "replace_all")
# The results of the built-in dialogs' buttons (`Ui.question_dialog`): `UiEvent.result` of ``"dialog_closed"``.
ANSWER_OK, ANSWER_CANCEL, ANSWER_YES, ANSWER_NO = 1, 2, 3, 4
PLATFORMS = ("mac", "other")
CHECK_KINDS = ("none", "check", "radio")
PROP_KINDS = ("group", "bool", "number", "text", "choice", "color", "vector")
ANIM_PROPS = ("offset", "opacity", "tint", "size", "scroll", "value")
EASES = ("linear", "in_quad", "out_quad", "in_out_quad", "out_back", "step")
ORIENTATIONS = ("horizontal", "vertical")
SIDES = ("left", "right", "top", "bottom")
SELECTION_MODES = ("none", "single", "multi")
DRAW_KINDS = ("rect", "rect_outline", "text", "image", "push_clip", "pop_clip", "layout")
# Text alignments (`Ui.set_text_align`) and overflows (`Ui.set_text_overflow`), 0.35.
TEXT_ALIGNS = ("start", "end", "center", "justify")
TEXT_OVERFLOWS = ("clip", "ellipsis")
_SIZE_KINDS = ("fit", "fixed", "fill")


class NoSuchWidget(ValueError):
    """Raised for a widget id that is not live (removed, or never made)."""


class DockLayoutError(ValueError):
    """Dock layout text that could not be read; `line` is its line number (from 1)."""

    def __init__(self, message, line):
        super().__init__(message)
        self.line = line


class ShortcutParseError(ValueError):
    """Shortcuts text that could not be read; `line` is its line number (from 1; 0 for the text as a whole)."""

    def __init__(self, message, line):
        super().__init__(message)
        self.line = line


class ThemeParseError(ValueError):
    """Theme text that could not be read; `line` is its line number (from 1)."""

    def __init__(self, message, line):
        super().__init__(message)
        self.line = line


_IO = -9


class _CSize(Structure):
    _fields_ = [("kind", c_uint32), ("value", c_float)]


class _CEdges(Structure):
    _fields_ = [("left", c_float), ("top", c_float), ("right", c_float), ("bottom", c_float)]


class _CRect(Structure):
    _fields_ = [("x", c_int32), ("y", c_int32), ("w", c_int32), ("h", c_int32)]


class _CColors(Structure):
    _fields_ = [("background", c_uint32), ("border", c_uint32), ("text", c_uint32)]


class _CStyle(Structure):
    _fields_ = [("normal", _CColors), ("hovered", _CColors), ("pressed", _CColors), ("disabled", _CColors),
                ("padding", _CEdges), ("text_px", c_float), ("border_width", c_float)]


_STYLE_NAMES = ("panel", "label", "button", "image", "checkbox", "slider", "text_input", "viewport", "split", "tabs",
                "tab", "scroll", "scrollbar", "dock", "float", "dock_preview", "view", "row", "column_header",
                "menu_bar", "menu", "menu_item", "dialog", "dialog_title", "color_picker")
_LENGTHS = ("slider_length", "text_input_length", "split_width", "scrollbar_width", "dock_tear", "float_border",
            "dock_target", "tree_indent")
_TRANSITIONS = ("hover_fade", "tab_slide", "float_fade")


class _CTheme(Structure):
    _fields_ = [("struct_size", c_size_t)] + [(n, _CStyle) for n in _STYLE_NAMES] + [("focus", c_uint32)] + [
        (n, c_float) for n in _LENGTHS] + [
        ("selection", c_uint32)] + [(n, c_float) for n in _TRANSITIONS] + [("dim", c_uint32)] + [
        ("thumbnail", _CStyle), ("placeholder", c_uint32), ("thumbnail_gap", c_float), ("caret_blink", c_float),
        ("caret_width", c_float), ("selection_inactive", c_uint32), ("link", c_uint32), ("link_hover", c_uint32),
        ("find_match", c_uint32), ("find_current", c_uint32)]

    def __init__(self):
        super().__init__()
        self.struct_size = ctypes.sizeof(_CTheme)


class _CNav(Structure):
    _fields_ = [(n, c_uint32) for n in ("up", "down", "left", "right", "accept", "back")]


class _CUiEvent(Structure):
    _fields_ = [("widget", c_uint32), ("kind", c_uint32), ("data", c_uint64), ("ascending", c_uint32),
                ("parent", c_uint64), ("has_parent", c_uint32)]


class _CDockTarget(Structure):
    _fields_ = [("kind", c_uint32), ("node", c_uint32), ("index", c_size_t), ("side", c_uint32),
                ("rect", c_float * 4)]


class _CRange(Structure):
    _fields_ = [("start", c_size_t), ("end", c_size_t)]


_COUNT = _CFUNCTYPE(c_size_t, c_void_p, c_int32, c_uint64)
_ROW = _CFUNCTYPE(None, c_void_p, c_int32, c_uint64, c_size_t, c_void_p)
_KEY = _CFUNCTYPE(c_uint64, c_void_p, c_int32, c_uint64, c_size_t)
_PARENT = _CFUNCTYPE(c_int32, c_void_p, c_uint64, POINTER(c_uint64))
_FIND = _CFUNCTYPE(c_int32, c_void_p, c_int32, c_uint64, c_uint64, POINTER(c_size_t))
_RELEASE = _CFUNCTYPE(None, c_void_p)
_CGET = _CFUNCTYPE(c_int32, c_void_p, c_void_p, c_size_t, POINTER(c_size_t))
_CSET = _CFUNCTYPE(None, c_void_p, c_void_p, c_size_t)


class _CRowSource(Structure):
    _fields_ = [("user", c_void_p), ("count", _COUNT), ("row", _ROW), ("key", _KEY), ("parent", _PARENT),
                ("find", _FIND), ("release", _RELEASE)]


class _CClipboard(Structure):
    _fields_ = [("user", c_void_p), ("get", _CGET), ("set", _CSET), ("release", _RELEASE)]


class _CDrawCmd(Structure):
    _fields_ = [("kind", c_uint32), ("rect", _CRect), ("color", c_uint32), ("thickness", c_int32), ("x", c_int32),
                ("y", c_int32), ("px", c_float), ("font", c_uint32), ("text_len", c_size_t), ("image", c_uint32),
                ("src", _CRect)]


_W = c_uint32
_LIST = [c_size_t, POINTER(c_size_t)]
_TEXT = [c_char_p, c_size_t]
_sig = {
    "bk_ui_new": [c_uint32, c_uint32, POINTER(_P)],
    "bk_ui_free": [_P],
    "bk_ui_set_viewport": [_P, c_uint32, c_uint32],
    "bk_ui_viewport": [_P, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_ui_set_scale": [_P, c_float],
    "bk_ui_scale": [_P, POINTER(c_float)],
    "bk_ui_contains": [_P, _W],
    "bk_ui_add_row": [_P, _W, POINTER(_W)],
    "bk_ui_add_column": [_P, _W, POINTER(_W)],
    "bk_ui_add_grid": [_P, _W, POINTER(_CSize), c_size_t, POINTER(_W)],
    "bk_ui_add_anchor_box": [_P, _W, POINTER(_W)],
    "bk_ui_add_label": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_add_button": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_add_image": [_P, _W, c_uint32, POINTER(_W)],
    "bk_ui_add_chart": [_P, _W, c_void_p, POINTER(_W)],
    "bk_ui_set_chart": [_P, _W, c_void_p],
    "bk_ui_chart_at": [_P, _W, c_int32, c_int32, POINTER(c_double), POINTER(c_double)],
    "bk_ui_add_checkbox": [_P, _W] + _TEXT + [c_int32, POINTER(_W)],
    "bk_ui_add_slider": [_P, _W, c_float, c_float, c_float, POINTER(_W)],
    "bk_ui_add_text_input": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_add_viewport": [_P, _W, c_uint32, POINTER(_W)],
    "bk_ui_remove": [_P, _W],
    "bk_ui_parent": [_P, _W, POINTER(_W)],
    "bk_ui_children": [_P, _W, POINTER(_W)] + _LIST,
    "bk_ui_kind": [_P, _W, POINTER(c_uint32)],
    "bk_ui_text": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_text": [_P, _W] + _TEXT,
    "bk_ui_set_size": [_P, _W, _CSize, _CSize],
    "bk_ui_size": [_P, _W, POINTER(_CSize), POINTER(_CSize)],
    "bk_ui_set_min_max": [_P, _W, c_float, c_float, c_float, c_float],
    "bk_ui_set_padding": [_P, _W, POINTER(_CEdges)],
    "bk_ui_set_margin": [_P, _W, _CEdges],
    "bk_ui_set_gap": [_P, _W, c_float],
    "bk_ui_set_align": [_P, _W, c_uint32],
    "bk_ui_set_columns": [_P, _W, POINTER(_CSize), c_size_t],
    "bk_ui_set_anchor": [_P, _W, c_uint32, c_float, c_float],
    "bk_ui_set_visible": [_P, _W, c_int32],
    "bk_ui_is_visible": [_P, _W],
    "bk_ui_set_enabled": [_P, _W, c_int32],
    "bk_ui_is_enabled": [_P, _W],
    "bk_ui_is_hovered": [_P, _W],
    "bk_ui_cursor": [_P, POINTER(c_uint32)],
    "bk_ui_hovered_link": [_P, POINTER(c_uint32), POINTER(c_uint64)],
    "bk_ui_set_widget_cursor": [_P, _W, c_uint32],
    "bk_ui_widget_cursor": [_P, _W, POINTER(c_uint32)],
    "bk_ui_is_pressed": [_P, _W],
    "bk_ui_layout": [_P],
    "bk_ui_rect": [_P, _W, POINTER(_CRect)],
    "bk_ui_set_style": [_P, _W, POINTER(_CStyle)],
    "bk_ui_style": [_P, _W, POINTER(_CStyle)],
    "bk_ui_theme_default": [POINTER(_CTheme)],
    "bk_ui_set_theme": [_P, POINTER(_CTheme)],
    "bk_ui_theme": [_P, POINTER(_CTheme)],
    "bk_ui_theme_to_text": [POINTER(_CTheme), c_char_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_theme_from_text": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_CTheme)],
    "bk_ui_theme_load": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_CTheme)],
    "bk_ui_theme_save": [POINTER(_CTheme), c_char_p, c_size_t],
    "bk_ui_register_font": [_P, _P, POINTER(c_uint32)],
    "bk_ui_set_font": [_P, _W, c_uint32],
    "bk_ui_register_image": [_P, _P, POINTER(c_uint32)],
    "bk_ui_update_image": [_P, c_uint32, _P],
    "bk_ui_set_image": [_P, _W, c_uint32],
    "bk_ui_set_tint": [_P, _W, c_uint32],
    "bk_ui_checked": [_P, _W],
    "bk_ui_set_checked": [_P, _W, c_int32],
    "bk_ui_value": [_P, _W, POINTER(c_float)],
    "bk_ui_set_value": [_P, _W, c_float],
    "bk_ui_slider_range": [_P, _W, POINTER(c_float), POINTER(c_float)],
    "bk_ui_set_slider_step": [_P, _W, POINTER(c_float)],
    "bk_ui_slider_step": [_P, _W, POINTER(c_float)],
    "bk_ui_caret": [_P, _W, POINTER(c_size_t)],
    "bk_ui_set_max_chars": [_P, _W, POINTER(c_size_t)],
    "bk_ui_max_chars": [_P, _W, POINTER(c_size_t)],
    "bk_ui_type_text": [_P] + _TEXT,
    "bk_ui_viewport_point": [_P, _W, c_int32, c_int32, POINTER(c_float), POINTER(c_float)],
    "bk_ui_focus": [_P, _W],
    "bk_ui_focused": [_P, POINTER(_W)],
    "bk_ui_clear_focus": [_P],
    "bk_ui_set_key_nav": [_P, c_int32],
    "bk_ui_key_nav": [_P],
    "bk_ui_key": [_P, c_int32, c_int32, c_uint32],
    "bk_ui_handle_actions": [_P, _P, POINTER(_CNav)],
    "bk_ui_pointer_moved": [_P, c_int32, c_int32],
    "bk_ui_pointer_button": [_P, c_int32, c_int32, c_int32, c_int32],
    "bk_ui_pointer_left": [_P],
    "bk_ui_poll": [_P, POINTER(_CUiEvent)],
    "bk_ui_clicked": [_P, _W],
    "bk_ui_submitted": [_P, _W],
    "bk_ui_imm_begin": [_P, _W],
    "bk_ui_imm_end": [_P],
    "bk_ui_imm_active": [_P],
    "bk_ui_imm_id": [_P, c_char_p, c_size_t],
    "bk_ui_imm_last": [_P, POINTER(_W)],
    "bk_ui_imm_created": [_P],
    "bk_ui_imm_label": [_P, c_char_p, c_size_t, POINTER(_W)],
    "bk_ui_imm_button": [_P, c_char_p, c_size_t],
    "bk_ui_imm_image": [_P, _W, POINTER(_W)],
    "bk_ui_imm_checkbox": [_P, c_char_p, c_size_t, POINTER(c_int32)],
    "bk_ui_imm_slider": [_P, c_float, c_float, POINTER(c_float)],
    "bk_ui_imm_text_input": [_P, c_char_p, c_size_t],
    "bk_ui_imm_begin_row": [_P, POINTER(_W)],
    "bk_ui_imm_begin_column": [_P, POINTER(_W)],
    "bk_ui_imm_begin_grid": [_P, POINTER(_CSize), c_size_t, POINTER(_W)],
    "bk_ui_imm_end_scope": [_P],
    "bk_ui_imm_begin_split": [_P, c_uint32, POINTER(_W)],
    "bk_ui_imm_begin_tabs": [_P, POINTER(_W)],
    "bk_ui_imm_begin_tab": [_P, c_char_p, c_size_t],
    "bk_ui_imm_begin_scroll": [_P, POINTER(_W)],
    "bk_ui_imm_pane_weight": [_P, c_float],
    "bk_ui_draw": [_P, _P],
    "bk_ui_draw_list": [_P, POINTER(_CDrawCmd)] + _LIST,
    "bk_ui_last_draw_list": [_P, POINTER(_CDrawCmd)] + _LIST,
    "bk_ui_draw_text": [_P, c_size_t, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_add_split": [_P, _W, c_uint32, POINTER(_W)],
    "bk_ui_split_orientation": [_P, _W, POINTER(c_uint32)],
    "bk_ui_set_pane_weight": [_P, _W, c_float],
    "bk_ui_pane_weight": [_P, _W, POINTER(c_float)],
    "bk_ui_add_tabs": [_P, _W, POINTER(_W)],
    "bk_ui_set_tab_title": [_P, _W] + _TEXT,
    "bk_ui_set_tab_closable": [_P, _W, c_int32],
    "bk_ui_tab_closable": [_P, _W],
    "bk_ui_tab_title": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_select_tab": [_P, _W],
    "bk_ui_selected_tab": [_P, _W, POINTER(_W)],
    "bk_ui_tab_rect": [_P, _W, POINTER(_CRect)],
    "bk_ui_add_scroll": [_P, _W, POINTER(_W)],
    "bk_ui_set_scroll_axes": [_P, _W, c_int32, c_int32],
    "bk_ui_scroll_axes": [_P, _W, POINTER(c_int32), POINTER(c_int32)],
    "bk_ui_set_scroll_offset": [_P, _W, c_float, c_float],
    "bk_ui_scroll_offset": [_P, _W, POINTER(c_float), POINTER(c_float)],
    "bk_ui_scroll_content_size": [_P, _W, POINTER(c_float), POINTER(c_float)],
    "bk_ui_scroll_into_view": [_P, _W],
    "bk_ui_pointer_wheel": [_P, c_float, c_float, c_int32, c_int32],
    "bk_ui_add_dock": [_P, _W, POINTER(_W)],
    "bk_ui_add_dock_panel": [_P, _W] + _TEXT + _TEXT + [POINTER(_W)],
    "bk_ui_dock_move": [_P, _W, POINTER(_CDockTarget)],
    "bk_ui_dock_panel": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_dock_panel_name": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_dock_panels": [_P, _W, POINTER(_W)] + _LIST,
    "bk_ui_dock_root": [_P, _W, POINTER(_W)],
    "bk_ui_dock_floats": [_P, _W, POINTER(_W)] + _LIST,
    "bk_ui_dock_of": [_P, _W, POINTER(_W)],
    "bk_ui_raise_float": [_P, _W],
    "bk_ui_set_float_rect": [_P, _W, c_float, c_float, c_float, c_float],
    "bk_ui_float_rect": [_P, _W] + [POINTER(c_float)] * 4,
    "bk_ui_dock_layout_text": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_dock_layout_text": [_P, _W] + _TEXT + [POINTER(c_uint32)],
    "bk_ui_save_dock_layout": [_P, _W] + _TEXT,
    "bk_ui_load_dock_layout": [_P, _W] + _TEXT + [POINTER(c_uint32)],
    "bk_ui_add_list": [_P, _W, POINTER(_W)],
    "bk_ui_add_tree": [_P, _W, POINTER(_W)],
    "bk_ui_add_table": [_P, _W, POINTER(_W)],
    "bk_ui_set_view_source": [_P, _W, POINTER(_CRowSource)],
    "bk_ui_row_set_key": [_P, c_uint64],
    "bk_ui_row_add_cell": [_P] + _TEXT,
    "bk_ui_row_set_icon": [_P, c_uint32],
    "bk_ui_row_set_check": [_P, POINTER(c_int32)],
    "bk_ui_row_set_has_children": [_P, c_int32],
    "bk_ui_set_tab_completes": [_P, _W, c_int32],
    "bk_ui_tab_completes": [_P, _W],
    "bk_ui_row_set_movable": [_P, c_int32],
    "bk_ui_row_set_holds_rows": [_P, c_int32],
    "bk_ui_row_set_dim": [_P, c_int32],
    "bk_ui_set_rows_move_anywhere": [_P, _W, c_int32],
    "bk_ui_set_rows_drag_out": [_P, _W, c_int32],
    "bk_ui_view_invalidate": [_P, _W],
    "bk_ui_view_row_count": [_P, _W, POINTER(c_size_t)],
    "bk_ui_view_row_at": [_P, _W, c_size_t, POINTER(c_uint64)],
    "bk_ui_view_row_index": [_P, _W, c_uint64, POINTER(c_size_t)],
    "bk_ui_view_row_at_point": [_P, _W, c_int32, c_int32, POINTER(c_uint64)],
    "bk_ui_set_selection_mode": [_P, _W, c_uint32],
    "bk_ui_selection_mode": [_P, _W, POINTER(c_uint32)],
    "bk_ui_selection": [_P, _W, POINTER(c_uint64)] + _LIST,
    "bk_ui_is_selected": [_P, _W, c_uint64],
    "bk_ui_set_selection": [_P, _W, POINTER(c_uint64), c_size_t],
    "bk_ui_view_cursor": [_P, _W, POINTER(c_uint64)],
    "bk_ui_set_view_cursor": [_P, _W, c_uint64],
    "bk_ui_scroll_to_row": [_P, _W, c_uint64],
    "bk_ui_set_expanded": [_P, _W, c_uint64, c_int32],
    "bk_ui_is_expanded": [_P, _W, c_uint64],
    "bk_ui_add_table_column": [_P, _W] + _TEXT + [_CSize, POINTER(c_size_t)],
    "bk_ui_remove_table_column": [_P, _W, c_size_t],
    "bk_ui_table_column_count": [_P, _W, POINTER(c_size_t)],
    "bk_ui_set_column_width": [_P, _W, c_size_t, _CSize],
    "bk_ui_column_size": [_P, _W, c_size_t, POINTER(_CSize)],
    "bk_ui_column_width": [_P, _W, c_size_t, POINTER(c_float)],
    "bk_ui_set_column_title": [_P, _W, c_size_t] + _TEXT,
    "bk_ui_column_title": [_P, _W, c_size_t, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_sort_indicator": [_P, _W, POINTER(c_size_t), c_int32],
    "bk_ui_sort_indicator": [_P, _W, POINTER(c_size_t), POINTER(c_int32)],
    "bk_ui_set_modifiers": [_P, c_uint32],
    "bk_ui_step": [_P, c_float],
    "bk_ui_time": [_P, POINTER(c_double)],
    "bk_ui_add_text_area": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_text_selection": [_P, _W, POINTER(c_size_t), POINTER(c_size_t)],
    "bk_ui_set_text_selection": [_P, _W, c_size_t, c_size_t],
    "bk_ui_selected_text": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_text_len": [_P, _W, POINTER(c_size_t)],
    "bk_ui_text_chars": [_P, _W, POINTER(c_size_t)],
    "bk_ui_text_bytes_to_chars": [_P, _W, c_size_t, POINTER(c_size_t)],
    "bk_ui_text_chars_to_bytes": [_P, _W, c_size_t, POINTER(c_size_t)],
    "bk_ui_text_line_count": [_P, _W, POINTER(c_size_t)],
    "bk_ui_replace_range": [_P, _W, c_size_t, c_size_t] + _TEXT,
    "bk_ui_set_find": [_P, _W] + _TEXT + [c_uint32],
    "bk_ui_find_query": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t), POINTER(c_uint32)],
    "bk_ui_find_next": [_P, _W, c_uint32, POINTER(c_uint32)],
    "bk_ui_find_status": [_P, _W, POINTER(c_size_t), POINTER(c_size_t)],
    "bk_ui_replace_match": [_P, _W] + _TEXT + [POINTER(c_uint32)],
    "bk_ui_add_find_bar": [_P, _W, _W, POINTER(_W)],
    "bk_ui_open_find_bar": [_P, _W, c_uint32],
    "bk_ui_close_find_bar": [_P, _W],
    "bk_ui_is_find_bar_open": [_P, _W],
    "bk_ui_find_bar_part": [_P, _W, c_uint32, POINTER(_W)],
    "bk_ui_replace_all": [_P, _W] + _TEXT + [c_uint32, POINTER(c_size_t)],
    "bk_ui_set_wrap": [_P, _W, c_int32],
    "bk_ui_wrap": [_P, _W],
    "bk_ui_set_undo_limit": [_P, _W, c_size_t],
    "bk_ui_undo_limit": [_P, _W, POINTER(c_size_t)],
    "bk_ui_undo": [_P, _W],
    "bk_ui_redo": [_P, _W],
    "bk_ui_can_undo": [_P, _W],
    "bk_ui_can_redo": [_P, _W],
    "bk_ui_set_clipboard": [_P, POINTER(_CClipboard)],
    "bk_ui_ime_wanted": [_P],
    "bk_ui_ime_preedit": [_P] + _TEXT + [POINTER(_CRange)],
    "bk_ui_ime_commit": [_P] + _TEXT,
    "bk_ui_ime_cancel": [_P],
    "bk_ui_ime_rect": [_P, POINTER(_CRect)],
    "bk_ui_set_wrap_width": [_P, _W, c_float],
    "bk_ui_wrap_width": [_P, _W, POINTER(c_float)],
    "bk_ui_set_text_align": [_P, _W, c_uint32],
    "bk_ui_text_align": [_P, _W, POINTER(c_uint32)],
    "bk_ui_set_text_overflow": [_P, _W, c_uint32],
    "bk_ui_text_overflow": [_P, _W, POINTER(c_uint32)],
    "bk_ui_set_max_lines": [_P, _W, c_size_t],
    "bk_ui_max_lines": [_P, _W, POINTER(c_size_t)],
    "bk_ui_is_truncated": [_P, _W],
    "bk_ui_add_rich_label": [_P, _W, _P, POINTER(_W)],
    "bk_ui_set_rich_text": [_P, _W, _P],
    "bk_ui_rich_text": [_P, _W, POINTER(_P)],
    "bk_ui_add_rich_text_area": [_P, _W, _P, POINTER(_W)],
    "bk_ui_apply_text_style": [_P, _W, c_size_t, c_size_t] + _TEXT,
    "bk_ui_style_selection": [_P, _W] + _TEXT,
    "bk_ui_clear_text_style": [_P, _W, c_size_t, c_size_t] + _TEXT,
    "bk_ui_set_text_link": [_P, _W, c_size_t, c_size_t, c_uint64],
    "bk_ui_text_style_at": [_P, _W, c_size_t, c_size_t, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_placeholder": [_P, _W] + _TEXT,
    "bk_ui_placeholder": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_window_focus": [_P, c_int32],
    "bk_ui_font_set": [_P, POINTER(_P)],
    "bk_ui_draw_layout_glyphs": [_P, c_size_t, POINTER(_textmod._CGlyph), c_size_t, POINTER(c_size_t)],
    "bk_ui_draw_layout_decorations": [_P, c_size_t, POINTER(_textmod._CDecoration), c_size_t, POINTER(c_size_t)],
    "bk_ui_draw_layout_to": [_P, c_size_t, _P],
    "bk_ui_glyph_bitmap": [_P, POINTER(_textmod._CGlyph), c_void_p, c_size_t, POINTER(_textmod._CBitmap)],
}
for _n, _a in _sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
_L.bk_ui_live_handles.restype, _L.bk_ui_live_handles.argtypes = c_size_t, []
for _n, _a in {"bk_ui_draw_canvas": [_P, _P], "bk_ui_set_gpu_image": [_P, c_uint32, _P],
               "bk_ui_handle_event": [_P, POINTER(_CEvent)]}.items():
    _fn = getattr(_L, _n, None)  # missing from libraries built without the "gpu" or "window" feature
    if _fn is not None:
        _fn.restype, _fn.argtypes = c_int32, _a


class _CPropValue(Structure):
    _fields_ = [("kind", c_uint32), ("number", c_float), ("min", c_float), ("max", c_float), ("step", c_float),
                ("text", c_void_p), ("text_len", c_size_t), ("index", c_size_t), ("color", c_uint32),
                ("values", c_float * 4), ("len", c_uint32)]


_PCOUNT = _CFUNCTYPE(c_size_t, c_void_p)
_PPROP = _CFUNCTYPE(None, c_void_p, c_size_t, c_void_p)
_PSET = _CFUNCTYPE(c_int32, c_void_p, c_uint64, POINTER(_CPropValue))


class _CPropSource(Structure):
    _fields_ = [("user", c_void_p), ("count", _PCOUNT), ("property", _PPROP), ("set", _PSET), ("release", _RELEASE)]


_F4 = POINTER(c_float)
for _n, _a in {
    "bk_ui_property_set_key": [_P, c_uint64], "bk_ui_property_set_name": [_P] + _TEXT,
    "bk_ui_property_set_depth": [_P, c_uint32], "bk_ui_property_set_read_only": [_P, c_int32],
    "bk_ui_property_group": [_P], "bk_ui_property_bool": [_P, c_int32],
    "bk_ui_property_number": [_P, c_float, c_float, c_float, c_float], "bk_ui_property_text": [_P] + _TEXT,
    "bk_ui_property_choice": [_P, c_size_t], "bk_ui_property_add_option": [_P] + _TEXT,
    "bk_ui_property_color": [_P, c_uint32], "bk_ui_property_vector": [_P, _F4, c_size_t, c_float, c_float, c_float],
    "bk_ui_add_inspector": [_P, _W, POINTER(_W)], "bk_ui_set_inspector_source": [_P, _W, POINTER(_CPropSource)],
    "bk_ui_inspector_refresh": [_P, _W], "bk_ui_inspector_widget": [_P, _W, c_uint64, POINTER(_W)],
    "bk_ui_set_inspector_name_width": [_P, _W, c_float], "bk_ui_inspector_name_width": [_P, _W, POINTER(c_float)],
    "bk_ui_set_inspector_expanded": [_P, _W, c_uint64, c_int32],
    "bk_ui_inspector_expanded": [_P, _W, c_uint64, POINTER(c_int32)],
    "bk_ui_animate": [_P, _W, c_uint32, _F4, c_float, c_float, c_uint32, POINTER(c_uint32)],
    "bk_ui_cancel_anim": [_P, _W, c_uint32], "bk_ui_finish_anims": [_P, _W], "bk_ui_animating": [_P, _W],
    "bk_ui_anim_value": [_P, _W, c_uint32, _F4], "bk_ui_imm_animate": [_P, c_uint32, _F4, c_float, c_float, c_uint32],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


for _n, _a in {
    "bk_ui_command_add": [_P, c_char_p, c_size_t, POINTER(c_uint32)],
    "bk_ui_command_find": [_P, c_char_p, c_size_t, POINTER(c_uint32)],
    "bk_ui_command_name": [_P, c_uint32, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_command_count": [_P, POINTER(c_uint32)],
    "bk_ui_command_set_enabled": [_P, c_uint32, c_uint32], "bk_ui_command_enabled": [_P, c_uint32],
    "bk_ui_command_set_check": [_P, c_uint32, c_uint32, c_uint32],
    "bk_ui_command_check": [_P, c_uint32, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_ui_command_set_checked": [_P, c_uint32, c_uint32], "bk_ui_command_checked": [_P, c_uint32],
    "bk_ui_set_platform": [_P, c_uint32], "bk_ui_platform": [_P, POINTER(c_uint32)],
    "bk_ui_shortcut_bind": [_P, c_uint32] + _TEXT + [_W],
    "bk_ui_shortcut_unbind": [_P, c_uint32] + _TEXT + [_W],
    "bk_ui_shortcut_clear": [_P, c_uint32],
    "bk_ui_shortcut_count": [_P, c_uint32, POINTER(c_uint32)],
    "bk_ui_shortcut_get": [_P, c_uint32, c_uint32, c_void_p, c_size_t, POINTER(c_size_t), POINTER(_W)],
    "bk_ui_shortcut_label": [_P] + _TEXT + [c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_scope_name": [_P, _W] + _TEXT,
    "bk_ui_scope_name": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_shortcuts_text": [_P, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_shortcuts_text": [_P] + _TEXT + [POINTER(c_uint32)],
    "bk_ui_add_menu_bar": [_P, _W, POINTER(_W)],
    "bk_ui_add_menu": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_add_menu_item": [_P, _W] + _TEXT + [c_uint32, POINTER(_W)],
    "bk_ui_add_menu_separator": [_P, _W, POINTER(_W)],
    "bk_ui_menu_item_command": [_P, _W, POINTER(c_uint32)],
    "bk_ui_set_menu_icon": [_P, _W, c_uint32], "bk_ui_menu_icon": [_P, _W, POINTER(c_uint32)],
    "bk_ui_set_context_menu": [_P, _W, _W], "bk_ui_context_menu": [_P, _W, POINTER(_W)],
    "bk_ui_open_menu": [_P, _W, c_int32, c_int32], "bk_ui_close_menus": [_P],
    "bk_ui_open_menus": [_P, POINTER(_W)] + _LIST,
    "bk_ui_menu_target": [_P, _W, POINTER(_W)], "bk_ui_menu_highlight": [_P, POINTER(_W)],
    "bk_ui_menus_active": [_P],
    "bk_ui_menu_title_rect": [_P, _W, POINTER(_CRect)], "bk_ui_menu_popup_rect": [_P, _W, POINTER(_CRect)],
    "bk_ui_menu_row_rect": [_P, _W, POINTER(_CRect)],
    "bk_ui_add_dialog": [_P] + _TEXT + [POINTER(_W)],
    "bk_ui_dialog_body": [_P, _W, POINTER(_W)], "bk_ui_dialog_button_row": [_P, _W, POINTER(_W)],
    "bk_ui_add_dialog_button": [_P, _W] + _TEXT + [c_uint32, POINTER(_W)],
    "bk_ui_dialog_button_result": [_P, _W, POINTER(c_uint32)],
    "bk_ui_set_dialog_default": [_P, _W, _W], "bk_ui_dialog_default": [_P, _W, POINTER(_W)],
    "bk_ui_set_dialog_cancel": [_P, _W, c_uint32, c_uint32], "bk_ui_dialog_cancel": [_P, _W, POINTER(c_uint32)],
    "bk_ui_set_dialog_hold": [_P, _W, c_uint32], "bk_ui_dialog_hold": [_P, _W],
    "bk_ui_open_dialog": [_P, _W], "bk_ui_close_dialog": [_P, _W, c_uint32],
    "bk_ui_dialogs": [_P, POINTER(_W)] + _LIST, "bk_ui_is_dialog_open": [_P, _W],
    "bk_ui_message_dialog": [_P] + _TEXT + _TEXT + [POINTER(_W)],
    "bk_ui_question_dialog": [_P] + _TEXT + _TEXT + [c_uint32, POINTER(_W)],
    "bk_ui_add_color_picker": [_P, _W, POINTER(c_uint16), c_uint32, POINTER(_W)],
    "bk_ui_color_picker_value": [_P, _W, POINTER(c_uint16), POINTER(c_uint32)],
    "bk_ui_set_color_picker_value": [_P, _W, POINTER(c_uint16)],
    "bk_ui_color_picker_float": [_P, _W, POINTER(c_float)],
    "bk_ui_set_color_picker_float": [_P, _W, POINTER(c_float)],
    "bk_ui_color_picker_hsv": [_P, _W, POINTER(c_double)],
    "bk_ui_set_color_picker_depth": [_P, _W, c_uint32],
    "bk_ui_set_color_picker_swatches": [_P, _W, POINTER(c_uint32), c_size_t],
    "bk_ui_color_picker_part": [_P, _W, c_uint32, POINTER(_W)],
    "bk_ui_parse_color": _TEXT + [c_uint32, POINTER(c_uint16)],
    "bk_ui_recent_colors": [_P, POINTER(c_uint16)] + _LIST,
    "bk_ui_add_recent_color": [_P, POINTER(c_uint16)],
    "bk_ui_set_recent_colors": [_P, POINTER(c_uint16), c_size_t],
    "bk_ui_recent_colors_text": [_P, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_recent_colors_text": [_P] + _TEXT,
    "bk_ui_color_dialog": [_P] + _TEXT + [POINTER(c_uint16), c_uint32, POINTER(_W)],
    "bk_ui_dialog_color_picker": [_P, _W, POINTER(_W)],
    "bk_ui_image_size": [_P, c_uint32, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_ui_image_read": [_P, c_uint32, _P],
    "bk_ui_image_owner": [_P, c_uint32, POINTER(_W)],
    "bk_ui_owned_image_count": [_P, POINTER(c_size_t)],
    "bk_ui_add_thumbnail_grid": [_P, _W, POINTER(_W)],
    "bk_ui_set_thumbnail": [_P, _W, c_uint64, _P],
    "bk_ui_forget_thumbnail": [_P, _W, c_uint64],
    "bk_ui_forget_thumbnails": [_P, _W],
    "bk_ui_set_thumbnail_size": [_P, _W, c_float],
    "bk_ui_thumbnail_size": [_P, _W, POINTER(c_float)],
    "bk_ui_set_thumbnail_budget": [_P, _W, c_size_t],
    "bk_ui_thumbnail_budget": [_P, _W, POINTER(c_size_t)],
    "bk_ui_thumbnail_usage": [_P, _W, POINTER(c_size_t), POINTER(c_size_t)],
    "bk_ui_thumbnail_image": [_P, _W, c_uint64, POINTER(_W)],
    "bk_ui_thumbnail_rect": [_P, _W, c_uint64, POINTER(_CRect)],
    "bk_ui_grid_columns": [_P, _W, POINTER(c_size_t)],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


def _cmd(v):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"a command id is an int, not {type(v).__name__}")
    if not 0 < v <= _U32_MAX:
        raise ValueError(f"no such command: {v}")
    return v


def _scope(v):
    return 0 if v is None else _id(v)


def _check(code):
    """A negative code becomes an exception (NoSuchWidget or ValueError for an invalid argument); 0 and 1 pass. An
    exception a callback (a `RowSource`, a clipboard) raised during the call is raised now."""
    if _pending:
        e = _pending.pop(0)
        _pending.clear()
        raise e
    if code == _INVALID:
        msg = _last_error()
        raise (NoSuchWidget if msg.startswith("no such widget") else ValueError)(msg)
    if code < 0:
        raise BrightkilnError(f"brightkiln: {_ERR_NAMES.get(code, 'error')} (code {code}): {_last_error()}")
    return code


def _check_io(code):
    if code == _IO:
        raise OSError(_last_error())
    return _check(code)


def _path_arg(path):
    """A path (str, bytes or path-like) as the system's bytes (see `brightkiln._paths`)."""
    return _fspath(path)


def live_handles():
    """How many native Ui handles are open (for finding leaks)."""
    return _L.bk_ui_live_handles()


def _id(v, what="widget id"):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"a {what} is an int, not {type(v).__name__}")
    if not 0 <= v <= _U32_MAX:
        raise NoSuchWidget(f"no such widget: {v}") if what == "widget id" else ValueError(f"no such {what}: {v}")
    return v


def _depth(bits):
    if isinstance(bits, bool) or not isinstance(bits, int):
        raise TypeError(f"a depth is an int (8 or 16), not {type(bits).__name__}")
    if bits not in (8, 16):
        raise ValueError(f"a depth is 8 or 16 bits, not {bits}")
    return bits


def _codes(rgba, what="colour"):
    """Four codes (red, green, blue, alpha) as a ctypes array; range checks are the library's."""
    if isinstance(rgba, (str, bytes)) or len(rgba) != 4:
        raise TypeError(f"a {what} is four codes (r, g, b, a)")
    if any(isinstance(v, bool) or not isinstance(v, int) for v in rgba):
        raise TypeError(f"a {what}'s codes are ints")
    if any(not 0 <= v <= 65535 for v in rgba):
        raise ValueError(f"a {what}'s codes are from 0 to 65535")
    return (c_uint16 * 4)(*rgba)


def parse_color(text, depth=8):
    """Read colour text (``#rrggbb``, ``#rrggbbaa``, ``#rrrrggggbbbb`` or ``#rrrrggggbbbbaaaa``, the ``#`` optional,
    spaces around ignored) into four codes at `depth` bits (8 or 16): 8-bit digits scale up exactly, 16-bit ones round
    to the nearest 8-bit code; alpha left out is opaque. ``ValueError`` for text that does not read."""
    b = _text(text)
    out = (c_uint16 * 4)()
    _check(_L.bk_ui_parse_color(b, len(b), _depth(depth), out))
    return tuple(out)


def _u32(v, name):
    """A whole number from 0 to 2**32 - 1."""
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not 0 <= v <= _U32_MAX:
        raise ValueError(f"{name} must be from 0 to {_U32_MAX}, not {v}")
    return v


def _chart(c):
    from .num import Chart

    if not isinstance(c, Chart):
        raise TypeError(f"chart must be a num.Chart, not {type(c).__name__}")
    return c._h


def _num(v, name):
    """A number as a float (NaN and infinities pass through to be refused by the library where they are bad)."""
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, not {type(v).__name__}")
    return float(v)


def _text(v, what="text"):
    if not isinstance(v, str):
        raise TypeError(f"{what} must be a string, not {type(v).__name__}")
    return v.encode("utf-8")


def _bool(v, name):
    if not isinstance(v, (bool, int)):
        raise TypeError(f"{name} must be a bool, not {type(v).__name__}")
    return 1 if v else 0


def _color_out(c):
    return ((c >> 24) & 255, (c >> 16) & 255, (c >> 8) & 255, c & 255)


def _choice(v, names, what):
    if not isinstance(v, str):
        raise TypeError(f"{what} must be a string, not {type(v).__name__}")
    try:
        return names.index(v)
    except ValueError:
        raise ValueError(f"{what} must be one of {', '.join(names)}, not {v!r}") from None


def _read_text(fn, *args):
    n = c_size_t()
    _check(fn(*args, None, 0, ctypes.byref(n)))
    buf = ctypes.create_string_buffer(max(n.value, 1))
    _check(fn(*args, buf, n.value, ctypes.byref(n)))
    return buf.raw[: n.value].decode("utf-8")


def _u64(v, name):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not 0 <= v < 2**64:
        raise ValueError(f"{name} must be in 0..2^64-1")
    return v


def _usize(v, name):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not 0 <= v < 2**63:
        raise ValueError(f"{name} must be 0 or more")
    return v


# Exceptions raised in callbacks, re-raised by `_check` after the call that ran them (they must not cross C).
_pending = []
# What callbacks stand for, by the token passed to C as their user data; dropped when the Ui releases it.
_keep = {}
_next_token = [0]


def _new_token(obj):
    _next_token[0] += 1
    _keep[_next_token[0]] = obj
    return _next_token[0]


def _fail(e):
    if not _pending:
        _pending.append(e)


class ViewRow:
    """One row of a view, as `RowSource.row` fills it: `key` (an int naming the row, unique in the view and stable
    while the data does not change; it comes set to the row's index), `cells` (a list of str, one per column; a list
    or tree shows the first), `icon` (a registered image id, or None), `check` (None for no check box, else whether
    it is checked), `has_children` (whether a tree's or table's row can be expanded), `movable` (whether the
    user may drag it among its siblings: ``"row_moved"``), `holds_rows` (whether rows may be dropped into it, in
    a tree whose rows move anywhere: `Ui.set_rows_move_anywhere`) and `dim` (its text drawn dimmed)."""

    __slots__ = ("key", "cells", "icon", "check", "has_children", "movable", "holds_rows", "dim")

    def __init__(self, key=0):
        self.key, self.cells, self.icon, self.check, self.has_children = key, [], None, None, False
        self.movable, self.holds_rows, self.dim = False, False, False

    def cell(self, text):
        """Add a cell's text (the next column); returns the row."""
        self.cells.append(text)
        return self

    def __repr__(self):
        return (f"ui.ViewRow(key={self.key}, cells={self.cells!r}, icon={self.icon!r}, check={self.check!r}, "
                f"has_children={self.has_children!r}, movable={self.movable!r}, holds_rows={self.holds_rows!r}, dim={self.dim!r})")


class RowSource:
    """Where a view's rows come from (`Ui.set_view_source`): subclass it and override `count` and `row`. `parent` is
    None for the top level and a row's key for its children. The view asks only for rows it shows and asks again
    after `Ui.view_invalidate`; between those calls the answers must not change. The methods run inside Ui calls,
    so they must not call that Ui; an exception in one is raised after the Ui call returns.

    `key`, `parent` and `find` are optional: override `key` when making a row is slow, and `parent` in trees and
    tables whose rows have children."""

    def count(self, parent):
        """How many rows `parent` has."""
        raise NotImplementedError

    def row(self, parent, index, row):
        """Fill `row` (a `ViewRow`, its key preset to `index`) for row `index` of `parent`."""
        raise NotImplementedError

    def key(self, parent, index):
        """The key of row `index` of `parent` (by default: fill the row and read its key)."""
        r = ViewRow(index)
        self.row(parent, index, r)
        return r.key

    def parent(self, key):
        """The key of the parent of the row with `key`, or None at the top level (the default)."""
        return None

    def find(self, parent, key):
        """The index of the row with `key` among `parent`'s rows, or None (by default: index `key`, then a scan)."""
        n = self.count(parent)
        if key < n and self.key(parent, key) == key:
            return key
        return next((i for i in range(n) if self.key(parent, i) == key), None)

    def _c(self):
        token = _new_token(self)
        c = _CRowSource()
        c.user, c.count, c.row, c.release = token, _count_c, _row_c, _release_c
        cls = type(self)
        if cls.key is not RowSource.key:
            c.key = _key_c
        if cls.parent is not RowSource.parent:
            c.parent = _parent_c
        if cls.find is not RowSource.find:
            c.find = _find_c
        return c, token


def _par(has, parent):
    return parent if has else None


def _count_cb(user, has, parent):
    try:
        n = _keep[user].count(_par(has, parent))
        return _usize(n, "RowSource.count's result")
    except BaseException as e:  # noqa: BLE001 - must not cross C
        _fail(e)
        return 0


def _row_cb(user, has, parent, index, row):
    try:
        r = ViewRow(index)
        _keep[user].row(_par(has, parent), index, r)
        _check(_L.bk_ui_row_set_key(row, _u64(r.key, "ViewRow.key")))
        for c in r.cells:
            t = _text(c, "a ViewRow cell")
            _check(_L.bk_ui_row_add_cell(row, t, len(t)))
        if r.icon is not None:
            _check(_L.bk_ui_row_set_icon(row, _id(r.icon, "image")))
        if r.check is not None:
            _check(_L.bk_ui_row_set_check(row, ctypes.byref(c_int32(_bool(r.check, "ViewRow.check")))))
        _check(_L.bk_ui_row_set_has_children(row, _bool(r.has_children, "ViewRow.has_children")))
        if r.movable:
            _check(_L.bk_ui_row_set_movable(row, _bool(r.movable, "ViewRow.movable")))
        if r.holds_rows:
            _check(_L.bk_ui_row_set_holds_rows(row, _bool(r.holds_rows, "ViewRow.holds_rows")))
        if r.dim:
            _check(_L.bk_ui_row_set_dim(row, _bool(r.dim, "ViewRow.dim")))
    except BaseException as e:  # noqa: BLE001
        _fail(e)


def _key_cb(user, has, parent, index):
    try:
        return _u64(_keep[user].key(_par(has, parent), index), "RowSource.key's result")
    except BaseException as e:  # noqa: BLE001
        _fail(e)
        return index


def _parent_cb(user, key, out):
    try:
        p = _keep[user].parent(key)
        if p is None:
            return 0
        out[0] = _u64(p, "RowSource.parent's result")
        return 1
    except BaseException as e:  # noqa: BLE001
        _fail(e)
        return 0


def _find_cb(user, has, parent, key, out):
    try:
        i = _keep[user].find(_par(has, parent), key)
        if i is None:
            return 0
        out[0] = _usize(i, "RowSource.find's result")
        return 1
    except BaseException as e:  # noqa: BLE001
        _fail(e)
        return 0


def _release_cb(user):
    _keep.pop(user, None)


class PropValue:
    """A property's value, which picks its editor in an inspector; make one with `PropValue.group`,
    `PropValue.bool`, `PropValue.number`, `PropValue.text`, `PropValue.choice`, `PropValue.color` or
    `PropValue.vector`. `kind` is one of `PROP_KINDS`; `value` is None (a group), a bool, a float, a str, the index
    of the option picked (a choice), a colour tuple or a tuple of 2 to 4 floats (a vector); `min`, `max` and `step`
    bound numbers and vectors (infinite for no bound, step 0 for any value); `options` is a choice's tuple of str.
    The inspector limits values to their range when it reads them."""

    __slots__ = ("kind", "value", "min", "max", "step", "options")

    def __init__(self, kind, value=None, min=-_INF, max=_INF, step=0.0, options=()):
        _choice(kind, PROP_KINDS, "kind")
        self.kind, self.value, self.min, self.max, self.step = kind, value, min, max, step
        self.options = tuple(options)

    @staticmethod
    def group():
        """A header that folds the deeper properties after it (a click or Enter on it: ``"expanded"`` /
        ``"collapsed"`` events with its key)."""
        return PropValue("group")

    @staticmethod
    def bool(value):
        """A checkbox, checked if `value`."""
        return PropValue("bool", _bool(value, "value") == 1)

    @staticmethod
    def number(value, min=-_INF, max=_INF, step=0.0):
        """A number from `min` to `max` on `step`: a slider when both bounds are finite, else a text input taking a
        number (Enter or leaving it commits)."""
        return PropValue("number", _num(value, "value"), _num(min, "min"), _num(max, "max"), _num(step, "step"))

    @staticmethod
    def text(value):
        """A text input (Enter or leaving it commits)."""
        _text(value, "value")
        return PropValue("text", value)

    @staticmethod
    def choice(index, options):
        """One of `options` (str), `index` picked: a button showing it; a click, Enter or Right picks the next one,
        Left the one before."""
        opts = tuple(options)
        for o in opts:
            _text(o, "an option")
        return PropValue("choice", _usize(index, "index"), options=opts)

    @staticmethod
    def color(color):
        """A colour ``(r, g, b[, a])``: a swatch and a text input taking ``#rrggbbaa`` or ``#rrggbb``."""
        return PropValue("color", _color_out(_rgba(color)))

    @staticmethod
    def vector(values, min=-_INF, max=_INF, step=0.0):
        """2 to 4 numbers side by side, each from `min` to `max` on `step`."""
        vals = tuple(_num(v, "a vector value") for v in values)
        if not 2 <= len(vals) <= 4:
            raise ValueError("a vector has 2 to 4 values")
        return PropValue("vector", vals, _num(min, "min"), _num(max, "max"), _num(step, "step"))

    def __eq__(self, other):
        return isinstance(other, PropValue) and all(getattr(self, n) == getattr(other, n) for n in self.__slots__)

    def __repr__(self):
        return "ui.PropValue(" + ", ".join(f"{n}={getattr(self, n)!r}" for n in self.__slots__) + ")"


class Property:
    """One row of an inspector, as `PropertySource.property` returns it: `key` (an int naming it in edits and
    events, unique in the inspector and stable while it exists), `name` (shown in the name column), `value` (a
    `PropValue`), `depth` (0 to 255: rows deeper than a group just before them belong to it and hide while it is
    collapsed) and `read_only` (shown but not editable)."""

    __slots__ = ("key", "name", "value", "depth", "read_only")

    def __init__(self, key, name, value, depth=0, read_only=False):
        self.key, self.name, self.value, self.depth, self.read_only = key, name, value, depth, read_only

    def __repr__(self):
        return "ui.Property(" + ", ".join(f"{n}={getattr(self, n)!r}" for n in self.__slots__) + ")"


class PropertySource:
    """Where an inspector's properties come from (`Ui.set_inspector_source`): subclass it and override `count`,
    `property` and, for properties that can be edited, `set`. The inspector reads every property when it gets the
    source and after `Ui.inspector_refresh`, and one property after an edit; between those the answers must not
    change. The methods run inside Ui calls, so they must not call that Ui; an exception in one is raised after the
    Ui call returns."""

    def count(self):
        """How many properties there are."""
        raise NotImplementedError

    def property(self, index):
        """The `Property` at `index`."""
        raise NotImplementedError

    def set(self, key, value):
        """The user edited property `key` to `value` (a `PropValue`; a choice's `value` is the index picked and its
        `options` are empty). Return True to accept it (an ``"edited"`` event follows and the property is read
        again) or False to refuse it (the default; the editor goes back to the property's value)."""
        return False

    def _c(self):
        token = _new_token(self)
        c = _CPropSource()
        c.user, c.count, c.property, c.set, c.release = token, _pcount_c, _pprop_c, _pset_c, _release_c
        return c, token


def _pcount_cb(user):
    try:
        return _usize(_keep[user].count(), "PropertySource.count's result")
    except BaseException as e:  # noqa: BLE001 - must not cross C
        _fail(e)
        return 0


def _put_value(p, v):
    if not isinstance(v, PropValue):
        raise TypeError("Property.value must be a PropValue")
    k = v.kind
    if k == "group":
        _check(_L.bk_ui_property_group(p))
    elif k == "bool":
        _check(_L.bk_ui_property_bool(p, _bool(v.value, "a bool value")))
    elif k == "number":
        _check(_L.bk_ui_property_number(p, _num(v.value, "a number value"), _num(v.min, "min"), _num(v.max, "max"),
                                        _num(v.step, "step")))
    elif k == "text":
        t = _text(v.value, "a text value")
        _check(_L.bk_ui_property_text(p, t, len(t)))
    elif k == "choice":
        _check(_L.bk_ui_property_choice(p, _usize(v.value, "a choice's index")))
        for o in v.options:
            t = _text(o, "an option")
            _check(_L.bk_ui_property_add_option(p, t, len(t)))
    elif k == "color":
        _check(_L.bk_ui_property_color(p, _rgba(v.value)))
    else:
        vals = [_num(x, "a vector value") for x in v.value]
        arr = (c_float * max(len(vals), 1))(*vals)
        _check(_L.bk_ui_property_vector(p, arr, len(vals), _num(v.min, "min"), _num(v.max, "max"),
                                        _num(v.step, "step")))


def _pprop_cb(user, index, p):
    try:
        prop = _keep[user].property(index)
        if not isinstance(prop, Property):
            raise TypeError("PropertySource.property must return a Property")
        n = _text(prop.name, "Property.name")
        if isinstance(prop.depth, bool) or not isinstance(prop.depth, int):
            raise TypeError("Property.depth must be an int")
        if not 0 <= prop.depth <= 255:
            raise ValueError("Property.depth must be 0 to 255")
        _check(_L.bk_ui_property_set_key(p, _u64(prop.key, "Property.key")))
        _check(_L.bk_ui_property_set_name(p, n, len(n)))
        _check(_L.bk_ui_property_set_depth(p, prop.depth))
        _check(_L.bk_ui_property_set_read_only(p, _bool(prop.read_only, "Property.read_only")))
        _put_value(p, prop.value)
    except BaseException as e:  # noqa: BLE001
        _fail(e)


def _pset_cb(user, key, v):
    try:
        c = v.contents
        k = PROP_KINDS[c.kind] if c.kind < len(PROP_KINDS) else "group"
        if k == "bool":
            val = PropValue("bool", c.index != 0)
        elif k == "number":
            val = PropValue("number", c.number, c.min, c.max, c.step)
        elif k == "text":
            val = PropValue("text", ctypes.string_at(c.text, c.text_len).decode("utf-8") if c.text_len else "")
        elif k == "choice":
            val = PropValue("choice", c.index)
        elif k == "color":
            val = PropValue("color", _color_out(c.color))
        elif k == "vector":
            val = PropValue("vector", tuple(c.values[: c.len]), c.min, c.max, c.step)
        else:
            val = PropValue("group")
        return 1 if _keep[user].set(key, val) else 0
    except BaseException as e:  # noqa: BLE001
        _fail(e)
        return 0


class Anim:
    """An animation for `Ui.animate` and `Imm.animate`: property `prop` (one of `ANIM_PROPS`) moves to `to` (4
    floats; unused ones 0) over `duration` seconds after `start_delay` seconds, eased `easing` (one of `EASES`,
    ``"out_quad"`` by default). Make one with `Anim.offset`, `Anim.opacity`, `Anim.tint`, `Anim.size`, `Anim.scroll`
    or `Anim.value` (or ``Anim(prop, to, duration)``), then chain `Anim.ease` and `Anim.delay`."""

    __slots__ = ("prop", "to", "duration", "easing", "start_delay")

    def __init__(self, prop, to, duration):
        _choice(prop, ANIM_PROPS, "prop")
        vals = tuple(_num(v, "to") for v in to)
        if len(vals) > 4:
            raise ValueError("to has at most 4 values")
        self.prop, self.to, self.duration = prop, vals + (0.0,) * (4 - len(vals)), _num(duration, "duration")
        self.easing, self.start_delay = "out_quad", 0.0

    @staticmethod
    def offset(dx, dy, duration):
        """Move where the widget is drawn by ``(dx, dy)`` logical pixels (hit tests and clips stay)."""
        return Anim("offset", (dx, dy), duration)

    @staticmethod
    def opacity(opacity, duration):
        """Fade the widget and its children to `opacity` (0 to 1)."""
        return Anim("opacity", (opacity,), duration)

    @staticmethod
    def tint(color, duration):
        """Tint the background toward ``(r, g, b[, a])`` by a/255 (alpha 0: no tint)."""
        return Anim("tint", _color_out(_rgba(color)), duration)

    @staticmethod
    def size(width, height, duration):
        """Resize to `width` x `height` logical pixels (the widget's sizes become fixed)."""
        return Anim("size", (width, height), duration)

    @staticmethod
    def scroll(x, y, duration):
        """Scroll a scroll box to offset ``(x, y)`` (scrolling by the user cancels it)."""
        return Anim("scroll", (x, y), duration)

    @staticmethod
    def value(value, duration):
        """Move a slider to `value` (no ``"changed"`` event; dragging by the user cancels it)."""
        return Anim("value", (value,), duration)

    def ease(self, ease):
        """A copy eased `ease` (one of `EASES`)."""
        _choice(ease, EASES, "ease")
        a = self._copy()
        a.easing = ease
        return a

    def delay(self, seconds):
        """A copy that waits `seconds` before it starts."""
        a = self._copy()
        a.start_delay = _num(seconds, "seconds")
        return a

    def _copy(self):
        a = Anim.__new__(Anim)
        for n in self.__slots__:
            setattr(a, n, getattr(self, n))
        return a

    def _args(self):
        return (ANIM_PROPS.index(self.prop), (c_float * 4)(*self.to), _num(self.duration, "duration"),
                _num(self.start_delay, "delay"), _choice(self.easing, EASES, "easing"))

    def __eq__(self, other):
        return isinstance(other, Anim) and all(getattr(self, n) == getattr(other, n) for n in self.__slots__)

    def __repr__(self):
        return (f"ui.Anim({self.prop!r}, {self.to!r}, {self.duration!r}).ease({self.easing!r})"
                f".delay({self.start_delay!r})")


_pcount_c, _pprop_c, _pset_c = _PCOUNT(_pcount_cb), _PPROP(_pprop_cb), _PSET(_pset_cb)


class _Board:
    __slots__ = ("get", "set", "held")

    def __init__(self, get, set):
        self.get, self.set, self.held = get, set, None


def _clip_get(user, buf, cap, length):
    try:
        b = _keep[user]
        data = b.held
        if data is None:
            t = b.get()
            if t is None:
                return 0
            data = _text(t, "the clipboard's text")
        length[0] = len(data)
        if len(data) > cap:
            b.held = data  # asked again with a larger buffer
        else:
            b.held = None
            ctypes.memmove(buf, data, len(data))
        return 1
    except BaseException as e:  # noqa: BLE001
        _fail(e)
        return 0


def _clip_set(user, text, length):
    try:
        _keep[user].set(ctypes.string_at(text, length).decode("utf-8"))
    except BaseException as e:  # noqa: BLE001
        _fail(e)


_count_c, _row_c, _key_c = _COUNT(_count_cb), _ROW(_row_cb), _KEY(_key_cb)
_parent_c, _find_c, _release_c = _PARENT(_parent_cb), _FIND(_find_cb), _RELEASE(_release_cb)
_clip_get_c, _clip_set_c = _CGET(_clip_get), _CSET(_clip_set)


class DockTarget:
    """Where `Ui.dock_move` puts a panel; make one with `DockTarget.tab`, `DockTarget.split` or
    `DockTarget.float`."""

    __slots__ = ("kind", "node", "index", "side", "rect")

    def __init__(self, kind, node=0, index=0, side="left", rect=(0.0, 0.0, 0.0, 0.0)):
        self.kind, self.node, self.index, self.side, self.rect = kind, node, index, side, rect

    @classmethod
    def tab(cls, stack, index=2**63 - 1):
        """Into `stack` (a dock's tabs) as a page at `index` among its pages (by default, or past the end: last).
        The panel becomes the selected page."""
        return cls("tab", node=stack, index=index)

    @classmethod
    def split(cls, node, side):
        """Into a new stack on `side` (``"left"``, ``"right"``, ``"top"`` or ``"bottom"``) of `node`: a stack or
        split of the dock (taking half its room), a floating window, or the dock itself (a quarter of it)."""
        return cls("split", node=node, side=side)

    @classmethod
    def float(cls, rect):
        """Into a new floating window at `rect` ``(x, y, w, h)``, logical pixels relative to the dock's content
        box; it goes on top."""
        return cls("float", rect=rect)

    def _to_c(self):
        c = _CDockTarget()
        c.kind = ("tab", "split", "float").index(self.kind)
        c.node = _id(self.node)
        c.index = _usize(self.index, "index")
        c.side = _choice(self.side, SIDES, "side")
        for i, v in enumerate(Ui._frect(self.rect)):
            c.rect[i] = v
        return c

    def __eq__(self, other):
        return isinstance(other, DockTarget) and all(getattr(self, n) == getattr(other, n) for n in self.__slots__)

    def __repr__(self):
        return (f"ui.DockTarget({self.kind!r}, node={self.node}, index={self.index}, side={self.side!r}, "
                f"rect={self.rect!r})")


class Size:
    """A widget's length rule along one axis: `Size.fixed` (exact logical pixels, padding included), `Size.fit`
    (just big enough for its content, the default; also ``ui.FIT``) or `Size.fill` (a share of the space left, by
    weight). Wherever a size is taken, a plain number means `Size.fixed`."""

    __slots__ = ("kind", "value")

    def __init__(self, kind="fit", value=0.0):
        _choice(kind, _SIZE_KINDS, "kind")
        self.kind, self.value = kind, 0.0 if kind == "fit" else _num(value, "value")

    @classmethod
    def fixed(cls, px):
        """Exactly `px` logical pixels (0 to 1e6)."""
        return cls("fixed", px)

    @classmethod
    def fit(cls):
        """Just big enough for the content."""
        return cls("fit")

    @classmethod
    def fill(cls, weight=1.0):
        """A share of the space left, by `weight` (above 0)."""
        return cls("fill", weight)

    def __eq__(self, other):
        return isinstance(other, Size) and (self.kind, self.value) == (other.kind, other.value)

    def __hash__(self):
        return hash((self.kind, self.value))

    def __repr__(self):
        return "ui.FIT" if self.kind == "fit" else f"ui.Size.{self.kind}({self.value!r})"

    def _to_c(self):
        return _CSize(_SIZE_KINDS.index(self.kind), self.value)

    @staticmethod
    def _from_c(c):
        return Size(_SIZE_KINDS[c.kind], c.value)


FIT = Size.fit()


def _size_arg(v, name):
    if isinstance(v, Size):
        return v._to_c()
    if v == "fit":
        return FIT._to_c()
    return Size.fixed(_num(v, name))._to_c()


class Edges:
    """Space on each side in logical pixels. Wherever edges are taken, a number means all four sides, a pair
    ``(x, y)`` means left and right, top and bottom, and four numbers are ``(left, top, right, bottom)``."""

    __slots__ = ("left", "top", "right", "bottom")

    def __init__(self, left=0.0, top=0.0, right=0.0, bottom=0.0):
        self.left, self.top = _num(left, "left"), _num(top, "top")
        self.right, self.bottom = _num(right, "right"), _num(bottom, "bottom")

    @classmethod
    def all(cls, v):
        """The same on every side."""
        return cls(v, v, v, v)

    @classmethod
    def xy(cls, x, y):
        """`x` left and right, `y` top and bottom."""
        return cls(x, y, x, y)

    def __eq__(self, other):
        return isinstance(other, Edges) and self._t() == other._t()

    def __repr__(self):
        return f"ui.Edges{self._t()}"

    def _t(self):
        return (self.left, self.top, self.right, self.bottom)

    def _to_c(self):
        return _CEdges(*self._t())

    @staticmethod
    def _from_c(c):
        return Edges(c.left, c.top, c.right, c.bottom)


def _edges(v, name):
    if isinstance(v, Edges):
        return v
    if isinstance(v, (int, float)) and not isinstance(v, bool):
        return Edges.all(v)
    try:
        parts = tuple(v)
    except TypeError:
        raise TypeError(f"{name} must be Edges, a number, an (x, y) pair or four numbers") from None
    if len(parts) == 2:
        return Edges.xy(*parts)
    if len(parts) == 4:
        return Edges(*parts)
    raise ValueError(f"{name} must be a number, an (x, y) pair or four numbers")


class StateColors:
    """The colours of a widget in one state (``(r, g, b, a)`` tuples; fully transparent parts are not drawn)."""

    __slots__ = ("background", "border", "text")

    def __init__(self, background=(0, 0, 0, 0), border=(0, 0, 0, 0), text=(255, 255, 255, 255)):
        self.background, self.border, self.text = background, border, text

    def __eq__(self, other):
        return isinstance(other, StateColors) and self._c() == other._c()

    def __repr__(self):
        return f"ui.StateColors(background={self.background}, border={self.border}, text={self.text})"

    def _c(self):
        return (_rgba(self.background), _rgba(self.border), _rgba(self.text))

    def _to_c(self):
        return _CColors(*self._c())

    @staticmethod
    def _from_c(c):
        return StateColors(_color_out(c.background), _color_out(c.border), _color_out(c.text))


class WidgetStyle:
    """How one kind of widget (or one widget) looks: colours for the `normal`, `hovered`, `pressed` and `disabled`
    states, the default `padding` (`Edges`), `text_px` (1 to 512) and `border_width` (0 to 64), in logical pixels.
    Get one with `Ui.style` or from a `Theme`, change it, and set it with `Ui.set_style`."""

    __slots__ = ("normal", "hovered", "pressed", "disabled", "padding", "text_px", "border_width")

    def __init__(self, normal=None, hovered=None, pressed=None, disabled=None, padding=None, text_px=16.0,
                 border_width=0.0):
        self.normal = normal or StateColors()
        self.hovered = hovered or StateColors()
        self.pressed = pressed or StateColors()
        self.disabled = disabled or StateColors()
        self.padding = padding if padding is not None else Edges()
        self.text_px, self.border_width = text_px, border_width

    def __eq__(self, other):
        return isinstance(other, WidgetStyle) and bytes(self._to_c()) == bytes(other._to_c())

    def __repr__(self):
        return (f"ui.WidgetStyle(normal={self.normal!r}, hovered={self.hovered!r}, pressed={self.pressed!r}, "
                f"disabled={self.disabled!r}, padding={self.padding!r}, text_px={self.text_px!r}, "
                f"border_width={self.border_width!r})")

    def _to_c(self):
        for n in ("normal", "hovered", "pressed", "disabled"):
            if not isinstance(getattr(self, n), StateColors):
                raise TypeError(f"WidgetStyle.{n} must be StateColors")
        return _CStyle(self.normal._to_c(), self.hovered._to_c(), self.pressed._to_c(), self.disabled._to_c(),
                       _edges(self.padding, "padding")._to_c(), _num(self.text_px, "text_px"),
                       _num(self.border_width, "border_width"))

    @staticmethod
    def _from_c(c):
        return WidgetStyle(StateColors._from_c(c.normal), StateColors._from_c(c.hovered),
                           StateColors._from_c(c.pressed), StateColors._from_c(c.disabled),
                           Edges._from_c(c.padding), c.text_px, c.border_width)


class Theme:
    """One `WidgetStyle` per kind of widget (`panel` for rows, columns, grids and anchor boxes; `label`, `button`,
    `image`, `checkbox`, `slider`, `text_input` (text areas too), `viewport`) and part: `split` (bars), `tabs`, `tab`
    (headers), `scroll`, `scrollbar`, `dock`, `float` (floating windows), `dock_preview` (drop targets), `view`,
    `row` (view rows), `column_header`, `menu_bar`, `menu`, `menu_item`, `dialog` and `dialog_title` (a dialog's
    title bar). Then the `focus` outline and text `selection` colours (transparent for
    none) and the lengths in logical pixels: the `Fit` widths of sliders and text inputs without padding
    (`slider_length`, `text_input_length`), `split_width`, `scrollbar_width`, `dock_tear` (how far a tab is dragged
    out before it tears off), `float_border` (resize edges), `dock_target` (drop target size) and `tree_indent`.
    Last the transition times in seconds (0, the default, for none; they run on `Ui.step`): `hover_fade` (state
    colours blend), `tab_slide` (a newly shown tab page slides in) and `float_fade` (a new floating window fades in).
    And `dim`, the colour drawn over everything under the top open dialog (transparent for none); `thumbnail`, the
    style of a thumbnail grid's items (selected ones ``pressed``), `placeholder`, what fills a grid's box until its
    thumbnail comes (transparent for nothing), and `thumbnail_gap`, the space between a grid's items. Last
    `caret_blink`, seconds per phase of a focused text field's blinking caret (0.5; 0 for steady; on `Ui.step`'s
    clock) and `caret_width`, the caret's width in logical pixels (1). Then `selection_inactive` (0.36), what the
    selection is underlaid with while the window is unfocused, and `find_match` and `find_current`, what a search's matches and the one
    selected are underlaid with (`Ui.set_find`), and `link` and `link_hover`, the colours of a rich
    label's links (where their own style sets none) and of the one under the pointer. `Theme()` is the default dark
    theme."""

    __slots__ = _STYLE_NAMES + ("focus", "selection") + _LENGTHS + _TRANSITIONS + ("dim", "thumbnail", "placeholder",
                                                                                   "thumbnail_gap", "caret_blink",
                                                                                   "caret_width",
                                                                                   "selection_inactive", "link",
                                                                                   "link_hover", "find_match",
                                                                                   "find_current")

    def __init__(self):
        c = _CTheme()
        _check(_L.bk_ui_theme_default(ctypes.byref(c)))
        self._set_from_c(c)

    def _set_from_c(self, c):
        for n in _STYLE_NAMES:
            setattr(self, n, WidgetStyle._from_c(getattr(c, n)))
        self.focus, self.selection = _color_out(c.focus), _color_out(c.selection)
        self.dim = _color_out(c.dim)
        for n in _LENGTHS + _TRANSITIONS:
            setattr(self, n, getattr(c, n))
        self.thumbnail = WidgetStyle._from_c(c.thumbnail)
        self.placeholder, self.thumbnail_gap = _color_out(c.placeholder), c.thumbnail_gap
        self.caret_blink, self.caret_width = c.caret_blink, c.caret_width
        self.selection_inactive = _color_out(c.selection_inactive)
        self.link, self.link_hover = _color_out(c.link), _color_out(c.link_hover)
        self.find_match, self.find_current = _color_out(c.find_match), _color_out(c.find_current)

    @staticmethod
    def _from_c(c):
        t = Theme.__new__(Theme)
        t._set_from_c(c)
        return t

    def _to_c(self):
        c = _CTheme()
        for n in _STYLE_NAMES:
            if not isinstance(getattr(self, n), WidgetStyle):
                raise TypeError(f"Theme.{n} must be a WidgetStyle")
            setattr(c, n, getattr(self, n)._to_c())
        c.focus, c.selection = _rgba(self.focus), _rgba(self.selection)
        c.dim = _rgba(self.dim)
        for n in _LENGTHS + _TRANSITIONS:
            setattr(c, n, _num(getattr(self, n), n))
        if not isinstance(self.thumbnail, WidgetStyle):
            raise TypeError("Theme.thumbnail must be a WidgetStyle")
        c.thumbnail = self.thumbnail._to_c()
        c.placeholder, c.thumbnail_gap = _rgba(self.placeholder), _num(self.thumbnail_gap, "thumbnail_gap")
        c.caret_blink, c.caret_width = _num(self.caret_blink, "caret_blink"), _num(self.caret_width, "caret_width")
        c.selection_inactive = _rgba(self.selection_inactive)
        c.link, c.link_hover = _rgba(self.link), _rgba(self.link_hover)
        c.find_match, c.find_current = _rgba(self.find_match), _rgba(self.find_current)
        return c

    def to_text(self):
        """The theme as theme text (see the tutorial's section 16): every setting, one per line in a fixed order,
        with numbers that read back exactly. ``ValueError`` if the theme is not valid."""
        n = c_size_t()
        c = self._to_c()
        _check(_L.bk_ui_theme_to_text(ctypes.byref(c), None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(_L.bk_ui_theme_to_text(ctypes.byref(c), buf, n.value, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8")

    @classmethod
    def from_text(cls, text):
        """A theme read from theme text; settings left out keep the default theme's values. `ThemeParseError`
        (a ``ValueError``) names the wrong line; nothing is read then."""
        b = _text(text)
        return cls._read(_L.bk_ui_theme_from_text, b, len(b))

    @classmethod
    def load(cls, path):
        """A theme read from the theme text file at `path`. ``OSError`` if it cannot be read, `ThemeParseError` if
        the text is wrong."""
        b = _path_arg(path)
        return cls._read(_L.bk_ui_theme_load, b, len(b))

    def save(self, path):
        """Write the theme as theme text to the file at `path`. ``ValueError`` if the theme is not valid,
        ``OSError`` if the file cannot be written."""
        b = _path_arg(path)
        _check_io(_L.bk_ui_theme_save(ctypes.byref(self._to_c()), b, len(b)))

    @classmethod
    def _read(cls, fn, *args):
        c, at = _CTheme(), c_uint32()
        code = fn(*args, ctypes.byref(at), ctypes.byref(c))
        if code == _INVALID and at.value:
            raise ThemeParseError(_last_error(), at.value)
        _check_io(code)
        return cls._from_c(c)

    def __eq__(self, other):
        return isinstance(other, Theme) and bytes(self._to_c()) == bytes(other._to_c())

    def __repr__(self):
        return f"<ui.Theme focus={self.focus}>"


class UiNav:
    """The actions (names or ids in an `actions.Actions`) that move focus and press widgets, for
    `Ui.handle_actions`: `up`, `down`, `left`, `right`, `accept` (as Enter) and `back` (as Escape)."""

    __slots__ = ("up", "down", "left", "right", "accept", "back")

    def __init__(self, up, down, left, right, accept, back):
        self.up, self.down, self.left, self.right, self.accept, self.back = up, down, left, right, accept, back

    def __repr__(self):
        return "ui.UiNav(" + ", ".join(f"{n}={getattr(self, n)!r}" for n in self.__slots__) + ")"


class UiEvent:
    """Something that happened to a widget, from `Ui.poll`: `widget` (an id), `kind` (one of `EVENT_KINDS`:
    ``"clicked"``, ``"changed"``, ``"submitted"``, ``"back"``, ``"scrolled"``, ``"reordered"``, ``"docked"``,
    ``"expanded"``, ``"collapsed"``, ``"toggled"``, ``"sorted"``, ``"column_resized"``, ``"edited"`` or
    ``"anim_done"``) and its data: `key` (the row's, for ``"expanded"``, ``"collapsed"`` and ``"toggled"``; the
    item's, for ``"thumbnail_wanted"``; the property's, for ``"edited"`` and an inspector's groups), `column` (for ``"sorted"`` and ``"column_resized"``),
    `ascending` (for ``"sorted"``), `anim` (the animation's id, for ``"anim_done"``) and `command` (the command's id,
    for ``"command"``: a menu item chosen, the widget being the item, or a shortcut pressed, the widget being the
    focused one or the root), `result` (a dialog's, for ``"dialog_closed"`` and ``"dialog_response"``) and `index`
    (for ``"row_moved"``: the row `key` dragged to this index among its siblings, counted with it taken out; move it
    in the source's data and call `Ui.view_invalidate`; for ``"row_moved_to"``, its index among the rows of its new
    parent) and `parent` (for ``"row_moved_to"``: the new parent's key, None for the top level), and `tag` (for
    ``"link"``, 0.36: a rich label's link opened by a click or Enter, the widget being the label; the tag of its
    span, `text.RichText.push_span`'s `tag`); ``"drag_out"`` (0.36: rows dragged out of a view that lets them be, `Ui.set_rows_drag_out`) carries the
    `key` of the row pressed; what is dragged is the view's selection. None where they do not apply. ``"menu_opened"`` and ``"menu_closed"``
    name a menu."""

    __slots__ = ("widget", "kind", "key", "column", "ascending", "anim", "command", "result", "index", "parent",
                 "tag")

    def __init__(self, widget, kind, key=None, column=None, ascending=None, anim=None, command=None, result=None,
                 index=None, parent=None, tag=None):
        self.widget, self.kind, self.key, self.column, self.ascending = widget, kind, key, column, ascending
        self.anim, self.command, self.result, self.index, self.parent = anim, command, result, index, parent
        self.tag = tag

    def __eq__(self, other):
        return isinstance(other, UiEvent) and all(getattr(self, n) == getattr(other, n) for n in self.__slots__)

    def __repr__(self):
        extra = "".join(f", {n}={getattr(self, n)!r}" for n in self.__slots__[2:] if getattr(self, n) is not None)
        return f"ui.UiEvent({self.widget}, {self.kind!r}{extra})"


class DrawCmd:
    """One drawing step from `Ui.draw_list`, in physical pixels. `kind` says which attributes are used (the rest
    are None): ``"rect"`` (`rect`, `color`), ``"rect_outline"`` (`rect`, `thickness`, `color`, drawn inward),
    ``"text"`` (`pos` of the top-left corner, `text`, `px`, `color`, `font`), ``"image"`` (`rect`, `image`, `src`,
    `tint`), ``"push_clip"`` (`rect`), ``"pop_clip"`` and ``"layout"`` (0.35: one line of laid-out text, a wrapping,
    rich or cut label's, with the same attributes as ``"text"``; `Ui.draw` draws it fully, styles included)."""

    __slots__ = ("kind", "rect", "color", "thickness", "pos", "text", "px", "font", "image", "src", "tint")

    def __init__(self, kind, **kw):
        self.kind = kind
        for n in self.__slots__[1:]:
            setattr(self, n, kw.get(n))

    def __eq__(self, other):
        return isinstance(other, DrawCmd) and all(getattr(self, n) == getattr(other, n) for n in self.__slots__)

    def __repr__(self):
        d = {n: getattr(self, n) for n in self.__slots__[1:] if getattr(self, n) is not None}
        return f"<ui.DrawCmd {self.kind} {d}>"


def _rect_out(r):
    return (r.x, r.y, r.w, r.h)


class Ui:
    """A tree of widgets, its layout, its look and its input state, for a `width` x `height` viewport in physical
    pixels. It starts at scale 1 with the default `Theme`, holding just the root (`ROOT`) and the built-in font
    (`BUILTIN_FONT`)."""

    def __init__(self, width, height):
        for n, v in (("width", width), ("height", height)):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError(f"{n} must be an int")
            if not 0 <= v <= _U32_MAX:
                raise ValueError(f"{n} must be in 0..2^32-1")
        h = _P()
        _check(_L.bk_ui_new(width, height, ctypes.byref(h)))
        self._h = h.value
        self._ev = None

    def close(self, _free=_L.bk_ui_free):
        """Free the native Ui now (it is also freed when the object is collected). Later calls raise."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    def __del__(self):
        self.close()

    @property
    def _handle(self):
        if not self._h:
            raise BrightkilnError("this Ui was closed")
        return self._h

    def _add(self, fn, parent, *args):
        out = c_uint32()
        _check(fn(self._handle, _id(parent), *args, ctypes.byref(out)))
        return out.value

    # ---- the viewport

    @property
    def root(self):
        """The root widget, `ROOT` (1): an anchor box that always fills the viewport."""
        return ROOT

    @property
    def viewport(self):
        """The viewport size ``(width, height)`` in physical pixels; set it when the window is resized."""
        w, h = c_uint32(), c_uint32()
        _check(_L.bk_ui_viewport(self._handle, ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    @viewport.setter
    def viewport(self, size):
        try:
            w, h = size
        except (TypeError, ValueError):
            raise TypeError("viewport must be a (width, height) pair") from None
        for n, v in (("width", w), ("height", h)):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError(f"{n} must be an int")
            if not 0 <= v <= _U32_MAX:
                raise ValueError(f"{n} must be in 0..2^32-1")
        _check(_L.bk_ui_set_viewport(self._handle, w, h))

    @property
    def scale(self):
        """Physical pixels per logical pixel, 0.25 to 16 (2.0 on most high-DPI screens)."""
        s = c_float()
        _check(_L.bk_ui_scale(self._handle, ctypes.byref(s)))
        return s.value

    @scale.setter
    def scale(self, value):
        _check(_L.bk_ui_set_scale(self._handle, _num(value, "scale")))

    def contains(self, widget):
        """Whether `widget` is a live widget id."""
        if isinstance(widget, bool) or not isinstance(widget, int):
            raise TypeError(f"a widget id is an int, not {type(widget).__name__}")
        return 0 <= widget <= _U32_MAX and _check(_L.bk_ui_contains(self._handle, widget)) == 1

    # ---- widgets

    def add_row(self, parent):
        """Add a row (children side by side, left to right) at the end of `parent`'s children; returns its id."""
        return self._add(_L.bk_ui_add_row, parent)

    def add_column(self, parent):
        """Add a column (children one under another); returns its id."""
        return self._add(_L.bk_ui_add_column, parent)

    def add_grid(self, parent, columns):
        """Add a grid whose column tracks are `columns` (1 to 1024 sizes, each fixed, fit or fill); children fill it
        row by row. Returns its id."""
        cols = self._columns(columns)
        return self._add(_L.bk_ui_add_grid, parent, cols, len(cols))

    @staticmethod
    def _columns(columns):
        try:
            items = list(columns)
        except TypeError:
            raise TypeError("columns must be a list of sizes") from None
        return (_CSize * len(items))(*[_size_arg(c, "column") for c in items])

    def add_anchor_box(self, parent):
        """Add an anchor box (children pinned to anchor points, overlapping, later ones on top); returns its id."""
        return self._add(_L.bk_ui_add_anchor_box, parent)

    def add_label(self, parent, text):
        """Add a label showing `text`; returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_label, parent, t, len(t))

    def add_button(self, parent, text):
        """Add a button showing `text`; returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_button, parent, t, len(t))

    def add_image(self, parent, image):
        """Add an image widget showing registered image `image` (from `register_image`); returns its id."""
        return self._add(_L.bk_ui_add_image, parent, _id(image, "image"))

    def add_chart(self, parent, chart):
        """Add a widget that shows a `num.Chart`, drawn anew at whatever size the layout gives it (`set_size`); returns its id. It keeps the chart as it is now: after a change,
        `set_chart` shows the new state."""
        return self._add(_L.bk_ui_add_chart, parent, _chart(chart))

    def add_checkbox(self, parent, text, checked=False):
        """Add a checkbox with the label `text`; returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_checkbox, parent, t, len(t), _bool(checked, "checked"))

    def add_slider(self, parent, min, max, value):
        """Add a slider over ``min..max`` (finite, `min` not above `max`) at `value` (limited to the range); returns
        its id."""
        return self._add(_L.bk_ui_add_slider, parent, _num(min, "min"), _num(max, "max"), _num(value, "value"))

    def add_text_input(self, parent, text=""):
        """Add a one-line text input holding `text` (control characters dropped); returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_text_input, parent, t, len(t))

    def add_viewport(self, parent, image):
        """Add a viewport showing registered image `image` (a render target you redraw, then `update_image`),
        stretched over it; pointer input over it passes through to the game. Its `Fit` size is the image's; along a
        `Fill` axis the image asks for no room, so a target kept the size of the viewport's `rect` is safe. Returns
        its id."""
        return self._add(_L.bk_ui_add_viewport, parent, _id(image, "image"))

    def remove(self, widget):
        """Remove a widget and everything under it (not the root); its ids are never used again."""
        _check(_L.bk_ui_remove(self._handle, _id(widget)))

    def parent(self, widget):
        """A widget's parent id (None for the root)."""
        p = c_uint32()
        _check(_L.bk_ui_parent(self._handle, _id(widget), ctypes.byref(p)))
        return p.value or None

    def children(self, widget):
        """A widget's children ids, in order (empty for widgets that hold none)."""
        n = c_size_t()
        _check(_L.bk_ui_children(self._handle, _id(widget), None, 0, ctypes.byref(n)))
        arr = (c_uint32 * max(n.value, 1))()
        _check(_L.bk_ui_children(self._handle, widget, arr, n.value, ctypes.byref(n)))
        return list(arr[: n.value])

    def kind(self, widget):
        """What a widget is, one of `KINDS`: ``"row"``, ``"column"``, ``"grid"``, ``"anchor_box"``, ``"label"``,
        ``"button"``, ``"image"``, ``"checkbox"``, ``"slider"``, ``"text_input"``, ``"viewport"``, ``"split"``,
        ``"tabs"``, ``"scroll"``, ``"dock"``, ``"float"``, ``"list"``, ``"tree"``, ``"table"`` or ``"text_area"``."""
        k = c_uint32()
        _check(_L.bk_ui_kind(self._handle, _id(widget), ctypes.byref(k)))
        return KINDS[k.value]

    def text(self, widget):
        """The text of a label, button, checkbox, text input or text area."""
        return _read_text(_L.bk_ui_text, self._handle, _id(widget))

    def set_text(self, widget, text):
        """Change the text of a label, button, checkbox, text input or text area (a text input drops control
        characters; both keep their character limit and put the caret at the end). No event is queued."""
        t = _text(text)
        _check(_L.bk_ui_set_text(self._handle, _id(widget), t, len(t)))

    # ---- layout

    def set_size(self, widget, width, height):
        """Set a widget's width and height rules (`Size`, ``ui.FIT`` or a number for fixed); not the root's."""
        _check(_L.bk_ui_set_size(self._handle, _id(widget), _size_arg(width, "width"), _size_arg(height, "height")))

    def size(self, widget):
        """A widget's ``(width, height)`` rules as `Size` values."""
        w, h = _CSize(), _CSize()
        _check(_L.bk_ui_size(self._handle, _id(widget), ctypes.byref(w), ctypes.byref(h)))
        return (Size._from_c(w), Size._from_c(h))

    def set_min_max(self, widget, min=(0, 0), max=(_INF, _INF)):
        """Set a widget's smallest and largest ``(width, height)`` in logical pixels (padding included; the minimum
        wins if they cross; ``float("inf")`` for no maximum)."""
        (a, b), (c, d) = self._pair(min, "min"), self._pair(max, "max")
        _check(_L.bk_ui_set_min_max(self._handle, _id(widget), a, b, c, d))

    @staticmethod
    def _pair(v, name):
        try:
            a, b = v
        except (TypeError, ValueError):
            raise TypeError(f"{name} must be a (width, height) pair") from None
        return _num(a, name), _num(b, name)

    def set_padding(self, widget, padding):
        """Set the space inside a widget (`Edges`, a number, ``(x, y)`` or four numbers); None uses the theme's."""
        e = None if padding is None else ctypes.byref(_edges(padding, "padding")._to_c())
        _check(_L.bk_ui_set_padding(self._handle, _id(widget), e))

    def set_margin(self, widget, margin):
        """Set the space outside a widget, kept free by its container (not the root's)."""
        _check(_L.bk_ui_set_margin(self._handle, _id(widget), _edges(margin, "margin")._to_c()))

    def set_gap(self, widget, gap):
        """Set the space between the children of a row, column or grid."""
        _check(_L.bk_ui_set_gap(self._handle, _id(widget), _num(gap, "gap")))

    def set_align(self, widget, align):
        """Set where a row's or column's children go across it (and inside their cells in a grid): ``"start"``,
        ``"center"``, ``"end"`` or ``"stretch"`` (the default)."""
        _check(_L.bk_ui_set_align(self._handle, _id(widget), _choice(align, ALIGNS, "align")))

    def set_columns(self, widget, columns):
        """Change a grid's column tracks."""
        cols = self._columns(columns)
        _check(_L.bk_ui_set_columns(self._handle, _id(widget), cols, len(cols)))

    def set_anchor(self, widget, anchor, offset=(0, 0)):
        """Pin a child of an anchor box (the root is one) to `anchor` (``"top_left"``, ``"top"``, ``"top_right"``,
        ``"left"``, ``"center"``, ``"right"``, ``"bottom_left"``, ``"bottom"``, ``"bottom_right"``), moved by
        `offset` logical pixels (right and down)."""
        dx, dy = self._pair(offset, "offset")
        _check(_L.bk_ui_set_anchor(self._handle, _id(widget), _choice(anchor, ANCHORS, "anchor"), dx, dy))

    def set_visible(self, widget, visible):
        """Show or hide a widget and everything under it (hidden widgets take no space and get no input)."""
        _check(_L.bk_ui_set_visible(self._handle, _id(widget), _bool(visible, "visible")))

    def is_visible(self, widget):
        """Whether a widget is set visible (False for a removed id)."""
        return _check(_L.bk_ui_is_visible(self._handle, _id(widget))) == 1

    def set_enabled(self, widget, enabled):
        """Enable or disable a widget and everything under it (disabled widgets look greyed and take no input)."""
        _check(_L.bk_ui_set_enabled(self._handle, _id(widget), _bool(enabled, "enabled")))

    def is_enabled(self, widget):
        """Whether a widget is set enabled (False for a removed id)."""
        return _check(_L.bk_ui_is_enabled(self._handle, _id(widget))) == 1

    def is_hovered(self, widget):
        """Whether a widget is under the pointer."""
        return _check(_L.bk_ui_is_hovered(self._handle, _id(widget))) == 1

    def is_pressed(self, widget):
        """Whether a widget is held down (or a slider dragged)."""
        return _check(_L.bk_ui_is_pressed(self._handle, _id(widget))) == 1

    def cursor(self):
        """The mouse cursor shape the UI wants now (a `CURSOR_` constant), to show with the window's `set_cursor`
        once a frame after input. A drag in progress decides first (resize arrows for split bars, column edges and
        floating-window edges, `CURSOR_MOVE` for a moved panel or floating window, `CURSOR_GRABBING` for panned
        content, `CURSOR_TEXT` for a text selection); else the widget under the pointer: its own cursor
        (`set_widget_cursor`), then its kind's (the same resize arrows over bars and edges, `CURSOR_TEXT` over an
        enabled text input or text area, `CURSOR_HAND` over a label's link), then the nearest ancestor's own.
        Otherwise `CURSOR_ARROW`."""
        shape = c_uint32()
        _check(_L.bk_ui_cursor(self._handle, ctypes.byref(shape)))
        return _CursorShape._out(shape.value)

    def hovered_link(self):
        """The link under the pointer (0.36): ``(label, tag)``, the rich label and its link's span's tag, or None.
        Links are tagged spans of a rich label (`text.RichText.push_span`'s `tag`), hit tested where they were last
        drawn; a click on one, or Enter on it with the keyboard focus, queues ``"link"``."""
        w, t = c_uint32(), c_uint64()
        found = _check(_L.bk_ui_hovered_link(self._handle, ctypes.byref(w), ctypes.byref(t)))
        return (w.value, t.value) if found else None

    def set_widget_cursor(self, widget, shape):
        """Give a widget a cursor shape of its own (a word or a `CURSOR_` constant), shown over it and its descendants
        that have none of their own or of their kind; `CURSOR_AUTO` takes it away. For example `CURSOR_CROSSHAIR`
        on a game viewport or `CURSOR_HAND` on a button."""
        shape = _cursor_shape(shape, auto=True)
        _check(_L.bk_ui_set_widget_cursor(self._handle, _id(widget), shape))

    def widget_cursor(self, widget):
        """A widget's own cursor shape, or `CURSOR_AUTO` if it has none (see `set_widget_cursor`)."""
        shape = c_uint32()
        _check(_L.bk_ui_widget_cursor(self._handle, _id(widget), ctypes.byref(shape)))
        return _CursorShape._out(shape.value)

    def layout(self):
        """Run the layout now if anything changed (drawing and input do it themselves)."""
        _check(_L.bk_ui_layout(self._handle))

    def rect(self, widget):
        """A widget's ``(x, y, width, height)`` in physical pixels as of the last layout, or None if it is not
        shown."""
        r = _CRect()
        return _rect_out(r) if _check(_L.bk_ui_rect(self._handle, _id(widget), ctypes.byref(r))) else None

    # ---- look

    def set_style(self, widget, style):
        """Give one widget its own `WidgetStyle`, or go back to the theme's for its kind with None."""
        if style is not None and not isinstance(style, WidgetStyle):
            raise TypeError("style must be a WidgetStyle or None")
        s = None if style is None else ctypes.byref(style._to_c())
        _check(_L.bk_ui_set_style(self._handle, _id(widget), s))

    def style(self, widget):
        """A widget's `WidgetStyle`: its own, or the theme's for its kind (a copy; change it and `set_style`)."""
        c = _CStyle()
        _check(_L.bk_ui_style(self._handle, _id(widget), ctypes.byref(c)))
        return WidgetStyle._from_c(c)

    @property
    def theme(self):
        """The `Theme` (a copy: change it and assign it back; every style and length is checked)."""
        c = _CTheme()
        _check(_L.bk_ui_theme(self._handle, ctypes.byref(c)))
        return Theme._from_c(c)

    @theme.setter
    def theme(self, theme):
        if not isinstance(theme, Theme):
            raise TypeError("theme must be a Theme")
        _check(_L.bk_ui_set_theme(self._handle, ctypes.byref(theme._to_c())))

    def register_font(self, font):
        """Register a copy of a `Font` for widget text; returns its id (the built-in font is `BUILTIN_FONT`)."""
        if not isinstance(font, _Font):
            raise TypeError("font must be a brightkiln Font")
        out = c_uint32()
        _check(_L.bk_ui_register_font(self._handle, font._h, ctypes.byref(out)))
        return out.value

    def set_font(self, widget, font):
        """Draw a widget's text with registered font `font`."""
        _check(_L.bk_ui_set_font(self._handle, _id(widget), _id(font, "font")))

    def register_image(self, surface):
        """Register a copy of a `Surface`'s pixels as an image (for image widgets and viewports); returns its id."""
        if not isinstance(surface, Surface):
            raise TypeError("register_image takes a Surface")
        out = c_uint32()
        _check(_L.bk_ui_register_image(self._handle, surface._handle, ctypes.byref(out)))
        return out.value

    def update_image(self, image, surface):
        """Replace registered image `image`'s pixels with a copy of `surface`'s (any size)."""
        if not isinstance(surface, Surface):
            raise TypeError("update_image takes a Surface")
        _check(_L.bk_ui_update_image(self._handle, _id(image, "image"), surface._handle))

    def set_image(self, widget, image):
        """Show registered image `image` in an image widget or viewport."""
        _check(_L.bk_ui_set_image(self._handle, _id(widget), _id(image, "image")))

    def set_chart(self, widget, chart):
        """Show another `num.Chart`, or the same one after a change, in a chart widget."""
        _check(_L.bk_ui_set_chart(self._handle, _id(widget), _chart(chart)))

    def chart_at(self, widget, x, y):
        """The numbers ``(x, y)`` that a chart widget shows at a pixel of the UI, such as the pointer's; None outside the box that the data is drawn in."""
        a, b = c_double(), c_double()
        inside = _check(_L.bk_ui_chart_at(self._handle, _id(widget), x, y, ctypes.byref(a), ctypes.byref(b)))
        return (a.value, b.value) if inside else None

    def set_tint(self, widget, tint):
        """Multiply an image widget's colours by `tint`."""
        _check(_L.bk_ui_set_tint(self._handle, _id(widget), _rgba(tint)))

    def set_gpu_image(self, image, gpu_image):
        """Draw registered image `image` from a `gpu.Image` (the same size) on canvases of that image's context,
        instead of uploading the registered pixels. Needs a library built with the "gpu" feature."""
        if not hasattr(_L, "bk_ui_set_gpu_image"):
            raise BrightkilnError("this library was built without GPU support")
        if not isinstance(gpu_image, _gpu.Image):
            raise TypeError("set_gpu_image takes a gpu.Image")
        _check(_L.bk_ui_set_gpu_image(self._handle, _id(image, "image"), gpu_image._handle))

    # ---- controls

    def checked(self, widget):
        """Whether a checkbox is checked."""
        return _check(_L.bk_ui_checked(self._handle, _id(widget))) == 1

    def set_checked(self, widget, checked):
        """Check or uncheck a checkbox (no event is queued)."""
        _check(_L.bk_ui_set_checked(self._handle, _id(widget), _bool(checked, "checked")))

    def value(self, widget):
        """A slider's value."""
        v = c_float()
        _check(_L.bk_ui_value(self._handle, _id(widget), ctypes.byref(v)))
        return v.value

    def set_value(self, widget, value):
        """Set a slider's value (finite; limited to its range and moved onto its step). No event is queued."""
        _check(_L.bk_ui_set_value(self._handle, _id(widget), _num(value, "value")))

    def slider_range(self, widget):
        """A slider's ``(min, max)``."""
        lo, hi = c_float(), c_float()
        _check(_L.bk_ui_slider_range(self._handle, _id(widget), ctypes.byref(lo), ctypes.byref(hi)))
        return (lo.value, hi.value)

    def set_slider_step(self, widget, step):
        """Make a slider's values ``min + k * step`` (`step` above 0), or any value in range with None."""
        s = None if step is None else ctypes.byref(c_float(_num(step, "step")))
        _check(_L.bk_ui_set_slider_step(self._handle, _id(widget), s))

    def slider_step(self, widget):
        """A slider's step, or None if it has none."""
        s = c_float()
        return s.value if _check(_L.bk_ui_slider_step(self._handle, _id(widget), ctypes.byref(s))) else None

    def caret(self, widget):
        """Where a text input's or text area's caret is, as a ``str`` index into its text (``text[:caret]`` is the
        text before it; C and Rust count bytes)."""
        c = c_size_t()
        _check(_L.bk_ui_caret(self._handle, _id(widget), ctypes.byref(c)))
        return self._to_index(widget, c.value)

    def _to_index(self, widget, byte):
        # A byte offset from C as a str index (counted within its line by the library).
        c = c_size_t()
        _check(_L.bk_ui_text_bytes_to_chars(self._handle, _id(widget), byte, ctypes.byref(c)))
        return c.value

    def _to_byte(self, widget, index, name):
        # A str index as the byte offset C takes (ValueError past the end).
        b = c_size_t()
        _check(_L.bk_ui_text_chars_to_bytes(self._handle, _id(widget), _usize(index, name), ctypes.byref(b)))
        return b.value

    def set_max_chars(self, widget, max_chars):
        """Limit a text input or text area to `max_chars` characters (longer text is cut at once), or lift the limit with None."""
        if max_chars is not None:
            if isinstance(max_chars, bool) or not isinstance(max_chars, int):
                raise TypeError("max_chars must be an int or None")
            if not 0 <= max_chars < 2**63:
                raise ValueError("max_chars must be 0 or more")
        m = None if max_chars is None else ctypes.byref(c_size_t(max_chars))
        _check(_L.bk_ui_set_max_chars(self._handle, _id(widget), m))

    def max_chars(self, widget):
        """A text input's or text area's character limit, or None."""
        m = c_size_t()
        return m.value if _check(_L.bk_ui_max_chars(self._handle, _id(widget), ctypes.byref(m))) else None

    def set_tab_completes(self, widget, on):
        """Make Tab in a text input queue ``"complete"`` instead of moving the focus on (True), or not: for
        completing what was typed, as a path field does. Shift+Tab still moves back."""
        _check(_L.bk_ui_set_tab_completes(self._handle, _id(widget), _bool(on, "on")))

    def tab_completes(self, widget):
        """Whether Tab in a text input queues ``"complete"``."""
        return _check(_L.bk_ui_tab_completes(self._handle, _id(widget))) == 1

    def type_text(self, text):
        """Type `text` into the focused text input or text area, replacing its selection (a text area keeps line
        breaks; other control characters are dropped), or find a row with it in a focused list, tree, table or grid
        (type-ahead: the first row from the cursor whose first cell begins with what was typed, case ignored; a pause
        of a second of `step` starts again). Returns whether either took it, so the game should not take the text."""
        t = _text(text)
        return _check(_L.bk_ui_type_text(self._handle, t, len(t))) == 1

    def viewport_point(self, widget, pos):
        """Where physical pixel `pos` falls in a viewport's image, as ``(x, y)`` in image pixels, or None outside
        its visible content."""
        x, y = self._ipos(pos)
        fx, fy = c_float(), c_float()
        hit = _check(_L.bk_ui_viewport_point(self._handle, _id(widget), x, y, ctypes.byref(fx), ctypes.byref(fy)))
        return (fx.value, fy.value) if hit else None

    @staticmethod
    def _ipos(pos):
        try:
            x, y = pos
        except (TypeError, ValueError):
            raise TypeError("pos must be an (x, y) pair") from None
        for v in (x, y):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError("pos must hold ints")
            if not -(2**31) <= v < 2**31:
                raise ValueError("pos must fit in 32-bit ints")
        return x, y

    # ---- focus and keys

    def focus(self, widget):
        """Focus a shown, enabled button, checkbox, slider, text input or viewport."""
        _check(_L.bk_ui_focus(self._handle, _id(widget)))

    @property
    def focused(self):
        """The focused widget's id, or None."""
        f = c_uint32()
        return f.value if _check(_L.bk_ui_focused(self._handle, ctypes.byref(f))) else None

    def clear_focus(self):
        """Take focus away from any widget."""
        _check(_L.bk_ui_clear_focus(self._handle))

    @property
    def key_nav(self):
        """Whether keyboard navigation (Tab, the arrows, Enter and Space) is on (the default). Off leaves those keys
        to the game; text editing and Escape still work."""
        return _check(_L.bk_ui_key_nav(self._handle)) == 1

    @key_nav.setter
    def key_nav(self, on):
        _check(_L.bk_ui_set_key_nav(self._handle, _bool(on, "key_nav")))

    def key(self, key, down, mods=0):
        """Key `key` (a ``K_*`` code) went down or up with modifiers `mods` (``KMOD_*`` bits, as in `Event.mods`).
        Returns whether the UI consumed it (the game should skip it)."""
        if isinstance(key, bool) or not isinstance(key, int):
            raise TypeError("key must be an int K_* code")
        if not -(2**31) <= key < 2**31:
            raise ValueError("key must fit in a 32-bit int")
        if isinstance(mods, bool) or not isinstance(mods, int):
            raise TypeError("mods must be an int of KMOD_* bits")
        if not 0 <= mods <= 15:
            raise ValueError("mods must be KMOD_* bits (0 to 15)")
        return _check(_L.bk_ui_key(self._handle, key, _bool(down, "down"), mods)) == 1

    def handle_actions(self, actions, nav):
        """Move focus and press widgets from `actions` (an `actions.Actions`, read as of its last update) through
        the actions named in `nav` (a `UiNav`). Returns whether any of them was pressed."""
        if not isinstance(actions, _actions.Actions):
            raise TypeError("handle_actions takes an actions.Actions")
        if not isinstance(nav, UiNav):
            raise TypeError("nav must be a UiNav")
        c = _CNav(*[actions._id(getattr(nav, n)) for n in UiNav.__slots__])
        return _check(_L.bk_ui_handle_actions(self._handle, actions._handle, ctypes.byref(c))) == 1

    # ---- pointer and events

    def pointer_moved(self, pos):
        """The pointer moved to physical pixel `pos`. Returns whether the UI consumed it."""
        x, y = self._ipos(pos)
        return _check(_L.bk_ui_pointer_moved(self._handle, x, y)) == 1

    def pointer_button(self, button, down, pos):
        """Mouse `button` (1 left, 2 middle, 3 right) went down or up at `pos`. Returns whether the UI consumed it."""
        if isinstance(button, bool) or not isinstance(button, int) or not -(2**31) <= button < 2**31:
            raise TypeError("button must be an int")
        x, y = self._ipos(pos)
        return _check(_L.bk_ui_pointer_button(self._handle, button, _bool(down, "down"), x, y)) == 1

    def pointer_left(self):
        """The pointer left the window: nothing is hovered or held any more."""
        _check(_L.bk_ui_pointer_left(self._handle))

    def handle_event(self, event):
        """Take a window `Event` into account (pointer motion, buttons, the wheel, leaving, focus, keys and typed
        text). Returns whether the UI consumed it, so the game should skip it. Needs a library built with the
        "window" feature."""
        if not isinstance(event, Event):
            raise TypeError(f"handle_event takes an Event, not {type(event).__name__}")
        if not hasattr(_L, "bk_ui_handle_event"):
            raise BrightkilnError("this library was built without window support")
        if self._ev is None:
            self._ev = _CEvent()
        c = self._ev
        ctypes.memset(ctypes.byref(c), 0, ctypes.sizeof(c))
        c.kind, c.mods = event.type, event.mods or 0
        if event.key is not None:
            c.a, c.b, c.c = event.key, -1 if event.scancode is None else event.scancode, 1 if event.repeat else 0
        elif event.button is not None:
            c.a, (c.b, c.c) = event.button, event.pos or (0, 0)
        elif event.pos is not None:
            c.a, c.b = event.pos
            if event.rel is not None:
                c.c, c.d = event.rel
            if event.wheel is not None:
                c.fx, c.fy, c.c = event.wheel[0], event.wheel[1], 1 if event.precise else 0
        elif event.size is not None:
            c.a, c.b = event.size
        if event.text:
            data = event.text.encode("utf-8")[:511]
            ctypes.memmove(ctypes.addressof(c) + _CEvent.text.offset, data, len(data))
        return _check(_L.bk_ui_handle_event(self._handle, ctypes.byref(c))) == 1

    def poll(self):
        """The next `UiEvent`, oldest first, or None (at most 4096 wait; older ones are dropped)."""
        e = _CUiEvent()
        if not _check(_L.bk_ui_poll(self._handle, ctypes.byref(e))):
            return None
        kind = EVENT_KINDS[e.kind] if e.kind < len(EVENT_KINDS) else "unknown"
        if kind in ("expanded", "collapsed", "toggled", "edited", "thumbnail_wanted", "drag_out"):
            return UiEvent(e.widget, kind, key=e.data)
        if kind == "anim_done":
            return UiEvent(e.widget, kind, anim=e.data)
        if kind == "sorted":
            return UiEvent(e.widget, kind, column=e.data, ascending=bool(e.ascending))
        if kind == "column_resized":
            return UiEvent(e.widget, kind, column=e.data)
        if kind == "command":
            return UiEvent(e.widget, kind, command=e.data)
        if kind in ("dialog_closed", "dialog_response"):
            return UiEvent(e.widget, kind, result=e.data)
        if kind == "row_moved":
            return UiEvent(e.widget, kind, key=e.data, index=e.ascending)
        if kind == "row_moved_to":
            return UiEvent(e.widget, kind, key=e.data, index=e.ascending, parent=e.parent if e.has_parent else None)
        if kind == "link":
            return UiEvent(e.widget, kind, tag=e.data)
        return UiEvent(e.widget, kind)

    def clicked(self, widget):
        """Whether `widget` was clicked this frame (since the last draw)."""
        return _check(_L.bk_ui_clicked(self._handle, _id(widget))) == 1

    def submitted(self, widget):
        """Whether the text input `widget` was submitted (Enter, or the accept action) this frame (since the last
        draw)."""
        return _check(_L.bk_ui_submitted(self._handle, _id(widget))) == 1

    # ---- splits, tabs and scroll boxes

    def add_split(self, parent, orientation="horizontal"):
        """Add a split: its children are panes side by side (``"horizontal"``) or one under another
        (``"vertical"``), with a bar between each pair that the user drags (or moves with the keys) to share the
        room. Returns its id."""
        return self._add(_L.bk_ui_add_split, parent, _choice(orientation, ORIENTATIONS, "orientation"))

    def split_orientation(self, widget):
        """A split's orientation, ``"horizontal"`` or ``"vertical"``."""
        o = c_uint32()
        _check(_L.bk_ui_split_orientation(self._handle, _id(widget), ctypes.byref(o)))
        return ORIENTATIONS[o.value]

    def set_pane_weight(self, pane, weight):
        """Set a split pane's weight (above 0, finite; 1 by default): panes share the split's length by weight, and
        the user's drags change the weights."""
        _check(_L.bk_ui_set_pane_weight(self._handle, _id(pane), _num(weight, "weight")))

    def pane_weight(self, pane):
        """A split pane's weight."""
        w = c_float()
        _check(_L.bk_ui_pane_weight(self._handle, _id(pane), ctypes.byref(w)))
        return w.value

    def add_tabs(self, parent):
        """Add tabs: one page (child) shows at a time under a strip of headers; a click on a header picks its page
        (``"changed"``), a drag along the strip reorders the pages (``"reordered"``). Returns its id."""
        return self._add(_L.bk_ui_add_tabs, parent)

    def set_tab_title(self, page, title):
        """Set the header title of a page of tabs (its own text by default: none)."""
        t = _text(title, "title")
        _check(_L.bk_ui_set_tab_title(self._handle, _id(page), t, len(t)))

    def set_tab_closable(self, page, on=True):
        """Make a page of tabs closable (or not): its header shows a close mark, and a click on it (or a middle
        click on the header) queues ``"close_requested"`` on the page; the page stays until you remove it."""
        _check(_L.bk_ui_set_tab_closable(self._handle, _id(page), _bool(on, "on")))

    def tab_closable(self, page):
        """Whether a page of tabs is closable."""
        return _check(_L.bk_ui_tab_closable(self._handle, _id(page))) == 1

    def tab_title(self, page):
        """The header title of a page of tabs."""
        return _read_text(_L.bk_ui_tab_title, self._handle, _id(page))

    def select_tab(self, page):
        """Show a page of its tabs (no event is queued)."""
        _check(_L.bk_ui_select_tab(self._handle, _id(page)))

    def selected_tab(self, tabs):
        """The page tabs show, or None if they have no pages."""
        p = c_uint32()
        return p.value if _check(_L.bk_ui_selected_tab(self._handle, _id(tabs), ctypes.byref(p))) else None

    def tab_rect(self, page):
        """Where a page's header is, ``(x, y, w, h)`` in physical pixels as of the last layout, or None if it is not
        shown."""
        r = _CRect()
        return _rect_out(r) if _check(_L.bk_ui_tab_rect(self._handle, _id(page), ctypes.byref(r))) else None

    def add_scroll(self, parent):
        """Add a scroll box: its children (laid out as a column) scroll inside it, with scrollbars, the wheel, Page
        Up/Down and dragging (``"scrolled"``). Returns its id."""
        return self._add(_L.bk_ui_add_scroll, parent)

    def set_scroll_axes(self, widget, x, y):
        """Which axes a scroll box scrolls along (both by default); along the others its content is as wide (or
        tall) as the box."""
        _check(_L.bk_ui_set_scroll_axes(self._handle, _id(widget), _bool(x, "x"), _bool(y, "y")))

    def scroll_axes(self, widget):
        """Which axes a scroll box scrolls along, ``(x, y)`` bools."""
        x, y = c_int32(), c_int32()
        _check(_L.bk_ui_scroll_axes(self._handle, _id(widget), ctypes.byref(x), ctypes.byref(y)))
        return (bool(x.value), bool(y.value))

    def set_scroll_offset(self, widget, offset):
        """Scroll a scroll box, view or text area to `offset` ``(x, y)`` in logical pixels (kept within its content
        at the next layout). No event is queued."""
        x, y = self._pair(offset, "offset")
        _check(_L.bk_ui_set_scroll_offset(self._handle, _id(widget), x, y))

    def scroll_offset(self, widget):
        """How far a scroll box, view or text area is scrolled, ``(x, y)`` in logical pixels."""
        x, y = c_float(), c_float()
        _check(_L.bk_ui_scroll_offset(self._handle, _id(widget), ctypes.byref(x), ctypes.byref(y)))
        return (x.value, y.value)

    def scroll_content_size(self, widget):
        """The size of what a scroll box, view or text area scrolls over, ``(w, h)`` in logical pixels as of the
        last layout."""
        w, h = c_float(), c_float()
        _check(_L.bk_ui_scroll_content_size(self._handle, _id(widget), ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    def scroll_into_view(self, widget):
        """Scroll every scroll box around `widget` just enough to show it (as of the last layout)."""
        _check(_L.bk_ui_scroll_into_view(self._handle, _id(widget)))

    def pointer_wheel(self, dx, dy, pos):
        """The mouse wheel turned by `dx`, `dy` lines (40 logical pixels each; positive: right / up, as window events
        report it) with the pointer at `pos`: the innermost scroller there that can move that way takes it. Returns
        whether the UI consumed it (the pointer is over a widget other than a viewport)."""
        x, y = self._ipos(pos)
        return _check(_L.bk_ui_pointer_wheel(self._handle, _num(dx, "dx"), _num(dy, "dy"), x, y)) == 1

    # ---- docking

    def add_dock(self, parent):
        """Add a dock: panels in a tree of splits and stacks of tabs, plus floating windows, that the user
        rearranges by dragging tabs (``"docked"``). Returns its id."""
        return self._add(_L.bk_ui_add_dock, parent)

    def add_dock_panel(self, dock, name, title):
        """Add a panel to a dock's first stack: `name` (1 to 64 of ``A-Z a-z 0-9 _ - .``, unique in the dock) names
        it in layouts, `title` is its tab's. Put its content in it as in a column. Returns its id."""
        n, t = _text(name, "name"), _text(title, "title")
        out = c_uint32()
        _check(_L.bk_ui_add_dock_panel(self._handle, _id(dock), n, len(n), t, len(t), ctypes.byref(out)))
        return out.value

    def dock_move(self, panel, target):
        """Move a dock's panel to `target` (a `DockTarget`). No event is queued."""
        if not isinstance(target, DockTarget):
            raise TypeError("target must be a DockTarget")
        _check(_L.bk_ui_dock_move(self._handle, _id(panel), ctypes.byref(target._to_c())))

    def dock_panel(self, dock, name):
        """A dock's panel named `name`, or None."""
        n, p = _text(name, "name"), c_uint32()
        return p.value if _check(_L.bk_ui_dock_panel(self._handle, _id(dock), n, len(n), ctypes.byref(p))) else None

    def dock_panel_name(self, panel):
        """A dock panel's name."""
        return _read_text(_L.bk_ui_dock_panel_name, self._handle, _id(panel))

    def dock_panels(self, dock):
        """A dock's panels, in the order they were added."""
        return self._ids(_L.bk_ui_dock_panels, dock)

    def dock_root(self, dock):
        """The root of a dock's main tree (a split or a stack), or None."""
        r = c_uint32()
        return r.value if _check(_L.bk_ui_dock_root(self._handle, _id(dock), ctypes.byref(r))) else None

    def dock_floats(self, dock):
        """A dock's floating windows, bottom to top."""
        return self._ids(_L.bk_ui_dock_floats, dock)

    def dock_of(self, widget):
        """The dock that manages `widget` (a panel, stack, split or floating window), or None."""
        d = c_uint32()
        return d.value if _check(_L.bk_ui_dock_of(self._handle, _id(widget), ctypes.byref(d))) else None

    def raise_float(self, float_window):
        """Put a floating window on top of its dock's others."""
        _check(_L.bk_ui_raise_float(self._handle, _id(float_window)))

    def set_float_rect(self, float_window, rect):
        """Move and size a floating window: `rect` is ``(x, y, w, h)`` in logical pixels, relative to its dock's
        content box."""
        r = self._frect(rect)
        _check(_L.bk_ui_set_float_rect(self._handle, _id(float_window), *r))

    def float_rect(self, float_window):
        """A floating window's ``(x, y, w, h)``, as set."""
        v = [c_float() for _ in range(4)]
        _check(_L.bk_ui_float_rect(self._handle, _id(float_window), *[ctypes.byref(c) for c in v]))
        return tuple(c.value for c in v)

    @staticmethod
    def _frect(rect):
        try:
            vals = tuple(rect)
        except TypeError:
            raise TypeError("rect must be an (x, y, w, h) tuple") from None
        if len(vals) != 4:
            raise TypeError("rect must be an (x, y, w, h) tuple")
        return tuple(_num(v, "rect") for v in vals)

    def dock_layout_text(self, dock):
        """A dock's arrangement as layout text (``brightkiln dock 1``; see the tutorial's section 16)."""
        return _read_text(_L.bk_ui_dock_layout_text, self._handle, _id(dock))

    def set_dock_layout_text(self, dock, text):
        """Rearrange a dock from layout text. Wrong text raises `DockLayoutError` (a ``ValueError``) with its line;
        nothing changes then."""
        t = _text(text)
        self._dock_read(_L.bk_ui_set_dock_layout_text, _id(dock), t, len(t))

    def save_dock_layout(self, dock, path):
        """Write a dock's layout text to the file at `path` (``OSError`` if it cannot be written)."""
        b = _path_arg(path)
        _check_io(_L.bk_ui_save_dock_layout(self._handle, _id(dock), b, len(b)))

    def load_dock_layout(self, dock, path):
        """Rearrange a dock from the layout text file at `path` (``OSError`` if it cannot be read,
        `DockLayoutError` if the text is wrong)."""
        b = _path_arg(path)
        self._dock_read(_L.bk_ui_load_dock_layout, _id(dock), b, len(b))

    def _dock_read(self, fn, *args):
        at = c_uint32()
        code = fn(self._handle, *args, ctypes.byref(at))
        if code == _INVALID and at.value:
            raise DockLayoutError(_last_error(), at.value)
        _check_io(code)

    def _ids(self, fn, widget):
        n = c_size_t()
        _check(fn(self._handle, _id(widget), None, 0, ctypes.byref(n)))
        arr = (c_uint32 * max(n.value, 1))()
        _check(fn(self._handle, widget, arr, n.value, ctypes.byref(n)))
        return list(arr[: n.value])

    # ---- views

    def add_list(self, parent):
        """Add a list: rows from a `RowSource` (`set_view_source`), only the visible ones made, so it can show
        millions. Returns its id."""
        return self._add(_L.bk_ui_add_list, parent)

    def add_tree(self, parent):
        """Add a tree: a list whose rows can have children, shown when expanded. Returns its id."""
        return self._add(_L.bk_ui_add_tree, parent)

    def add_table(self, parent):
        """Add a table: a tree with columns (`add_table_column`) under a header. Returns its id."""
        return self._add(_L.bk_ui_add_table, parent)

    # ---- thumbnail grids

    def add_thumbnail_grid(self, parent):
        """Add a thumbnail grid: items from a `RowSource` (`set_view_source`; the top level only, each row's first cell
        its label and its icon shown until its thumbnail comes) as square thumbnails with labels, in rows that wrap to
        the width and scroll down; only the rows that show are made. It is a view (selection ``"multi"`` at first,
        the cursor, `view_invalidate` and the events are a list's): the arrows move by item and row, Page Up and Page
        Down by the rows that show, Home and End to the ends, and a right press moves the cursor before a context
        menu opens. An item that shows without a thumbnail queues ``"thumbnail_wanted"`` (its `key`): answer with
        `set_thumbnail`. Returns its id."""
        return self._add(_L.bk_ui_add_thumbnail_grid, parent)

    def set_thumbnail(self, grid, key, surface):
        """Give the item with `key` its thumbnail: the grid keeps a copy of `surface` that fits its box at the physical
        size (shrunk keeping its shape by an area average, never enlarged), dropping older copies past the budget.
        Any key may be given; nothing is queued."""
        if not isinstance(surface, Surface):
            raise TypeError("set_thumbnail takes a Surface")
        _check(_L.bk_ui_set_thumbnail(self._handle, _id(grid), _u64(key, "key"), surface._handle))

    def forget_thumbnail(self, grid, key=None):
        """Drop the copy of one item's thumbnail (or of all, with no key): items that show are asked for again."""
        if key is None:
            _check(_L.bk_ui_forget_thumbnails(self._handle, _id(grid)))
        else:
            _check(_L.bk_ui_forget_thumbnail(self._handle, _id(grid), _u64(key, "key")))

    def set_thumbnail_size(self, grid, size):
        """Set the side of a grid's thumbnail boxes in logical pixels (16 to 1024; 96 at first): the copies are made
        again (asked for) at the next layout."""
        _check(_L.bk_ui_set_thumbnail_size(self._handle, _id(grid), _num(size, "size")))

    def thumbnail_size(self, grid):
        """The side of a grid's thumbnail boxes, in logical pixels."""
        v = c_float()
        _check(_L.bk_ui_thumbnail_size(self._handle, _id(grid), ctypes.byref(v)))
        return v.value

    def set_thumbnail_budget(self, grid, nbytes):
        """Set how many bytes a grid's copies may take (4 per pixel; 64 MiB at first), dropping the least recently
        shown ones now if they take more; copies that show are kept past it."""
        _check(_L.bk_ui_set_thumbnail_budget(self._handle, _id(grid), _usize(nbytes, "nbytes")))

    def thumbnail_budget(self, grid):
        """How many bytes a grid's copies may take."""
        n = c_size_t()
        _check(_L.bk_ui_thumbnail_budget(self._handle, _id(grid), ctypes.byref(n)))
        return n.value

    def thumbnail_usage(self, grid):
        """``(count, nbytes)``: how many copies a grid keeps now and how many bytes they take."""
        n, b = c_size_t(), c_size_t()
        _check(_L.bk_ui_thumbnail_usage(self._handle, _id(grid), ctypes.byref(n), ctypes.byref(b)))
        return (n.value, b.value)

    def thumbnail_image(self, grid, key):
        """The id of the owned image holding an item's copy (read it with `image_pixels`), or None."""
        out = c_uint32()
        found = _check(_L.bk_ui_thumbnail_image(self._handle, _id(grid), _u64(key, "key"), ctypes.byref(out)))
        return out.value if found else None

    def thumbnail_rect(self, grid, key):
        """An item's thumbnail box, ``(x, y, w, h)`` in physical pixels as of the last layout, or None if the item
        does not show."""
        r = _CRect()
        found = _check(_L.bk_ui_thumbnail_rect(self._handle, _id(grid), _u64(key, "key"), ctypes.byref(r)))
        return _rect_out(r) if found else None

    def grid_columns(self, grid):
        """How many items a grid shows across, as of the last layout."""
        n = c_size_t()
        _check(_L.bk_ui_grid_columns(self._handle, _id(grid), ctypes.byref(n)))
        return n.value

    # ---- property inspectors

    def add_inspector(self, parent):
        """Add a property inspector: a column of name and editor rows for the properties of a `PropertySource`
        (`set_inspector_source`), with groups that fold. Returns its id."""
        return self._add(_L.bk_ui_add_inspector, parent)

    def _native_source(self, fn, id, fill, ctype):
        c = ctype()
        fill(ctypes.addressof(c))
        code = fn(self._handle, id, ctypes.byref(c))
        if code < 0 and c.release:
            c.release(c.user)
        _check(code)

    def set_inspector_source(self, inspector, source):
        """Give an inspector its properties: a `PropertySource` or an `ecs.EntityInspector` (or None for none),
        read at once. Its methods run
        during this and later Ui calls; an exception in one is raised after that call returns."""
        if source is None:
            _check(_L.bk_ui_set_inspector_source(self._handle, _id(inspector), None))
            return
        if hasattr(source, "_fill_property_source"):
            self._native_source(_L.bk_ui_set_inspector_source, _id(inspector), source._fill_property_source,
                                _CPropSource)
            return
        if not isinstance(source, PropertySource):
            raise TypeError("source must be a PropertySource")
        c, token = source._c()
        code = _L.bk_ui_set_inspector_source(self._handle, _id(inspector), ctypes.byref(c))
        if code < 0:
            _keep.pop(token, None)
        _check(code)

    def inspector_refresh(self, inspector):
        """Read an inspector's properties again (after the data changed), keeping focus and folding where it can."""
        _check(_L.bk_ui_inspector_refresh(self._handle, _id(inspector)))

    def inspector_widget(self, inspector, key):
        """The editor widget of property `key` (a vector's first), or None if there is no such property or its row
        is hidden under a collapsed group."""
        w = c_uint32()
        k = _u64(key, "key")
        return w.value if _check(_L.bk_ui_inspector_widget(self._handle, _id(inspector), k, ctypes.byref(w))) else None

    def set_inspector_name_width(self, inspector, width):
        """Set the width of an inspector's name column in logical pixels (120 by default)."""
        _check(_L.bk_ui_set_inspector_name_width(self._handle, _id(inspector), _num(width, "width")))

    def inspector_name_width(self, inspector):
        """The width of an inspector's name column in logical pixels."""
        w = c_float()
        _check(_L.bk_ui_inspector_name_width(self._handle, _id(inspector), ctypes.byref(w)))
        return w.value

    def set_inspector_expanded(self, inspector, key, expanded):
        """Expand or collapse the group `key` (groups start expanded); no event is queued."""
        _check(_L.bk_ui_set_inspector_expanded(self._handle, _id(inspector), _u64(key, "key"),
                                               _bool(expanded, "expanded")))

    def inspector_expanded(self, inspector, key):
        """Whether the group `key` is expanded, or None if there is no such group."""
        e = c_int32()
        found = _check(_L.bk_ui_inspector_expanded(self._handle, _id(inspector), _u64(key, "key"), ctypes.byref(e)))
        return e.value == 1 if found else None

    # ---- animation

    def animate(self, widget, anim):
        """Start `anim` (an `Anim`) on `widget` from its current value, replacing any animation of the same property.
        It moves only with `Ui.step`; an ``"anim_done"`` event comes when it ends. Returns its id (an int from 1)."""
        if not isinstance(anim, Anim):
            raise TypeError("anim must be a ui.Anim")
        out = c_uint32()
        _check(_L.bk_ui_animate(self._handle, _id(widget), *anim._args(), ctypes.byref(out)))
        return out.value

    def cancel_anim(self, widget, prop):
        """Stop `widget`'s animation of `prop` (one of `ANIM_PROPS`) where it is, with no event."""
        _check(_L.bk_ui_cancel_anim(self._handle, _id(widget), _choice(prop, ANIM_PROPS, "prop")))

    def finish_anims(self, widget):
        """Jump every animation of `widget` to its end (an ``"anim_done"`` event for each, in start order)."""
        _check(_L.bk_ui_finish_anims(self._handle, _id(widget)))

    def animating(self, widget):
        """Whether any animation of `widget` is running or waiting (theme transitions included)."""
        return _check(_L.bk_ui_animating(self._handle, _id(widget))) == 1

    def anim_value(self, widget, prop):
        """`widget`'s current value of `prop` (one of `ANIM_PROPS`) as 4 floats (unused ones 0), or None if it does
        not have that property (``"scroll"`` on a widget that does not scroll, ``"value"`` on one that is not a
        slider)."""
        v = (c_float * 4)()
        found = _check(_L.bk_ui_anim_value(self._handle, _id(widget), _choice(prop, ANIM_PROPS, "prop"), v))
        return tuple(v) if found else None

    def set_view_source(self, view, source):
        """Give a view its rows: a `RowSource` or an `ecs.Outliner` (or None for none). Its methods run during layout and input calls;
        an exception in one is raised after that call returns."""
        if source is None:
            _check(_L.bk_ui_set_view_source(self._handle, _id(view), None))
            return
        if hasattr(source, "_fill_row_source"):
            self._native_source(_L.bk_ui_set_view_source, _id(view), source._fill_row_source, _CRowSource)
            return
        if not isinstance(source, RowSource):
            raise TypeError("source must be a RowSource")
        c, token = source._c()
        code = _L.bk_ui_set_view_source(self._handle, _id(view), ctypes.byref(c))
        if code < 0:
            _keep.pop(token, None)
        _check(code)

    def view_invalidate(self, view):
        """Tell a view its data changed: it asks its source again at the next layout."""
        _check(_L.bk_ui_view_invalidate(self._handle, _id(view)))

    def view_row_count(self, view):
        """How many rows a view shows (expanded children included)."""
        n = c_size_t()
        _check(_L.bk_ui_view_row_count(self._handle, _id(view), ctypes.byref(n)))
        return n.value

    def view_row_at(self, view, index):
        """The key of the view's shown row `index`, or None."""
        k = c_uint64()
        return k.value if _check(_L.bk_ui_view_row_at(self._handle, _id(view), _usize(index, "index"),
                                                      ctypes.byref(k))) else None

    def view_row_index(self, view, key):
        """Where the row with `key` shows (its index among shown rows), or None if it does not show."""
        i = c_size_t()
        return i.value if _check(_L.bk_ui_view_row_index(self._handle, _id(view), _u64(key, "key"),
                                                         ctypes.byref(i))) else None

    def view_row_at_point(self, view, pos):
        """The key of the row at physical pixel `pos` (as of the last layout), or None."""
        x, y = self._ipos(pos)
        k = c_uint64()
        return k.value if _check(_L.bk_ui_view_row_at_point(self._handle, _id(view), x, y, ctypes.byref(k))) else None

    def set_selection_mode(self, view, mode):
        """How a view's rows are selected: ``"none"``, ``"single"`` (the default) or ``"multi"`` (Ctrl+click,
        Shift+click, Space, Ctrl+A). A narrower mode trims the selection."""
        _check(_L.bk_ui_set_selection_mode(self._handle, _id(view), _choice(mode, SELECTION_MODES, "mode")))

    def set_rows_move_anywhere(self, view, on=True):
        """Lets a tree's (or table's) movable rows be dragged anywhere: between any two rows or into a row that
        holds rows (`ViewRow.holds_rows`), never into themselves. A move under another parent queues
        ``"row_moved_to"`` (with `parent`, None for the top level, and `index`); one among its siblings still
        ``"row_moved"``."""
        _check(_L.bk_ui_set_rows_move_anywhere(self._handle, _id(view), _bool(on, "on")))

    def set_rows_drag_out(self, view, on=True):
        """Lets a view's rows (a grid's items) be dragged out of it (0.36): a press on one that becomes a drag queues
        ``"drag_out"``, the view's `selection` being what is dragged. While the button is held, give what they stand
        for to the system (`Window.drag_files` for files). Movable rows move instead, and a drag from empty space, or
        from a row past its text, is still a rubber band."""
        _check(_L.bk_ui_set_rows_drag_out(self._handle, _id(view), _bool(on, "on")))

    def selection_mode(self, view):
        """A view's selection mode."""
        m = c_uint32()
        _check(_L.bk_ui_selection_mode(self._handle, _id(view), ctypes.byref(m)))
        return SELECTION_MODES[m.value]

    def selection(self, view):
        """The keys of a view's selected rows, smallest first."""
        n = c_size_t()
        _check(_L.bk_ui_selection(self._handle, _id(view), None, 0, ctypes.byref(n)))
        arr = (c_uint64 * max(n.value, 1))()
        _check(_L.bk_ui_selection(self._handle, view, arr, n.value, ctypes.byref(n)))
        return list(arr[: n.value])

    def is_selected(self, view, key):
        """Whether the row with `key` is selected."""
        return _check(_L.bk_ui_is_selected(self._handle, _id(view), _u64(key, "key"))) == 1

    def set_selection(self, view, keys):
        """Select exactly the rows with these keys (no event is queued); more than one only in ``"multi"``."""
        ks = [_u64(k, "key") for k in keys]
        arr = (c_uint64 * max(len(ks), 1))(*ks)
        _check(_L.bk_ui_set_selection(self._handle, _id(view), arr, len(ks)))

    def view_cursor(self, view):
        """The key of a view's cursor row (where the keys act; read it on ``"submitted"``), or None."""
        k = c_uint64()
        return k.value if _check(_L.bk_ui_view_cursor(self._handle, _id(view), ctypes.byref(k))) else None

    def set_view_cursor(self, view, key):
        """Move a view's cursor to the row with `key` (it must show), without selecting it."""
        _check(_L.bk_ui_set_view_cursor(self._handle, _id(view), _u64(key, "key")))

    def scroll_to_row(self, view, key):
        """Scroll a view to show the row with `key`. Returns whether it shows (its parents expanded)."""
        return _check(_L.bk_ui_scroll_to_row(self._handle, _id(view), _u64(key, "key"))) == 1

    def set_expanded(self, view, key, expanded):
        """Expand or collapse a tree's or table's row (no event is queued)."""
        _check(_L.bk_ui_set_expanded(self._handle, _id(view), _u64(key, "key"), _bool(expanded, "expanded")))

    def is_expanded(self, view, key):
        """Whether the row with `key` is expanded."""
        return _check(_L.bk_ui_is_expanded(self._handle, _id(view), _u64(key, "key"))) == 1

    def add_table_column(self, table, title, width=None):
        """Add a column to a table with header `title` and width rule `width` (`Size`; ``ui.FIT`` by default).
        Returns its index."""
        t = _text(title, "title")
        w = _size_arg(FIT if width is None else width, "width")
        i = c_size_t()
        _check(_L.bk_ui_add_table_column(self._handle, _id(table), t, len(t), w, ctypes.byref(i)))
        return i.value

    def remove_table_column(self, table, column):
        """Remove a table's column (later ones move down by one)."""
        _check(_L.bk_ui_remove_table_column(self._handle, _id(table), _usize(column, "column")))

    def table_column_count(self, table):
        """How many columns a table has."""
        n = c_size_t()
        _check(_L.bk_ui_table_column_count(self._handle, _id(table), ctypes.byref(n)))
        return n.value

    def set_column_width(self, table, column, width):
        """Set a table column's width rule (`Size`); the user can resize it by dragging its edge."""
        _check(_L.bk_ui_set_column_width(self._handle, _id(table), _usize(column, "column"),
                                         _size_arg(width, "width")))

    def column_size(self, table, column):
        """A table column's width rule (`Size`)."""
        s = _CSize()
        _check(_L.bk_ui_column_size(self._handle, _id(table), _usize(column, "column"), ctypes.byref(s)))
        return Size._from_c(s)

    def column_width(self, table, column):
        """A table column's width in logical pixels, as of the last layout."""
        w = c_float()
        _check(_L.bk_ui_column_width(self._handle, _id(table), _usize(column, "column"), ctypes.byref(w)))
        return w.value

    def set_column_title(self, table, column, title):
        """Set a table column's header title."""
        t = _text(title, "title")
        _check(_L.bk_ui_set_column_title(self._handle, _id(table), _usize(column, "column"), t, len(t)))

    def column_title(self, table, column):
        """A table column's header title."""
        return _read_text(_L.bk_ui_column_title, self._handle, _id(table), _usize(column, "column"))

    def set_sort_indicator(self, table, column, ascending=True):
        """Show the sort arrow on `column` (up when `ascending`), or on none with None."""
        c = None if column is None else ctypes.byref(c_size_t(_usize(column, "column")))
        _check(_L.bk_ui_set_sort_indicator(self._handle, _id(table), c, _bool(ascending, "ascending")))

    def sort_indicator(self, table):
        """The column with the sort arrow and its direction, ``(column, ascending)``, or None."""
        c, a = c_size_t(), c_int32()
        hit = _check(_L.bk_ui_sort_indicator(self._handle, _id(table), ctypes.byref(c), ctypes.byref(a)))
        return (c.value, bool(a.value)) if hit else None

    def set_modifiers(self, mods):
        """The modifier keys held (``KMOD_*`` bits), for clicks (Ctrl+click, Shift+click). `key` and `handle_event`
        keep them up to date; call this when clicks come through `pointer_button` and keys do not."""
        if isinstance(mods, bool) or not isinstance(mods, int):
            raise TypeError("mods must be an int of KMOD_* bits")
        if not 0 <= mods <= 15:
            raise ValueError("mods must be KMOD_* bits (0 to 15)")
        _check(_L.bk_ui_set_modifiers(self._handle, mods))

    def step(self, dt):
        """Advance the UI's clock by `dt` seconds (0 or more): call it on the fixed step. It times double clicks and
        text undo groups and scrolls a text drag-selection; without it no press counts as a double click."""
        _check(_L.bk_ui_step(self._handle, _num(dt, "dt")))

    @property
    def time(self):
        """Seconds stepped so far (`step`)."""
        t = c_double()
        _check(_L.bk_ui_time(self._handle, ctypes.byref(t)))
        return t.value

    # ---- text editing

    def add_text_area(self, parent, text=""):
        """Add a text area holding `text`: multi-line editing with selection, undo, the clipboard, wrapping and
        scrolling. Returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_text_area, parent, t, len(t))

    def text_selection(self, widget):
        """A text input's or text area's selection, ``(anchor, caret)`` as ``str`` indices (equal when nothing is
        selected)."""
        a, c = c_size_t(), c_size_t()
        _check(_L.bk_ui_text_selection(self._handle, _id(widget), ctypes.byref(a), ctypes.byref(c)))
        return (self._to_index(widget, a.value), self._to_index(widget, c.value))

    def set_text_selection(self, widget, anchor, caret):
        """Select from ``str`` index `anchor` to `caret` (equal: just place the caret); ``ValueError`` past the
        end."""
        a, c = self._to_byte(widget, anchor, "anchor"), self._to_byte(widget, caret, "caret")
        _check(_L.bk_ui_set_text_selection(self._handle, _id(widget), a, c))

    def selected_text(self, widget):
        """The selected text (empty when nothing is selected)."""
        return _read_text(_L.bk_ui_selected_text, self._handle, _id(widget))

    def text_len(self, widget):
        """The length of a text input's or text area's text as ``len()`` counts it (characters; a line break counts
        1). What `set_max_chars` limits."""
        n = c_size_t()
        _check(_L.bk_ui_text_chars(self._handle, _id(widget), ctypes.byref(n)))
        return n.value

    def text_line_count(self, widget):
        """How many lines a text input's or text area's text has (line breaks plus 1)."""
        n = c_size_t()
        _check(_L.bk_ui_text_line_count(self._handle, _id(widget), ctypes.byref(n)))
        return n.value

    def replace_range(self, widget, start, end, text):
        """Replace ``str`` indices `start` to `end` with `text` (undoable on its own; no event is queued)."""
        t = _text(text)
        a, b = self._to_byte(widget, start, "start"), self._to_byte(widget, end, "end")
        _check(_L.bk_ui_replace_range(self._handle, _id(widget), a, b, t, len(t)))

    def set_find(self, widget, query, *, match_case=False, whole_word=False):
        """Look for `query` in a text input or text area (0.36; an empty one ends it): every match is underlaid with
        the theme's `find_match` colour, the one selected with `find_current`, as the text changes. Text matches as
        `unicode.find_all` says: case ignored unless `match_case`, however accents were typed, whole words only with
        `whole_word`; a text area's query may hold line breaks. The selection stays: go to a match with `find_next`."""
        q = _text(query)
        flags = (1 if _bool(match_case, "match_case") else 0) | (2 if _bool(whole_word, "whole_word") else 0)
        _check(_L.bk_ui_set_find(self._handle, _id(widget), q, len(q), flags))

    def find_query(self, widget):
        """What `set_find` looks for in a text input or text area: ``(query, match_case, whole_word)``, or None."""
        flags = c_uint32()

        def read(handle, wid, buf, cap, n):
            return _L.bk_ui_find_query(handle, wid, buf, cap, n, ctypes.byref(flags))

        q = _read_text(read, self._handle, _id(widget))
        return (q, flags.value & 1 != 0, flags.value & 2 != 0) if q else None

    def find_next(self, widget, forward=True):
        """Select the next match after the selection (or the last before it), round the text's ends, and scroll to it;
        a selection that is no match is searched too. Whether there is a match. No event is queued."""
        found = c_uint32()
        _check(_L.bk_ui_find_next(self._handle, _id(widget), _bool(forward, "forward"), ctypes.byref(found)))
        return found.value != 0

    def find_status(self, widget):
        """``(current, count)``: which match is selected, from 1 (0 when the selection is not a match), and how many
        there are."""
        a, n = c_size_t(), c_size_t()
        _check(_L.bk_ui_find_status(self._handle, _id(widget), ctypes.byref(a), ctypes.byref(n)))
        return (a.value, n.value)

    def replace_match(self, widget, text):
        """Replace the match selected with `text` and select the next one (one undo step, no event); when the
        selection is not a match, only go to the next. Whether it replaced: not when `text` does not fit
        `set_max_chars` either. In a rich text area `text` takes the style and link of the match's first character."""
        t = _text(text)
        done = c_uint32()
        _check(_L.bk_ui_replace_match(self._handle, _id(widget), t, len(t), ctypes.byref(done)))
        return done.value != 0

    def replace_all(self, widget, text, *, in_selection=False):
        """Replace every match (with `in_selection`, those wholly inside the selection) with `text` as one undo step
        (no event), stopping before the first that would take the text past `set_max_chars`: how many. The selection
        stays on the text it was on."""
        t = _text(text)
        n = c_size_t()
        _check(_L.bk_ui_replace_all(self._handle, _id(widget), t, len(t), _bool(in_selection, "in_selection"),
                                    ctypes.byref(n)))
        return n.value

    def add_find_bar(self, parent, field):
        """Add a find bar for the text input or text area `field` under `parent` (0.36): a field for the query, the
        number of matches, buttons to the next and the one before, boxes for matching case and whole words, and,
        opened for replacing, a field and buttons to replace one match or all. It is hidden, taking no room, until
        `open_find_bar` or Ctrl+F in `field` opens it (Command+F on a Mac; Ctrl+H or Command+Alt+F for replacing;
        Ctrl+G and Ctrl+Shift+G step through the matches; Escape in the bar closes it). Its own events are not queued;
        replacing from it queues ``"changed"`` on `field`. ``ValueError`` if `field` has a bar already."""
        return self._add(_L.bk_ui_add_find_bar, parent, _id(field))

    def open_find_bar(self, bar, replace=False):
        """Open a find bar (with `replace`, its replacing parts too) and give its query the focus. Text selected on one
        line in the field becomes the query; text selected over several is what "In selection" keeps Replace all to."""
        _check(_L.bk_ui_open_find_bar(self._handle, _id(bar), _bool(replace, "replace")))

    def close_find_bar(self, bar):
        """Close a find bar: it hides, the field's matches are no longer underlaid, and the focus goes back to the
        field if it was in the bar."""
        _check(_L.bk_ui_close_find_bar(self._handle, _id(bar)))

    def is_find_bar_open(self, bar):
        """Whether a find bar is open."""
        return _check(_L.bk_ui_is_find_bar_open(self._handle, _id(bar))) == 1

    def find_bar_part(self, bar, part):
        """The widget a find bar is made of for `part` (one of `FIND_BAR_PARTS`), to focus or style it, or to give its
        text in another language with `set_text`."""
        out = c_uint32()
        _check(_L.bk_ui_find_bar_part(self._handle, _id(bar), _choice(part, FIND_BAR_PARTS, "part"),
                                      ctypes.byref(out)))
        return out.value

    def set_wrap(self, widget, wrap):
        """Wrap a text area's lines at its width, or let them run on (scrolling sideways; the default). A label (0.35)
        wraps at the width the layout gives it, its height following its lines."""
        _check(_L.bk_ui_set_wrap(self._handle, _id(widget), _bool(wrap, "wrap")))

    def wrap(self, widget):
        """Whether a text area or a label wraps its lines."""
        return _check(_L.bk_ui_wrap(self._handle, _id(widget))) == 1

    # ---- labels' and text fields' text, and laid-out lines (0.35)

    def set_wrap_width(self, widget, width):
        """Wrap a label at a fixed width in logical pixels (1 to 1e6; its box asks for that width), or None to stop
        (it then wraps at its box's width if `set_wrap` is on). Lines break where Unicode's line breaking allows."""
        if width is None:
            w = 0.0
        else:
            w = _num(width, "width")
            if w == 0.0:
                raise ValueError("a wrap width is 1 to 1e6 logical pixels (None for none)")
        _check(_L.bk_ui_set_wrap_width(self._handle, _id(widget), w))

    def wrap_width(self, widget):
        """A label's fixed wrap width, or None."""
        out = c_float()
        _check(_L.bk_ui_wrap_width(self._handle, _id(widget), ctypes.byref(out)))
        return out.value or None

    def set_text_align(self, widget, align):
        """How a label's lines sit in its box (or its wrap width), or a text input's or text area's in its text box:
        one of `TEXT_ALIGNS` (``"start"``, the default, ``"end"``, ``"center"``, ``"justify"``: wrapped lines but the
        last stretched to both edges). A line wider than the box starts at its start."""
        if align not in TEXT_ALIGNS:
            raise ValueError(f"a text alignment is one of {', '.join(TEXT_ALIGNS)}, not {align!r}")
        _check(_L.bk_ui_set_text_align(self._handle, _id(widget), TEXT_ALIGNS.index(align)))

    def text_align(self, widget):
        """A label's, text input's or text area's text alignment (one of `TEXT_ALIGNS`)."""
        out = c_uint32()
        _check(_L.bk_ui_text_align(self._handle, _id(widget), ctypes.byref(out)))
        return TEXT_ALIGNS[out.value]

    def set_text_overflow(self, widget, overflow):
        """What a label does with text that does not fit: ``"clip"`` it at the box's edges (the default) or cut it
        with an ``"ellipsis"`` (at a grapheme cluster, U+2026 after it)."""
        if overflow not in TEXT_OVERFLOWS:
            raise ValueError(f"a text overflow is one of {', '.join(TEXT_OVERFLOWS)}, not {overflow!r}")
        _check(_L.bk_ui_set_text_overflow(self._handle, _id(widget), TEXT_OVERFLOWS.index(overflow)))

    def text_overflow(self, widget):
        """A label's overflow setting (``"clip"`` or ``"ellipsis"``)."""
        out = c_uint32()
        _check(_L.bk_ui_text_overflow(self._handle, _id(widget), ctypes.byref(out)))
        return TEXT_OVERFLOWS[out.value]

    def set_max_lines(self, widget, lines):
        """Show at most `lines` lines of a label (its box asks for no more), or None for all. With an ellipsis the
        last line shown ends in one when lines are left out."""
        if lines is not None and (isinstance(lines, bool) or not isinstance(lines, int)):
            raise TypeError("lines is an int or None")
        if lines is not None and lines < 1:
            raise ValueError("a label shows at least one line (None for all)")
        _check(_L.bk_ui_set_max_lines(self._handle, _id(widget), 0 if lines is None else lines))

    def max_lines(self, widget):
        """A label's line limit, or None."""
        out = c_size_t()
        _check(_L.bk_ui_max_lines(self._handle, _id(widget), ctypes.byref(out)))
        return out.value or None

    def is_truncated(self, widget):
        """Whether a label's text was not all shown at the last draw: cut with an ellipsis, lines left out, or
        clipped by its box (to show the whole text another way, a tooltip say). False for other widgets."""
        return _check(_L.bk_ui_is_truncated(self._handle, _id(widget))) == 1

    def add_rich_label(self, parent, rich):
        """Add a label showing rich text (a `text.RichText`, copied): its spans' styles over the label's font, the
        theme's text size and colour (text without a colour of its own takes the theme's) and line height. `text`
        gives its plain text, and `set_text` makes it plain again."""
        if not isinstance(rich, _textmod.RichText):
            raise TypeError("add_rich_label takes a text.RichText")
        return self._add(_L.bk_ui_add_rich_label, parent, rich._live())

    def set_rich_text(self, widget, rich):
        """Show rich text (a `text.RichText`, copied) in a label, or in a text area (0.36: see
        `add_rich_text_area`; the caret goes to the end and the undo history is cleared)."""
        if not isinstance(rich, _textmod.RichText):
            raise TypeError("set_rich_text takes a text.RichText")
        _check(_L.bk_ui_set_rich_text(self._handle, _id(widget), rich._live()))

    def rich_text(self, widget):
        """A copy of a rich label's `text.RichText`, or of a rich text area's read back (0.36: flat, one span per
        run of one style, links as tagged spans around them); None for a plain label or text area."""
        out = _P()
        _check(_L.bk_ui_rich_text(self._handle, _id(widget), ctypes.byref(out)))
        return _textmod.RichText._adopt(out.value) if out.value else None

    # ---- rich text areas (0.36)

    def add_rich_text_area(self, parent, rich):
        """Add a text area showing rich text (a `text.RichText`, copied): its spans folded into flat runs of one
        style and one tag each, under its root style (over the area's font, size and colour). `rich_text` reads it
        back flat: the same look, not the same nesting. Typed text takes the style of the character before it (at a
        line's start, the one after), and a link's tag only inside the link."""
        if not isinstance(rich, _textmod.RichText):
            raise TypeError("add_rich_text_area takes a text.RichText")
        return self._add(_L.bk_ui_add_rich_text_area, parent, rich._live())

    def apply_text_style(self, widget, start, end, style):
        """Apply `style` (a `text.Style` or CSS text) to ``str`` indices `start` to `end` of a text area, property by
        property: what it sets replaces what the text had, what it leaves unset stays (``em`` sizes of the area's
        root size, ``bolder`` from the root's weight). One undo step (none when nothing changes); the selection
        stays; no event. With `start` == `end` at the caret and nothing selected, the style is merged into what the
        next typed text takes there."""
        b = _textmod._style_text(style, "style")
        a, z = self._to_byte(widget, start, "start"), self._to_byte(widget, end, "end")
        _check(_L.bk_ui_apply_text_style(self._handle, _id(widget), a, z, b, len(b)))

    def style_selection(self, widget, style):
        """`apply_text_style` on a text area's selection (with nothing selected, on what the next typed text takes)."""
        b = _textmod._style_text(style, "style")
        _check(_L.bk_ui_style_selection(self._handle, _id(widget), b, len(b)))

    def clear_text_style(self, widget, start, end, properties=None):
        """Take properties off ``str`` indices `start` to `end` of a text area, back to its root style's:
        `properties` is a list of CSS property names (``"font"`` and ``"text-decoration"`` name all of theirs), None
        for every property. Links stay. One undo step, as `apply_text_style`."""
        if properties is None:
            names = []
        elif isinstance(properties, str):
            names = [properties]
        else:
            names = list(properties)
        for n in names:
            if not isinstance(n, str) or "," in n:
                raise ValueError(f"a property name is a CSS name such as 'font-weight', not {n!r}")
        b = _text(",".join(names))
        a, z = self._to_byte(widget, start, "start"), self._to_byte(widget, end, "end")
        _check(_L.bk_ui_clear_text_style(self._handle, _id(widget), a, z, b, len(b)))

    def set_text_link(self, widget, start, end, tag):
        """Make ``str`` indices `start` to `end` of a text area a link with `tag` (an int of the program's own,
        1 to 2**64-1), or no link with 0, as one undo step."""
        t = _u64(tag, "tag")
        a, z = self._to_byte(widget, start, "start"), self._to_byte(widget, end, "end")
        _check(_L.bk_ui_set_text_link(self._handle, _id(widget), a, z, t))

    def text_style_at(self, widget, start, end):
        """The style of ``str`` indices `start` to `end` of a text area, for a toolbar: a `text.Style` with every
        property set to its value there, resolved (``font_weight`` 400, the size in pixels, the theme's text colour),
        and unset where the range's text differs in it. With `start` == `end`, the style text typed there would
        take."""
        a, z = self._to_byte(widget, start, "start"), self._to_byte(widget, end, "end")
        css = _read_text(_L.bk_ui_text_style_at, self._handle, _id(widget), a, z)
        return _textmod.Style.from_css(css)

    def set_placeholder(self, widget, text):
        """A text input's or text area's placeholder: text shown, in the style's disabled text colour, while the
        field is empty (until typing; ``""`` for none)."""
        b = _text(text)
        _check(_L.bk_ui_set_placeholder(self._handle, _id(widget), b, len(b)))

    def placeholder(self, widget):
        """A text input's or text area's placeholder (``""`` for none)."""
        return _read_text(_L.bk_ui_placeholder, self._handle, _id(widget))

    def set_window_focus(self, focused):
        """Tell the UI whether its window has the keyboard focus (True at first): while it does not, the focused text
        field's caret is hidden and does not blink. `handle_event` does this for the window's focus events."""
        _check(_L.bk_ui_set_window_focus(self._handle, _bool(focused, "focused")))

    def font_set(self):
        """A copy of the UI's `text.FontSet` (bk_sans and the registered fonts), to lay text out as the UI does."""
        out = _P()
        _check(_L.bk_ui_font_set(self._handle, ctypes.byref(out)))
        return _textmod.FontSet._adopt(out.value)

    def draw_layout_glyphs(self, index):
        """The glyphs of a ``"layout"`` command (its `index` in the last `draw_list`), as `text.Glyph` values placed
        in physical pixels, their colours as drawn; draw each with `glyph_bitmap` at ``(pen_x + left, pen_y - top)``
        and you draw what `draw` draws. Their `cluster` is a byte offset in the label's text."""
        return [_textmod._glyph(g, None)
                for g in _textmod._read_list(_L.bk_ui_draw_layout_glyphs, _textmod._CGlyph, self._handle, index)]

    def draw_layout_decorations(self, index):
        """The underlines, overlines and line-throughs of a ``"layout"`` command, as `text.Decoration` values."""
        return [_textmod._decoration(d) for d in
                _textmod._read_list(_L.bk_ui_draw_layout_decorations, _textmod._CDecoration, self._handle, index)]

    def draw_layout_to(self, index, surface):
        """Draw a ``"layout"`` command's line onto a `Surface`, as `draw` draws it."""
        if not isinstance(surface, Surface):
            raise TypeError("draw_layout_to takes a Surface")
        _check(_L.bk_ui_draw_layout_to(self._handle, index, surface._handle))

    def glyph_bitmap(self, glyph):
        """A glyph's bitmap (from `draw_layout_glyphs`), as a `text.GlyphBitmap`."""
        if not isinstance(glyph, _textmod.Glyph):
            raise TypeError("glyph_bitmap takes a text.Glyph")
        return _textmod._bitmap(_L.bk_ui_glyph_bitmap, self._handle, glyph._c(None))

    def set_undo_limit(self, widget, limit):
        """How many undo steps a text input or text area keeps (1000 by default; 0 keeps none)."""
        _check(_L.bk_ui_set_undo_limit(self._handle, _id(widget), _usize(limit, "limit")))

    def undo_limit(self, widget):
        """How many undo steps a text input or text area keeps."""
        n = c_size_t()
        _check(_L.bk_ui_undo_limit(self._handle, _id(widget), ctypes.byref(n)))
        return n.value

    def undo(self, widget):
        """Undo the last edit (no event is queued). Returns whether there was one."""
        return _check(_L.bk_ui_undo(self._handle, _id(widget))) == 1

    def redo(self, widget):
        """Redo the last undone edit (no event is queued). Returns whether there was one."""
        return _check(_L.bk_ui_redo(self._handle, _id(widget))) == 1

    def can_undo(self, widget):
        """Whether there is an edit to undo."""
        return _check(_L.bk_ui_can_undo(self._handle, _id(widget))) == 1

    def can_redo(self, widget):
        """Whether there is an undone edit to redo."""
        return _check(_L.bk_ui_can_redo(self._handle, _id(widget))) == 1

    def set_clipboard(self, get=None, set=None):
        """Set the clipboard copy, cut and paste use: `get()` returns its text (or None) and `set(text)` puts text
        on it. With neither, the Ui goes back to its own (a string kept in it, the default). An exception in one is
        raised after the call that ran it."""
        for n, f in (("get", get), ("set", set)):
            if f is not None and not callable(f):
                raise TypeError(f"{n} must be callable or None")
        if get is None and set is None:
            _check(_L.bk_ui_set_clipboard(self._handle, None))
            return
        token = _new_token(_Board(get, set))
        c = _CClipboard()
        c.user, c.release = token, _release_c
        if get is not None:
            c.get = _clip_get_c
        if set is not None:
            c.set = _clip_set_c
        code = _L.bk_ui_set_clipboard(self._handle, ctypes.byref(c))
        if code < 0:
            _keep.pop(token, None)
        _check(code)

    def ime_wanted(self):
        """Whether the focused widget takes text (a text input or text area): turn the platform's text input (IME)
        on while it does."""
        return _check(_L.bk_ui_ime_wanted(self._handle)) == 1

    def ime_preedit(self, text, cursor=None):
        """Show `text` being composed by an IME at the caret of the focused text widget, with its `cursor` range
        ``(start, end)`` as ``str`` indices of `text` (None: at its end); empty text ends the composition. Returns
        whether a text widget has focus."""
        t = _text(text)
        r = None
        if cursor is not None:
            s, e = self._pair_int(cursor, "cursor")
            s, e = (len(text[:i].encode("utf-8")) for i in (s, e))
            r = ctypes.byref(_CRange(s, e))
        return _check(_L.bk_ui_ime_preedit(self._handle, t, len(t), r)) == 1

    def ime_commit(self, text):
        """Commit `text` from an IME into the focused text widget (replacing the composition and the selection; its
        own undo step; ``"changed"``). Returns whether a text widget has focus."""
        t = _text(text)
        return _check(_L.bk_ui_ime_commit(self._handle, t, len(t))) == 1

    def ime_cancel(self):
        """Drop the IME composition. Returns whether a text widget has focus."""
        return _check(_L.bk_ui_ime_cancel(self._handle)) == 1

    def ime_rect(self):
        """The focused text widget's caret rectangle ``(x, y, w, h)`` in physical pixels (as of the last draw), for
        placing the IME's window, or None."""
        r = _CRect()
        return _rect_out(r) if _check(_L.bk_ui_ime_rect(self._handle, ctypes.byref(r))) else None

    @staticmethod
    def _pair_int(v, name):
        try:
            a, b = v
        except (TypeError, ValueError):
            raise TypeError(f"{name} must be a pair of ints") from None
        return _usize(a, name), _usize(b, name)

    # ---- immediate style

    def imm(self, panel):
        """An `Imm` for immediate-style frames building into the container `panel`: use it as
        ``with ui.imm(panel) as im:`` once per frame, after input and before drawing."""
        return Imm(self, panel)

    @property
    def imm_active(self):
        """Whether an immediate-style frame is open on this Ui."""
        return _check(_L.bk_ui_imm_active(self._handle)) == 1

    # ---- drawing

    def draw(self, surface):
        """Draw the UI onto `surface` (within its clip rectangle). Ends the frame."""
        if not isinstance(surface, Surface):
            raise TypeError("draw takes a Surface (use draw_canvas for a gpu.Canvas)")
        _check(_L.bk_ui_draw(self._handle, surface._handle))

    def draw_canvas(self, canvas):
        """Draw the UI onto a `gpu.Canvas`: the same pixels as `draw`, within 2 per channel. Ends the frame."""
        if not hasattr(_L, "bk_ui_draw_canvas"):
            raise BrightkilnError("this library was built without GPU support")
        if not isinstance(canvas, _gpu.Canvas):
            raise TypeError("draw_canvas takes a gpu.Canvas")
        _check(_L.bk_ui_draw_canvas(self._handle, canvas._handle))

    def draw_list(self):
        """The commands that draw the UI, as a list of `DrawCmd`, in physical pixels (for your own renderer). Ends
        the frame."""
        n = c_size_t()
        _check(_L.bk_ui_draw_list(self._handle, None, 0, ctypes.byref(n)))
        arr = (_CDrawCmd * max(n.value, 1))()
        _check(_L.bk_ui_last_draw_list(self._handle, arr, n.value, ctypes.byref(n)))
        out = []
        for i, c in enumerate(arr[: n.value]):
            kind = DRAW_KINDS[c.kind] if c.kind < len(DRAW_KINDS) else "unknown"
            if kind == "rect":
                out.append(DrawCmd(kind, rect=_rect_out(c.rect), color=_color_out(c.color)))
            elif kind == "rect_outline":
                out.append(DrawCmd(kind, rect=_rect_out(c.rect), thickness=c.thickness, color=_color_out(c.color)))
            elif kind in ("text", "layout"):
                text = _read_text(_L.bk_ui_draw_text, self._handle, i)
                out.append(DrawCmd(kind, pos=(c.x, c.y), text=text, px=c.px, color=_color_out(c.color), font=c.font))
            elif kind == "image":
                out.append(DrawCmd(kind, rect=_rect_out(c.rect), image=c.image, src=_rect_out(c.src),
                                   tint=_color_out(c.color)))
            elif kind == "push_clip":
                out.append(DrawCmd(kind, rect=_rect_out(c.rect)))
            else:
                out.append(DrawCmd(kind))
        return out

    # ---- commands, menus and shortcuts (0.34)

    def add_command(self, name=None):
        """Add a command (enabled and plain), optionally named (1 to 64 ASCII letters, digits, ``.``, ``_`` or ``-``,
        unique) so shortcuts text can name it; gives its id (an int from 1). Menu items and shortcuts run commands;
        each run queues a ``"command"`` event."""
        out = c_uint32()
        if name is None:
            _check(_L.bk_ui_command_add(self._handle, None, 0, ctypes.byref(out)))
        else:
            b = _text(name, "name")
            _check(_L.bk_ui_command_add(self._handle, b, len(b), ctypes.byref(out)))
        return out.value

    def command(self, name):
        """The id of the command named `name`, or None."""
        b, out = _text(name, "name"), c_uint32()
        return out.value if _check(_L.bk_ui_command_find(self._handle, b, len(b), ctypes.byref(out))) else None

    def command_name(self, command):
        """A command's name, or None for an unnamed one."""
        return _read_text(_L.bk_ui_command_name, self._handle, _cmd(command)) or None

    def command_count(self):
        """How many commands there are (their ids run from 1 to it)."""
        out = c_uint32()
        _check(_L.bk_ui_command_count(self._handle, ctypes.byref(out)))
        return out.value

    def set_command_enabled(self, command, on):
        """Enable or disable a command: its menu items grey out and its shortcuts do nothing."""
        _check(_L.bk_ui_command_set_enabled(self._handle, _cmd(command), _bool(on, "on")))

    def command_enabled(self, command):
        """Whether a command is enabled."""
        return _check(_L.bk_ui_command_enabled(self._handle, _cmd(command))) == 1

    def set_command_check(self, command, kind, group=0):
        """Make a command ``"none"`` (plain), ``"check"`` (running it flips it) or ``"radio"`` (one of radio group
        `group`: running it checks it and unchecks the others), unchecked."""
        k = _choice(kind, CHECK_KINDS, "kind")
        g = _u64(group, "group")
        if g > _U32_MAX:
            raise ValueError("group must be in 0..2^32-1")
        _check(_L.bk_ui_command_set_check(self._handle, _cmd(command), k, g))

    def command_check(self, command):
        """A command's kind and radio group: ``("none", 0)``, ``("check", 0)`` or ``("radio", group)``."""
        k, g = c_uint32(), c_uint32()
        _check(_L.bk_ui_command_check(self._handle, _cmd(command), ctypes.byref(k), ctypes.byref(g)))
        return (CHECK_KINDS[k.value], g.value)

    def set_command_checked(self, command, on):
        """Check or uncheck a checkable command (checking a radio one unchecks its group's others)."""
        _check(_L.bk_ui_command_set_checked(self._handle, _cmd(command), _bool(on, "on")))

    def command_checked(self, command):
        """Whether a command is checked."""
        return _check(_L.bk_ui_command_checked(self._handle, _cmd(command))) == 1

    @property
    def platform(self):
        """The keyboard conventions followed: ``"mac"`` (primary is Cmd; F10 or Ctrl+F2 reach the menu bar) or
        ``"other"`` (primary is Ctrl; F10 or a tap of Alt; Alt+letter mnemonics). By default the library's own."""
        out = c_uint32()
        _check(_L.bk_ui_platform(self._handle, ctypes.byref(out)))
        return PLATFORMS[out.value]

    @platform.setter
    def platform(self, value):
        _check(_L.bk_ui_set_platform(self._handle, _choice(value, PLATFORMS, "platform")))

    def bind_shortcut(self, command, chord, scope=None):
        """Bind a shortcut (``"primary+s"``, ``"ctrl+shift+z"``, ``"f5"``) to a command, in a scope (a widget: while
        the focus is in it; None: global). Raises ``ValueError`` (naming the other command) if the keys are already
        bound in that scope on either platform."""
        b = _text(chord, "chord")
        _check(_L.bk_ui_shortcut_bind(self._handle, _cmd(command), b, len(b), _scope(scope)))

    def unbind_shortcut(self, command, chord, scope=None):
        """Remove a shortcut from a command; whether it had it."""
        b = _text(chord, "chord")
        return _check(_L.bk_ui_shortcut_unbind(self._handle, _cmd(command), b, len(b), _scope(scope))) == 1

    def clear_shortcuts(self, command):
        """Remove every shortcut of a command."""
        _check(_L.bk_ui_shortcut_clear(self._handle, _cmd(command)))

    def shortcuts(self, command):
        """A command's shortcuts in the order bound: ``(chord_text, scope)`` pairs, the scope a widget or None."""
        n = c_uint32()
        _check(_L.bk_ui_shortcut_count(self._handle, _cmd(command), ctypes.byref(n)))
        out = []
        for i in range(n.value):
            w, ln = c_uint32(), c_size_t()
            _check(_L.bk_ui_shortcut_get(self._handle, command, i, None, 0, ctypes.byref(ln), ctypes.byref(w)))
            buf = ctypes.create_string_buffer(max(ln.value, 1))
            _check(_L.bk_ui_shortcut_get(self._handle, command, i, buf, ln.value, ctypes.byref(ln), ctypes.byref(w)))
            out.append((buf.raw[: ln.value].decode("utf-8"), w.value or None))
        return out

    def shortcut_label(self, chord):
        """How a menu shows a shortcut on this Ui's platform: ``"Ctrl+S"``, or ``"Cmd+S"`` on a Mac."""
        b = _text(chord, "chord")
        return _read_text(_L.bk_ui_shortcut_label, self._handle, b, len(b))

    def set_scope_name(self, widget, name):
        """Name a widget's scope for the shortcuts text (``[canvas] tool.brush = b``), or take the name away (None)."""
        if name is None:
            _check(_L.bk_ui_set_scope_name(self._handle, _id(widget), None, 0))
        else:
            b = _text(name, "name")
            _check(_L.bk_ui_set_scope_name(self._handle, _id(widget), b, len(b)))

    def scope_name(self, widget):
        """A widget's scope name, or None."""
        return _read_text(_L.bk_ui_scope_name, self._handle, _id(widget)) or None

    def shortcuts_text(self):
        """The shortcuts of every named command as text (``brightkiln shortcuts 1``; the format is in the tutorial's
        section 16), for user settings."""
        return _read_text(_L.bk_ui_shortcuts_text, self._handle)

    def set_shortcuts_text(self, text):
        """Read shortcuts text: every command it lists gets exactly the shortcuts it gives. Wrong text raises
        `ShortcutParseError` (a ``ValueError``) with its line; nothing changes then."""
        b, at = _text(text), c_uint32()
        code = _L.bk_ui_set_shortcuts_text(self._handle, b, len(b), ctypes.byref(at))
        if code == _INVALID:
            raise ShortcutParseError(_last_error(), at.value)
        _check(code)

    def add_menu_bar(self, parent):
        """Add a menu bar (a row of menu titles) as the last child of `parent`."""
        return self._add(_L.bk_ui_add_menu_bar, parent)

    def add_menu(self, parent, title):
        """Add a menu titled `title` (``&`` marks the mnemonic: ``"&File"``): to a menu bar, to a menu (a submenu), or
        to another container (a menu to open as a context menu). Menus show only while open."""
        b = _text(title, "title")
        return self._add(_L.bk_ui_add_menu, parent, b, len(b))

    def add_menu_item(self, menu, text, command=None):
        """Add an item to a menu, running `command` (a new unnamed one if None; `menu_item_command` gives it)."""
        b = _text(text)
        return self._add(_L.bk_ui_add_menu_item, menu, b, len(b), 0 if command is None else _cmd(command))

    def add_menu_separator(self, menu):
        """Add a separator line to a menu."""
        return self._add(_L.bk_ui_add_menu_separator, menu)

    def menu_item_command(self, item):
        """The command a menu item runs."""
        out = c_uint32()
        _check(_L.bk_ui_menu_item_command(self._handle, _id(item), ctypes.byref(out)))
        return out.value

    def set_menu_icon(self, item, image):
        """Show a registered image before a menu item's text (None: none)."""
        _check(_L.bk_ui_set_menu_icon(self._handle, _id(item), 0 if image is None else _id(image, "image id")))

    def menu_icon(self, item):
        """A menu item's icon, or None."""
        out = c_uint32()
        _check(_L.bk_ui_menu_icon(self._handle, _id(item), ctypes.byref(out)))
        return out.value or None

    def set_context_menu(self, widget, menu):
        """Open `menu` as the context menu of `widget` and what it holds (right click, the Menu key, Shift+F10);
        None takes it away."""
        _check(_L.bk_ui_set_context_menu(self._handle, _id(widget), 0 if menu is None else _id(menu)))

    def context_menu(self, widget):
        """The context menu set on `widget` itself, or None."""
        out = c_uint32()
        _check(_L.bk_ui_context_menu(self._handle, _id(widget), ctypes.byref(out)))
        return out.value or None

    def open_menu(self, menu, x, y):
        """Open a menu with its corner at (x, y) in physical pixels (moved to stay inside the viewport), closing any
        open one. Queues nothing."""
        for n, v in (("x", x), ("y", y)):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError(f"{n} must be an int")
        _check(_L.bk_ui_open_menu(self._handle, _id(menu), x, y))

    def close_menus(self):
        """Close every open menu. Queues nothing."""
        _check(_L.bk_ui_close_menus(self._handle))

    def open_menus(self):
        """The open menus, outermost first."""
        n = c_size_t()
        _check(_L.bk_ui_open_menus(self._handle, None, 0, ctypes.byref(n)))
        arr = (c_uint32 * max(n.value, 1))()
        _check(_L.bk_ui_open_menus(self._handle, arr, n.value, ctypes.byref(n)))
        return list(arr[: n.value])

    def menu_target(self, menu):
        """The widget an open context menu was opened on, or None."""
        out = c_uint32()
        _check(_L.bk_ui_menu_target(self._handle, _id(menu), ctypes.byref(out)))
        return out.value or None

    def menu_highlight(self):
        """The highlighted row of the innermost open menu (an item or submenu), or None."""
        out = c_uint32()
        _check(_L.bk_ui_menu_highlight(self._handle, ctypes.byref(out)))
        return out.value or None

    def _menu_rect(self, fn, widget):
        r = _CRect()
        return _rect_out(r) if _check(fn(self._handle, _id(widget), ctypes.byref(r))) else None

    def menu_title_rect(self, menu):
        """Where a menu bar's menu has its title, ``(x, y, w, h)`` in physical pixels, or None."""
        return self._menu_rect(_L.bk_ui_menu_title_rect, menu)

    def menu_popup_rect(self, menu):
        """Where an open menu is, ``(x, y, w, h)`` in physical pixels, or None."""
        return self._menu_rect(_L.bk_ui_menu_popup_rect, menu)

    def menu_row_rect(self, row):
        """Where a row of an open menu is, ``(x, y, w, h)`` in physical pixels, or None if it does not show."""
        return self._menu_rect(_L.bk_ui_menu_row_rect, row)

    def menus_active(self):
        """Whether menus hold the keyboard (one is open, or a menu bar was reached from the keyboard)."""
        return _check(_L.bk_ui_menus_active(self._handle)) == 1

    # ---- colour pickers

    def add_color_picker(self, parent, rgba=(0, 0, 0, 255), depth=8):
        """Add a colour picker holding `rgba` (four codes at `depth` bits: 8 or 16, a document's depth) exactly: an
        HSV square, hue and alpha strips, old and new swatches, presets and recent colours, and R, G, B, A, H, S, V
        and hex fields (text taken on Enter or when the focus leaves). What the user changes queues ``"changed"`` on
        the picker. Returns its id."""
        return self._add(_L.bk_ui_add_color_picker, parent, _codes(rgba), _depth(depth))

    def color_picker_value(self, picker):
        """A picker's colour: four codes at its depth."""
        out, bits = (c_uint16 * 4)(), c_uint32()
        _check(_L.bk_ui_color_picker_value(self._handle, _id(picker), out, ctypes.byref(bits)))
        return tuple(out)

    def color_picker_depth(self, picker):
        """A picker's depth: 8 or 16 bits."""
        out, bits = (c_uint16 * 4)(), c_uint32()
        _check(_L.bk_ui_color_picker_value(self._handle, _id(picker), out, ctypes.byref(bits)))
        return bits.value

    def set_color_picker_value(self, picker, rgba):
        """Set a picker's colour (four codes at its depth); it also becomes the old colour. Queues nothing."""
        _check(_L.bk_ui_set_color_picker_value(self._handle, _id(picker), _codes(rgba)))

    def color_picker_float(self, picker):
        """A picker's colour as four floats from 0 to 1 (code / largest code), exact for a document's tools."""
        out = (c_float * 4)()
        _check(_L.bk_ui_color_picker_float(self._handle, _id(picker), out))
        return tuple(out)

    def set_color_picker_float(self, picker, rgba):
        """Set a picker's colour from four floats from 0 to 1 (each rounded to the nearest code)."""
        if len(rgba) != 4:
            raise TypeError("a colour is four floats")
        vals = (c_float * 4)(*[_num(v, "colour") for v in rgba])
        _check(_L.bk_ui_set_color_picker_float(self._handle, _id(picker), vals))

    def color_picker_hsv(self, picker):
        """A picker's hue (degrees), saturation and value (0 to 1)."""
        out = (c_double * 3)()
        _check(_L.bk_ui_color_picker_hsv(self._handle, _id(picker), out))
        return tuple(out)

    def set_color_picker_depth(self, picker, depth):
        """Change a picker's depth (8 or 16 bits): its codes convert (16 to 8 rounds to the nearest)."""
        _check(_L.bk_ui_set_color_picker_depth(self._handle, _id(picker), _depth(depth)))

    def set_color_picker_swatches(self, picker, colors):
        """A picker's preset swatches: up to 16 ``(r, g, b[, a])`` 8-bit colours (a click picks one)."""
        arr = (c_uint32 * max(len(colors), 1))(*[_rgba(c) for c in colors])
        _check(_L.bk_ui_set_color_picker_swatches(self._handle, _id(picker), arr, len(colors)))

    def color_picker_part(self, picker, part):
        """The widget a picker is made of for `part` (one of `PICKER_PARTS`), to focus or style it."""
        out = c_uint32()
        _check(_L.bk_ui_color_picker_part(self._handle, _id(picker), _choice(part, PICKER_PARTS, "part"),
                                          ctypes.byref(out)))
        return out.value

    def recent_colors(self):
        """The recent colours (16-bit codes, newest first, at most 16), shared by every picker of this Ui."""
        n = c_size_t()
        _check(_L.bk_ui_recent_colors(self._handle, None, 0, ctypes.byref(n)))
        arr = (c_uint16 * max(4 * n.value, 4))()
        _check(_L.bk_ui_recent_colors(self._handle, arr, n.value, ctypes.byref(n)))
        return [tuple(arr[i * 4:i * 4 + 4]) for i in range(n.value)]

    def add_recent_color(self, rgba):
        """Put a colour (16-bit codes) first in the recent colours."""
        _check(_L.bk_ui_add_recent_color(self._handle, _codes(rgba)))

    def set_recent_colors(self, colors):
        """Replace the recent colours (16-bit codes, newest first; at most 16)."""
        flat = [v for c in colors for v in tuple(_codes(c))]
        arr = (c_uint16 * max(len(flat), 1))(*flat)
        _check(_L.bk_ui_set_recent_colors(self._handle, arr, len(colors)))

    def recent_colors_text(self):
        """The recent colours as text: one ``#rrrrggggbbbb`` per line (``aaaa`` after it when not opaque), for user
        settings."""
        return _read_text(_L.bk_ui_recent_colors_text, self._handle)

    def set_recent_colors_text(self, text):
        """Read the recent colours from text (one colour per line); ``ValueError`` and nothing changed on a bad
        line."""
        b = _text(text)
        _check(_L.bk_ui_set_recent_colors_text(self._handle, b, len(b)))

    def color_dialog(self, title, rgba=(0, 0, 0, 255), depth=8):
        """Open a colour dialog (a picker holding `rgba` at `depth` bits, OK answering 1 and Cancel 2) and return its
        id. Read the colour from `dialog_color_picker` when ``"dialog_closed"`` comes (OK also adds it to the recent
        colours). It stays until removed."""
        b = _text(title, "title")
        out = c_uint32()
        _check(_L.bk_ui_color_dialog(self._handle, b, len(b), _codes(rgba), _depth(depth), ctypes.byref(out)))
        return out.value

    def dialog_color_picker(self, dialog):
        """The picker of a colour dialog, or None for other dialogs."""
        out = c_uint32()
        _check(_L.bk_ui_dialog_color_picker(self._handle, _id(dialog), ctypes.byref(out)))
        return out.value or None

    # ---- images the UI owns

    def image_size(self, image):
        """The size of an image: a registered one, or one the UI owns (ids from ``0x80000000``)."""
        w, h = c_uint32(), c_uint32()
        _check(_L.bk_ui_image_size(self._handle, _id(image, "image id"), ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    def image_pixels(self, image):
        """A copy of an image's pixels as a `Surface`: a registered one, or one the UI made for its widgets (for
        drawing the draw list yourself)."""
        s = Surface((1, 1))
        _check(_L.bk_ui_image_read(self._handle, _id(image, "image id"), s._handle))
        return s

    def image_owner(self, image):
        """The widget an image the UI owns was made for, or None (registered images, freed ids)."""
        out = c_uint32()
        return out.value if _check(_L.bk_ui_image_owner(self._handle, _id(image, "image id"),
                                                        ctypes.byref(out))) else None

    def owned_image_count(self):
        """How many images the UI owns now (freed with their widgets)."""
        n = c_size_t()
        _check(_L.bk_ui_owned_image_count(self._handle, ctypes.byref(n)))
        return n.value

    # ---- dialogs

    def add_dialog(self, title):
        """Make a dialog titled `title`, closed (open it with `open_dialog`): fill its body (`dialog_body`) and give it
        buttons (`add_dialog_button`). It stays until removed, and can be opened again after it closes."""
        b = _text(title, "title")
        out = c_uint32()
        _check(_L.bk_ui_add_dialog(self._handle, b, len(b), ctypes.byref(out)))
        return out.value

    def dialog_body(self, dialog):
        """The scroll box that holds a dialog's own widgets (add yours to it)."""
        out = c_uint32()
        _check(_L.bk_ui_dialog_body(self._handle, _id(dialog), ctypes.byref(out)))
        return out.value

    def dialog_button_row(self, dialog):
        """The row a dialog's buttons are in."""
        out = c_uint32()
        _check(_L.bk_ui_dialog_button_row(self._handle, _id(dialog), ctypes.byref(out)))
        return out.value

    def add_dialog_button(self, dialog, text, result):
        """Add a button to a dialog's row that answers `result` (an int): it closes the dialog with that result (or,
        while the dialog holds, queues ``"dialog_response"``). It queues ``"clicked"`` first, as any button."""
        b = _text(text)
        return self._add(_L.bk_ui_add_dialog_button, dialog, b, len(b), _u32(result, "result"))

    def dialog_button_result(self, button):
        """The result a dialog button answers, or None for any other widget."""
        out = c_uint32()
        return out.value if _check(_L.bk_ui_dialog_button_result(self._handle, _id(button), ctypes.byref(out))) else None

    def set_dialog_default(self, dialog, button):
        """Set the button Enter presses (one of the dialog's buttons, or None)."""
        _check(_L.bk_ui_set_dialog_default(self._handle, _id(dialog), 0 if button is None else _id(button)))

    def dialog_default(self, dialog):
        """The button Enter presses, or None."""
        out = c_uint32()
        _check(_L.bk_ui_dialog_default(self._handle, _id(dialog), ctypes.byref(out)))
        return out.value or None

    def set_dialog_cancel(self, dialog, result):
        """Set the result Escape (or the back action) answers; None (the default for your own dialogs): Escape does
        nothing."""
        on = result is not None
        _check(_L.bk_ui_set_dialog_cancel(self._handle, _id(dialog), int(on), _u32(result, "result") if on else 0))

    def dialog_cancel(self, dialog):
        """The result Escape answers, or None."""
        out = c_uint32()
        return out.value if _check(_L.bk_ui_dialog_cancel(self._handle, _id(dialog), ctypes.byref(out))) else None

    def set_dialog_hold(self, dialog, hold):
        """Make a dialog hold: its buttons, Enter and Escape queue ``"dialog_response"`` and leave it open until
        `close_dialog`."""
        _check(_L.bk_ui_set_dialog_hold(self._handle, _id(dialog), _bool(hold, "hold")))

    def dialog_hold(self, dialog):
        """Whether a dialog holds."""
        return _check(_L.bk_ui_dialog_hold(self._handle, _id(dialog))) == 1

    def open_dialog(self, dialog):
        """Open a dialog over everything (on top of any open ones, centred): it takes the keyboard and the pointer
        until it closes. The focus moves inside and comes back when it closes. Opening an open dialog does nothing."""
        _check(_L.bk_ui_open_dialog(self._handle, _id(dialog)))

    def close_dialog(self, dialog, result):
        """Close an open dialog with `result`, queuing ``"dialog_closed"``; a built-in dialog is removed."""
        _check(_L.bk_ui_close_dialog(self._handle, _id(dialog), _u32(result, "result")))

    def dialogs(self):
        """The open dialogs, bottom first (the last holds input)."""
        n = c_size_t()
        _check(_L.bk_ui_dialogs(self._handle, None, 0, ctypes.byref(n)))
        arr = (c_uint32 * max(n.value, 1))()
        _check(_L.bk_ui_dialogs(self._handle, arr, n.value, ctypes.byref(n)))
        return list(arr[: n.value])

    def is_dialog_open(self, dialog):
        """Whether a dialog is open."""
        return _check(_L.bk_ui_is_dialog_open(self._handle, _id(dialog))) == 1

    def message_dialog(self, title, text):
        """Open a message (`text`, one label per line, and OK; Enter and Escape answer `ANSWER_OK`) and return its
        id; it is removed once closed."""
        t, m = _text(title, "title"), _text(text)
        out = c_uint32()
        _check(_L.bk_ui_message_dialog(self._handle, t, len(t), m, len(m), ctypes.byref(out)))
        return out.value

    def question_dialog(self, title, text, buttons="ok_cancel"):
        """Open a question with `buttons` (one of `BUTTONS`: ``"ok"``, ``"ok_cancel"``, ``"yes_no"``,
        ``"yes_no_cancel"``; the first is the default, Escape answers the last; each answers its ``ANSWER_*``) and
        return its id; it is removed once closed."""
        kind = _choice(buttons, BUTTONS, "buttons")
        t, q = _text(title, "title"), _text(text)
        out = c_uint32()
        _check(_L.bk_ui_question_dialog(self._handle, t, len(t), q, len(q), kind, ctypes.byref(out)))
        return out.value


class _ImmScope:
    """A scope opened by an `Imm` (row, column, grid, split, scroll box, tabs or tab page); leaving the ``with``
    block closes it."""

    def __init__(self, imm, widget, value=None):
        self._imm, self.widget = imm, widget
        self._value = widget if value is None else value

    def __enter__(self):
        return self._value

    def __exit__(self, *exc):
        if self._imm._ui.imm_active:
            self._imm.end_scope()
        return False


class Imm:
    """Immediate-style frames on a `Ui`: per-frame calls such as ``if im.button("Play"):`` or
    ``volume = im.slider(0, 1, volume)`` that make retained widgets in the container `panel` the first time and
    reuse them later (by kind and place among same-kind calls in their scope, or by an ``id=``), removing those not
    called in a frame. What the user did comes back from the next frame's call. Make one with `Ui.imm`."""

    def __init__(self, ui, panel):
        if not isinstance(ui, Ui):
            raise TypeError("ui must be a brightkiln.ui.Ui")
        self._ui, self.panel = ui, _id(panel)
        self._changed = False

    def begin(self):
        """Start a frame (``with`` does this): the calls until `Imm.end` describe the panel."""
        _check(_L.bk_ui_imm_begin(self._ui._handle, self.panel))
        self._changed = False

    def end(self):
        """Finish the frame (``with`` does this): close open scopes, remove widgets not called this frame and put
        the rest in call order."""
        _check(_L.bk_ui_imm_end(self._ui._handle))

    def __enter__(self):
        self.begin()
        return self

    def __exit__(self, *exc):
        if self._ui.imm_active:
            self.end()
        return False

    def _key(self, id):
        if id is not None:
            t = _text(id, "id")
            _check(_L.bk_ui_imm_id(self._ui._handle, t, len(t)))

    def _out_id(self, fn, *args, id=None):
        self._key(id)
        out = c_uint32()
        _check(fn(self._ui._handle, *args, ctypes.byref(out)))
        return out.value

    def label(self, text, id=None):
        """A label showing `text`; returns its widget id."""
        t = _text(text)
        return self._out_id(_L.bk_ui_imm_label, t, len(t), id=id)

    def button(self, text, id=None):
        """A button showing `text`; True when it was clicked this frame (since the last draw)."""
        t = _text(text)
        self._key(id)
        return _check(_L.bk_ui_imm_button(self._ui._handle, t, len(t))) == 1

    def image(self, image, id=None):
        """An image widget showing registered image `image`; returns its widget id."""
        return self._out_id(_L.bk_ui_imm_image, _id(image, "image"), id=id)

    def checkbox(self, text, checked, id=None):
        """A checkbox labelled `text` showing `checked`; returns the state to keep: the user's toggle if there was
        one since the last call (then `Imm.changed` is True), else `checked`."""
        t = _text(text)
        v = c_int32(_bool(checked, "checked"))
        self._key(id)
        self._changed = _check(_L.bk_ui_imm_checkbox(self._ui._handle, t, len(t), ctypes.byref(v))) == 1
        return bool(v.value) if self._changed else bool(checked)

    def slider(self, min, max, value, id=None):
        """A slider over `min`..`max` showing `value`; returns the value to keep: the user's if they moved it since
        the last call (then `Imm.changed` is True), else `value`. A changed range applies at once."""
        v = c_float(_num(value, "value"))
        self._key(id)
        self._changed = _check(_L.bk_ui_imm_slider(self._ui._handle, _num(min, "min"), _num(max, "max"),
                                                   ctypes.byref(v))) == 1
        return v.value if self._changed else value

    def text_input(self, text, id=None):
        """A single-line text input showing `text`; returns the text to keep: the user's if they edited it since the
        last call (then `Imm.changed` is True), else `text`. `Imm.submitted` says whether Enter was pressed."""
        t = _text(text)
        self._key(id)
        self._changed = _check(_L.bk_ui_imm_text_input(self._ui._handle, t, len(t))) == 1
        return self._ui.text(self.last) if self._changed else text

    def animate(self, anim):
        """Animate the last call's widget with `anim` (an `Anim`), but only when its target differs from where that
        property is going (the running animation's target, else its current value): calling it every frame starts it
        once."""
        if not isinstance(anim, Anim):
            raise TypeError("anim must be a ui.Anim")
        _check(_L.bk_ui_imm_animate(self._ui._handle, *anim._args()))

    def row(self, id=None):
        """Open a row scope: ``with im.row() as row:`` (the widget id); calls inside go into it."""
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_row, id=id))

    def column(self, id=None):
        """Open a column scope: ``with im.column() as col:``."""
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_column, id=id))

    def grid(self, columns, id=None):
        """Open a grid scope with these column `Size` tracks: ``with im.grid([ui.FIT, Size.fill()]) as g:``."""
        c = Ui._columns(columns)
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_grid, c, len(c), id=id))

    def split(self, orientation, id=None):
        """Open a split scope (``"horizontal"``: panes side by side, ``"vertical"``: one under another; a changed
        orientation applies at once): ``with im.split("horizontal") as split:``. Each call inside is a pane; the
        weights live in the split, so the user's bar drags persist (give first weights with `Imm.pane_weight`)."""
        o = _choice(orientation, ORIENTATIONS, "orientation")
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_split, o, id=id))

    def scroll(self, id=None):
        """Open a scroll box scope: ``with im.scroll() as box:``; the user's scrolling persists."""
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_scroll, id=id))

    def tabs(self, id=None):
        """Open a tabs scope for `Imm.tab` pages: ``with im.tabs() as tabs:``. Closing it keeps the pages in their
        order, so the user's tab drags persist: a new page goes at the end, a page not called this frame is removed
        and the selected page stays selected."""
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_tabs, id=id))

    def tab(self, title, id=None):
        """Open a tab page (a column titled `title`) in a tabs scope: ``with im.tab("Scene") as shown:``, where
        `shown` says whether the tabs show this page (as of this call). Call the page's content either way (a page
        whose calls are skipped loses its widgets); use `shown` to skip expensive updates. `Imm.last` is the page."""
        t = _text(title, "title")
        self._key(id)
        shown = _check(_L.bk_ui_imm_begin_tab(self._ui._handle, t, len(t))) == 1
        return _ImmScope(self, self.last, shown)

    def pane_weight(self, weight):
        """Give the current split pane (the last call's widget if it is one, else the innermost open scope that is
        one) its share of the split, if this frame made it: later frames keep the user's bar drags."""
        _check(_L.bk_ui_imm_pane_weight(self._ui._handle, _num(weight, "weight")))

    def end_scope(self):
        """Close the scope opened last (``with`` does this)."""
        _check(_L.bk_ui_imm_end_scope(self._ui._handle))

    @property
    def last(self):
        """The widget of the last call this frame (None before the first): style or place it with the `Ui` calls."""
        out = c_uint32()
        _check(_L.bk_ui_imm_last(self._ui._handle, ctypes.byref(out)))
        return out.value or None

    @property
    def created(self):
        """Whether the last call made its widget (its first frame): the time to style it once."""
        return _check(_L.bk_ui_imm_created(self._ui._handle)) == 1

    @property
    def changed(self):
        """Whether the user changed the last checkbox, slider or text input since its previous call."""
        return self._changed

    @property
    def submitted(self):
        """Whether the last widget is a text input submitted this frame (Enter, or the accept action)."""
        last = self.last
        return last is not None and self._ui.submitted(last)
