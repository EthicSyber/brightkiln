/* The gamepad C API from C, with virtual pads only (no hardware needed): adding, polling and events agreeing,
 * deadzones, raw controls, rumble, removal releasing held controls, slots, the queue, and misuse (null, freed and
 * wrong-kind handles; one handle used from several threads).
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/gamepad_smoke.c -Ltarget/release -lbrightkiln -lpthread */
#include <math.h>
#include <pthread.h>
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

/* Takes every waiting event; returns how many, and copies up to `cap` of them. */
static int drain(BkGamepads *g, BkGamepadEvent *evs, int cap) {
  BkGamepadEvent e;
  int n = 0;
  while (bk_gamepads_poll_event(g, &e) == 1) {
    if (n < cap) evs[n] = e;
    n++;
  }
  return n;
}

struct shared { BkGamepads *pads; uint64_t vpad; int failures; };

static void *hammer(void *arg) {
  struct shared *s = arg;
  BkGamepadEvent e;
  for (int i = 0; i < 500; i++) {
    if (bk_gamepads_virtual_button(s->pads, s->vpad, BK_PAD_BUTTON_SOUTH, i & 1) != BK_OK) s->failures++;
    if (bk_gamepads_update(s->pads) != BK_OK) s->failures++;
    while (bk_gamepads_poll_event(s->pads, &e) == 1) {
    }
  }
  return NULL;
}

int main(void) {
  BkGamepads *g = NULL;
  CHECK(bk_gamepads_new_virtual_only(&g) == BK_OK && g != NULL, 1);
  size_t count = 99;
  CHECK(bk_gamepads_pads(g, NULL, 0, &count) == BK_OK && count == 0, 2);

  /* a virtual pad appears at the next update, with its id and slot in BK_PAD_EV_ADDED */
  uint64_t v1 = 0;
  CHECK(bk_gamepads_add_virtual(g, "Bot One", 7, BK_PAD_KIND_XBOX, &v1) == BK_OK && v1 != 0, 3);
  CHECK(bk_gamepads_update(g) == BK_OK, 4);
  BkGamepadEvent evs[64];
  CHECK(drain(g, evs, 64) == 1 && evs[0].kind == BK_PAD_EV_ADDED && evs[0].control == 0, 5);
  uint32_t p1 = evs[0].pad, ids[4];
  CHECK(bk_gamepads_pads(g, ids, 4, &count) == BK_OK && count == 1 && ids[0] == p1, 6);
  BkGamepadInfo info;
  CHECK(bk_gamepads_info(g, p1, &info) == 1, 7);
  CHECK(info.id == p1 && info.slot == 0 && strcmp((const char *)info.name, "Bot One") == 0, 8);
  CHECK(info.kind == BK_PAD_KIND_XBOX && info.known == 1 && info.raw_buttons == BK_PAD_BUTTON_COUNT, 9);
  CHECK(info.raw_axes == BK_PAD_AXIS_COUNT && info.raw_hats == 0, 10);
  CHECK(bk_gamepads_info(g, 999, &info) == 0, 11);

  /* a press and release between two updates both show, in order; the state follows the events taken */
  CHECK(bk_gamepads_virtual_button(g, v1, BK_PAD_BUTTON_EAST, 1) == BK_OK, 12);
  CHECK(bk_gamepads_virtual_button(g, v1, BK_PAD_BUTTON_EAST, 0) == BK_OK, 13);
  CHECK(bk_gamepads_virtual_button(g, v1, BK_PAD_BUTTON_START, 1) == BK_OK, 14);
  CHECK(bk_gamepads_update(g) == BK_OK, 15);
  size_t pending = 0;
  uint64_t dropped = 9;
  CHECK(bk_gamepads_queue(g, &pending, &dropped) == BK_OK && pending == 3 && dropped == 0, 16);
  CHECK(bk_gamepads_button_down(g, p1, BK_PAD_BUTTON_START) == 0, 17); /* not taken yet */
  CHECK(drain(g, evs, 64) == 3, 18);
  CHECK(evs[0].kind == BK_PAD_EV_BUTTONDOWN && evs[0].control == BK_PAD_BUTTON_EAST, 19);
  CHECK(evs[1].kind == BK_PAD_EV_BUTTONUP && evs[1].control == BK_PAD_BUTTON_EAST, 20);
  CHECK(evs[2].kind == BK_PAD_EV_BUTTONDOWN && evs[2].control == BK_PAD_BUTTON_START, 21);
  CHECK(bk_gamepads_button_down(g, p1, BK_PAD_BUTTON_START) == 1, 22);
  CHECK(bk_gamepads_button_down(g, p1, BK_PAD_BUTTON_EAST) == 0, 23);
  uint32_t mask = 0;
  CHECK(bk_gamepads_buttons(g, p1, &mask) == BK_OK && mask == 1u << BK_PAD_BUTTON_START, 24);
  int32_t down = -1;
  CHECK(bk_gamepads_raw_button(g, p1, BK_PAD_BUTTON_START, &down) == 1 && down == 1, 25);
  CHECK(bk_gamepads_raw_button(g, p1, 500, &down) == 0, 26);

  /* axes: the radial stick deadzone, the trigger deadzone, one event per axis per update */
  float stick = 0, trig = 0, value = 0;
  CHECK(bk_gamepads_deadzone(g, p1, &stick, &trig) == 1, 27);
  CHECK(stick == (float)BK_PAD_DEFAULT_STICK_DEADZONE && trig == (float)BK_PAD_DEFAULT_TRIGGER_DEADZONE, 28);
  CHECK(bk_gamepads_virtual_axis(g, v1, BK_PAD_AXIS_LEFTX, 0.1f) == BK_OK, 29); /* inside the deadzone */
  CHECK(bk_gamepads_virtual_axis(g, v1, BK_PAD_AXIS_TRIGGERRIGHT, 0.3f) == BK_OK, 30);
  CHECK(bk_gamepads_virtual_axis(g, v1, BK_PAD_AXIS_TRIGGERRIGHT, 1.0f) == BK_OK, 31);
  CHECK(bk_gamepads_update(g) == BK_OK, 32);
  CHECK(drain(g, evs, 64) == 1 && evs[0].kind == BK_PAD_EV_AXIS, 33);
  CHECK(evs[0].control == BK_PAD_AXIS_TRIGGERRIGHT && evs[0].value == 1.0f, 34);
  CHECK(bk_gamepads_axis(g, p1, BK_PAD_AXIS_LEFTX, &value) == BK_OK && value == 0.0f, 35);
  float raw = 0;
  CHECK(bk_gamepads_raw_axis(g, p1, BK_PAD_AXIS_LEFTX, &raw) == 1 && fabsf(raw - 0.1f) < 1e-6f, 36);
  CHECK(bk_gamepads_set_deadzone(g, p1, 0.0f, 0.0f) == BK_OK, 37);
  CHECK(bk_gamepads_update(g) == BK_OK && drain(g, evs, 64) == 1, 38);
  CHECK(bk_gamepads_axis(g, p1, BK_PAD_AXIS_LEFTX, &value) == BK_OK && fabsf(value - 0.1f) < 1e-6f, 39);
  CHECK(bk_gamepads_set_deadzone(g, p1, 1.0f, 0.0f) == BK_ERR_INVALID, 40);
  CHECK(bk_gamepads_set_deadzone(g, 999, 0.1f, 0.1f) == BK_ERR_INVALID, 41);
  uint8_t hat = 0;
  CHECK(bk_gamepads_raw_hat(g, p1, 0, &hat) == 0, 42); /* virtual pads have no hats */

  /* a pad that is not connected reads as at rest; bad numbers are errors */
  CHECK(bk_gamepads_button_down(g, 999, BK_PAD_BUTTON_SOUTH) == 0, 43);
  CHECK(bk_gamepads_axis(g, 999, BK_PAD_AXIS_LEFTY, &value) == BK_OK && value == 0.0f, 44);
  CHECK(bk_gamepads_button_down(g, p1, BK_PAD_BUTTON_COUNT) == BK_ERR_INVALID, 45);
  CHECK(bk_gamepads_axis(g, p1, -1, &value) == BK_ERR_INVALID, 46);
  CHECK(bk_gamepads_virtual_axis(g, v1, BK_PAD_AXIS_LEFTY, NAN) == BK_ERR_INVALID, 47);
  CHECK(bk_gamepads_virtual_button(g, v1, 99, 1) == BK_ERR_INVALID, 48);

  /* rumble: a virtual pad keeps what was asked */
  float lo = 0, hi = 0;
  uint32_t ms = 0;
  CHECK(bk_gamepads_virtual_rumble(g, v1, &lo, &hi, &ms) == 0, 49);
  CHECK(bk_gamepads_rumble(g, p1, 0.25f, 0.75f, 300) == BK_OK, 50);
  CHECK(bk_gamepads_virtual_rumble(g, v1, &lo, &hi, &ms) == 1 && lo == 0.25f && hi == 0.75f && ms == 300, 51);
  CHECK(bk_gamepads_rumble(g, p1, 1.5f, 0.0f, 10) == BK_ERR_INVALID, 52);
  CHECK(bk_gamepads_rumble(g, 999, 0.5f, 0.5f, 10) == BK_ERR_INVALID, 53);

  /* a second pad takes slot 1; when the first goes, its held button and moved axes are released first */
  uint64_t v2 = 0;
  CHECK(bk_gamepads_add_virtual(g, "", 0, BK_PAD_KIND_PLAYSTATION, &v2) == BK_OK && v2 != v1, 54);
  CHECK(bk_gamepads_remove_virtual(g, v1) == BK_OK, 55);
  CHECK(bk_gamepads_update(g) == BK_OK, 56);
  int n = drain(g, evs, 64);
  CHECK(n == 5, 57);
  CHECK(evs[0].kind == BK_PAD_EV_ADDED && evs[0].control == 1, 58);
  uint32_t p2 = evs[0].pad;
  CHECK(p2 > p1, 59);
  CHECK(evs[1].kind == BK_PAD_EV_BUTTONUP && evs[1].pad == p1 && evs[1].control == BK_PAD_BUTTON_START, 60);
  CHECK(evs[2].kind == BK_PAD_EV_AXIS && evs[2].value == 0.0f, 61);
  CHECK(evs[3].kind == BK_PAD_EV_AXIS && evs[3].value == 0.0f, 62);
  CHECK(evs[4].kind == BK_PAD_EV_REMOVED && evs[4].pad == p1, 63);
  CHECK(bk_gamepads_pads(g, ids, 4, &count) == BK_OK && count == 1 && ids[0] == p2, 64);
  CHECK(bk_gamepads_info(g, p2, &info) == 1 && info.slot == 1 && info.name[0] == 0, 65);
  CHECK(bk_gamepads_virtual_button(g, v1, 0, 1) == BK_ERR_INVALID && last_error_contains("no such virtual pad"), 66);
  CHECK(bk_gamepads_virtual_rumble(g, v1, NULL, NULL, NULL) == BK_ERR_INVALID, 67);
  CHECK(bk_gamepads_remove_virtual(g, v1) == BK_ERR_INVALID, 68);
  CHECK(bk_gamepads_add_virtual(g, "x", 1, 9, &v1) == BK_ERR_INVALID, 69);
  CHECK(bk_gamepads_add_virtual(g, "\xff", 1, 0, &v1) == BK_ERR_INVALID, 70);

  /* the queue is bounded; skipped events still count toward the state */
  for (int i = 0; i < 700; i++) {
    CHECK(bk_gamepads_virtual_button(g, v2, BK_PAD_BUTTON_NORTH, 1) == BK_OK, 71);
    CHECK(bk_gamepads_virtual_button(g, v2, BK_PAD_BUTTON_NORTH, 0) == BK_OK, 72);
  }
  CHECK(bk_gamepads_virtual_button(g, v2, BK_PAD_BUTTON_WEST, 1) == BK_OK, 73);
  CHECK(bk_gamepads_update(g) == BK_OK, 74);
  CHECK(bk_gamepads_queue(g, &pending, &dropped) == BK_OK && pending == 1024 && dropped == 1401 - 1024, 75);
  CHECK(drain(g, evs, 64) == 1024, 76);
  CHECK(bk_gamepads_buttons(g, p2, &mask) == BK_OK && mask == 1u << BK_PAD_BUTTON_WEST, 77);

  /* one handle from several threads */
  struct shared s = {g, v2, 0};
  pthread_t t[4];
  for (int i = 0; i < 4; i++) pthread_create(&t[i], NULL, hammer, &s);
  for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
  CHECK(s.failures == 0, 78);

  /* mapping text: entries are read (virtual pads keep the standard mapping), errors name the line */
  uint32_t entries = 0;
  const char *text = "pad 054c:09cc playstation\nsouth = b1\n; pad 057e:2009 keep; trigger_left = b6";
  CHECK(bk_gamepads_add_mappings(g, text, strlen(text), &entries) == BK_OK && entries == 2, 96);
  CHECK(bk_gamepads_add_mappings(g, "pad 054c:09cc\njump = b1", 23, NULL) == BK_ERR_INVALID, 97);
  CHECK(last_error_contains("line 2") && last_error_contains("\"jump\""), 98);
  CHECK(bk_gamepads_add_mappings(g, NULL, 0, &entries) == BK_OK && entries == 0, 99);
  CHECK(bk_gamepads_add_mappings(g, NULL, 3, NULL) == BK_ERR_NULL, 100);
  size_t mlen = 0;
  char mtext[16];
  CHECK(bk_gamepads_mapping(g, p2, NULL, 0, &mlen) == 1 && mlen > 100, 101);
  CHECK(bk_gamepads_mapping(g, p2, (uint8_t *)mtext, sizeof mtext, NULL) == 1, 102);
  CHECK(memcmp(mtext, "pad 0000:0000 pl", 16) == 0, 103);
  CHECK(bk_gamepads_mapping(g, 999, NULL, 0, &mlen) == 0, 104);

  /* the standard controls' names */
  char name[8] = "";
  size_t nlen = 0;
  CHECK(bk_gamepad_button_name(BK_PAD_BUTTON_SOUTH, (uint8_t *)name, sizeof name, &nlen) == BK_OK, 105);
  CHECK(nlen == 5 && memcmp(name, "south", 5) == 0 && name[5] == 0, 106);
  CHECK(bk_gamepad_button_name(BK_PAD_BUTTON_LEFTSHOULDER, (uint8_t *)name, 4, &nlen) == BK_OK, 107);
  CHECK(nlen == 13 && memcmp(name, "lefth", 5) == 0, 108); /* cut to the 4 bytes given */
  CHECK(bk_gamepad_axis_name(BK_PAD_AXIS_TRIGGERRIGHT, NULL, 0, &nlen) == BK_OK && nlen == 13, 109);
  for (int i = 0; i < BK_PAD_BUTTON_COUNT; i++) CHECK(bk_gamepad_button_name(i, NULL, 0, NULL) == BK_OK, 110);
  for (int i = 0; i < BK_PAD_AXIS_COUNT; i++) CHECK(bk_gamepad_axis_name(i, NULL, 0, NULL) == BK_OK, 111);
  CHECK(bk_gamepad_button_name(BK_PAD_BUTTON_COUNT, NULL, 0, &nlen) == BK_ERR_INVALID, 112);
  CHECK(last_error_contains("no standard button 21") && nlen == 13, 113); /* nothing written */
  CHECK(bk_gamepad_axis_name(-1, NULL, 0, NULL) == BK_ERR_INVALID && last_error_contains("no standard axis -1"), 114);

  /* misuse: null, made-up and freed handles, null out-pointers */
  BkGamepadEvent e;
  CHECK(bk_gamepads_update(NULL) == BK_ERR_NULL, 79);
  CHECK(bk_gamepads_update((BkGamepads *)(uintptr_t)0x7fffffff) == BK_ERR_HANDLE, 80);
  CHECK(bk_gamepads_poll_event(g, NULL) == BK_ERR_NULL, 81);
  CHECK(bk_gamepads_pads(g, NULL, 4, &count) == BK_ERR_NULL, 82);
  CHECK(bk_gamepads_new_virtual_only(NULL) == BK_ERR_NULL, 83);
  CHECK(bk_gamepads_live_handles() >= 1, 84);
  CHECK(bk_gamepads_free(g) == BK_OK, 85);
  CHECK(bk_gamepads_poll_event(g, &e) == BK_ERR_HANDLE, 86);
  CHECK(bk_gamepads_free(g) == BK_ERR_HANDLE && last_error_contains("freed twice"), 87);
  CHECK(bk_gamepads_free(NULL) == BK_OK, 88);
#ifdef BK_AUDIO
  BkMixer *m = NULL;
  CHECK(bk_mixer_new(48000, 2, &m) == BK_OK, 89);
  CHECK(bk_gamepads_update((BkGamepads *)m) == BK_ERR_HANDLE, 90); /* a mixer is not a gamepads handle */
  CHECK(bk_mixer_free((BkMixer *)g) == BK_ERR_HANDLE, 91);          /* nor a freed gamepads handle a mixer */
  CHECK(bk_mixer_free(m) == BK_OK, 92);
#endif

  /* the system backend starts (with no pads here, or with whatever is plugged in) and stops cleanly */
  BkGamepads *sys = NULL;
  CHECK(bk_gamepads_new(&sys) == BK_OK, 93);
  for (int i = 0; i < 3; i++) CHECK(bk_gamepads_update(sys) == BK_OK, 94);
  drain(sys, evs, 64);
  CHECK(bk_gamepads_free(sys) == BK_OK, 95);
  puts("gamepad C ABI smoke test passed");
  return 0;
}
