"""Entities, components, systems and events: a thin layer over the C ECS API (``bk_ecs_*``).

    from brightkiln import ecs

    world = ecs.World()
    health = world.register("Health", [("hp", "i32"), ("max", "i32")])
    hero = world.spawn()
    world.add(hero, health, hp=10, max=10)
    world.set_transform(hero, ecs.Transform((100, 50)))

    def regen(world, ctx):
        for e in world.query(health):
            h = world.get(e, health)
            if h["hp"] < h["max"]:
                world.set(e, health, hp=h["hp"] + 1)

    schedule = ecs.Schedule()
    schedule.add("regen", regen)
    schedule.run(world, 1 / 60)

Entities are ints (0 means none). Components and events are named types with fields; the built-in ones are module
attributes (`Name`, `Transform2D`, ... and `Spawned`, `Destroyed`, ...). Wherever a component or event type is
wanted, its `ComponentType` / `EventType` or its name works. Field kinds are ``"bool"``, ``"i32"``, ``"u32"``,
``"f32"``, ``"vec2"`` (an ``(x, y)`` tuple), ``"color"`` (``(r, g, b, a)``), ``"entity"`` (an int, or ``None``),
``"enum"`` (an option name) and ``"text"`` (a ``str``). Floats cross as 32-bit floats. Bad input raises
``ValueError`` (wrong types ``TypeError``).
"""
import ctypes
import itertools
import re as _re
import weakref
from ctypes import CFUNCTYPE as _CFUNCTYPE
from ctypes import POINTER, Structure, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p

from . import BrightkilnError, _CBlitOptions, _L, _last_error
from . import SpriteSheet as _SpriteSheet
from . import data as _data
from ._paths import fspath as _fspath
from ._control import _check_cancel, _ctl
from . import Surface as _Surface

_INVALID, _IO = -4, -9
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle"}
_U32, _U64 = 2**32, 2**64
_I32_MIN, _I32_MAX = -(2**31), 2**31 - 1
_KINDS = ["bool", "i32", "u32", "f32", "vec2", "color", "entity", "enum", "text"]
_SIZE_MAX = 2**64 - 1 if ctypes.sizeof(c_size_t) == 8 else 2**32 - 1


class _V(Structure):
    _fields_ = [("x", c_float), ("y", c_float)]


class _Value(Structure):
    _fields_ = [("kind", c_uint32), ("i", c_int32), ("u", c_uint32), ("f", c_float), ("v", _V), ("color", c_uint32),
                ("entity", c_uint64), ("text", c_char_p), ("text_len", c_size_t)]


class _FieldDef(Structure):
    _fields_ = [("name", c_char_p), ("name_len", c_size_t), ("kind", c_uint32), ("options", c_char_p),
                ("options_len", c_size_t)]


class _TypeInfo(Structure):
    _fields_ = [("field_count", c_size_t), ("size", c_size_t), ("is_rust", c_uint32)]


class _FieldInfo(Structure):
    _fields_ = [("kind", c_uint32), ("option_count", c_uint32), ("offset", c_size_t)]


class _Since(Structure):
    _fields_ = [("component", c_uint32), ("tick", c_uint64)]


class _Query(Structure):
    _fields_ = [("with_", POINTER(c_uint32)), ("with_count", c_size_t), ("without", POINTER(c_uint32)),
                ("without_count", c_size_t), ("changed", POINTER(_Since)), ("changed_count", c_size_t),
                ("added", POINTER(_Since)), ("added_count", c_size_t)]


class _Cursor(Structure):
    _fields_ = [("next", c_uint64)]


class _Transform(Structure):
    _fields_ = [("pos", _V), ("angle", c_float), ("scale", _V)]


_RUN = _CFUNCTYPE(None, c_void_p, c_void_p, c_void_p)
_CMD = _CFUNCTYPE(None, c_void_p, c_void_p)
_RELEASE = _CFUNCTYPE(None, c_void_p)


class _System(Structure):
    _fields_ = [("user", c_void_p), ("run", _RUN), ("release", _RELEASE)]


class _CommandFn(Structure):
    _fields_ = [("user", c_void_p), ("run", _CMD), ("release", _RELEASE)]


_H, _P, _S, _U64P, _SZP, _U32P = c_void_p, c_void_p, c_size_t, POINTER(c_uint64), POINTER(c_size_t), POINTER(c_uint32)
_TXT = [c_void_p, c_size_t, _SZP]


class _MapOpts(Structure):
    _fields_ = [("unknown_fields", c_uint32), ("from_text", c_uint8)]


_sig = {
    "bk_ecs_entity_map_new": [POINTER(c_void_p)],
    "bk_ecs_entity_map_free": [_H],
    "bk_ecs_entity_map_insert": [_H, c_uint64, _U32P],
    "bk_ecs_entity_map_bind": [_H, c_uint32, c_uint64],
    "bk_ecs_entity_map_local": [_H, c_uint64, _U32P],
    "bk_ecs_entity_map_entity": [_H, c_uint32, _U64P],
    "bk_ecs_entity_map_len": [_H, _SZP],
    "bk_ecs_entity_map_entries": [_H, _U32P, _U64P, _S, _SZP],
    "bk_ecs_component_to_data": [_H, c_uint64, c_uint32, _H, _H, c_uint32, c_char_p, _S, _U32P],
    "bk_ecs_component_from_data": [_H, c_uint64, c_uint32, _H, c_uint32, _H, POINTER(_MapOpts)],
    "bk_ecs_world_new": [POINTER(c_void_p)],
    "bk_ecs_world_free": [_H],
    "bk_ecs_spawn": [_H, _U64P],
    "bk_ecs_alive": [_H, c_uint64],
    "bk_ecs_destroy": [_H, c_uint64],
    "bk_ecs_destroy_keep_children": [_H, c_uint64],
    "bk_ecs_len": [_H, _SZP],
    "bk_ecs_entities": [_H, _U64P, _S, _SZP],
    "bk_ecs_clear": [_H],
    "bk_ecs_tick": [_H, _U64P],
    "bk_ecs_advance_tick": [_H, _U64P],
    "bk_ecs_register": [_H, c_char_p, _S, POINTER(_FieldDef), _S, _U32P],
    "bk_ecs_component_named": [_H, c_char_p, _S, _U32P],
    "bk_ecs_component_ids": [_H, _U32P, _S, _SZP],
    "bk_ecs_component_info": [_H, c_uint32, POINTER(_TypeInfo)],
    "bk_ecs_component_name": [_H, c_uint32] + _TXT,
    "bk_ecs_component_field": [_H, c_uint32, c_uint32, POINTER(_FieldInfo)],
    "bk_ecs_component_field_name": [_H, c_uint32, c_uint32] + _TXT,
    "bk_ecs_component_option_name": [_H, c_uint32, c_uint32, c_uint32] + _TXT,
    "bk_ecs_components_of": [_H, c_uint64, _U32P, _S, _SZP],
    "bk_ecs_add_id": [_H, c_uint64, c_uint32],
    "bk_ecs_remove_id": [_H, c_uint64, c_uint32],
    "bk_ecs_has_id": [_H, c_uint64, c_uint32],
    "bk_ecs_get_field": [_H, c_uint64, c_uint32, c_uint32, POINTER(_Value)],
    "bk_ecs_get_text": [_H, c_uint64, c_uint32, c_uint32] + _TXT,
    "bk_ecs_set_field": [_H, c_uint64, c_uint32, c_uint32, POINTER(_Value)],
    "bk_ecs_bytes": [_H, c_uint64, c_uint32] + _TXT,
    "bk_ecs_set_bytes": [_H, c_uint64, c_uint32, c_char_p, _S],
    "bk_ecs_added_tick": [_H, c_uint64, c_uint32, _U64P],
    "bk_ecs_changed_tick": [_H, c_uint64, c_uint32, _U64P],
    "bk_ecs_query": [_H, POINTER(_Query), _U64P, _S, _SZP],
    "bk_ecs_register_event": [_H, c_char_p, _S, POINTER(_FieldDef), _S, _U32P],
    "bk_ecs_event_named": [_H, c_char_p, _S, _U32P],
    "bk_ecs_event_kinds": [_H, _U32P, _S, _SZP],
    "bk_ecs_event_info": [_H, c_uint32, POINTER(_TypeInfo)],
    "bk_ecs_event_name": [_H, c_uint32] + _TXT,
    "bk_ecs_event_field": [_H, c_uint32, c_uint32, POINTER(_FieldInfo)],
    "bk_ecs_event_field_name": [_H, c_uint32, c_uint32] + _TXT,
    "bk_ecs_event_option_name": [_H, c_uint32, c_uint32, c_uint32] + _TXT,
    "bk_ecs_send_event": [_H, c_uint32, POINTER(_Value), _S, _U64P],
    "bk_ecs_read_events": [_H, c_uint32, POINTER(_Cursor), _U64P, _S, _SZP],
    "bk_ecs_event_value": [_H, c_uint32, c_uint64, c_uint32, POINTER(_Value)],
    "bk_ecs_event_text": [_H, c_uint32, c_uint64, c_uint32] + _TXT,
    "bk_ecs_update_events": [_H],
    "bk_ecs_parent": [_H, c_uint64, _U64P],
    "bk_ecs_children": [_H, c_uint64, _U64P, _S, _SZP],
    "bk_ecs_child_count": [_H, c_uint64, _SZP],
    "bk_ecs_roots": [_H, _U64P, _S, _SZP],
    "bk_ecs_sibling_index": [_H, c_uint64, _SZP],
    "bk_ecs_descendants": [_H, c_uint64, _U64P, _S, _SZP],
    "bk_ecs_set_parent": [_H, c_uint64, c_uint64, _S],
    "bk_ecs_set_parent_keep_global": [_H, c_uint64, c_uint64, _S],
    "bk_ecs_get_transform": [_H, c_uint64, POINTER(_Transform)],
    "bk_ecs_set_transform": [_H, c_uint64, POINTER(_Transform)],
    "bk_ecs_get_global_transform": [_H, c_uint64, POINTER(_Transform)],
    "bk_ecs_propagate_transforms": [_H],
    "bk_ecs_transform_apply": [POINTER(_Transform), _V, POINTER(_V)],
    "bk_ecs_transform_compose": [POINTER(_Transform), POINTER(_Transform), POINTER(_Transform)],
    "bk_ecs_transform_local_of": [POINTER(_Transform), POINTER(_Transform), POINTER(_Transform)],
    "bk_ecs_world_to_text": [_H] + _TXT,
    "bk_ecs_world_load_text": [_H, c_char_p, _S, _U64P, _S, _SZP, _U32P],
    "bk_ecs_world_save": [_H, c_char_p, _S],
    "bk_ecs_world_load": [_H, c_char_p, _S, _U64P, _S, _SZP, _U32P],
    "bk_ecs_world_load_ctl": [_H, c_char_p, _S, _H, _U64P, _S, _SZP, _U32P],
    "bk_ecs_world_to_text_flat": [_H] + _TXT,
    "bk_ecs_world_text_error_position": [_U32P, _U32P],
    "bk_ecs_prefab_define": [_H, c_char_p, _S, c_uint64],
    "bk_ecs_prefab_instantiate": [_H, c_char_p, _S, c_uint64, _U64P],
    "bk_ecs_prefab_remove": [_H, c_char_p, _S],
    "bk_ecs_prefab_unlink": [_H, c_uint64],
    "bk_ecs_prefab_count": [_H, _SZP],
    "bk_ecs_prefab_name": [_H, _S] + _TXT,
    "bk_ecs_prefab_of": [_H, c_uint64] + _TXT,
    "bk_ecs_world_to_data": [_H, c_uint32, c_uint8, _H, c_uint32, c_char_p, _S, _U32P],
    "bk_ecs_world_write_data": [_H, c_uint32, c_uint8, _H] + _TXT,
    "bk_ecs_world_save_data": [_H, c_uint32, c_uint8, c_char_p, _S, _H],
    "bk_ecs_world_load_data": [_H, _H, c_uint32, POINTER(_MapOpts), _U64P, _S, _SZP],
    "bk_ecs_world_read_data": [_H, c_uint32, c_char_p, _S, _H, POINTER(_MapOpts), _U64P, _S, _SZP],
    "bk_ecs_world_load_data_file": [_H, c_uint32, c_char_p, _S, _H, POINTER(_MapOpts), _U64P, _S, _SZP],
    "bk_ecs_commands_new": [_H, POINTER(c_void_p)],
    "bk_ecs_commands_free": [_H],
    "bk_ecs_commands_len": [_H, _SZP],
    "bk_ecs_cmd_spawn": [_H, _U64P],
    "bk_ecs_cmd_destroy": [_H, c_uint64],
    "bk_ecs_cmd_destroy_keep_children": [_H, c_uint64],
    "bk_ecs_cmd_add_id": [_H, c_uint64, c_uint32],
    "bk_ecs_cmd_remove_id": [_H, c_uint64, c_uint32],
    "bk_ecs_cmd_set_field": [_H, c_uint64, c_uint32, c_uint32, POINTER(_Value)],
    "bk_ecs_cmd_set_parent": [_H, c_uint64, c_uint64, _S],
    "bk_ecs_cmd_send_event": [_H, c_uint32, POINTER(_Value), _S],
    "bk_ecs_cmd_push": [_H, POINTER(_CommandFn)],
    "bk_ecs_apply": [_H, _H],
    "bk_ecs_schedule_new": [POINTER(c_void_p)],
    "bk_ecs_schedule_free": [_H],
    "bk_ecs_schedule_add": [_H, c_char_p, _S, POINTER(_System)],
    "bk_ecs_schedule_add_before": [_H, c_char_p, _S, c_char_p, _S, POINTER(_System)],
    "bk_ecs_schedule_add_after": [_H, c_char_p, _S, c_char_p, _S, POINTER(_System)],
    "bk_ecs_schedule_remove": [_H, c_char_p, _S],
    "bk_ecs_schedule_contains": [_H, c_char_p, _S],
    "bk_ecs_schedule_len": [_H, _SZP],
    "bk_ecs_schedule_name": [_H, _S] + _TXT,
    "bk_ecs_schedule_last_run": [_H, c_char_p, _S, _U64P],
    "bk_ecs_schedule_run": [_H, _H, c_float],
    "bk_ecs_ctx_dt": [_H, POINTER(c_float)],
    "bk_ecs_ctx_ticks": [_H, _U64P, _U64P],
    "bk_ecs_ctx_commands": [_H, POINTER(c_void_p)],
    "bk_ecs_ctx_read_events": [_H, c_uint32, _U64P, _S, _SZP],
}


class _Body(Structure):
    _fields_ = [("body", c_uint32), ("entity", c_uint64)]


class _Velocity(Structure):
    _fields_ = [("linear", _V), ("angular", c_float)]


class _Sprite(Structure):
    _fields_ = [("image", c_uint32), ("frame", c_uint32), ("pivot", _V), ("tint", c_uint32), ("flip_x", c_int32),
                ("flip_y", c_int32), ("z", c_int32), ("visible", c_int32)]


class _Collider(Structure):
    _fields_ = [("shape", c_uint32), ("size", _V), ("offset", _V), ("kind", c_uint32), ("density", c_float),
                ("mass", c_float), ("restitution", c_float), ("friction", c_float), ("gravity_scale", c_float),
                ("layer", c_uint32), ("mask", c_uint32), ("sensor", c_int32)]


class _CameraFollow(Structure):
    _fields_ = [("offset", _V), ("priority", c_int32), ("active", c_int32)]


class _SpriteDraw(Structure):
    _fields_ = [("entity", c_uint64), ("image", c_uint32), ("frame", c_uint32), ("z", c_int32), ("pos", _V),
                ("opts", _CBlitOptions)]


class _SpriteImage(Structure):
    _fields_ = [("key", c_uint32), ("image", c_void_p), ("sheet", c_void_p)]


_FP = POINTER(c_float)
_sig.update({
    "bk_ecs_integrate_velocity": [_H, c_float],
    "bk_ecs_velocity_system": [POINTER(_System)],
    "bk_ecs_propagate_system": [POINTER(_System)],
    "bk_ecs_physics_sync_new": [_H, POINTER(c_void_p)],
    "bk_ecs_physics_sync_free": [_H],
    "bk_ecs_physics_sync_system": [_H, POINTER(_System)],
    "bk_ecs_physics_sync_push": [_H, _H],
    "bk_ecs_physics_sync_step": [_H, c_float, _U32P],
    "bk_ecs_physics_sync_pull": [_H, _H],
    "bk_ecs_physics_sync_update": [_H, _H, c_float],
    "bk_ecs_physics_sync_entity_of": [_H, c_uint32, _U64P],
    "bk_ecs_physics_sync_bodies": [_H, POINTER(_Body), _S, _SZP],
    "bk_ecs_anim_sync_new": [POINTER(c_void_p)],
    "bk_ecs_anim_sync_free": [_H],
    "bk_ecs_anim_sync_system": [_H, POINTER(_System)],
    "bk_ecs_anim_sync_add_clip": [_H, c_char_p, _S, _P],
    "bk_ecs_anim_sync_remove_clip": [_H, c_char_p, _S],
    "bk_ecs_anim_sync_clip": [_H, c_char_p, _S, POINTER(c_void_p)],
    "bk_ecs_anim_sync_clip_count": [_H, _SZP],
    "bk_ecs_anim_sync_clip_name": [_H, _S] + _TXT,
    "bk_ecs_anim_sync_update": [_H, _H, c_float],
    "bk_ecs_emitter_sync_new": [_H, POINTER(c_void_p)],
    "bk_ecs_emitter_sync_free": [_H],
    "bk_ecs_emitter_sync_system": [_H, POINTER(_System)],
    "bk_ecs_emitter_sync_add_preset": [_H, c_char_p, _S, _P],
    "bk_ecs_emitter_sync_remove_preset": [_H, c_char_p, _S],
    "bk_ecs_emitter_sync_preset": [_H, c_char_p, _S, _P],
    "bk_ecs_emitter_sync_preset_count": [_H, _SZP],
    "bk_ecs_emitter_sync_preset_name": [_H, _S] + _TXT,
    "bk_ecs_emitter_sync_entity_of": [_H, c_uint32, _U64P],
    "bk_ecs_emitter_sync_update": [_H, _H, c_float],
    "bk_ecs_camera_sync_new": [_H, POINTER(c_void_p)],
    "bk_ecs_camera_sync_free": [_H],
    "bk_ecs_camera_sync_system": [_H, POINTER(_System)],
    "bk_ecs_camera_sync_update": [_H, _H, c_float, _U64P],
    "bk_ecs_camera_target": [_H, _U64P],
    "bk_ecs_sprite_draws": [_H, POINTER(_SpriteDraw), _S, _SZP],
    "bk_ecs_place_sprite": [POINTER(_SpriteDraw), c_uint32, c_uint32, _P, _H, _FP, _FP, POINTER(_CBlitOptions)],
    "bk_ecs_draw_sprites": [_H, POINTER(_SpriteDraw), _S, _H, POINTER(_SpriteImage), _S],
    "bk_ecs_inspector_new": [_H, c_uint64, POINTER(c_void_p)],
    "bk_ecs_inspector_free": [_H],
    "bk_ecs_inspector_entity": [_H, _U64P],
    "bk_ecs_inspector_set_entity": [_H, c_uint64],
    "bk_ecs_inspector_source": [_H, c_void_p],
    "bk_ecs_outliner_source": [_H, c_void_p],
    "bk_ecs_get_velocity": [_H, c_uint64, POINTER(_Velocity)],
    "bk_ecs_set_velocity": [_H, c_uint64, POINTER(_Velocity)],
    "bk_ecs_sprite_init": [POINTER(_Sprite), c_uint32],
    "bk_ecs_get_sprite": [_H, c_uint64, POINTER(_Sprite)],
    "bk_ecs_set_sprite": [_H, c_uint64, POINTER(_Sprite)],
    "bk_ecs_collider_init": [POINTER(_Collider)],
    "bk_ecs_collider_rect": [POINTER(_Collider), c_uint32, c_float, c_float],
    "bk_ecs_collider_circle": [POINTER(_Collider), c_uint32, c_float],
    "bk_ecs_get_collider": [_H, c_uint64, POINTER(_Collider)],
    "bk_ecs_set_collider": [_H, c_uint64, POINTER(_Collider)],
    "bk_ecs_camera_follow_init": [POINTER(_CameraFollow)],
    "bk_ecs_get_camera_follow": [_H, c_uint64, POINTER(_CameraFollow)],
    "bk_ecs_set_camera_follow": [_H, c_uint64, POINTER(_CameraFollow)],
    "bk_ecs_get_body": [_H, c_uint64, _U32P],
    "bk_ecs_get_name": [_H, c_uint64] + _TXT,
    "bk_ecs_set_name": [_H, c_uint64, c_char_p, _S],
})
if hasattr(_L, "bk_ecs_draw_sprites_gpu"):
    _sig["bk_ecs_draw_sprites_gpu"] = [_H, POINTER(_SpriteDraw), _S, _H, POINTER(_SpriteImage), _S]
for _n, _a in _sig.items():
    _f = getattr(_L, _n)
    _f.restype, _f.argtypes = c_int32, _a
for _n in ("bk_ecs_world_live_handles", "bk_ecs_schedule_live_handles", "bk_ecs_commands_live_handles",
           "bk_ecs_physics_sync_live_handles", "bk_ecs_anim_sync_live_handles", "bk_ecs_emitter_sync_live_handles",
           "bk_ecs_camera_sync_live_handles", "bk_ecs_inspector_live_handles", "bk_ecs_entity_map_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []


class WorldTextError(BrightkilnError, ValueError):
    """World text that could not be read: `line` and `column` (1-based, in characters; column 0 when unknown) and
    `message` say where and why; ``str(e)`` is ``line 3, column 9: msg`` (``line 3: msg`` without a column)."""

    def __init__(self, line, message, column=0):
        super().__init__(f"line {line}, column {column}: {message}" if column else f"line {line}: {message}")
        self.line = line
        self.column = column
        self.message = message


def _check(code):
    _check_cancel(code)
    if code == _INVALID:
        raise ValueError(_last_error())
    if code == _IO:
        raise OSError(_last_error())
    if code < 0:
        raise BrightkilnError(f"brightkiln: {_ERR_NAMES.get(code, 'error')} (code {code}): {_last_error()}")
    return code


# Exceptions raised in callbacks (they must not cross C): re-raised once the outermost call returns.
_errors = []


def _fail(e):
    _errors.append(e)


def _reraise():
    if _errors:
        e = _errors[0]
        _errors.clear()
        raise e


def _b(s, name):
    if not isinstance(s, str):
        raise TypeError(f"{name} must be a str, not {type(s).__name__}")
    return s.encode("utf-8")


def _int(v, name, lo, hi):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not lo <= v <= hi:
        raise ValueError(f"{name} must be {lo} to {hi}, not {v}")
    return v


def _ent(v, name="entity"):
    return _int(v, name, 0, _U64 - 1)


def _num(v, name):
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, not {type(v).__name__}")
    return float(v)


def _pair(p, name):
    try:
        x, y = p
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be an (x, y) pair, not {p!r}") from None
    return _V(_num(x, name), _num(y, name))


def _tup(v):
    return (v.x, v.y)


def _text_out(fn, *args):
    n = c_size_t()
    _check(fn(*args, None, 0, ctypes.byref(n)))
    while True:
        buf = ctypes.create_string_buffer(max(n.value, 1))
        want = n.value
        _check(fn(*args, buf, want, ctypes.byref(n)))
        if n.value <= want:
            return buf.raw[:n.value]


def _list(fn, ctype, *args):
    n = c_size_t()
    _check(fn(*args, None, 0, ctypes.byref(n)))
    while True:
        cap = n.value
        arr = (ctype * max(cap, 1))()
        _check(fn(*args, arr, cap, ctypes.byref(n)))
        if n.value <= cap:
            return list(arr[:n.value])


def _opt(e):
    return None if e == 0 else e


class ComponentType:
    """A component type: its `id` in a world and its `name`. The built-in types are the same in every world; one
    returned by `World.register` names a component of that world."""

    def __init__(self, id, name):
        self.id = id
        self.name = name

    def __eq__(self, o):
        return isinstance(o, ComponentType) and (o.id, o.name) == (self.id, self.name)

    def __hash__(self):
        return hash(("component", self.id, self.name))

    def __repr__(self):
        return f"ComponentType({self.id}, {self.name!r})"


class EventType:
    """An event kind: its `id` in a world and its `name` (like `ComponentType`)."""

    def __init__(self, id, name):
        self.id = id
        self.name = name

    def __eq__(self, o):
        return isinstance(o, EventType) and (o.id, o.name) == (self.id, self.name)

    def __hash__(self):
        return hash(("event", self.id, self.name))

    def __repr__(self):
        return f"EventType({self.id}, {self.name!r})"


Name = ComponentType(1, "Name")
Transform2D = ComponentType(2, "Transform2D")
GlobalTransform2D = ComponentType(3, "GlobalTransform2D")
Velocity = ComponentType(4, "Velocity")
Sprite = ComponentType(5, "Sprite")
SpriteAnim = ComponentType(6, "SpriteAnim")
Body = ComponentType(7, "Body")
Collider = ComponentType(8, "Collider")
Emitter = ComponentType(9, "Emitter")
CameraFollow = ComponentType(10, "CameraFollow")
Spawned = EventType(1, "Spawned")
Destroyed = EventType(2, "Destroyed")
ComponentAdded = EventType(3, "ComponentAdded")
ComponentRemoved = EventType(4, "ComponentRemoved")
Contact = EventType(5, "Contact")
AnimFinished = EventType(6, "AnimFinished")


class EventCursor:
    """Where a reader is in the events of one kind (`World.read_events`): `next` is the sequence number it reads
    from next (0 at first: every event still kept)."""

    def __init__(self, next=0):
        self.next = _ent(next, "next")

    def __repr__(self):
        return f"EventCursor({self.next})"


class Transform:
    """A 2D transform: `scale` (x, y) applies first, then `angle` (degrees, clockwise on screen), then the move to
    `pos` (x, y). The math runs in the library, in 32-bit floats, so it matches Rust and C exactly."""

    def __init__(self, pos=(0.0, 0.0), angle=0.0, scale=(1.0, 1.0)):
        self.pos = _tup(_pair(pos, "pos"))
        self.angle = _num(angle, "angle")
        self.scale = _tup(_pair(scale, "scale"))

    def _c(self):
        return _Transform(_pair(self.pos, "pos"), _num(self.angle, "angle"), _pair(self.scale, "scale"))

    @staticmethod
    def _from(t):
        return Transform(_tup(t.pos), t.angle, _tup(t.scale))

    def apply(self, point):
        """The world position of local `point` under this (world) transform."""
        o = _V()
        _check(_L.bk_ecs_transform_apply(ctypes.byref(self._c()), _pair(point, "point"), ctypes.byref(o)))
        return _tup(o)

    def compose(self, local):
        """The world transform of a child with transform `local` under this (world) transform."""
        o = _Transform()
        _check(_L.bk_ecs_transform_compose(ctypes.byref(self._c()), ctypes.byref(_tf(local)), ctypes.byref(o)))
        return Transform._from(o)

    def local_of(self, world_transform):
        """The local transform that puts a child at `world_transform` under this (world) transform."""
        o = _Transform()
        _check(_L.bk_ecs_transform_local_of(ctypes.byref(self._c()), ctypes.byref(_tf(world_transform)),
                                            ctypes.byref(o)))
        return Transform._from(o)

    def __eq__(self, o):
        return isinstance(o, Transform) and (o.pos, o.angle, o.scale) == (self.pos, self.angle, self.scale)

    def __repr__(self):
        return f"Transform({self.pos}, {self.angle}, {self.scale})"


_SHAPES = ("rect", "circle", "segment")
_BODY_KINDS = ("static", "kinematic", "dynamic")


def _choice_of(v, name, names):
    if v not in names:
        raise ValueError(f"{name} must be one of {', '.join(map(repr, names))}, not {v!r}")
    return names.index(v)


def _color32(c, name):
    try:
        parts = tuple(c)
    except TypeError:
        raise TypeError(f"{name} must be an (r, g, b, a) sequence") from None
    if len(parts) != 4 or any(isinstance(x, bool) or not isinstance(x, int) or not 0 <= x <= 255 for x in parts):
        raise ValueError(f"{name} must be four ints 0 to 255")
    r, g, b, a = parts
    return (r << 24) | (g << 16) | (b << 8) | a


def _bool(v, name):
    if not isinstance(v, bool):
        raise TypeError(f"{name} must be a bool, not {type(v).__name__}")
    return int(v)


class _ComponentValue:
    """A built-in component's fields as attributes (the names and values `World.get` gives), made with keywords;
    those left out take the C API's defaults."""

    _fields = ()

    def __init__(self, **kw):
        for k, v in self._from_c(self._default_c()).items():
            setattr(self, k, v)
        for k, v in kw.items():
            if k not in self._fields:
                raise TypeError(f"{type(self).__name__} has no field {k!r} (fields: {', '.join(self._fields)})")
            setattr(self, k, v)
        self._c()  # check them now

    @classmethod
    def _of(cls, c):
        return cls(**cls._from_c(c))

    def __eq__(self, o):
        return type(o) is type(self) and all(getattr(o, k) == getattr(self, k) for k in self._fields)

    __hash__ = None

    def __repr__(self):
        return f"{type(self).__name__}({', '.join(f'{k}={getattr(self, k)!r}' for k in self._fields)})"


class VelocityValue(_ComponentValue):
    """The fields of a `Velocity`: `linear` (units per second, an (x, y) pair) and `angular` (degrees per second,
    clockwise on screen). For `World.velocity` and `World.set_velocity`."""

    _fields = ("linear", "angular")

    @staticmethod
    def _default_c():
        return _Velocity()

    @staticmethod
    def _from_c(c):
        return {"linear": _tup(c.linear), "angular": c.angular}

    def _c(self):
        return _Velocity(_pair(self.linear, "linear"), _num(self.angular, "angular"))


class SpriteValue(_ComponentValue):
    """The fields of a `Sprite`: `image` (the app's key for a picture), `frame`, `pivot` (x, y), `tint`
    (r, g, b, a), `flip_x`, `flip_y`, `z` (lower drawn first) and `visible`; defaults from `bk_ecs_sprite_init`."""

    _fields = ("image", "frame", "pivot", "tint", "flip_x", "flip_y", "z", "visible")

    def __init__(self, image=0, **kw):
        self._image = _int(image, "image", 0, _U32 - 1)
        super().__init__(image=image, **kw)

    def _default_c(self):
        c = _Sprite()
        _check(_L.bk_ecs_sprite_init(ctypes.byref(c), self._image))
        return c

    @staticmethod
    def _from_c(c):
        t = c.tint
        return {"image": c.image, "frame": c.frame, "pivot": _tup(c.pivot),
                "tint": (t >> 24 & 255, t >> 16 & 255, t >> 8 & 255, t & 255), "flip_x": bool(c.flip_x),
                "flip_y": bool(c.flip_y), "z": c.z, "visible": bool(c.visible)}

    def _c(self):
        return _Sprite(_int(self.image, "image", 0, _U32 - 1), _int(self.frame, "frame", 0, _U32 - 1),
                       _pair(self.pivot, "pivot"), _color32(self.tint, "tint"), _bool(self.flip_x, "flip_x"),
                       _bool(self.flip_y, "flip_y"), _int(self.z, "z", _I32_MIN, _I32_MAX),
                       _bool(self.visible, "visible"))


class ColliderValue(_ComponentValue):
    """The fields of a `Collider`: `shape` (``"rect"``, ``"circle"`` or ``"segment"``), `size` and `offset` (x, y),
    `kind` (``"static"``, ``"kinematic"`` or ``"dynamic"``), `density`, `mass`, `restitution`, `friction`,
    `gravity_scale`, `layer`, `mask` and `sensor`; defaults from `bk_ecs_collider_init`. `rect` and `circle` make
    the usual ones."""

    _fields = ("shape", "size", "offset", "kind", "density", "mass", "restitution", "friction", "gravity_scale",
               "layer", "mask", "sensor")

    @staticmethod
    def _default_c():
        c = _Collider()
        _check(_L.bk_ecs_collider_init(ctypes.byref(c)))
        return c

    @classmethod
    def rect(cls, kind, width, height, **kw):
        """A `kind` rectangle `width` by `height`, other fields default (or as given)."""
        c = _Collider()
        _check(_L.bk_ecs_collider_rect(ctypes.byref(c), _choice_of(kind, "kind", _BODY_KINDS),
                                       _num(width, "width"), _num(height, "height")))
        return cls(**{**cls._from_c(c), **kw})

    @classmethod
    def circle(cls, kind, radius, **kw):
        """A `kind` circle of radius `radius`, other fields default (or as given)."""
        c = _Collider()
        _check(_L.bk_ecs_collider_circle(ctypes.byref(c), _choice_of(kind, "kind", _BODY_KINDS),
                                         _num(radius, "radius")))
        return cls(**{**cls._from_c(c), **kw})

    @staticmethod
    def _from_c(c):
        return {"shape": _SHAPES[c.shape] if c.shape < len(_SHAPES) else c.shape, "size": _tup(c.size),
                "offset": _tup(c.offset), "kind": _BODY_KINDS[c.kind] if c.kind < len(_BODY_KINDS) else c.kind,
                "density": c.density, "mass": c.mass, "restitution": c.restitution, "friction": c.friction,
                "gravity_scale": c.gravity_scale, "layer": c.layer, "mask": c.mask, "sensor": bool(c.sensor)}

    def _c(self):
        return _Collider(_choice_of(self.shape, "shape", _SHAPES), _pair(self.size, "size"),
                         _pair(self.offset, "offset"), _choice_of(self.kind, "kind", _BODY_KINDS),
                         _num(self.density, "density"), _num(self.mass, "mass"), _num(self.restitution, "restitution"),
                         _num(self.friction, "friction"), _num(self.gravity_scale, "gravity_scale"),
                         _int(self.layer, "layer", 0, _U32 - 1), _int(self.mask, "mask", 0, _U32 - 1),
                         _bool(self.sensor, "sensor"))


class CameraFollowValue(_ComponentValue):
    """The fields of a `CameraFollow`: `offset` (x, y: where the camera looks from the entity), `priority` (of the
    active follows, the highest wins) and `active`; defaults from `bk_ecs_camera_follow_init`."""

    _fields = ("offset", "priority", "active")

    @staticmethod
    def _default_c():
        c = _CameraFollow()
        _check(_L.bk_ecs_camera_follow_init(ctypes.byref(c)))
        return c

    @staticmethod
    def _from_c(c):
        return {"offset": _tup(c.offset), "priority": c.priority, "active": bool(c.active)}

    def _c(self):
        return _CameraFollow(_pair(self.offset, "offset"), _int(self.priority, "priority", _I32_MIN, _I32_MAX),
                             _bool(self.active, "active"))


def _value(v, cls, name):
    if not isinstance(v, cls):
        raise TypeError(f"{name} must be a {cls.__name__}, not {type(v).__name__}")
    return v._c()


def _tf(t, name="transform"):
    if not isinstance(t, Transform):
        raise TypeError(f"{name} must be a Transform, not {type(t).__name__}")
    return t._c()


def _field_defs(fields):
    if isinstance(fields, (str, bytes)):
        raise TypeError("fields must be a list of (name, kind) pairs")
    defs, keep = [], []
    for f in fields:
        if not isinstance(f, (tuple, list)) or len(f) not in (2, 3):
            raise TypeError(f"a field must be (name, kind) or (name, 'enum', options), not {f!r}")
        name = _b(f[0], "a field name")
        kind = f[1]
        if kind not in _KINDS:
            raise ValueError(f"unknown field kind {kind!r} (one of {', '.join(_KINDS)})")
        opts = b""
        if kind == "enum":
            if len(f) != 3 or isinstance(f[2], str):
                raise TypeError(f"an enum field is (name, 'enum', [option names]), not {f!r}")
            opts = b"\n".join(_b(o, "an option name") for o in f[2])
        elif len(f) == 3:
            raise ValueError(f"only enum fields take options: {f!r}")
        keep += [name, opts]
        defs.append(_FieldDef(name, len(name), _KINDS.index(kind), opts, len(opts)))
    return (_FieldDef * max(len(defs), 1))(*defs), len(defs), keep


class _Layout:
    """A type's fields as the world gives them: [(name, kind, options)] plus an index by name."""

    def __init__(self, name, fields):
        self.name = name
        self.fields = fields
        self.index = {f[0]: i for i, f in enumerate(fields)}

    def spec(self):
        return [(n, k, list(o)) if k == "enum" else (n, k) for n, k, o in self.fields]


def _to_c(kind, options, v, name):
    """A Python value as a _Value for a field of `kind` (and something to keep alive for the call)."""
    c = _Value(kind=_KINDS.index(kind))
    keep = None
    if kind == "bool":
        if not isinstance(v, bool):
            raise TypeError(f"{name} must be a bool, not {type(v).__name__}")
        c.i = int(v)
    elif kind == "i32":
        c.i = _int(v, name, _I32_MIN, _I32_MAX)
    elif kind == "u32":
        c.u = _int(v, name, 0, _U32 - 1)
    elif kind == "f32":
        c.f = _num(v, name)
    elif kind == "vec2":
        c.v = _pair(v, name)
    elif kind == "color":
        if not isinstance(v, (tuple, list)) or len(v) not in (3, 4):
            raise TypeError(f"{name} must be an (r, g, b[, a]) tuple, not {v!r}")
        r, g, b, a = (list(v) + [255])[:4]
        r, g, b, a = (_int(x, name, 0, 255) for x in (r, g, b, a))
        c.color = r << 24 | g << 16 | b << 8 | a
    elif kind == "entity":
        c.entity = 0 if v is None else _ent(v, name)
    elif kind == "enum":
        if isinstance(v, str):
            if v not in options:
                raise ValueError(f"{name}: {v!r} is not one of {', '.join(options)}")
            c.u = options.index(v)
        else:
            c.u = _int(v, name, 0, len(options) - 1)
    else:
        keep = _b(v, name)
        c.text, c.text_len = keep, len(keep)
    return c, keep


def _from_c(kind, options, c, text):
    if kind == "bool":
        return bool(c.i)
    if kind == "i32":
        return c.i
    if kind in ("u32",):
        return c.u
    if kind == "f32":
        return c.f
    if kind == "vec2":
        return _tup(c.v)
    if kind == "color":
        x = c.color
        return (x >> 24 & 255, x >> 16 & 255, x >> 8 & 255, x & 255)
    if kind == "entity":
        return _opt(c.entity)
    if kind == "enum":
        return options[c.u] if c.u < len(options) else c.u
    return text().decode("utf-8")


_WORLDS = weakref.WeakValueDictionary()
_keep = {}
_next_user = itertools.count(1)


@_RELEASE
def _release_cb(user):
    _keep.pop(user, None)


@_RUN
def _system_cb(user, world, ctx):
    try:
        fn = _keep[user]
        w = _WORLDS[world]
        c = SystemCtx(ctx, w)
        try:
            fn(w, c)
        finally:
            c._h = None
            if c._cmds is not None:
                c._cmds._h = None
    except BaseException as e:  # noqa: BLE001 - must not cross C
        _fail(e)


@_CMD
def _command_cb(user, world):
    try:
        _keep[user](_WORLDS[world])
    except BaseException as e:  # noqa: BLE001
        _fail(e)


def _keep_fn(fn, what):
    if not callable(fn):
        raise TypeError(f"{what} must be callable, not {type(fn).__name__}")
    user = next(_next_user)
    _keep[user] = fn
    return user


class World:
    """Entities and their components, events and hierarchy (`brightkiln.ecs.World`). Use it as a context manager,
    or `close` it, to free it at once."""

    def __init__(self):
        h = c_void_p()
        _check(_L.bk_ecs_world_new(ctypes.byref(h)))
        self._h = h.value
        self._layouts = {}
        _WORLDS[self._h] = self

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the world is closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless."""
        if self._h is not None:
            _check(_L.bk_ecs_world_free(self._h))
            _WORLDS.pop(self._h, None)
            self._h = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 (nothing to do about it at exit)
            pass

    @staticmethod
    def live_handles():
        """How many native world handles are open (for finding leaks)."""
        return _L.bk_ecs_world_live_handles()

    # components as data

    def component_to_data(self, entity, component, map=None):
        """`entity`'s `component` as plain objects: a dict of its fields in order (vec2 as ``[x, y]``, color as
        ``"#rrggbbaa"``, enums by option name, entity fields as their number in `map` (an `ecs.EntityMap`; None:
        an empty one), or None)."""
        id, _ = self._type(component, False)
        with _data.Document() as doc:
            n = c_uint32()
            _data._check(_L.bk_ecs_component_to_data(self._handle, _ent(entity), id, _emap(map), doc._handle, 0,
                                                     None, 0, ctypes.byref(n)))
            return doc.to_python()

    def component_to_node(self, entity, component, parent, key=None, map=None):
        """Writes `entity`'s `component` (as `component_to_data`) into a data document and returns its
        `data.Node`: added to `parent` (a Node: an array or element, or an object with `key`), or as the new root
        when `parent` is a `data.Document`."""
        id, _ = self._type(component, False)
        if isinstance(parent, _data.Document):
            doc, pid = parent, 0
        elif isinstance(parent, _data.Node):
            doc, pid = parent.document, parent.id
        else:
            raise TypeError(f"parent must be a data.Node or a data.Document, not {type(parent).__name__}")
        k = None if key is None else _data._text_arg(key, "key")
        n = c_uint32()
        _data._check(_L.bk_ecs_component_to_data(self._handle, _ent(entity), id, _emap(map), doc._handle, pid, k,
                                                 0 if k is None else len(k), ctypes.byref(n)))
        return _data.Node(doc, n.value)

    def component_from_data(self, entity, component, src, map=None, *, unknown_fields=None, from_text=None,
                            lenient=False, strict=False):
        """Sets `entity`'s `component` from data: `src` is a `data.Node`, a `data.Document` (its root) or plain
        objects (a dict of fields, or a `data.Element`). Adds the component if missing; fields left out keep their
        values; nothing is set unless every field reads. Entity numbers are looked up in `map` (None: an empty one);
        null clears an entity field. Errors raise `data.DataError` with the position (for Nodes) and field path.
        The mapping keywords are those of `data.from_data`."""
        id, _ = self._type(component, False)
        uf, ft = _data._map_opts(dict(unknown_fields=unknown_fields, from_text=from_text, lenient=lenient,
                                      strict=strict))
        opts = _MapOpts(1 if uf else 0, 1 if ft else 0)
        if isinstance(src, _data.Node):
            self._from_node(entity, id, src.document, src.id, map, opts)
        elif isinstance(src, _data.Document):
            self._from_node(entity, id, src, src.root.id, map, opts)
        else:
            with _data.Document(src) as doc:
                try:
                    self._from_node(entity, id, doc, doc.root.id, map, opts)
                except _data.DataError as e:  # plain objects have no place: drop the transfer's byte offset
                    raise _data.DataError(e.message, path=e.path) from None

    def _from_node(self, entity, id, doc, node, map, opts):
        _data._check(_L.bk_ecs_component_from_data(self._handle, _ent(entity), id, doc._handle, node, _emap(map),
                                                   ctypes.byref(opts)))

    # entities

    def spawn(self):
        """Make an entity (no components, last among the roots) and return it."""
        e = c_uint64()
        _check(_L.bk_ecs_spawn(self._handle, ctypes.byref(e)))
        return e.value

    def alive(self, entity):
        """Whether `entity` is alive."""
        return bool(_check(_L.bk_ecs_alive(self._handle, _ent(entity))))

    def destroy(self, entity):
        """Destroy `entity` and its descendants; False if it was not alive."""
        return bool(_check(_L.bk_ecs_destroy(self._handle, _ent(entity))))

    def destroy_keep_children(self, entity):
        """Destroy `entity` only: its children move to its parent (or the roots) where it was, keeping their place
        in the world. False if it was not alive."""
        return bool(_check(_L.bk_ecs_destroy_keep_children(self._handle, _ent(entity))))

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_ecs_len(self._handle, ctypes.byref(n)))
        return n.value

    def entities(self):
        """The live entities, by slot index."""
        return _list(_L.bk_ecs_entities, c_uint64, self._handle)

    def clear(self):
        """Destroy every entity."""
        _check(_L.bk_ecs_clear(self._handle))

    @property
    def tick(self):
        """The current tick (it starts at 1); changes are stamped with it."""
        t = c_uint64()
        _check(_L.bk_ecs_tick(self._handle, ctypes.byref(t)))
        return t.value

    def advance_tick(self):
        """Advance the tick by one and return the new one."""
        t = c_uint64()
        _check(_L.bk_ecs_advance_tick(self._handle, ctypes.byref(t)))
        return t.value

    # types

    def _layout(self, event, id):
        key = (event, id)
        lay = self._layouts.get(key)
        if lay is None:
            p = "bk_ecs_event" if event else "bk_ecs_component"
            info = _TypeInfo()
            _check(getattr(_L, p + "_info")(self._handle, id, ctypes.byref(info)))
            name = _text_out(getattr(_L, p + "_name"), self._handle, id).decode()
            fields = []
            for i in range(info.field_count):
                fi = _FieldInfo()
                _check(getattr(_L, p + "_field")(self._handle, id, i, ctypes.byref(fi)))
                fname = _text_out(getattr(_L, p + "_field_name"), self._handle, id, i).decode()
                opts = tuple(_text_out(getattr(_L, p + "_option_name"), self._handle, id, i, k).decode()
                             for k in range(fi.option_count))
                fields.append((fname, _KINDS[fi.kind], opts))
            lay = _Layout(name, fields)
            self._layouts[key] = lay
        return lay

    def _type(self, t, event):
        cls, what = (EventType, "event type") if event else (ComponentType, "component")
        if isinstance(t, str):
            found = (self.event_type if event else self.component)(t)
            if found is None:
                raise ValueError(f"no {what} named {t!r}")
            t = found
        if not isinstance(t, cls):
            raise TypeError(f"expected a {cls.__name__} or a name, not {type(t).__name__}")
        try:
            lay = self._layout(event, t.id)
        except ValueError:
            raise ValueError(f"this world has no {what} {t!r}") from None
        if lay.name != t.name:
            raise ValueError(f"{t!r} is not this world's {what} {t.id} ({lay.name!r})")
        return t.id, lay

    def _register(self, event, name, fields):
        arr, n, keep = _field_defs(fields)
        nb = _b(name, "name")
        id = c_uint32()
        fn = _L.bk_ecs_register_event if event else _L.bk_ecs_register
        _check(fn(self._handle, nb, len(nb), arr, n, ctypes.byref(id)))
        del keep
        return (EventType if event else ComponentType)(id.value, name)

    def register(self, name, fields):
        """Register a component named `name` with `fields`, a list of ``(name, kind)`` pairs (``(name, "enum",
        [option names])`` for an enum), and return its `ComponentType`."""
        return self._register(False, name, fields)

    def component(self, name):
        """The component named `name`, or None."""
        nb = _b(name, "name")
        id = c_uint32()
        if _check(_L.bk_ecs_component_named(self._handle, nb, len(nb), ctypes.byref(id))):
            return ComponentType(id.value, name)
        return None

    def components(self):
        """Every component type, in id order (the built-ins first)."""
        return [ComponentType(i, self._layout(False, i).name)
                for i in _list(_L.bk_ecs_component_ids, c_uint32, self._handle)]

    def fields(self, type):
        """The fields of a component or event type, as `register` takes them."""
        return self._type(type, isinstance(type, EventType))[1].spec()

    def components_of(self, entity):
        """The components `entity` has, in id order."""
        return [ComponentType(i, self._layout(False, i).name)
                for i in _list(_L.bk_ecs_components_of, c_uint32, self._handle, _ent(entity))]

    # component data

    def _field(self, lay, field):
        if not isinstance(field, str):
            raise TypeError(f"a field name must be a str, not {type(field).__name__}")
        i = lay.index.get(field)
        if i is None:
            raise ValueError(f"{lay.name} has no field {field!r}")
        return i

    def has(self, entity, component):
        """Whether `entity` is alive and has `component`."""
        id, _ = self._type(component, False)
        return bool(_check(_L.bk_ecs_has_id(self._handle, _ent(entity), id)))

    def add(self, entity, component, **fields):
        """Give `entity` `component` (with default fields if it had none), then set the given `fields`. True if it
        was newly added."""
        id, lay = self._type(component, False)
        values = [self._value(lay, k, v) for k, v in fields.items()]
        new = bool(_check(_L.bk_ecs_add_id(self._handle, _ent(entity), id)))
        for i, c, _keep_alive in values:
            _check(_L.bk_ecs_set_field(self._handle, entity, id, i, ctypes.byref(c)))
        return new

    def remove(self, entity, component):
        """Take `component` from `entity`; False if it did not have it."""
        id, _ = self._type(component, False)
        return bool(_check(_L.bk_ecs_remove_id(self._handle, _ent(entity), id)))

    def _value(self, lay, field, v):
        i = self._field(lay, field)
        _, kind, opts = lay.fields[i]
        c, keep = _to_c(kind, opts, v, f"{lay.name}.{field}")
        return i, c, keep

    def _read(self, entity, id, lay, i):
        _, kind, opts = lay.fields[i]
        c = _Value()
        _check(_L.bk_ecs_get_field(self._handle, entity, id, i, ctypes.byref(c)))
        return _from_c(kind, opts, c, lambda: _text_out(_L.bk_ecs_get_text, self._handle, entity, id, i))

    def get(self, entity, component):
        """`entity`'s `component` as a dict of its fields (ValueError if it does not have it)."""
        id, lay = self._type(component, False)
        e = _ent(entity)
        return {lay.fields[i][0]: self._read(e, id, lay, i) for i in range(len(lay.fields))}

    def get_field(self, entity, component, field):
        """One field of `entity`'s `component`."""
        id, lay = self._type(component, False)
        return self._read(_ent(entity), id, lay, self._field(lay, field))

    def set(self, entity, component, **fields):
        """Set the given fields of `entity`'s `component` (marking it changed)."""
        id, lay = self._type(component, False)
        e = _ent(entity)
        for i, c, _keep_alive in [self._value(lay, k, v) for k, v in fields.items()]:
            _check(_L.bk_ecs_set_field(self._handle, e, id, i, ctypes.byref(c)))

    def bytes(self, entity, component):
        """The bytes of `entity`'s runtime-registered `component` (laid out like a C struct of its fields)."""
        id, _ = self._type(component, False)
        return _text_out(_L.bk_ecs_bytes, self._handle, _ent(entity), id)

    def set_bytes(self, entity, component, data):
        """Replace the bytes of `entity`'s runtime-registered `component` (exactly its size)."""
        id, _ = self._type(component, False)
        if not isinstance(data, (bytes, bytearray)):
            raise TypeError(f"data must be bytes, not {type(data).__name__}")
        data = bytes(data)
        _check(_L.bk_ecs_set_bytes(self._handle, _ent(entity), id, data, len(data)))

    def added_tick(self, entity, component):
        """The tick at which `entity` got `component`, or None if it does not have it."""
        id, _ = self._type(component, False)
        t = c_uint64()
        return t.value if _check(_L.bk_ecs_added_tick(self._handle, _ent(entity), id, ctypes.byref(t))) else None

    def changed_tick(self, entity, component):
        """The tick at which `entity`'s `component` last changed, or None if it does not have it."""
        id, _ = self._type(component, False)
        t = c_uint64()
        return t.value if _check(_L.bk_ecs_changed_tick(self._handle, _ent(entity), id, ctypes.byref(t))) else None

    def query(self, *with_, without=(), changed=(), added=(), since=None):
        """The entities with every component in `with_` and none in `without`, in a deterministic order. `changed`
        and `added` hold components (changed / added after `since`) or ``(component, tick)`` pairs."""
        def ids(ts):
            return [self._type(t, False)[0] for t in ts]

        def ticks(ts, what):
            out = []
            for t in ts:
                if isinstance(t, tuple):
                    c, tick = t
                elif since is None:
                    raise ValueError(f"{what} needs since= or (component, tick) pairs")
                else:
                    c, tick = t, since
                out.append(_Since(self._type(c, False)[0], _ent(tick, "tick")))
            return out

        w, wo = ids(with_), ids(without)
        ch, ad = ticks(changed, "changed"), ticks(added, "added")
        q = _Query((c_uint32 * max(len(w), 1))(*w), len(w), (c_uint32 * max(len(wo), 1))(*wo), len(wo),
                   (_Since * max(len(ch), 1))(*ch), len(ch), (_Since * max(len(ad), 1))(*ad), len(ad))
        return _list(_L.bk_ecs_query, c_uint64, self._handle, ctypes.byref(q))

    # commands

    def commands(self):
        """New `Commands` for this world."""
        return Commands(self)

    def apply(self, commands):
        """Apply `commands` in order and empty them."""
        if not isinstance(commands, Commands):
            raise TypeError(f"commands must be Commands, not {type(commands).__name__}")
        r = _L.bk_ecs_apply(self._handle, commands._handle)
        _reraise()
        _check(r)

    # events

    def register_event(self, name, fields):
        """Register an event kind named `name` with `fields` (as for `register`) and return its `EventType`."""
        return self._register(True, name, fields)

    def event_type(self, name):
        """The event kind named `name`, or None."""
        nb = _b(name, "name")
        id = c_uint32()
        if _check(_L.bk_ecs_event_named(self._handle, nb, len(nb), ctypes.byref(id))):
            return EventType(id.value, name)
        return None

    def event_types(self):
        """Every event kind, in id order (the built-ins first)."""
        return [EventType(i, self._layout(True, i).name) for i in _list(_L.bk_ecs_event_kinds, c_uint32, self._handle)]

    def _event_values(self, kind, fields):
        id, lay = self._type(kind, True)
        vals = [None] * len(lay.fields)
        keep = []
        for k, v in fields.items():
            i, c, kp = self._value(lay, k, v)
            vals[i] = c
            keep.append(kp)
        n = max([i + 1 for i, c in enumerate(vals) if c is not None], default=0)
        for i in range(n):
            if vals[i] is None:
                _, kind_name, opts = lay.fields[i]
                vals[i] = _Value(kind=_KINDS.index(kind_name))  # zero: the field's default
        return id, (_Value * max(n, 1))(*vals[:n]), n, keep

    def send_event(self, kind, **fields):
        """Send an event of `kind` with the given fields (the rest default) and return its sequence number. Events
        are kept for the step they are sent in and the next."""
        id, arr, n, keep = self._event_values(kind, fields)
        seq = c_uint64()
        _check(_L.bk_ecs_send_event(self._handle, id, arr, n, ctypes.byref(seq)))
        del keep
        return seq.value

    def _event_dict(self, id, lay, seq):
        def one(i):
            _, kind, opts = lay.fields[i]
            c = _Value()
            _check(_L.bk_ecs_event_value(self._handle, id, seq, i, ctypes.byref(c)))
            return _from_c(kind, opts, c, lambda: _text_out(_L.bk_ecs_event_text, self._handle, id, seq, i))
        return {lay.fields[i][0]: one(i) for i in range(len(lay.fields))}

    def read_events(self, kind, cursor):
        """The events of `kind` after `cursor` (an `EventCursor`, moved past them), oldest first, as
        ``(seq, fields)`` pairs."""
        if not isinstance(cursor, EventCursor):
            raise TypeError(f"cursor must be an EventCursor, not {type(cursor).__name__}")
        id, lay = self._type(kind, True)
        c = _Cursor(cursor.next)
        n = c_size_t()
        cap = 16
        while True:
            arr = (c_uint64 * cap)()
            _check(_L.bk_ecs_read_events(self._handle, id, ctypes.byref(c), arr, cap, ctypes.byref(n)))
            if n.value <= cap:
                break
            cap = n.value
        cursor.next = c.next
        return [(s, self._event_dict(id, lay, s)) for s in arr[:n.value]]

    def event_field(self, kind, seq, field):
        """One field of the event `seq` of `kind` (while it is kept)."""
        id, lay = self._type(kind, True)
        i = self._field(lay, field)
        _, k, opts = lay.fields[i]
        c = _Value()
        seq = _ent(seq, "seq")
        _check(_L.bk_ecs_event_value(self._handle, id, seq, i, ctypes.byref(c)))
        return _from_c(k, opts, c, lambda: _text_out(_L.bk_ecs_event_text, self._handle, id, seq, i))

    def update_events(self):
        """Start a new step for events: those from two steps ago are dropped (`Schedule.run` does this)."""
        _check(_L.bk_ecs_update_events(self._handle))

    # hierarchy

    def parent(self, entity):
        """`entity`'s parent, or None for a root."""
        p = c_uint64()
        return p.value if _check(_L.bk_ecs_parent(self._handle, _ent(entity), ctypes.byref(p))) else None

    def children(self, entity):
        """`entity`'s children, in order."""
        return _list(_L.bk_ecs_children, c_uint64, self._handle, _ent(entity))

    def child_count(self, entity):
        """How many children `entity` has."""
        n = c_size_t()
        _check(_L.bk_ecs_child_count(self._handle, _ent(entity), ctypes.byref(n)))
        return n.value

    def roots(self):
        """The entities without a parent, in order."""
        return _list(_L.bk_ecs_roots, c_uint64, self._handle)

    def sibling_index(self, entity):
        """Where `entity` is among its parent's children (or the roots)."""
        n = c_size_t()
        _check(_L.bk_ecs_sibling_index(self._handle, _ent(entity), ctypes.byref(n)))
        return n.value

    def descendants(self, entity):
        """`entity`'s descendants in preorder (not `entity` itself)."""
        return _list(_L.bk_ecs_descendants, c_uint64, self._handle, _ent(entity))

    def set_parent(self, child, parent, index=None, keep_global=False):
        """Move `child` under `parent` (None: to the roots) at `index` among its new siblings (None: last). With
        `keep_global` its `Transform2D` is rewritten so it stays where it is in the world. A cycle is ValueError."""
        p = 0 if parent is None else _ent(parent, "parent")
        i = _SIZE_MAX if index is None else _int(index, "index", 0, _SIZE_MAX)
        fn = _L.bk_ecs_set_parent_keep_global if keep_global else _L.bk_ecs_set_parent
        _check(fn(self._handle, _ent(child, "child"), p, i))

    # transforms

    def transform(self, entity):
        """`entity`'s `Transform2D` as a `Transform`, or None if it has none."""
        t = _Transform()
        return Transform._from(t) if _check(_L.bk_ecs_get_transform(self._handle, _ent(entity), ctypes.byref(t))) \
            else None

    def set_transform(self, entity, transform):
        """Give `entity` the `Transform2D` `transform` (added if missing)."""
        _check(_L.bk_ecs_set_transform(self._handle, _ent(entity), ctypes.byref(_tf(transform))))

    def global_transform(self, entity):
        """`entity`'s `GlobalTransform2D` (kept by `propagate_transforms`), or None if it has none."""
        t = _Transform()
        ok = _check(_L.bk_ecs_get_global_transform(self._handle, _ent(entity), ctypes.byref(t)))
        return Transform._from(t) if ok else None

    def propagate_transforms(self):
        """Set every `GlobalTransform2D` from the `Transform2D`s down the hierarchy."""
        _check(_L.bk_ecs_propagate_transforms(self._handle))

    # the other built-in components, typed (0.36), as transform is

    def velocity(self, entity):
        """`entity`'s `Velocity` as a `VelocityValue`, or None if it has none."""
        c = _Velocity()
        return VelocityValue._of(c) if _check(_L.bk_ecs_get_velocity(self._handle, _ent(entity), ctypes.byref(c))) \
            else None

    def set_velocity(self, entity, velocity):
        """Give `entity` the `Velocity` `velocity` (a `VelocityValue`; added if missing)."""
        c = _value(velocity, VelocityValue, "velocity")
        _check(_L.bk_ecs_set_velocity(self._handle, _ent(entity), ctypes.byref(c)))

    def sprite(self, entity):
        """`entity`'s `Sprite` as a `SpriteValue`, or None if it has none."""
        c = _Sprite()
        return SpriteValue._of(c) if _check(_L.bk_ecs_get_sprite(self._handle, _ent(entity), ctypes.byref(c))) \
            else None

    def set_sprite(self, entity, sprite):
        """Give `entity` the `Sprite` `sprite` (a `SpriteValue`; added if missing)."""
        c = _value(sprite, SpriteValue, "sprite")
        _check(_L.bk_ecs_set_sprite(self._handle, _ent(entity), ctypes.byref(c)))

    def collider(self, entity):
        """`entity`'s `Collider` as a `ColliderValue`, or None if it has none."""
        c = _Collider()
        ok = _check(_L.bk_ecs_get_collider(self._handle, _ent(entity), ctypes.byref(c)))
        return ColliderValue._of(c) if ok else None

    def set_collider(self, entity, collider):
        """Give `entity` the `Collider` `collider` (a `ColliderValue`; added if missing). A physics sync applies it
        at its next push."""
        c = _value(collider, ColliderValue, "collider")
        _check(_L.bk_ecs_set_collider(self._handle, _ent(entity), ctypes.byref(c)))

    def camera_follow(self, entity):
        """`entity`'s `CameraFollow` as a `CameraFollowValue`, or None if it has none."""
        c = _CameraFollow()
        ok = _check(_L.bk_ecs_get_camera_follow(self._handle, _ent(entity), ctypes.byref(c)))
        return CameraFollowValue._of(c) if ok else None

    def set_camera_follow(self, entity, follow):
        """Give `entity` the `CameraFollow` `follow` (a `CameraFollowValue`; added if missing)."""
        c = _value(follow, CameraFollowValue, "follow")
        _check(_L.bk_ecs_set_camera_follow(self._handle, _ent(entity), ctypes.byref(c)))

    def name(self, entity):
        """`entity`'s `Name` as a str, or None if it has none."""
        e = _ent(entity)
        n = c_size_t()
        if not _check(_L.bk_ecs_get_name(self._handle, e, None, 0, ctypes.byref(n))):
            return None
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(_L.bk_ecs_get_name(self._handle, e, buf, n.value, ctypes.byref(n)))
        return buf.raw[:n.value].decode("utf-8")

    def set_name(self, entity, name):
        """Give `entity` the `Name` `name` (a str; added if missing)."""
        b = _b(name, "name")
        _check(_L.bk_ecs_set_name(self._handle, _ent(entity), b, len(b)))

    def body(self, entity):
        """The id of `entity`'s physics body (its `Body`, kept by a `PhysicsSync`), or None if it has none."""
        b = c_uint32()
        return b.value if _check(_L.bk_ecs_get_body(self._handle, _ent(entity), ctypes.byref(b))) else None

    # world text

    def to_text(self):
        """The world as text (``brightkiln-world 1``, or ``brightkiln-world 2`` when it has prefabs or
        instances)."""
        return _text_out(_L.bk_ecs_world_to_text, self._handle).decode("utf-8")

    def to_text_flat(self):
        """The world as text with every entity written in full and no prefabs (``brightkiln-world 1``)."""
        return _text_out(_L.bk_ecs_world_to_text_flat, self._handle).decode("utf-8")

    def _loaded(self, fn, arg, *extra):
        line = c_uint32()
        n = c_size_t()
        arr = (c_uint64 * 16)()
        r = fn(self._handle, arg, len(arg), *extra, arr, 16, ctypes.byref(n), ctypes.byref(line))
        if r == _INVALID and line.value:
            msg = _last_error()
            m = _re.match(r"line \d+(, column \d+)?: ", msg)
            col = c_uint32()
            _L.bk_ecs_world_text_error_position(None, ctypes.byref(col))
            raise WorldTextError(line.value, msg[m.end():] if m else msg, col.value)
        _check(r)
        if n.value <= 16:
            return list(arr[:n.value])
        return self.roots()[-n.value:]  # loaded already (the array was short): the new roots come last

    def load_text(self, text):
        """Add the entities in world `text` after the existing roots and return the new roots. Nothing is added if
        the text is bad: `WorldTextError`."""
        return self._loaded(_L.bk_ecs_world_load_text, _b(text, "text"))

    def save(self, path):
        """Write the world text to the file at `path` (``OSError`` if that fails)."""
        p = _fspath(path)
        _check(_L.bk_ecs_world_save(self._handle, p, len(p)))

    def load(self, path, control=None):
        """Like `load_text` with the file at `path` (``OSError`` if it cannot be read). With a `brightkiln.Control`,
        setting its cancel flag (from any thread) stops the call with `brightkiln.Cancelled`, and nothing is
        added."""
        return self._loaded(_L.bk_ecs_world_load_ctl, _fspath(path), _ctl(control))

    # prefabs

    def define_prefab(self, name, root):
        """Make (or redefine) the prefab `name` from `root` and its descendants (`root`'s own name is not part of
        it); `root` becomes an instance of it. Redefining updates every instance, keeping the changes each made.
        A root that is an instance of another prefab gives a variant of it."""
        n = _b(name, "name")
        _check(_L.bk_ecs_prefab_define(self._handle, n, len(n), _ent(root, "root")))

    def instantiate(self, name, parent=None):
        """A new instance of the prefab `name` (named after it), last among `parent`'s children (None: the
        roots); returns its root entity."""
        n = _b(name, "name")
        e = c_uint64()
        p = 0 if parent is None else _ent(parent, "parent")
        _check(_L.bk_ecs_prefab_instantiate(self._handle, n, len(n), p, ctypes.byref(e)))
        return e.value

    def prefab_names(self):
        """The prefab names, in name order."""
        n = c_size_t()
        _check(_L.bk_ecs_prefab_count(self._handle, ctypes.byref(n)))
        return [_text_out(_L.bk_ecs_prefab_name, self._handle, i).decode("utf-8") for i in range(n.value)]

    def prefab_of(self, entity):
        """The name of the prefab `entity` is an instance root of, or None."""
        h, e, n = self._handle, _ent(entity), c_size_t()
        if not _check(_L.bk_ecs_prefab_of(h, e, None, 0, ctypes.byref(n))):
            return None
        while True:
            want = n.value
            buf = ctypes.create_string_buffer(max(want, 1))
            if not _check(_L.bk_ecs_prefab_of(h, e, buf, want, ctypes.byref(n))):
                return None
            if n.value <= want:
                return buf.raw[:n.value].decode("utf-8")

    def unlink(self, entity):
        """Make the instance `entity` a plain entity (it keeps its components and children); False if it was not
        an instance root."""
        return bool(_check(_L.bk_ecs_prefab_unlink(self._handle, _ent(entity))))

    def remove_prefab(self, name):
        """Remove the prefab `name`; its instances become plain entities. False if there is none; ValueError if
        another prefab is made from it."""
        n = _b(name, "name")
        return bool(_check(_L.bk_ecs_prefab_remove(self._handle, n, len(n))))

    # the world as data

    def to_data(self, *, flat=False, xml=False):
        """The world as a new `data.Document`: its root is the world object (for JSON and binary), or the
        ``<world>`` element with ``xml=True``. ``flat=True`` writes every entity in full with no prefabs."""
        doc = _data.Document()
        try:
            self._to_doc(doc, 0, None, flat, xml)
        except BaseException:
            doc.close()
            raise
        return doc

    def to_node(self, parent, key=None, *, flat=False, xml=False):
        """Writes the world (as `to_data`) into a data document and returns its `data.Node`: added to `parent` (a
        Node: an array, an element, or an object with `key`), or as the new root when `parent` is a
        `data.Document`."""
        if isinstance(parent, _data.Document):
            doc, pid = parent, 0
        elif isinstance(parent, _data.Node):
            doc, pid = parent.document, parent.id
        else:
            raise TypeError(f"parent must be a data.Node or a data.Document, not {type(parent).__name__}")
        return _data.Node(doc, self._to_doc(doc, pid, key, flat, xml))

    def _to_doc(self, doc, pid, key, flat, xml):
        k = None if key is None else _data._text_arg(key, "key")
        n = c_uint32()
        _data._check(_L.bk_ecs_world_to_data(self._handle, 1 if _data._flag(xml, "xml") else 0,
                                             _data._flag(flat, "flat"), doc._handle, pid, k,
                                             0 if k is None else len(k), ctypes.byref(n)))
        return n.value

    def load_data(self, src, *, unknown_fields=None, from_text=None, lenient=False, strict=False):
        """Add the world held in `src` (a `data.Node`, a `data.Document` (its root), or plain objects: a dict, or
        what `data.loads_xml` gives) after the existing roots and return the new roots. Prefabs in it are defined,
        or redefined with their instances updated. Nothing changes on an error: `data.DataError` with the line,
        column and path. Component fields follow the keywords of `data.from_data` (by default unknown fields are
        ignored); the world's own keys are always checked."""
        mo = _world_map_opts(dict(unknown_fields=unknown_fields, from_text=from_text, lenient=lenient,
                                  strict=strict))
        if isinstance(src, _data.Node):
            return self._data_loaded(_L.bk_ecs_world_load_data, src.document._handle, src.id, mo)
        if isinstance(src, _data.Document):
            return self._data_loaded(_L.bk_ecs_world_load_data, src._handle, src.root.id, mo)
        with _data.Document(src) as doc:
            try:
                return self._data_loaded(_L.bk_ecs_world_load_data, doc._handle, doc.root.id, mo)
            except _data.DataError as e:  # plain objects have no place: drop the internal transfer's byte offset
                raise _data.DataError(e.message, path=e.path) from None

    def _data_loaded(self, fn, *args):
        n = c_size_t()
        arr = (c_uint64 * 16)()
        _data._check(fn(self._handle, *args, arr, 16, ctypes.byref(n)))
        if n.value <= 16:
            return list(arr[:n.value])
        return self.roots()[-n.value:]  # loaded already (the array was short): the new roots come last

    def write_data(self, format="json", *, flat=False, **options):
        """The world written as "json", "xml" or "binary" (str for text, bytes for binary), with the writing
        options of the matching `data.dumps_*` call. ``flat=True`` writes every entity in full with no prefabs.
        A NaN field fails in JSON unless ``non_finite="null"``."""
        fmt = _data._format(format)
        opts = _data._options(options, _data._WRITE_KEYS)
        b = _data._out(_L.bk_ecs_world_write_data, self._handle, fmt, _data._flag(flat, "flat"),
                       ctypes.byref(opts), guess=4096)
        return _data._text_out(fmt, b)

    def to_json(self, **options):
        """The world as JSON text: ``write_data("json", ...)`` (``pretty=True`` indents it)."""
        return self.write_data("json", **options)

    def save_data(self, path, format=None, *, flat=False, **options):
        """Write the world to a file in `format` ("json", "xml" or "binary"; may be left out for .json and .xml
        files), replacing it; options as for `write_data` (``OSError`` if writing fails)."""
        fmt = _data._format_for(path, format)
        p = _data._path(path)
        opts = _data._options(options, _data._WRITE_KEYS)
        _data._check(_L.bk_ecs_world_save_data(self._handle, fmt, _data._flag(flat, "flat"), p, len(p),
                                               ctypes.byref(opts)))

    def read_data(self, src, format="json", **options):
        """Add the world in `src` (str or bytes) written as "json", "xml" or "binary" and return the new roots, as
        `load_data`. Takes the reading options of the matching `data.loads_*` call (no depth limit unless
        `max_depth` is given) and the mapping keywords of `data.from_data`; without mapping keywords it is
        strict (unknown component fields are errors)."""
        fmt = _data._format(format)
        ro, mo = _world_read_opts(options)
        b = _data._input(src)
        return self._data_loaded(_L.bk_ecs_world_read_data, fmt, b, len(b), ro, mo)

    def load_json(self, text, **options):
        """``read_data(text, "json", ...)``: strict, with no depth limit unless `max_depth` is given."""
        return self.read_data(text, "json", **options)

    def load_data_file(self, path, format=None, **options):
        """`read_data` with the file at `path` (`format` may be left out for .json and .xml files; binary needs
        ``format="binary"``); ``OSError`` if it cannot be read."""
        fmt = _data._format_for(path, format)
        ro, mo = _world_read_opts(options)
        p = _data._path(path)
        return self._data_loaded(_L.bk_ecs_world_load_data_file, fmt, p, len(p), ro, mo)

    def integrate_velocity(self, dt):
        """Move the `Transform2D` of every entity with a `Velocity` and no `Body` by `dt` seconds (finite, not
        negative) of it."""
        _check(_L.bk_ecs_integrate_velocity(self._handle, _num(dt, "dt")))

    def sprite_draws(self):
        """The visible sprites as `SpriteDraw` values in drawing order (by z; ties in hierarchy order), with
        global transforms worked out as `propagate_transforms` would."""
        n = c_size_t()
        while True:
            cap = n.value
            arr = (_SpriteDraw * max(cap, 1))()
            _check(_L.bk_ecs_sprite_draws(self._handle, arr, cap, ctypes.byref(n)))
            if n.value <= cap:
                return [SpriteDraw(_SpriteDraw.from_buffer_copy(arr[i])) for i in range(n.value)]


class Commands:
    """Changes recorded to make to a world later (`World.apply`, or after a system returns). Entities they spawn
    are made at once. A system's commands (`SystemCtx.commands`) are usable only while it runs."""

    def __init__(self, world):
        if not isinstance(world, World):
            raise TypeError(f"world must be a World, not {type(world).__name__}")
        h = c_void_p()
        _check(_L.bk_ecs_commands_new(world._handle, ctypes.byref(h)))
        self._h = h.value
        self._world = world
        self._owned = True

    @classmethod
    def _lent(cls, h, world):
        c = cls.__new__(cls)
        c._h, c._world, c._owned = h, world, False
        return c

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("these commands are closed (or their system returned)")
        return self._h

    def close(self):
        """Free the native object now, dropping the changes it holds (a system's commands are not closed)."""
        if self._h is not None and self._owned:
            _check(_L.bk_ecs_commands_free(self._h))
        self._h = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            if getattr(self, "_owned", False):
                self.close()
        except Exception:  # noqa: BLE001
            pass

    @staticmethod
    def live_handles():
        """How many native commands handles are open (for finding leaks)."""
        return _L.bk_ecs_commands_live_handles()

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_ecs_commands_len(self._handle, ctypes.byref(n)))
        return n.value

    def spawn(self):
        """Make an entity now and return it (its `Spawned` event is sent when the commands are applied)."""
        e = c_uint64()
        _check(_L.bk_ecs_cmd_spawn(self._handle, ctypes.byref(e)))
        return e.value

    def destroy(self, entity):
        """Record destroying `entity` and its descendants."""
        _check(_L.bk_ecs_cmd_destroy(self._handle, _ent(entity)))

    def destroy_keep_children(self, entity):
        """Record `World.destroy_keep_children`."""
        _check(_L.bk_ecs_cmd_destroy_keep_children(self._handle, _ent(entity)))

    def add(self, entity, component, **fields):
        """Record `World.add`."""
        id, lay = self._world._type(component, False)
        e = _ent(entity)
        values = [self._world._value(lay, k, v) for k, v in fields.items()]
        _check(_L.bk_ecs_cmd_add_id(self._handle, e, id))
        for i, c, _keep_alive in values:
            _check(_L.bk_ecs_cmd_set_field(self._handle, e, id, i, ctypes.byref(c)))

    def remove(self, entity, component):
        """Record `World.remove`."""
        id, _ = self._world._type(component, False)
        _check(_L.bk_ecs_cmd_remove_id(self._handle, _ent(entity), id))

    def set(self, entity, component, **fields):
        """Record `World.set` (a change that no longer applies when they are applied is skipped)."""
        id, lay = self._world._type(component, False)
        e = _ent(entity)
        for i, c, _keep_alive in [self._world._value(lay, k, v) for k, v in fields.items()]:
            _check(_L.bk_ecs_cmd_set_field(self._handle, e, id, i, ctypes.byref(c)))

    def set_parent(self, child, parent, index=None):
        """Record `World.set_parent`."""
        p = 0 if parent is None else _ent(parent, "parent")
        i = _SIZE_MAX if index is None else _int(index, "index", 0, _SIZE_MAX)
        _check(_L.bk_ecs_cmd_set_parent(self._handle, _ent(child, "child"), p, i))

    def send_event(self, kind, **fields):
        """Record `World.send_event`."""
        id, arr, n, keep = self._world._event_values(kind, fields)
        _check(_L.bk_ecs_cmd_send_event(self._handle, id, arr, n))
        del keep

    def push(self, fn):
        """Record calling ``fn(world)`` when the commands are applied."""
        user = _keep_fn(fn, "fn")
        f = _CommandFn(user, _command_cb, _release_cb)
        _check(_L.bk_ecs_cmd_push(self._handle, ctypes.byref(f)))


class SystemCtx:
    """What a running system is given (valid only while it runs): the step length `dt`, its `last_run` and
    `this_run` ticks, its `commands` and its own event cursors (`read`)."""

    def __init__(self, h, world):
        self._h = h
        self._world = world
        self._cmds = None

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("this system context is over: its system returned")
        return self._h

    @property
    def dt(self):
        """The step length in seconds."""
        d = c_float()
        _check(_L.bk_ecs_ctx_dt(self._handle, ctypes.byref(d)))
        return d.value

    def _ticks(self):
        a, b = c_uint64(), c_uint64()
        _check(_L.bk_ecs_ctx_ticks(self._handle, ctypes.byref(a), ctypes.byref(b)))
        return a.value, b.value

    @property
    def last_run(self):
        """The tick of this system's previous run (0 on its first): ask for changes after it."""
        return self._ticks()[0]

    @property
    def this_run(self):
        """The tick of this run."""
        return self._ticks()[1]

    @property
    def commands(self):
        """The system's `Commands`, applied after it returns."""
        if self._cmds is None:
            h = c_void_p()
            _check(_L.bk_ecs_ctx_commands(self._handle, ctypes.byref(h)))
            self._cmds = Commands._lent(h.value, self._world)
        return self._cmds

    def read(self, kind):
        """The events of `kind` sent since this system last read them, as ``(seq, fields)`` pairs."""
        id, lay = self._world._type(kind, True)
        n = c_size_t()
        cap = 16
        while True:
            arr = (c_uint64 * cap)()
            _check(_L.bk_ecs_ctx_read_events(self._handle, id, arr, cap, ctypes.byref(n)))
            if n.value <= cap:
                break
            cap = n.value
        return [(s, self._world._event_dict(id, lay, s)) for s in arr[:n.value]]


class Schedule:
    """An ordered list of named systems, run once per fixed step (`run`). A system is any ``fn(world, ctx)``."""

    def __init__(self):
        h = c_void_p()
        _check(_L.bk_ecs_schedule_new(ctypes.byref(h)))
        self._h = h.value

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the schedule is closed")
        return self._h

    def close(self):
        """Free the native object now (releasing its systems). Closing twice is harmless."""
        if self._h is not None:
            _check(_L.bk_ecs_schedule_free(self._h))
            self._h = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001
            pass

    @staticmethod
    def live_handles():
        """How many native schedule handles are open (for finding leaks)."""
        return _L.bk_ecs_schedule_live_handles()

    def add(self, name, fn, before=None, after=None):
        """Add system ``fn(world, ctx)`` named `name` at the end, or just `before` / `after` the system of that name.
        Names follow the component name rules and are unique in a schedule. `fn` may also be a sync
        (`PhysicsSync`, `AnimSync`, `EmitterSync`, `CameraSync`, shared, run with the step's dt), a
        `VelocitySystem` or a `PropagateSystem`."""
        if before is not None and after is not None:
            raise ValueError("give before or after, not both")
        nb = _b(name, "name")
        fill = getattr(fn, "_fill_system", None)
        if fill is not None:
            s = _System()
            fill(s)
        else:
            user = _keep_fn(fn, "fn")
            s = _System(user, _system_cb, _release_cb)
        if before is None and after is None:
            _check(_L.bk_ecs_schedule_add(self._handle, nb, len(nb), ctypes.byref(s)))
        else:
            a = _b(before if before is not None else after, "anchor")
            f = _L.bk_ecs_schedule_add_before if before is not None else _L.bk_ecs_schedule_add_after
            _check(f(self._handle, a, len(a), nb, len(nb), ctypes.byref(s)))

    def remove(self, name):
        """Remove the system named `name`; False if there is none."""
        nb = _b(name, "name")
        return bool(_check(_L.bk_ecs_schedule_remove(self._handle, nb, len(nb))))

    def __contains__(self, name):
        nb = _b(name, "name")
        return bool(_check(_L.bk_ecs_schedule_contains(self._handle, nb, len(nb))))

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_ecs_schedule_len(self._handle, ctypes.byref(n)))
        return n.value

    def names(self):
        """The system names in run order."""
        return [_text_out(_L.bk_ecs_schedule_name, self._handle, i).decode() for i in range(len(self))]

    def last_run(self, name):
        """The tick of the last run of the system named `name` (0 before its first), or None if there is none."""
        nb = _b(name, "name")
        t = c_uint64()
        return t.value if _check(_L.bk_ecs_schedule_last_run(self._handle, nb, len(nb), ctypes.byref(t))) else None

    def run(self, world, dt):
        """Run one step of `dt` seconds on `world`: start a new step for events, then for each system advance the
        tick, run it and apply its commands. An exception raised in a system is raised here, after the step."""
        if not isinstance(world, World):
            raise TypeError(f"world must be a World, not {type(world).__name__}")
        r = _L.bk_ecs_schedule_run(self._handle, world._handle, _num(dt, "dt"))
        _reraise()
        _check(r)


# ---------------------------------------------------------------------------------------- built-in systems


class VelocitySystem:
    """A system for `Schedule.add` that runs `World.integrate_velocity` with the step's dt."""

    def _fill_system(self, s):
        _check(_L.bk_ecs_velocity_system(ctypes.byref(s)))


class PropagateSystem:
    """A system for `Schedule.add` that runs `World.propagate_transforms`."""

    def _fill_system(self, s):
        _check(_L.bk_ecs_propagate_system(ctypes.byref(s)))


def _world_arg(world):
    if not isinstance(world, World):
        raise TypeError(f"world must be an ecs.World, not {type(world).__name__}")
    return world._handle


def _opt_out(fn, *args):
    e = c_uint64()
    return e.value if _check(fn(*args, ctypes.byref(e))) else None


class _Native:
    _what = "object"
    _prefix = ""

    def _set(self, h):
        self._h = h

    @property
    def _handle(self):
        if getattr(self, "_h", None) is None:
            raise BrightkilnError(f"the {self._what} is closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError; schedules and Ui views it was given to
        keep their own reference). Closing twice is harmless."""
        h = getattr(self, "_h", None)
        if h is not None:
            _check(getattr(_L, self._prefix + "_free")(h))
            self._h = None

    def __del__(self):
        h = getattr(self, "_h", None)
        if h is not None and _L is not None:
            getattr(_L, self._prefix + "_free")(h)
            self._h = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def _fill_system(self, s):
        _check(getattr(_L, self._prefix + "_system")(self._handle, ctypes.byref(s)))

    def _names(self, kind):
        n = c_size_t()
        _check(getattr(_L, f"{self._prefix}_{kind}_count")(self._handle, ctypes.byref(n)))
        fn = getattr(_L, f"{self._prefix}_{kind}_name")
        return [_text_out(fn, self._handle, i).decode() for i in range(n.value)]


class PhysicsSync(_Native):
    """Keeps a `collide.World`'s bodies in step with the entities that have a `Collider` (shared: the physics world
    stays usable). Bodies it did not make are never touched. Use it as a context manager, or `close` it."""

    _what, _prefix = "physics sync", "bk_ecs_physics_sync"

    def __init__(self, physics):
        from .collide import World as _PhysicsWorld

        if not isinstance(physics, _PhysicsWorld):
            raise TypeError(f"physics must be a collide.World, not {type(physics).__name__}")
        h = c_void_p()
        _check(_L.bk_ecs_physics_sync_new(physics._handle, ctypes.byref(h)))
        self._set(h.value)
        self._physics = physics

    @staticmethod
    def live_handles():
        """How many native physics sync handles are open (for finding leaks)."""
        return _L.bk_ecs_physics_sync_live_handles()

    @property
    def physics(self):
        """The `collide.World` it drives."""
        return self._physics

    def push(self, world):
        """Bring the physics world up to date with `world`: remove bodies of dead or collider-less entities, make
        bodies for new colliders, apply changed colliders and velocities, move bodies whose entity was moved."""
        _check(_L.bk_ecs_physics_sync_push(self._handle, _world_arg(world)))

    def step(self, dt):
        """Step the physics world by `dt` seconds; the number of fixed steps taken."""
        n = c_uint32()
        _check(_L.bk_ecs_physics_sync_step(self._handle, _num(dt, "dt"), ctypes.byref(n)))
        return n.value

    def pull(self, world):
        """Copy moving bodies' positions and velocities into `world` and send `Contact` events."""
        _check(_L.bk_ecs_physics_sync_pull(self._handle, _world_arg(world)))

    def update(self, world, dt):
        """`push`, `step` by `dt`, then `pull`."""
        _check(_L.bk_ecs_physics_sync_update(self._handle, _world_arg(world), _num(dt, "dt")))

    def entity_of(self, body):
        """The entity of body id `body`, or None if this sync did not make it."""
        return _opt_out(_L.bk_ecs_physics_sync_entity_of, self._handle, _int(body, "body", 0, 2**32 - 1))

    def bodies(self):
        """The bodies this sync made, as ``(body, entity)`` pairs by body id."""
        return [(b.body, b.entity) for b in _list(_L.bk_ecs_physics_sync_bodies, _Body, self._handle)]


class AnimSync(_Native):
    """Plays the `SpriteAnim` clips it knows (named `Animation` copies) into `Sprite.frame`. Use it as a context
    manager, or `close` it."""

    _what, _prefix = "animation sync", "bk_ecs_anim_sync"

    def __init__(self):
        h = c_void_p()
        _check(_L.bk_ecs_anim_sync_new(ctypes.byref(h)))
        self._set(h.value)
        self._modes = {}

    @staticmethod
    def live_handles():
        """How many native animation sync handles are open (for finding leaks)."""
        return _L.bk_ecs_anim_sync_live_handles()

    def add_clip(self, name, animation):
        """Add (or replace) clip `name`: a copy of `animation` (its own time is not used)."""
        from . import Animation

        if not isinstance(animation, Animation):
            raise TypeError(f"animation must be an Animation, not {type(animation).__name__}")
        nb = _b(name, "name")
        _check(_L.bk_ecs_anim_sync_add_clip(self._handle, nb, len(nb), animation._h))
        self._modes[name] = animation.mode

    def remove_clip(self, name):
        """Remove clip `name`; False if there was none."""
        nb = _b(name, "name")
        self._modes.pop(name, None)
        return bool(_check(_L.bk_ecs_anim_sync_remove_clip(self._handle, nb, len(nb))))

    def clip(self, name):
        """A copy of clip `name` as an `Animation`, or None."""
        from . import Animation

        nb = _b(name, "name")
        h = c_void_p()
        if not _check(_L.bk_ecs_anim_sync_clip(self._handle, nb, len(nb), ctypes.byref(h))):
            return None
        a = Animation.__new__(Animation)
        a._h, a.mode = h.value, self._modes.get(name)
        return a

    def clip_names(self):
        """The clip names, sorted."""
        return self._names("clip")

    def update(self, world, dt):
        """Advance every playing `SpriteAnim` of `world` by `dt` seconds times its speed and set its sprite's
        frame (a ``"once"`` clip stops at its end and sends `AnimFinished`)."""
        _check(_L.bk_ecs_anim_sync_update(self._handle, _world_arg(world), _num(dt, "dt")))


class EmitterSync(_Native):
    """Makes, moves and ends the emitters of a `particles.ParticleSet` (shared) for entities with an `Emitter`,
    from named presets. Use it as a context manager, or `close` it."""

    _what, _prefix = "emitter sync", "bk_ecs_emitter_sync"

    def __init__(self, particles):
        from .particles import ParticleSet

        if not isinstance(particles, ParticleSet):
            raise TypeError(f"particles must be a particles.ParticleSet, not {type(particles).__name__}")
        h = c_void_p()
        _check(_L.bk_ecs_emitter_sync_new(particles._handle, ctypes.byref(h)))
        self._set(h.value)
        self._particles = particles

    @staticmethod
    def live_handles():
        """How many native emitter sync handles are open (for finding leaks)."""
        return _L.bk_ecs_emitter_sync_live_handles()

    @property
    def particles(self):
        """The `particles.ParticleSet` it drives."""
        return self._particles

    def add_preset(self, name, config):
        """Add (or replace) preset `name`: a copy of `config` (a `particles.EmitterConfig`, validated)."""
        from .particles import EmitterConfig

        if not isinstance(config, EmitterConfig):
            raise TypeError(f"config must be a particles.EmitterConfig, not {type(config).__name__}")
        nb = _b(name, "name")
        _check(_L.bk_ecs_emitter_sync_add_preset(self._handle, nb, len(nb), ctypes.addressof(config._c)))

    def remove_preset(self, name):
        """Remove preset `name`; False if there was none."""
        nb = _b(name, "name")
        return bool(_check(_L.bk_ecs_emitter_sync_remove_preset(self._handle, nb, len(nb))))

    def preset(self, name):
        """A copy of preset `name` as a `particles.EmitterConfig`, or None."""
        from .particles import EmitterConfig, _CConfig

        nb = _b(name, "name")
        c = _CConfig()
        if not _check(_L.bk_ecs_emitter_sync_preset(self._handle, nb, len(nb), ctypes.addressof(c))):
            return None
        return EmitterConfig._from_c(c)

    def preset_names(self):
        """The preset names, sorted."""
        return self._names("preset")

    def entity_of(self, emitter):
        """The entity that owns emitter id `emitter` of the particle set, or None."""
        return _opt_out(_L.bk_ecs_emitter_sync_entity_of, self._handle, _int(emitter, "emitter", 0, 2**32 - 1))

    def update(self, world, dt):
        """Make, move and end emitters for `world`'s `Emitter` components, then update the particle set by `dt`."""
        _check(_L.bk_ecs_emitter_sync_update(self._handle, _world_arg(world), _num(dt, "dt")))


class CameraSync(_Native):
    """Makes a `camera.Camera` (shared) follow the entity with the highest-priority active `CameraFollow`. Use it
    as a context manager, or `close` it."""

    _what, _prefix = "camera sync", "bk_ecs_camera_sync"

    def __init__(self, camera):
        from .camera import Camera

        if not isinstance(camera, Camera):
            raise TypeError(f"camera must be a camera.Camera, not {type(camera).__name__}")
        h = c_void_p()
        _check(_L.bk_ecs_camera_sync_new(camera._handle, ctypes.byref(h)))
        self._set(h.value)
        self._camera = camera

    @staticmethod
    def live_handles():
        """How many native camera sync handles are open (for finding leaks)."""
        return _L.bk_ecs_camera_sync_live_handles()

    @property
    def camera(self):
        """The `camera.Camera` it drives."""
        return self._camera

    def update(self, world, dt):
        """Make the camera follow `world`'s `target` and update it by `dt`; the entity followed, or None (the
        camera stops following only if this sync made it follow)."""
        return _opt_out(_L.bk_ecs_camera_sync_update, self._handle, _world_arg(world), _num(dt, "dt"))

    @staticmethod
    def target(world):
        """The entity a camera sync would follow in `world` (highest priority, first on a tie), or None."""
        return _opt_out(_L.bk_ecs_camera_target, _world_arg(world))


# ---------------------------------------------------------------------------------------- sprite drawing


class SpriteDraw:
    """One sprite to draw, from `World.sprite_draws` (read-only)."""

    def __init__(self, c):
        self._c = c

    def __repr__(self):
        return f"SpriteDraw(entity={self.entity}, image={self.image}, frame={self.frame}, z={self.z}, pos={self.pos})"

    @property
    def entity(self):
        """The sprite's entity."""
        return self._c.entity

    @property
    def image(self):
        """The image key (`Sprite.image`)."""
        return self._c.image

    @property
    def frame(self):
        """The frame of the image's sprite sheet."""
        return self._c.frame

    @property
    def z(self):
        """The drawing order key (lower first)."""
        return self._c.z

    @property
    def pos(self):
        """The world position ``(x, y)`` the pivot goes to."""
        return _tup(self._c.pos)

    @property
    def angle(self):
        """The global angle in degrees (clockwise on screen)."""
        return self._c.opts.angle

    @property
    def scale(self):
        """The global scale ``(x, y)``."""
        return (self._c.opts.scale_x, self._c.opts.scale_y)

    @property
    def pivot(self):
        """The pivot in the frame, in pixels from its top-left corner."""
        return (self._c.opts.pivot_x, self._c.opts.pivot_y)

    @property
    def flip_x(self):
        """Whether the sprite is mirrored left to right."""
        return bool(self._c.opts.flags & 1)

    @property
    def flip_y(self):
        """Whether the sprite is mirrored top to bottom."""
        return bool(self._c.opts.flags & 2)

    @property
    def tint(self):
        """The tint ``(r, g, b, a)``."""
        x = self._c.opts.tint
        return (x >> 24 & 255, x >> 16 & 255, x >> 8 & 255, x & 255)

    def place(self, size, sheet=None, camera=None):
        """Where the sprite's top-left corner lands, ``(x, y)``, for an image of `size` ``(w, h)`` cut by `sheet`
        (a `SpriteSheet`, or None for one frame) through `camera` (None: world = screen); None if it is off
        screen or the frame is not in the sheet."""
        w, h = size
        w, h = _int(w, "width", 0, 2**32 - 1), _int(h, "height", 0, 2**32 - 1)
        x, y, o = c_float(), c_float(), _CBlitOptions()
        r = _check(_L.bk_ecs_place_sprite(ctypes.byref(self._c), w, h, _sheet_arg(sheet), _camera_arg(camera),
                                          ctypes.byref(x), ctypes.byref(y), ctypes.byref(o)))
        return (x.value, y.value) if r else None


def _sheet_arg(sheet):
    if sheet is None:
        return None
    if not isinstance(sheet, _SpriteSheet):
        raise TypeError(f"sheet must be a SpriteSheet or None, not {type(sheet).__name__}")
    return ctypes.addressof(sheet._c)


def _camera_arg(camera):
    if camera is None:
        return None
    from .camera import Camera

    if not isinstance(camera, Camera):
        raise TypeError(f"camera must be a camera.Camera or None, not {type(camera).__name__}")
    return camera._handle


def draw_sprites(target, draws, images, camera=None):
    """Draw `draws` (from `World.sprite_draws`, maybe filtered) onto `target` (a `Surface`, or a `gpu.Canvas`)
    through `camera` (None: world = screen). `images` maps each image key to its picture (a `Surface`, or a
    `gpu.Image` for a canvas) or to a ``(picture, SpriteSheet)`` pair; sprites with a key not there are skipped."""
    gpu = not isinstance(target, _Surface)
    if gpu:
        from .gpu import Canvas, Image

        if not isinstance(target, Canvas):
            raise TypeError(f"target must be a Surface or a gpu.Canvas, not {type(target).__name__}")
        kind, kname = Image, "gpu.Image"
    else:
        kind, kname = _Surface, "Surface"
    ds = list(draws)
    for d in ds:
        if not isinstance(d, SpriteDraw):
            raise TypeError(f"draws must be SpriteDraw values, not {type(d).__name__}")
    if not isinstance(images, dict):
        raise TypeError("images must be a dict of image key -> picture or (picture, SpriteSheet)")
    items = []
    for key, v in images.items():
        pic, sheet = v if isinstance(v, tuple) else (v, None)
        if not isinstance(pic, kind):
            raise TypeError(f"images[{key!r}] must be a {kname}, not {type(pic).__name__}")
        items.append(_SpriteImage(_int(key, "image key", 0, 2**32 - 1), pic._handle, _sheet_arg(sheet)))
    darr = (_SpriteDraw * max(len(ds), 1))(*[d._c for d in ds])
    iarr = (_SpriteImage * max(len(items), 1))(*items)
    fn = _L.bk_ecs_draw_sprites_gpu if gpu else _L.bk_ecs_draw_sprites
    _check(fn(target._handle, darr, len(ds), _camera_arg(camera), iarr, len(items)))


# ---------------------------------------------------------------------------------------- editor views


class EntityInspector(_Native):
    """Shows an entity's components in a Ui inspector: give it to `ui.Ui.set_inspector_source`. A group per
    component (in id order), then its fields; `GlobalTransform2D`, `Body` and entity fields are read-only. While
    the world is busy on another thread it shows what it last read and refuses edits. Use it as a context
    manager, or `close` it."""

    _what, _prefix = "inspector", "bk_ecs_inspector"

    def __init__(self, world, entity=None):
        h = c_void_p()
        _check(_L.bk_ecs_inspector_new(_world_arg(world), _ent(entity) if entity is not None else 0,
                                       ctypes.byref(h)))
        self._set(h.value)
        self._world = world

    @staticmethod
    def live_handles():
        """How many native inspector handles are open (for finding leaks)."""
        return _L.bk_ecs_inspector_live_handles()

    @property
    def world(self):
        """The `World` it shows."""
        return self._world

    @property
    def entity(self):
        """The entity shown, or None. Setting it shows another; call `ui.Ui.inspector_refresh` afterwards."""
        e = c_uint64()
        _check(_L.bk_ecs_inspector_entity(self._handle, ctypes.byref(e)))
        return _opt(e.value)

    @entity.setter
    def entity(self, entity):
        _check(_L.bk_ecs_inspector_set_entity(self._handle, _ent(entity) if entity is not None else 0))

    def _fill_property_source(self, address):
        _check(_L.bk_ecs_inspector_source(self._handle, address))


class Outliner:
    """Shows a world's hierarchy in a Ui view (a tree): give it to `ui.Ui.set_view_source`. The roots are the
    top level; a row's key is its entity and its one cell the entity's `Name` (else ``#3v1``). While the world is
    busy on another thread it shows what it last read."""

    def __init__(self, world):
        _world_arg(world)
        self._world = world

    @property
    def world(self):
        """The `World` it shows."""
        return self._world

    def _fill_row_source(self, address):
        _check(_L.bk_ecs_outliner_source(self._world._handle, address))


_MAP_KEYS = ("unknown_fields", "from_text", "lenient", "strict")


def _world_map_opts(kw):
    """Mapping options for a world load: None (the library's default) when no keyword was given."""
    if kw["unknown_fields"] is None and kw["from_text"] is None and kw["lenient"] is False and kw["strict"] is False:
        return None
    uf, ft = _data._map_opts(dict(kw))
    return ctypes.byref(_MapOpts(1 if uf else 0, 1 if ft else 0))


def _world_read_opts(options):
    """(read options, mapping options) for read_data / load_data_file: None for either when no keyword of its kind
    was given (the library then lifts the depth limit, and reads strictly)."""
    map_kw = {k: options.pop(k) for k in _MAP_KEYS if k in options}
    if map_kw:
        map_kw.setdefault("lenient", False)
        map_kw.setdefault("strict", False)
        uf, ft = _data._map_opts(map_kw)
        mo = ctypes.byref(_MapOpts(1 if uf else 0, 1 if ft else 0))
    else:
        mo = None
    if not options:
        return None, mo
    ro = _data._options(options, _data._READ_KEYS)
    if "max_depth" not in options:
        ro.max_depth = 0
    return ctypes.byref(ro), mo


def _emap(map):
    if map is None:
        return None
    if not isinstance(map, EntityMap):
        raise TypeError(f"map must be an ecs.EntityMap or None, not {type(map).__name__}")
    return map._handle


class EntityMap:
    """Numbers for entities while components are written or read as data (`World.component_to_data` and
    `World.component_from_data`): an entity field is written as its number, so saved data doesn't depend on the
    entity ids of one run. Use it as a context manager, or `close` it, to free it at once."""

    def __init__(self):
        h = c_void_p()
        _check(_L.bk_ecs_entity_map_new(ctypes.byref(h)))
        self._h = h.value

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the entity map is closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless."""
        if self._h is not None:
            _check(_L.bk_ecs_entity_map_free(self._h))
            self._h = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self, _L=_L):
        if getattr(self, "_h", None) is not None and _L is not None:
            try:
                _L.bk_ecs_entity_map_free(self._h)
            except Exception:  # noqa: BLE001 (nothing to do about it at exit)
                pass
            self._h = None

    @staticmethod
    def live_handles():
        """How many native entity map handles are open (for finding leaks)."""
        return _L.bk_ecs_entity_map_live_handles()

    def insert(self, entity):
        """The number of `entity`, giving it the next one (one past the highest) if it has none yet."""
        n = c_uint32()
        _check(_L.bk_ecs_entity_map_insert(self._handle, _ent(entity), ctypes.byref(n)))
        return n.value

    def bind(self, number, entity):
        """Gives `entity` the number `number` (as when loading): False if `number` is 0 or either is taken."""
        n = _int(number, "number", 0, 2**32 - 1)
        return bool(_check(_L.bk_ecs_entity_map_bind(self._handle, n, _ent(entity))))

    def local(self, entity):
        """The number of `entity`, or None."""
        n = c_uint32()
        return n.value if _check(_L.bk_ecs_entity_map_local(self._handle, _ent(entity), ctypes.byref(n))) else None

    def entity(self, number):
        """The entity numbered `number`, or None."""
        e = c_uint64()
        n = _int(number, "number", 0, 2**32 - 1)
        return e.value if _check(_L.bk_ecs_entity_map_entity(self._handle, n, ctypes.byref(e))) else None

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_ecs_entity_map_len(self._handle, ctypes.byref(n)))
        return n.value

    def items(self):
        """Every (number, entity) pair, by number."""
        while True:
            cap = len(self)
            nums, ents, count = (c_uint32 * cap)(), (c_uint64 * cap)(), c_size_t()
            _check(_L.bk_ecs_entity_map_entries(self._handle, nums, ents, cap, ctypes.byref(count)))
            if count.value <= cap:
                return [(nums[i], ents[i]) for i in range(count.value)]
