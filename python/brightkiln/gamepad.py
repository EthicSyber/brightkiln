"""Gamepads: game-style polling plus events, independent of any window. A thin layer over the C gamepad API
(``bk_gamepads_*``).

    from brightkiln import gamepad

    pads = gamepad.Gamepads()
    while playing:
        for e in pads.update():                    # once a frame; returns what happened, in order
            if e.type == gamepad.ADDED:
                print("player", e.slot + 1, "joined:", pads.info(e.pad).name)
        for pad in pads.pads():                    # or just ask for the state
            if pads.button_down(pad, gamepad.BUTTON_SOUTH):
                jump(pad)
            x, y = pads.stick(pad, "left")         # -1..1 each, y positive down

Every pad is shown in the **standard layout**: buttons named by position (``BUTTON_SOUTH`` is the bottom face button,
whatever its label), sticks from -1 to 1 with *y* positive down, triggers from 0 to 1. Buttons and axes can be given
as numbers (``BUTTON_*``, ``AXIS_*``) or as names (``"south"``, ``"left_x"``). Between two updates the state stays
put, and it is always the state after the events the last update returned. Pad ids start at 1 and are never reused; a pad's *slot* (0, 1, ...) suits "player 1, player 2".

Virtual pads (``add_virtual``) are fed by the program and behave exactly like real ones: for tests, replays and bots.
"""
import ctypes
from ctypes import POINTER, Structure, c_char, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint16, c_uint32
from ctypes import c_uint64, c_void_p

from . import BrightkilnError, InputError, InvalidInputError, _L, _kinded

if not hasattr(_L, "bk_gamepads_new"):  # pragma: no cover - only for a library older than 0.22
    raise ImportError("this libbrightkiln has no gamepad support (it is older than 0.22)")

BUTTON_SOUTH, BUTTON_EAST, BUTTON_WEST, BUTTON_NORTH = 0, 1, 2, 3
BUTTON_BACK, BUTTON_GUIDE, BUTTON_START = 4, 5, 6
BUTTON_LEFTSTICK, BUTTON_RIGHTSTICK, BUTTON_LEFTSHOULDER, BUTTON_RIGHTSHOULDER = 7, 8, 9, 10
BUTTON_DPAD_UP, BUTTON_DPAD_DOWN, BUTTON_DPAD_LEFT, BUTTON_DPAD_RIGHT = 11, 12, 13, 14
BUTTON_MISC1, BUTTON_PADDLE1, BUTTON_PADDLE2, BUTTON_PADDLE3, BUTTON_PADDLE4, BUTTON_TOUCHPAD = 15, 16, 17, 18, 19, 20
BUTTON_COUNT = 21
AXIS_LEFTX, AXIS_LEFTY, AXIS_RIGHTX, AXIS_RIGHTY, AXIS_TRIGGERLEFT, AXIS_TRIGGERRIGHT = 0, 1, 2, 3, 4, 5
AXIS_COUNT = 6
ADDED, REMOVED, BUTTONDOWN, BUTTONUP, AXIS = 1, 2, 3, 4, 5
HAT_UP, HAT_RIGHT, HAT_DOWN, HAT_LEFT = 1, 2, 4, 8
MAX_PADS = 16
QUEUE_CAP = 1024
DEFAULT_STICK_DEADZONE = 0.15
DEFAULT_TRIGGER_DEADZONE = 0.05

BUTTON_NAMES = (
    "south", "east", "west", "north", "back", "guide", "start", "left_stick", "right_stick", "left_shoulder",
    "right_shoulder", "dpad_up", "dpad_down", "dpad_left", "dpad_right", "misc1", "paddle1", "paddle2", "paddle3",
    "paddle4", "touchpad",
)
AXIS_NAMES = ("left_x", "left_y", "right_x", "right_y", "trigger_left", "trigger_right")
KINDS = {"unknown": 0, "xbox": 1, "playstation": 2, "nintendo": 3}
EVENT_NAMES = {ADDED: "ADDED", REMOVED: "REMOVED", BUTTONDOWN: "BUTTONDOWN", BUTTONUP: "BUTTONUP", AXIS: "AXIS"}
_KIND_NAMES = {v: k for k, v in KINDS.items()}
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle",
              -10: "not supported"}
_UNSUPPORTED = -10


class _CEvent(Structure):
    _fields_ = [("kind", c_uint32), ("pad", c_uint32), ("control", c_int32), ("value", c_float)]


class _CInfo(Structure):
    _fields_ = [
        ("id", c_uint32), ("slot", c_uint32), ("name", c_char * 129), ("vendor", c_uint16), ("product", c_uint16),
        ("kind", c_uint32), ("known", c_int32), ("raw_buttons", c_uint32), ("raw_axes", c_uint32), ("raw_hats", c_uint32),
    ]


_P = c_void_p
_sig = {
    "bk_gamepads_new": [POINTER(_P)],
    "bk_gamepads_new_virtual_only": [POINTER(_P)],
    "bk_gamepads_free": [_P],
    "bk_gamepads_update": [_P],
    "bk_gamepads_poll_event": [_P, POINTER(_CEvent)],
    "bk_gamepads_queue": [_P, POINTER(c_size_t), POINTER(c_uint64)],
    "bk_gamepads_pads": [_P, POINTER(c_uint32), c_size_t, POINTER(c_size_t)],
    "bk_gamepads_info": [_P, c_uint32, POINTER(_CInfo)],
    "bk_gamepads_button_down": [_P, c_uint32, c_int32],
    "bk_gamepads_buttons": [_P, c_uint32, POINTER(c_uint32)],
    "bk_gamepads_axis": [_P, c_uint32, c_int32, POINTER(c_float)],
    "bk_gamepads_raw_button": [_P, c_uint32, c_uint32, POINTER(c_int32)],
    "bk_gamepads_raw_axis": [_P, c_uint32, c_uint32, POINTER(c_float)],
    "bk_gamepads_raw_hat": [_P, c_uint32, c_uint32, POINTER(c_uint8)],
    "bk_gamepads_set_deadzone": [_P, c_uint32, c_float, c_float],
    "bk_gamepads_deadzone": [_P, c_uint32, POINTER(c_float), POINTER(c_float)],
    "bk_gamepads_rumble": [_P, c_uint32, c_float, c_float, c_uint32],
    "bk_gamepads_add_virtual": [_P, c_char_p, c_size_t, c_uint32, POINTER(c_uint64)],
    "bk_gamepads_virtual_button": [_P, c_uint64, c_int32, c_int32],
    "bk_gamepads_virtual_axis": [_P, c_uint64, c_int32, c_float],
    "bk_gamepads_virtual_rumble": [_P, c_uint64, POINTER(c_float), POINTER(c_float), POINTER(c_uint32)],
    "bk_gamepads_remove_virtual": [_P, c_uint64],
    "bk_gamepads_add_mappings": [_P, c_char_p, c_size_t, POINTER(c_uint32)],
    "bk_gamepads_mapping": [_P, c_uint32, c_char_p, c_size_t, POINTER(c_size_t)],
}
for _n, _a in _sig.items():
    _f = getattr(_L, _n)
    _f.restype, _f.argtypes = c_int32, _a
_L.bk_gamepads_live_handles.restype, _L.bk_gamepads_live_handles.argtypes = c_size_t, []


def _message():
    n = _L.bk_last_error_message(None, 0)
    buf = ctypes.create_string_buffer(max(n, 1))
    _L.bk_last_error_message(buf, n)
    return buf.raw[:n].decode("utf-8", "replace")


def _check(code):
    """A negative code becomes an `InputError` with the library's message (`InvalidInputError` for an invalid
    argument); 0 and 1 (no / yes) pass."""
    if code < 0:
        raise _kinded(InvalidInputError if code == -4 else InputError, code, _ERR_NAMES)
    return code


def _control(v, names, what):
    """A button or axis given as its number or its name."""
    if isinstance(v, str):
        if v not in names:
            raise ValueError(f"{what} must be one of {', '.join(names)}, not {v!r}")
        return names.index(v)
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{what} must be a number or a name, not {type(v).__name__}")
    if not 0 <= v < len(names):
        raise ValueError(f"{what} must be from 0 to {len(names) - 1}, not {v}")
    return v


def _button(v):
    return _control(v, BUTTON_NAMES, "button")


def _axis(v):
    return _control(v, AXIS_NAMES, "axis")


def _u32(v, name):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an integer, not {type(v).__name__}")
    if not 0 <= v <= 2**32 - 1:
        raise ValueError(f"{name} must be from 0 to {2**32 - 1}, not {v}")
    return v


def _pad(v):
    """A pad id; ids that cannot exist (0, negative, huge) are refused, since they are surely mistakes."""
    return _u32(v, "pad")


def _num(v, name):
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, not {type(v).__name__}")
    return float(v)


def live_handles():
    """How many native gamepad handles are open (for finding leaks)."""
    return _L.bk_gamepads_live_handles()


def button_name(button):
    """The name of standard button number `button` (such as ``"south"``)."""
    return BUTTON_NAMES[_button(button)]


def axis_name(axis):
    """The name of standard axis number `axis` (such as ``"left_x"``)."""
    return AXIS_NAMES[_axis(axis)]


class PadEvent:
    """Something a pad did. `type` is ``ADDED``, ``REMOVED``, ``BUTTONDOWN``, ``BUTTONUP`` or ``AXIS``; `pad` is the
    pad's id. `button` is set for button events, `axis` and `value` for axis events (`value` after the deadzone), and
    `slot` for ``ADDED``; the others are None."""

    __slots__ = ("type", "pad", "button", "axis", "value", "slot")

    def __init__(self, type, pad, button=None, axis=None, value=None, slot=None):
        self.type, self.pad, self.button, self.axis, self.value, self.slot = type, pad, button, axis, value, slot

    def __eq__(self, other):
        return isinstance(other, PadEvent) and all(getattr(self, k) == getattr(other, k) for k in self.__slots__)

    def __repr__(self):
        parts = [EVENT_NAMES.get(self.type, str(self.type)), f"pad={self.pad}"]
        if self.button is not None:
            parts.append(f"button={BUTTON_NAMES[self.button]}")
        if self.axis is not None:
            parts.append(f"axis={AXIS_NAMES[self.axis]} value={self.value:.3f}")
        if self.slot is not None:
            parts.append(f"slot={self.slot}")
        return f"PadEvent({' '.join(parts)})"


def _event(c):
    if c.kind == ADDED:
        return PadEvent(ADDED, c.pad, slot=c.control)
    if c.kind in (BUTTONDOWN, BUTTONUP):
        return PadEvent(c.kind, c.pad, button=c.control)
    if c.kind == AXIS:
        return PadEvent(AXIS, c.pad, axis=c.control, value=c.value)
    return PadEvent(c.kind, c.pad)


class PadInfo:
    """What is known about a pad: `id`, `slot`, `name`, `vendor` and `product` (USB ids, 0 if unknown), `kind`
    (``"xbox"``, ``"playstation"``, ``"nintendo"`` or ``"unknown"``), `known` (False when the library guessed the
    layout) and how many raw buttons, axes and hats it has (`raw_buttons`, `raw_axes`, `raw_hats`)."""

    __slots__ = ("id", "slot", "name", "vendor", "product", "kind", "known", "raw_buttons", "raw_axes", "raw_hats")

    def __init__(self, c):
        self.id, self.slot = c.id, c.slot
        self.name = c.name.decode("utf-8", "replace")
        self.vendor, self.product = c.vendor, c.product
        self.kind = _KIND_NAMES.get(c.kind, "unknown")
        self.known = bool(c.known)
        self.raw_buttons, self.raw_axes, self.raw_hats = c.raw_buttons, c.raw_axes, c.raw_hats

    def __repr__(self):
        return (f"PadInfo(id={self.id}, slot={self.slot}, name={self.name!r}, {self.vendor:04x}:{self.product:04x}, "
                f"kind={self.kind}{'' if self.known else ' (guessed)'})")


class Gamepads:
    """The connected pads. ``Gamepads()`` sees the operating system's pads (IOKit on macOS, evdev on Linux, XInput on
    Windows) plus any virtual pads; ``Gamepads(virtual_only=True)`` sees only virtual pads.
    Free it with ``close()`` or a ``with`` block (or let it be collected). Usable from any thread: each call locks it."""

    def __init__(self, virtual_only=False):
        h = _P()
        _check((_L.bk_gamepads_new_virtual_only if virtual_only else _L.bk_gamepads_new)(ctypes.byref(h)))
        self._h = h.value
        self._ev = _CEvent()

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("these gamepads have been closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless."""
        h, self._h = self._h, None
        if h is not None:
            _check(_L.bk_gamepads_free(h))

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 - never raise from a finaliser (e.g. at interpreter exit)
            pass

    def update(self):
        """Read what the pads did since the last call; call it once a frame. Returns what happened, oldest first, as a
        list of `PadEvent`s (use it or ignore it); afterwards the state (`button_down`, `axis`, `pads`, ...) is the
        state after those events."""
        h = self._handle
        _check(_L.bk_gamepads_update(h))
        out = []
        while _check(_L.bk_gamepads_poll_event(h, ctypes.byref(self._ev))):
            out.append(_event(self._ev))
        return out

    def _queue(self):
        pending, dropped = c_size_t(), c_uint64()
        _check(_L.bk_gamepads_queue(self._handle, ctypes.byref(pending), ctypes.byref(dropped)))
        return pending.value, dropped.value

    @property
    def dropped_events(self):
        """How many events were skipped because more than ``QUEUE_CAP`` happened between two updates (the state still
        counts them)."""
        return self._queue()[1]

    def pads(self):
        """The ids of the connected pads, in id order."""
        ids, n = (c_uint32 * MAX_PADS)(), c_size_t()
        _check(_L.bk_gamepads_pads(self._handle, ids, MAX_PADS, ctypes.byref(n)))
        return list(ids[: min(n.value, MAX_PADS)])

    def info(self, pad):
        """A `PadInfo` for a connected pad, or None."""
        c = _CInfo()
        if not _check(_L.bk_gamepads_info(self._handle, _pad(pad), ctypes.byref(c))):
            return None
        return PadInfo(c)

    def button_down(self, pad, button):
        """Is this standard button held? False for a pad that is not connected."""
        return bool(_check(_L.bk_gamepads_button_down(self._handle, _pad(pad), _button(button))))

    def buttons(self, pad):
        """The standard buttons held, as a sorted list of button numbers."""
        mask = c_uint32()
        _check(_L.bk_gamepads_buttons(self._handle, _pad(pad), ctypes.byref(mask)))
        return [b for b in range(BUTTON_COUNT) if mask.value >> b & 1]

    def axis(self, pad, axis):
        """A standard axis after the deadzone: sticks -1..1 (y positive down), triggers 0..1; 0 for a pad that is not
        connected."""
        v = c_float()
        _check(_L.bk_gamepads_axis(self._handle, _pad(pad), _axis(axis), ctypes.byref(v)))
        return v.value

    def stick(self, pad, which):
        """A stick's position as ``(x, y)``: `which` is ``"left"`` or ``"right"``."""
        if which not in ("left", "right"):
            raise ValueError(f"which must be 'left' or 'right', not {which!r}")
        base = AXIS_LEFTX if which == "left" else AXIS_RIGHTX
        return self.axis(pad, base), self.axis(pad, base + 1)

    def raw_button(self, pad, index):
        """The device's own button `index` as of the last update (True/False), or None if it has no such button."""
        v = c_int32()
        found = _check(_L.bk_gamepads_raw_button(self._handle, _pad(pad), _u32(index, "index"), ctypes.byref(v)))
        return bool(v.value) if found else None

    def raw_axis(self, pad, index):
        """The device's own axis `index` (-1..1 over the range it declares), or None if it has no such axis."""
        v = c_float()
        found = _check(_L.bk_gamepads_raw_axis(self._handle, _pad(pad), _u32(index, "index"), ctypes.byref(v)))
        return v.value if found else None

    def raw_hat(self, pad, index):
        """The device's own hat `index` as a mask of ``HAT_*`` (0 when centred), or None if it has no such hat."""
        v = c_uint8()
        found = _check(_L.bk_gamepads_raw_hat(self._handle, _pad(pad), _u32(index, "index"), ctypes.byref(v)))
        return v.value if found else None

    def deadzone(self, pad):
        """A pad's ``(stick, trigger)`` deadzones, or None for a pad that is not connected."""
        s, t = c_float(), c_float()
        if not _check(_L.bk_gamepads_deadzone(self._handle, _pad(pad), ctypes.byref(s), ctypes.byref(t))):
            return None
        return s.value, t.value

    def set_deadzone(self, pad, stick=None, trigger=None):
        """Set a pad's deadzones (each at least 0 and less than 1; one left as None keeps its value). The stick
        deadzone is radial; both rescale what is outside them so values still reach 0 and 1 smoothly. Takes effect
        at the next update."""
        now = self.deadzone(pad)
        if now is None:
            raise BrightkilnError(f"no pad has the id {pad}")
        stick = now[0] if stick is None else _num(stick, "stick")
        trigger = now[1] if trigger is None else _num(trigger, "trigger")
        for v, name in ((stick, "stick"), (trigger, "trigger")):
            if not 0.0 <= v < 1.0:
                raise ValueError(f"the {name} deadzone must be at least 0 and less than 1, not {v}")
        _check(_L.bk_gamepads_set_deadzone(self._handle, pad, stick, trigger))

    def rumble(self, pad, low, high, ms):
        """Run the low- and high-frequency motors at `low` and `high` (0..1) for `ms` milliseconds; a new call
        replaces the old one, and ``rumble(pad, 0, 0, 0)`` stops. Returns False if the pad cannot rumble (yet)."""
        low, high = _num(low, "low"), _num(high, "high")
        for v, name in ((low, "low"), (high, "high")):
            if not 0.0 <= v <= 1.0:
                raise ValueError(f"{name} must be from 0 to 1, not {v}")
        code = _L.bk_gamepads_rumble(self._handle, _pad(pad), low, high, _u32(ms, "ms"))
        if code == _UNSUPPORTED:
            return False
        _check(code)
        return True

    def add_mappings(self, text):
        """Read a mapping text (brightkiln's own format, in the reference: ``pad 054c:09cc playstation`` and lines
        such as ``south = b1``) and use its entries from now on, for pads already connected and those that come later.
        Returns how many entries there were. An `InvalidInputError` (a ValueError) names the line if the text is wrong;
        then nothing changes."""
        if not isinstance(text, str):
            raise TypeError(f"text must be a string, not {type(text).__name__}")
        data, n = text.encode("utf-8"), c_uint32()
        code = _L.bk_gamepads_add_mappings(self._handle, data, len(data), ctypes.byref(n))
        if code == -4:
            e = InvalidInputError(_message())
            e.code, e.kind = code, "invalid"
            raise e
        _check(code)
        return n.value

    def mapping(self, pad):
        """A connected pad's mapping as mapping text (a whole entry, ready to edit and give to `add_mappings`), or
        None if no pad has that id."""
        n = c_size_t()
        if not _check(_L.bk_gamepads_mapping(self._handle, _pad(pad), None, 0, ctypes.byref(n))):
            return None
        buf = ctypes.create_string_buffer(max(n.value, 1))
        if not _check(_L.bk_gamepads_mapping(self._handle, pad, buf, n.value, ctypes.byref(n))):
            return None
        return buf.raw[: n.value].decode("utf-8")

    def add_virtual(self, name="virtual pad", kind="xbox"):
        """Add a virtual pad (a `VirtualPad`); it appears, with an ``ADDED`` event giving its pad id, at the next
        update. `kind` is ``"xbox"``, ``"playstation"``, ``"nintendo"`` or ``"unknown"``."""
        if not isinstance(name, str):
            raise TypeError(f"name must be a string, not {type(name).__name__}")
        if kind not in KINDS:
            raise ValueError(f"kind must be one of {', '.join(KINDS)}, not {kind!r}")
        data, v = name.encode("utf-8"), c_uint64()
        _check(_L.bk_gamepads_add_virtual(self._handle, data, len(data), KINDS[kind], ctypes.byref(v)))
        return VirtualPad(self, v.value, name)


class VirtualPad:
    """A pad the program plays (from `Gamepads.add_virtual`). Changes take effect at the next `Gamepads.update`, in
    the order they were made, so a press and release before an update both show."""

    def __init__(self, pads, handle, name):
        self._pads, self.handle, self.name = pads, handle, name

    def set_button(self, button, down):
        """Press (`down` true) or release a standard button."""
        _check(_L.bk_gamepads_virtual_button(self._pads._handle, self.handle, _button(button), 1 if down else 0))

    def press(self, button):
        """Press a standard button."""
        self.set_button(button, True)

    def release(self, button):
        """Release a standard button."""
        self.set_button(button, False)

    def set_axis(self, axis, value):
        """Move a standard axis: sticks take -1..1, triggers 0..1 (values outside are limited to the range)."""
        value = _num(value, "value")
        if value != value:
            raise ValueError("an axis value cannot be NaN")
        _check(_L.bk_gamepads_virtual_axis(self._pads._handle, self.handle, _axis(axis), value))

    def set_stick(self, which, x, y):
        """Move a stick: `which` is ``"left"`` or ``"right"``."""
        if which not in ("left", "right"):
            raise ValueError(f"which must be 'left' or 'right', not {which!r}")
        base = AXIS_LEFTX if which == "left" else AXIS_RIGHTX
        self.set_axis(base, x)
        self.set_axis(base + 1, y)

    @property
    def rumble(self):
        """The last rumble asked of this pad, as ``(low, high, ms)``, or None if none was."""
        lo, hi, ms = c_float(), c_float(), c_uint32()
        if not _check(_L.bk_gamepads_virtual_rumble(self._pads._handle, self.handle, ctypes.byref(lo), ctypes.byref(hi),
                                                    ctypes.byref(ms))):
            return None
        return lo.value, hi.value, ms.value

    def remove(self):
        """Unplug the pad: at the next update its held controls are released, then ``REMOVED`` follows."""
        _check(_L.bk_gamepads_remove_virtual(self._pads._handle, self.handle))

    def __repr__(self):
        return f"VirtualPad({self.name!r}, handle={self.handle})"
