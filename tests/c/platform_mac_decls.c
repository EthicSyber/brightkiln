/* Checks the macOS declarations of src/platform against Apple's SDK headers: the type of every function (in the headers'
 * own types, whose sizes are asserted to be those of the Rust types used), the structures and the constants. Compiled
 * by scripts/check_platform_decls.sh on macOS. Keep it in step with the Rust files. */
#include <CoreFoundation/CoreFoundation.h>
#include <CoreGraphics/CoreGraphics.h>
#include <fcntl.h>
#include <sys/event.h>
#include <time.h>
#include <stddef.h>
#include <stdint.h>

#define SIG(f, ...) _Static_assert(__builtin_types_compatible_p(__typeof__(&f), __VA_ARGS__), #f " has another type")
#define SIZE(t, n) _Static_assert(sizeof(t) == (n), #t " is not " #n " bytes")
#define VALUE(c, n) _Static_assert((c) == (n), #c " is not " #n)

/* The Rust side: CFIndex = isize */
SIZE(CFIndex, sizeof(void *));

/* watch/kqueue.rs */
SIG(kqueue, int (*)(void));
SIG(kevent, int (*)(int, const struct kevent *, int, struct kevent *, int, const struct timespec *));
SIZE(struct kevent, 32);
_Static_assert(offsetof(struct kevent, filter) == 8 && offsetof(struct kevent, flags) == 10 &&
               offsetof(struct kevent, fflags) == 12 && offsetof(struct kevent, data) == 16 &&
               offsetof(struct kevent, udata) == 24, "struct kevent");
SIZE(struct timespec, 16);
VALUE(EVFILT_VNODE, -4);
VALUE(EVFILT_USER, -10);
VALUE(EV_ADD, 0x1);
VALUE(EV_CLEAR, 0x20);
VALUE(NOTE_DELETE, 0x1);
VALUE(NOTE_WRITE, 0x2);
VALUE(NOTE_EXTEND, 0x4);
VALUE(NOTE_ATTRIB, 0x8);
VALUE(NOTE_LINK, 0x10);
VALUE(NOTE_RENAME, 0x20);
VALUE(NOTE_REVOKE, 0x40);
VALUE(NOTE_TRIGGER, 0x01000000);
VALUE(O_NONBLOCK, 0x4);
VALUE(O_EVTONLY, 0x8000);
VALUE(O_SYMLINK, 0x00200000);

/* monitor.rs */
SIZE(CGDirectDisplayID, 4);
SIG(CGDisplayCopyColorSpace, CGColorSpaceRef (*)(CGDirectDisplayID));
SIG(CGColorSpaceCopyICCData, CFDataRef (*)(CGColorSpaceRef));
SIG(CFDataGetLength, CFIndex (*)(CFDataRef));
SIG(CFDataGetBytePtr, const UInt8 *(*)(CFDataRef));

int main(void) { return 0; }
