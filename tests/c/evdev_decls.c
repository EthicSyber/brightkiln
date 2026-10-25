/* Checks the evdev declarations in src/gamepad/evdev.rs against the kernel's and the C library's headers. Every numeric
 * constant evdev.rs declares is compared by scripts/check_evdev_decls.sh, which includes the assertions it generates
 * (BK_RUST_CONSTS); the structures, functions and request numbers are restated here. Keep it in step with evdev.rs. */
#include <errno.h>
#include <linux/input.h>
#include <poll.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/inotify.h>
#include <sys/ioctl.h>
#include <unistd.h>

#include BK_RUST_CONSTS

#define SAME(f, type) _Static_assert(__builtin_types_compatible_p(__typeof__(&f), type), #f " differs from evdev.rs")
SAME(close, int (*)(int));
SAME(read, ssize_t (*)(int, void *, size_t));
SAME(write, ssize_t (*)(int, const void *, size_t));
SAME(ioctl, int (*)(int, unsigned long, ...));
SAME(poll, int (*)(struct pollfd *, nfds_t, int));
SAME(inotify_init1, int (*)(int));
SAME(inotify_add_watch, int (*)(int, const char *, uint32_t));
_Static_assert(__builtin_types_compatible_p(nfds_t, unsigned long), "nfds_t: c_ulong");
_Static_assert(__builtin_types_compatible_p(ssize_t, long), "ssize_t: isize");
_Static_assert(IN_CLOEXEC == 02000000, "IN_CLOEXEC (all but SPARC)");

/* the structures, as evdev.rs lays them out */
_Static_assert(sizeof(struct pollfd) == 8 && offsetof(struct pollfd, events) == 4, "pollfd");
_Static_assert(sizeof(struct input_event) == 2 * sizeof(long) + 8, "input_event: two longs, then type, code, value");
_Static_assert(offsetof(struct input_event, type) == 2 * sizeof(long), "input_event.type");
_Static_assert(offsetof(struct input_event, value) == 2 * sizeof(long) + 4, "input_event.value");
_Static_assert(sizeof(struct input_id) == 8 && offsetof(struct input_id, product) == 4, "input_id");
_Static_assert(sizeof(struct input_absinfo) == 24 && offsetof(struct input_absinfo, minimum) == 4, "input_absinfo");
_Static_assert(offsetof(struct input_absinfo, maximum) == 8, "input_absinfo.maximum");
_Static_assert(offsetof(struct ff_effect, id) == 2 && offsetof(struct ff_effect, trigger) == 6, "ff_effect");
_Static_assert(offsetof(struct ff_effect, replay) == 10, "ff_effect.replay");
_Static_assert(offsetof(struct ff_replay, length) == 0, "ff_replay.length first");
_Static_assert(offsetof(struct ff_effect, u) == 16, "ff_effect.u");
_Static_assert(offsetof(struct ff_rumble_effect, strong_magnitude) == 0, "rumble: strong first");
_Static_assert(offsetof(struct ff_rumble_effect, weak_magnitude) == 2, "rumble: then weak");
_Static_assert(sizeof(struct ff_effect) == 16 + sizeof(struct ff_periodic_effect), "the union is its periodic member");
_Static_assert(offsetof(struct ff_periodic_effect, custom_len) == 20, "ff_periodic_effect.custom_len");

/* the request numbers evdev.rs's tests expect (64-bit, generic _IOC encoding) */
#if __SIZEOF_POINTER__ == 8 && (defined(__x86_64__) || defined(__aarch64__))
_Static_assert(sizeof(struct ff_effect) == 48, "ff_effect is 48 bytes");
_Static_assert(EVIOCGID == 0x80084502, "");
_Static_assert(EVIOCGNAME(256) == 0x81004506, "");
_Static_assert(EVIOCGKEY(96) == 0x80604518, "");
_Static_assert(EVIOCGBIT(0, 4) == 0x80044520, "");
_Static_assert(EVIOCGBIT(EV_KEY, 96) == 0x80604521, "");
_Static_assert(EVIOCGBIT(EV_ABS, 8) == 0x80084523, "");
_Static_assert(EVIOCGBIT(EV_FF, 16) == 0x80104535, "");
_Static_assert(EVIOCGABS(ABS_Y) == 0x80184541, "");
_Static_assert(EVIOCSFF == 0x40304580, "");
#endif
