"""Input actions: named buttons and axes that a game reads instead of raw keys, mouse buttons and gamepad controls.
A thin layer over the C actions API (``bk_actions_*``).

    from brightkiln import actions

    controls = actions.Actions('''
        button jump = key space, pad south
        axis move_x = keys a d, pad left_x
    ''')
    while playing:
        for e in bk.event.get():
            controls.handle(e)
        for e in pads.update():
            controls.handle(e)
        controls.update()                     # once a frame, after the events
        if controls.pressed("jump"):
            jump()
        x = controls.value("move_x")          # -1..1

Actions are named by their name (or by the id `add_button` / `add_axis` returned). Bindings are bindings text, one
at a time (``"key space"``, ``"mouse left"``, ``"pad left_y-"``, ``"keys a d"``), the same spelling as in the text
`save` writes and `load` reads; `label` turns one into what to show a player (``"Space"``, ``"Left Stick ↑"``).
Chords need modifiers held: ``"key ctrl+s"``, ``"mouse shift+left"``. For local multiplayer, give each player an
`Actions` limited to their pad with `pad`, and feed every set every event.
"""
import ctypes
from ctypes import POINTER, c_char_p, c_float, c_int32, c_size_t, c_uint32, c_void_p

from . import BrightkilnError, Event, InputError, InvalidInputError, _L, _kinded
from . import gamepad as _gamepad

DEFAULT_THRESHOLD = 0.5
MAX_NAME = 64
MAX_BINDINGS = 32
MAX_MOUSE_BUTTON = 5
LISTEN_PUSH = 0.5

_INVALID = -4
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle"}
_KINDS = ("button", "axis")

_P = c_void_p
_TEXT_OUT = [c_void_p, c_size_t, POINTER(c_size_t)]
_sig = {
    "bk_actions_new": [POINTER(_P)],
    "bk_actions_free": [_P],
    "bk_actions_add_button": [_P, c_char_p, c_size_t, POINTER(c_uint32)],
    "bk_actions_add_axis": [_P, c_char_p, c_size_t, POINTER(c_uint32)],
    "bk_actions_id": [_P, c_char_p, c_size_t, POINTER(c_uint32)],
    "bk_actions_count": [_P, POINTER(c_uint32)],
    "bk_actions_name": [_P, c_uint32] + _TEXT_OUT,
    "bk_actions_kind": [_P, c_uint32, POINTER(c_uint32)],
    "bk_actions_handle_pad": [_P, POINTER(_gamepad._CEvent)],
    "bk_actions_handle_input": [_P, c_uint32, c_uint32, c_int32, c_float],
    "bk_actions_update": [_P],
    "bk_actions_down": [_P, c_uint32],
    "bk_actions_pressed": [_P, c_uint32],
    "bk_actions_released": [_P, c_uint32],
    "bk_actions_value": [_P, c_uint32, POINTER(c_float)],
    "bk_actions_vector": [_P, c_uint32, c_uint32, POINTER(c_float), POINTER(c_float)],
    "bk_actions_bind": [_P, c_uint32, c_char_p, c_size_t],
    "bk_actions_unbind": [_P, c_uint32, c_char_p, c_size_t],
    "bk_actions_clear_bindings": [_P, c_uint32],
    "bk_actions_binding_count": [_P, c_uint32, POINTER(c_uint32)],
    "bk_actions_binding": [_P, c_uint32, c_uint32] + _TEXT_OUT,
    "bk_actions_set_deadzone": [_P, c_uint32, c_float],
    "bk_actions_deadzone": [_P, c_uint32, POINTER(c_float)],
    "bk_actions_set_threshold": [_P, c_uint32, c_float],
    "bk_actions_threshold": [_P, c_uint32, POINTER(c_float)],
    "bk_actions_save": [_P] + _TEXT_OUT,
    "bk_actions_load": [_P, c_char_p, c_size_t],
    "bk_actions_conflicts": [_P, c_char_p, c_size_t, POINTER(c_uint32), c_size_t, POINTER(c_size_t)],
    "bk_actions_listen": [_P],
    "bk_actions_listen_for": [_P, c_uint32],
    "bk_actions_listening": [_P],
    "bk_actions_cancel_listen": [_P],
    "bk_actions_take_listened": [_P] + _TEXT_OUT,
    "bk_actions_label": [c_char_p, c_size_t, c_uint32] + _TEXT_OUT,
    "bk_actions_set_pad": [_P, c_uint32],
    "bk_actions_pad": [_P, POINTER(c_uint32)],
    "bk_actions_pad_lost": [_P],
}
for _n, _a in _sig.items():
    _f = getattr(_L, _n)
    _f.restype, _f.argtypes = c_int32, _a
_L.bk_actions_live_handles.restype, _L.bk_actions_live_handles.argtypes = c_size_t, []
_HAS_EVENTS = hasattr(_L, "bk_actions_handle_event")  # libraries built without the "window" feature have no events
from . import _CEvent as _CWindowEvent  # noqa: E402

if _HAS_EVENTS:
    _L.bk_actions_handle_event.restype = c_int32
    _L.bk_actions_handle_event.argtypes = [_P, POINTER(_CWindowEvent)]


def _check(code):
    """A negative code becomes an `InputError` with the library's message (`InvalidInputError`, also a ValueError,
    for an invalid argument, with the message alone as before); 0 and 1 (no / yes) pass."""
    if code == _INVALID:
        e = InvalidInputError(_gamepad._message())
        e.code, e.kind = code, "invalid"
        raise e
    if code < 0:
        raise _kinded(InputError, code, _ERR_NAMES)
    return code


def _text(v, what):
    if not isinstance(v, str):
        raise TypeError(f"{what} must be a string, not {type(v).__name__}")
    return v.encode("utf-8")


def _read_text(fn, *args, optional=False):
    """Calls a C function that writes text (buf, cap, len) twice: once for the length, once for the text. With
    `optional`, the function answers 1 or 0 (nothing there, then this returns None)."""
    n = c_size_t()
    if _check(fn(*args, None, 0, ctypes.byref(n))) == 0 and optional:
        return None
    buf = ctypes.create_string_buffer(max(n.value, 1))
    if _check(fn(*args, buf, n.value, ctypes.byref(n))) == 0 and optional:
        return None
    return buf.raw[: n.value].decode("utf-8")


def live_handles():
    """How many native actions handles are open (for finding leaks)."""
    return _L.bk_actions_live_handles()


def label(binding, kind="unknown"):
    """How to show a binding (bindings text such as ``"key pageup"``) to a player: ``"Page Up"``, ``"Mouse Left"``,
    ``"Left Stick ←"``, ``"A / D"``. Pad buttons and triggers are named as a pad of `kind` (``"xbox"``,
    ``"playstation"``, ``"nintendo"``; a `PadInfo`'s ``kind``) prints them, such as ``"A"``, ``"Cross"``, ``"RT"``,
    or by position for ``"unknown"`` (``"South Button"``). Labels are only for showing: save the bindings text."""
    if kind not in _gamepad.KINDS:
        raise ValueError(f"kind must be one of {', '.join(_gamepad.KINDS)}, not {kind!r}")
    data = _text(binding, "binding")
    return _read_text(_L.bk_actions_label, data, len(data), _gamepad.KINDS[kind])


class Actions:
    """A set of named actions and the input state behind them. ``Actions(text)`` loads bindings text at once (see
    `load`). Each frame, give `handle` every event (window events and `gamepad.PadEvent`s), call `update` once, then
    read the actions with `down`, `pressed`, `released` and `value`. Free it with ``close()`` or a ``with`` block (or
    let it be collected). Usable from any thread: each call locks it."""

    def __init__(self, text=None):
        h = _P()
        _check(_L.bk_actions_new(ctypes.byref(h)))
        self._h = h.value
        self._ids = {}
        self._ev = None
        self._pad_ev = _gamepad._CEvent()
        if text is not None:
            self.load(text)

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("these actions have been closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless."""
        h, self._h = self._h, None
        if h is not None:
            _check(_L.bk_actions_free(h))

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 - never raise from a finaliser (e.g. at interpreter exit)
            pass

    # ---- actions

    def _id(self, action):
        """An action given by name or id, as its id (KeyError if there is no such action)."""
        if isinstance(action, str):
            i = self._ids.get(action)
            if i is None:
                i = self.id(action)
                if i is None:
                    raise KeyError(f"no action is called {action!r}")
            return i
        if isinstance(action, bool) or not isinstance(action, int):
            raise TypeError(f"an action is given by its name or id, not {type(action).__name__}")
        if not 0 <= action < len(self):
            raise KeyError(f"no action has the id {action}")
        return action

    def _add(self, fn, name):
        data, i = _text(name, "name"), c_uint32()
        _check(fn(self._handle, data, len(data), ctypes.byref(i)))
        self._ids[name] = i.value
        return i.value

    def add_button(self, name):
        """Add a button action with no bindings and return its id. Names are letters, digits, ``_``, ``-`` and
        ``.`` (at most ``MAX_NAME`` bytes) and must be unique (ValueError otherwise)."""
        return self._add(_L.bk_actions_add_button, name)

    def add_axis(self, name):
        """Add an axis action with no bindings and return its id (names as for `add_button`)."""
        return self._add(_L.bk_actions_add_axis, name)

    def id(self, name):
        """The id of the action called `name`, or None."""
        data, i = _text(name, "name"), c_uint32()
        if not _check(_L.bk_actions_id(self._handle, data, len(data), ctypes.byref(i))):
            return None
        self._ids[name] = i.value
        return i.value

    def __len__(self):
        n = c_uint32()
        _check(_L.bk_actions_count(self._handle, ctypes.byref(n)))
        return n.value

    def names(self):
        """Every action's name, in id order (the order they were added)."""
        return [self.name(i) for i in range(len(self))]

    def name(self, action):
        """An action's name."""
        return _read_text(_L.bk_actions_name, self._handle, self._id(action))

    def kind(self, action):
        """An action's kind: ``"button"`` or ``"axis"``."""
        k = c_uint32()
        _check(_L.bk_actions_kind(self._handle, self._id(action), ctypes.byref(k)))
        return _KINDS[k.value]

    # ---- input

    def handle(self, event):
        """Take an event into account: a window event (an `Event`, from ``event.get()``, a gpu.Window's
        ``events()`` or an ``on_event`` callback; keys, mouse buttons and focus loss count, auto-repeats and the
        rest are ignored) or a `gamepad.PadEvent` (from `Gamepads.update`)."""
        if isinstance(event, _gamepad.PadEvent):
            c = self._pad_ev
            c.kind, c.pad, c.value = event.type, event.pad, event.value or 0.0
            control = event.button if event.button is not None else event.axis
            c.control = control if control is not None else (event.slot or 0)
            _check(_L.bk_actions_handle_pad(self._handle, ctypes.byref(c)))
            return
        if not isinstance(event, Event):
            raise TypeError(f"handle takes an Event or a gamepad.PadEvent, not {type(event).__name__}")
        if not _HAS_EVENTS:
            raise BrightkilnError("this libbrightkiln was built without windows, so it has no window events")
        if self._ev is None:
            self._ev = _CWindowEvent()
        c = self._ev
        c.kind, c.a, c.b, c.c, c.d = event.type, 0, 0, 0, 0
        if event.key is not None:
            c.a, c.c = event.key, 1 if event.repeat else 0
        elif event.button is not None:
            c.a = event.button
        _check(_L.bk_actions_handle_event(self._handle, ctypes.byref(c)))

    def update(self):
        """Start a new frame: until the next call, the reads answer for the events handled so far. Call it once a
        frame, after handling the frame's events."""
        _check(_L.bk_actions_update(self._handle))

    # ---- reads (as of the last update)

    def down(self, action):
        """Is the action held?"""
        return bool(_check(_L.bk_actions_down(self._handle, self._id(action))))

    def pressed(self, action):
        """Did the action go down since the update before (even if it has been released again)?"""
        return bool(_check(_L.bk_actions_pressed(self._handle, self._id(action))))

    def released(self, action):
        """Did the action go up since the update before (even if it has been pressed again)?"""
        return bool(_check(_L.bk_actions_released(self._handle, self._id(action))))

    def value(self, action):
        """The action's value: -1..1 for an axis, 0.0 or 1.0 for a button."""
        v = c_float()
        _check(_L.bk_actions_value(self._handle, self._id(action), ctypes.byref(v)))
        return v.value

    def vector(self, x, y):
        """Two axis actions read as a direction ``(x, y)``, shortened to length 1 if longer (so diagonals are not
        faster)."""
        vx, vy = c_float(), c_float()
        _check(_L.bk_actions_vector(self._handle, self._id(x), self._id(y), ctypes.byref(vx), ctypes.byref(vy)))
        return vx.value, vy.value

    # ---- players

    @property
    def pad(self):
        """The one pad this set reads (an id from the gamepads), or None for every pad (the default). Set it for
        local multiplayer: one set per player, each fed every event; keys and mouse are read as usual and `listen`
        hears only this pad. If the pad goes away its controls read as released, `pad_lost` turns True, and no other
        pad takes its place: a pad that comes back has a new id, so set it again. Makes no pressed or released
        edge."""
        p = c_uint32()
        _check(_L.bk_actions_pad(self._handle, ctypes.byref(p)))
        return p.value or None

    @pad.setter
    def pad(self, pad):
        if pad is not None and (not isinstance(pad, int) or isinstance(pad, bool) or not 0 < pad < 2**32):
            raise ValueError(f"pad must be a pad id (from 1) or None, not {pad!r}")
        _check(_L.bk_actions_set_pad(self._handle, pad or 0))

    @property
    def pad_lost(self):
        """Has the pad given to `pad` gone away (its removal handled) since it was set?"""
        return bool(_check(_L.bk_actions_pad_lost(self._handle)))

    # ---- bindings

    def bind(self, action, binding):
        """Add a binding, given as bindings text (``"key space"``, ``"pad left_y-"``, ``"keys a d"``). Binding one
        the action already has does nothing; pairs (``keys``, ``pads``) only suit axis actions. ValueError with the
        reason otherwise."""
        data = _text(binding, "binding")
        _check(_L.bk_actions_bind(self._handle, self._id(action), data, len(data)))

    def unbind(self, action, binding):
        """Remove a binding; returns whether the action had it."""
        data = _text(binding, "binding")
        return bool(_check(_L.bk_actions_unbind(self._handle, self._id(action), data, len(data))))

    def clear_bindings(self, action):
        """Remove all of an action's bindings."""
        _check(_L.bk_actions_clear_bindings(self._handle, self._id(action)))

    def bindings(self, action):
        """An action's bindings as bindings text, in the order they were added."""
        i, n = self._id(action), c_uint32()
        _check(_L.bk_actions_binding_count(self._handle, i, ctypes.byref(n)))
        return [_read_text(_L.bk_actions_binding, self._handle, i, k, optional=True) for k in range(n.value)]

    def labels(self, action, kind="unknown"):
        """An action's bindings as `label` shows them to a player, in the same order as `bindings`."""
        return [label(b, kind) for b in self.bindings(action)]

    def deadzone(self, action):
        """An action's deadzone (0 by default)."""
        v = c_float()
        _check(_L.bk_actions_deadzone(self._handle, self._id(action), ctypes.byref(v)))
        return v.value

    def set_deadzone(self, action, deadzone):
        """Set an action's deadzone, at least 0 and less than 1: an axis value inside it reads 0 and the rest is
        stretched back to the full range. Used by axis actions (pads have their own deadzone already)."""
        _check(_L.bk_actions_set_deadzone(self._handle, self._id(action), _gamepad._num(deadzone, "deadzone")))

    def threshold(self, action):
        """How far an axis must be pushed for the action to count as down (``DEFAULT_THRESHOLD`` by default)."""
        v = c_float()
        _check(_L.bk_actions_threshold(self._handle, self._id(action), ctypes.byref(v)))
        return v.value

    def set_threshold(self, action, threshold):
        """Set how far an axis must be pushed to count as down: above 0 and at most 1."""
        _check(_L.bk_actions_set_threshold(self._handle, self._id(action), _gamepad._num(threshold, "threshold")))

    def save(self):
        """Every action and its bindings as bindings text, one line each in id order, to keep and give to `load`."""
        return _read_text(_L.bk_actions_save, self._handle)

    def load(self, text):
        """Read bindings text: each action listed gets exactly the kind, settings and bindings given (added if it is
        not there yet); unlisted actions are left alone. A ValueError names the line if the text is wrong; then
        nothing changes."""
        data = _text(text, "text")
        _check(_L.bk_actions_load(self._handle, data, len(data)))

    def conflicts(self, binding):
        """The names of the actions with a binding that reads any input `binding` reads (one key of a pair, an
        overlapping half of an axis...), in id order: for warning about, or undoing, a clash on a controls screen."""
        data, n = _text(binding, "binding"), c_size_t()
        _check(_L.bk_actions_conflicts(self._handle, data, len(data), None, 0, ctypes.byref(n)))
        ids = (c_uint32 * max(n.value, 1))()
        _check(_L.bk_actions_conflicts(self._handle, data, len(data), ids, n.value, ctypes.byref(n)))
        return [self.name(i) for i in ids[: n.value]]

    # ---- listening

    def listen(self, action=None):
        """Start listening for the next fresh input, for a controls screen: a key, mouse button or pad button going
        down, or a pad axis pushed past ``LISTEN_PUSH``. Inputs already held do not count. The input heard fires
        nothing and is held back until let go, so binding it at once makes no edge. With `action` given, what is
        heard suits it: a stick is the whole axis for an axis action and the half pushed along for a button action
        (without, always the half). Take what was heard with `take_listened`."""
        if action is None:
            _check(_L.bk_actions_listen(self._handle))
        else:
            _check(_L.bk_actions_listen_for(self._handle, self._id(action)))

    @property
    def listening(self):
        """Is `listen` still waiting for an input?"""
        return bool(_check(_L.bk_actions_listening(self._handle)))

    def cancel_listen(self):
        """Stop listening without hearing anything (an input heard and not yet taken is dropped too)."""
        _check(_L.bk_actions_cancel_listen(self._handle))

    def take_listened(self):
        """The input `listen` heard, as bindings text (once: later calls return None until it hears another), or
        None."""
        buf, n = ctypes.create_string_buffer(256), c_size_t()
        if not _check(_L.bk_actions_take_listened(self._handle, buf, 256, ctypes.byref(n))):
            return None
        return buf.raw[: n.value].decode("utf-8")

    def __repr__(self):
        if self._h is None:
            return "Actions(closed)"
        return f"Actions({', '.join(self.names())})"
