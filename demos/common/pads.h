/* Names and texts of gamepads, as Python's gamepad module gives them (its BUTTON_NAMES, a PadEvent's text). */
#ifndef PADS_H
#define PADS_H
#include "demo_common.h"

/* The standard buttons' names, by number. */
static inline const char *button_name(int button) {
  static const char *const names[] = {
      "south", "east", "west", "north", "back", "guide", "start", "left_stick", "right_stick", "left_shoulder",
      "right_shoulder", "dpad_up", "dpad_down", "dpad_left", "dpad_right", "misc1", "paddle1", "paddle2",
      "paddle3", "paddle4", "touchpad"};
  return names[button];
}

/* The standard axes' names, by number. */
static inline const char *axis_name(int axis) {
  static const char *const names[] = {"left_x", "left_y", "right_x", "right_y", "trigger_left", "trigger_right"};
  return names[axis];
}

/* A kind of pad (its number) as a word. */
static inline const char *pad_kind_name(uint32_t kind) {
  static const char *const names[] = {"unknown", "xbox", "playstation", "nintendo"};
  return names[kind < COUNT(names) ? kind : 0];
}

/* What a pad did, on one line. */
static inline const char *pad_event_text(const BkGamepadEvent *e, char *buf, size_t cap) {
  switch (e->kind) {
    case BK_PAD_EV_ADDED: put(buf, cap, "PadEvent(ADDED pad=%u slot=%d)", e->pad, e->control); break;
    case BK_PAD_EV_REMOVED: put(buf, cap, "PadEvent(REMOVED pad=%u)", e->pad); break;
    case BK_PAD_EV_BUTTONDOWN:
      put(buf, cap, "PadEvent(BUTTONDOWN pad=%u button=%s)", e->pad, button_name(e->control));
      break;
    case BK_PAD_EV_BUTTONUP:
      put(buf, cap, "PadEvent(BUTTONUP pad=%u button=%s)", e->pad, button_name(e->control));
      break;
    default: put(buf, cap, "PadEvent(AXIS pad=%u axis=%s value=%.3f)", e->pad, axis_name(e->control), e->value);
  }
  return buf;
}

/* What is known about a pad, on one line. */
static inline const char *pad_info_text(const BkGamepadInfo *i, char *buf, size_t cap) {
  put(buf, cap, "PadInfo(id=%u, slot=%u, name='%s', %04x:%04x, kind=%s%s)", i->id, i->slot, (const char *)i->name,
      i->vendor, i->product, pad_kind_name(i->kind), i->known ? "" : " (guessed)");
  return buf;
}
#endif
