/* Names and texts of gamepads, as Python's gamepad module gives them (a PadEvent's text). */
#ifndef PADS_H
#define PADS_H
#include "demo_common.h"

/* A standard button's name (kept, zero-terminated, from the first time it is asked for). */
static inline const char *button_name(int button) {
  static char names[BK_PAD_BUTTON_COUNT][32];
  check(bk_gamepad_button_name(button, (uint8_t *)names[button], sizeof names[button] - 1, NULL), "a button's name");
  return names[button];
}

/* A standard axis's name, kept the same way. */
static inline const char *axis_name(int axis) {
  static char names[BK_PAD_AXIS_COUNT][32];
  check(bk_gamepad_axis_name(axis, (uint8_t *)names[axis], sizeof names[axis] - 1, NULL), "an axis's name");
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
