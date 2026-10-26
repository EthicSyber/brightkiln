/* The input actions C API from C, with no window or gamepad needed: adding and naming actions, bindings as text,
 * edges and values from window events, raw input and virtual-pad events, save/load (and a bad text changing
 * nothing), conflicts, listening (plain and for an action), labels, and misuse (null, freed and wrong-kind handles,
 * unknown ids), chords and a set limited to one pad.
 * Build (-DBK_WINDOW if the library has windows): cc -Wall -Wextra -Werror -DBK_WINDOW -Iinclude tests/c/actions_smoke.c -Ltarget/release -lbrightkiln */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define CHECK(cond, code)                                                     \
  do {                                                                        \
    if (!(cond)) {                                                            \
      char msg[256];                                                          \
      size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);       \
      msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;                       \
      fprintf(stderr, "check %d failed at line %d (%s)\n", code, __LINE__, msg); \
      return code;                                                            \
    }                                                                         \
  } while (0)

static int last_error_contains(const char *needle) {
  char msg[256];
  size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
  msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;
  return strstr(msg, needle) != NULL;
}

/* Text out of the API, zero-terminated (cut to fit). */
static char text_buf[1024];

static int bind(BkActions *a, uint32_t id, const char *b) { return bk_actions_bind(a, id, b, strlen(b)); }

static const char *label(const char *b, uint32_t kind) {
  size_t n = 0;
  if (bk_actions_label(b, strlen(b), kind, (uint8_t *)text_buf, sizeof text_buf - 1, &n) != BK_OK) return "(error)";
  text_buf[n < sizeof text_buf - 1 ? n : sizeof text_buf - 1] = 0;
  return text_buf;
}

static const char *taken(BkActions *a) {
  size_t n = 0;
  if (bk_actions_take_listened(a, (uint8_t *)text_buf, sizeof text_buf - 1, &n) != 1) return NULL;
  text_buf[n] = 0;
  return text_buf;
}

#define DOWN_PRESSED_RELEASED(a, id) \
  (bk_actions_down(a, id) * 100 + bk_actions_pressed(a, id) * 10 + bk_actions_released(a, id))

int main(void) {
  BkActions *a = NULL;
  CHECK(bk_actions_new(&a) == BK_OK && a != NULL, 1);
  uint32_t jump = 99, move = 99, count = 0, kind = 9;
  CHECK(bk_actions_add_button(a, "jump", 4, &jump) == BK_OK && jump == 0, 2);
  CHECK(bk_actions_add_axis(a, "move_x", 6, &move) == BK_OK && move == 1, 3);
  CHECK(bk_actions_add_button(a, "jump", 4, NULL) == BK_ERR_INVALID && last_error_contains("already"), 4);
  CHECK(bk_actions_add_button(a, "has space", 9, NULL) == BK_ERR_INVALID, 5);
  CHECK(bk_actions_count(a, &count) == BK_OK && count == 2, 6);
  uint32_t found = 9;
  CHECK(bk_actions_id(a, "move_x", 6, &found) == 1 && found == move, 7);
  CHECK(bk_actions_id(a, "nope", 4, &found) == 0, 8);
  CHECK(bk_actions_kind(a, move, &kind) == BK_OK && kind == BK_ACTION_KIND_AXIS, 9);
  CHECK(bk_actions_kind(a, jump, &kind) == BK_OK && kind == BK_ACTION_KIND_BUTTON, 10);
  size_t n = 0;
  CHECK(bk_actions_name(a, move, (uint8_t *)text_buf, 3, &n) == BK_OK && n == 6 && memcmp(text_buf, "mov", 3) == 0, 11);
  CHECK(bk_actions_down(a, 7) == BK_ERR_INVALID && last_error_contains("no action has the id 7"), 12);

  /* bindings as text */
  CHECK(bind(a, jump, "key space") == BK_OK && bind(a, jump, "pad south") == BK_OK, 13);
  CHECK(bind(a, jump, "mouse left") == BK_OK && bind(a, jump, "key space") == BK_OK, 14);
  CHECK(bind(a, jump, "keys a d") == BK_ERR_INVALID && last_error_contains("button action"), 15);
  CHECK(bind(a, jump, "key nosuchkey") == BK_ERR_INVALID && last_error_contains("nosuchkey"), 16);
  CHECK(bind(a, move, "keys a d") == BK_OK && bind(a, move, "pad left_x") == BK_OK, 17);
  CHECK(bk_actions_binding_count(a, jump, &count) == BK_OK && count == 3, 18);
  CHECK(bk_actions_binding(a, jump, 1, (uint8_t *)text_buf, sizeof text_buf, &n) == 1, 19);
  CHECK(n == 9 && memcmp(text_buf, "pad south", 9) == 0, 20);
  CHECK(bk_actions_binding(a, jump, 3, (uint8_t *)text_buf, sizeof text_buf, &n) == 0, 21);
  CHECK(bk_actions_unbind(a, jump, "mouse left", 10) == 1 && bk_actions_unbind(a, jump, "mouse left", 10) == 0, 22);

#if defined(BK_WINDOW) /* the library's window events (not in a build without windows) */
  /* window events: a tap between two updates shows as pressed and released; auto-repeats are ignored */
  BkInputEvent e;
  memset(&e, 0, sizeof e);
  e.kind = BK_EV_KEYDOWN;
  e.a = BK_K_SPACE;
  CHECK(bk_actions_handle_event(a, &e) == BK_OK, 23);
  CHECK(bk_actions_update(a) == BK_OK && DOWN_PRESSED_RELEASED(a, jump) == 110, 24);
  e.c = 1; /* a repeat */
  CHECK(bk_actions_handle_event(a, &e) == BK_OK && bk_actions_update(a) == BK_OK, 25);
  CHECK(DOWN_PRESSED_RELEASED(a, jump) == 100, 26);
  e.kind = BK_EV_KEYUP;
  e.c = 0;
  CHECK(bk_actions_handle_event(a, &e) == BK_OK && bk_actions_update(a) == BK_OK, 27);
  CHECK(DOWN_PRESSED_RELEASED(a, jump) == 1, 28);
  CHECK(bk_actions_handle_event(a, NULL) == BK_ERR_NULL, 29);
#endif

  /* raw input: a pair of keys and a stick, the furthest wins; vector() caps the length */
  float v = 9, vx = 9, vy = 9;
  CHECK(bk_actions_handle_input(a, BK_ACTION_INPUT_KEY, 0, BK_K_D, 1) == BK_OK && bk_actions_update(a) == BK_OK, 30);
  CHECK(bk_actions_value(a, move, &v) == BK_OK && v == 1.0f && bk_actions_pressed(a, move) == 1, 31);
  CHECK(bk_actions_handle_input(a, BK_ACTION_INPUT_FOCUS_LOST, 0, 0, 0) == BK_OK && bk_actions_update(a) == BK_OK, 32);
  CHECK(bk_actions_value(a, move, &v) == BK_OK && v == 0.0f && bk_actions_released(a, move) == 1, 33);
  CHECK(bk_actions_handle_input(a, 42, 0, 0, 0) == BK_ERR_INVALID, 34);
  CHECK(bk_actions_set_deadzone(a, move, 0.2f) == BK_OK && bk_actions_set_deadzone(a, move, 1.0f) == BK_ERR_INVALID, 35);
  CHECK(bk_actions_deadzone(a, move, &v) == BK_OK && v == 0.2f, 36);
  CHECK(bk_actions_set_threshold(a, jump, 0.0f) == BK_ERR_INVALID && bk_actions_threshold(a, jump, &v) == BK_OK, 37);
  CHECK(v == BK_ACTION_DEFAULT_THRESHOLD, 38);
  CHECK(bk_actions_handle_input(a, BK_ACTION_INPUT_PAD_AXIS, 3, BK_PAD_AXIS_LEFTX, -0.6f) == BK_OK, 39);
  CHECK(bk_actions_update(a) == BK_OK && bk_actions_value(a, move, &v) == BK_OK && fabsf(v + 0.5f) < 1e-6f, 40);
  CHECK(bk_actions_vector(a, move, move, &vx, &vy) == BK_OK && fabsf(vx * vx + vy * vy - 0.5f) < 1e-6f, 41);
  CHECK(bk_actions_handle_input(a, BK_ACTION_INPUT_PAD_REMOVED, 3, 0, 0) == BK_OK && bk_actions_update(a) == BK_OK, 42);
  CHECK(bk_actions_value(a, move, &v) == BK_OK && v == 0.0f, 43);

  /* virtual-pad events */
  BkGamepads *g = NULL;
  uint64_t vp = 0;
  CHECK(bk_gamepads_new_virtual_only(&g) == BK_OK, 44);
  CHECK(bk_gamepads_add_virtual(g, "Bot", 3, BK_PAD_KIND_XBOX, &vp) == BK_OK, 45);
  CHECK(bk_gamepads_update(g) == BK_OK, 46);
  CHECK(bk_gamepads_virtual_button(g, vp, BK_PAD_BUTTON_SOUTH, 1) == BK_OK && bk_gamepads_update(g) == BK_OK, 47);
  BkGamepadEvent pe;
  while (bk_gamepads_poll_event(g, &pe) == 1) CHECK(bk_actions_handle_pad(a, &pe) == BK_OK, 48);
  CHECK(bk_actions_update(a) == BK_OK && DOWN_PRESSED_RELEASED(a, jump) == 110, 49);
  CHECK(bk_gamepads_remove_virtual(g, vp) == BK_OK && bk_gamepads_update(g) == BK_OK, 50);
  while (bk_gamepads_poll_event(g, &pe) == 1) CHECK(bk_actions_handle_pad(a, &pe) == BK_OK, 51);
  CHECK(bk_actions_update(a) == BK_OK && DOWN_PRESSED_RELEASED(a, jump) == 1, 52);
  CHECK(bk_gamepads_free(g) == BK_OK, 53);

  /* save and load */
  CHECK(bk_actions_save(a, NULL, 0, &n) == BK_OK && n > 0 && n < sizeof text_buf, 54);
  CHECK(bk_actions_save(a, (uint8_t *)text_buf, sizeof text_buf, &n) == BK_OK, 55);
  text_buf[n] = 0;
  const char *want = "button jump = key space, pad south\naxis move_x (deadzone 0.2) = keys a d, pad left_x\n";
  CHECK(strcmp(text_buf, want) == 0, 56);
  const char *bad = "button jump = key q\naxis move_x = key nope";
  CHECK(bk_actions_load(a, bad, strlen(bad)) == BK_ERR_INVALID && last_error_contains("line 2"), 57);
  CHECK(bk_actions_binding_count(a, jump, &count) == BK_OK && count == 2, 58); /* nothing changed */
  const char *good = "button jump = key q; button fire = mouse left";
  CHECK(bk_actions_load(a, good, strlen(good)) == BK_OK && bk_actions_count(a, &count) == BK_OK && count == 3, 59);
  CHECK(bk_actions_binding_count(a, jump, &count) == BK_OK && count == 1, 60);

  /* conflicts */
  uint32_t ids[4];
  size_t nids = 0;
  CHECK(bk_actions_conflicts(a, "key d", 5, ids, 4, &nids) == BK_OK && nids == 1 && ids[0] == move, 61);
  CHECK(bk_actions_conflicts(a, "pad left_x-", 11, NULL, 0, &nids) == BK_OK && nids == 1, 62);
  CHECK(bk_actions_conflicts(a, "key z", 5, ids, 4, &nids) == BK_OK && nids == 0, 63);
  CHECK(bk_actions_conflicts(a, "key d", 5, NULL, 4, &nids) == BK_ERR_NULL, 64);

  /* listening: plain hears a stick's half, listen_for an axis action hears the whole axis */
  CHECK(bk_actions_listen(a) == BK_OK && bk_actions_listening(a) == 1, 65);
  CHECK(bk_actions_handle_input(a, BK_ACTION_INPUT_PAD_AXIS, 1, BK_PAD_AXIS_RIGHTY, -0.9f) == BK_OK, 66);
  CHECK(bk_actions_listening(a) == 0 && taken(a) && strcmp(text_buf, "pad right_y-") == 0 && !taken(a), 67);
  CHECK(bk_actions_handle_input(a, BK_ACTION_INPUT_PAD_AXIS, 1, BK_PAD_AXIS_RIGHTY, 0) == BK_OK, 68);
  CHECK(bk_actions_listen_for(a, move) == BK_OK, 69);
  CHECK(bk_actions_handle_input(a, BK_ACTION_INPUT_PAD_AXIS, 1, BK_PAD_AXIS_RIGHTY, -0.9f) == BK_OK, 70);
  CHECK(taken(a) && strcmp(text_buf, "pad right_y") == 0, 71);
  CHECK(bind(a, move, text_buf) == BK_OK && bk_actions_update(a) == BK_OK, 72);
  CHECK(bk_actions_value(a, move, &v) == BK_OK && v == 0.0f && bk_actions_pressed(a, move) == 0, 73); /* held back */
  CHECK(bk_actions_listen_for(a, 77) == BK_ERR_INVALID, 74);
  CHECK(bk_actions_listen(a) == BK_OK && bk_actions_cancel_listen(a) == BK_OK && bk_actions_listening(a) == 0, 75);

  /* labels */
  CHECK(strcmp(label("key pageup", BK_PAD_KIND_UNKNOWN), "Page Up") == 0, 76);
  CHECK(strcmp(label("keys a d", BK_PAD_KIND_UNKNOWN), "A / D") == 0, 77);
  CHECK(strcmp(label("pad left_x-", BK_PAD_KIND_UNKNOWN), "Left Stick \xe2\x86\x90") == 0, 78);
  CHECK(strcmp(label("pad south", BK_PAD_KIND_XBOX), "A") == 0, 79);
  CHECK(strcmp(label("pad trigger_right", BK_PAD_KIND_PLAYSTATION), "R2") == 0, 80);
  CHECK(bk_actions_label("pad south", 9, 9, NULL, 0, &n) == BK_ERR_INVALID, 81);
  CHECK(bk_actions_label("pad nope", 8, 0, NULL, 0, &n) == BK_ERR_INVALID, 82);

  /* chords, and a set limited to one pad */
  {
    BkActions *b = NULL;
    uint32_t down = 0, save = 0, jump = 0, pad = 9;
    const char *t = "button down = key s; button save = key ctrl+s; button jump = pad south";
    CHECK(bk_actions_new(&b) == BK_OK && bk_actions_load(b, t, strlen(t)) == BK_OK, 89);
    CHECK(bk_actions_id(b, "down", 4, &down) == 1 && bk_actions_id(b, "save", 4, &save) == 1, 90);
    CHECK(bk_actions_id(b, "jump", 4, &jump) == 1, 91);
    CHECK(bk_actions_handle_input(b, BK_ACTION_INPUT_KEY, 0, BK_K_LCTRL, 1) == BK_OK, 92);
    CHECK(bk_actions_handle_input(b, BK_ACTION_INPUT_KEY, 0, BK_K_S, 1) == BK_OK && bk_actions_update(b) == BK_OK, 93);
    CHECK(bk_actions_down(b, save) == 1 && bk_actions_down(b, down) == 0, 94);
    CHECK(strcmp(label("key ctrl+s", BK_PAD_KIND_UNKNOWN), "Ctrl+S") == 0, 95);
    CHECK(bind(b, down, "key ctrl+lshift") == BK_ERR_INVALID, 96);
    CHECK(bk_actions_pad(b, &pad) == BK_OK && pad == 0, 97);
    CHECK(bk_actions_set_pad(b, 2) == BK_OK && bk_actions_pad(b, &pad) == BK_OK && pad == 2, 98);
    CHECK(bk_actions_handle_input(b, BK_ACTION_INPUT_PAD_BUTTON, 1, BK_PAD_BUTTON_SOUTH, 1) == BK_OK, 99);
    CHECK(bk_actions_update(b) == BK_OK && bk_actions_down(b, jump) == 0, 100); /* not its pad */
    CHECK(bk_actions_handle_input(b, BK_ACTION_INPUT_PAD_BUTTON, 2, BK_PAD_BUTTON_SOUTH, 1) == BK_OK, 101);
    CHECK(bk_actions_update(b) == BK_OK && bk_actions_down(b, jump) == 1 && bk_actions_pad_lost(b) == 0, 102);
    CHECK(bk_actions_handle_input(b, BK_ACTION_INPUT_PAD_REMOVED, 2, 0, 0) == BK_OK && bk_actions_update(b) == BK_OK, 103);
    CHECK(bk_actions_down(b, jump) == 0 && bk_actions_pad_lost(b) == 1, 104);
    CHECK(bk_actions_set_pad(b, 0) == BK_OK && bk_actions_update(b) == BK_OK && bk_actions_down(b, jump) == 1, 105);
    CHECK(bk_actions_pad(b, NULL) == BK_ERR_NULL && bk_actions_free(b) == BK_OK, 106);
  }

  /* misuse */
  CHECK(bk_actions_update(NULL) == BK_ERR_NULL, 83);
  CHECK(bk_actions_update((BkActions *)(uintptr_t)0x1234) == BK_ERR_HANDLE, 84);
  CHECK(bk_actions_update((BkActions *)g) == BK_ERR_HANDLE, 85); /* a freed gamepads handle */
  CHECK(bk_actions_live_handles() == 1, 86);
  CHECK(bk_actions_free(a) == BK_OK && bk_actions_free(a) == BK_ERR_HANDLE && bk_actions_free(NULL) == BK_OK, 87);
  CHECK(bk_actions_live_handles() == 0, 88);
  printf("actions C smoke test: ok\n");
  return 0;
}
