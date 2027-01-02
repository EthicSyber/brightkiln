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
#include <errno.h>
#include <signal.h>
#include <sys/ioctl.h>
#include <termios.h>
#include BK_RUST_CONSTS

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

/* terminal/unix.rs and terminal/macos.rs: signals and modes come from the Rust file; here the structures and functions */
#include <signal.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/select.h>
#include <termios.h>
SIG(tcgetattr, int (*)(int, struct termios *));
SIG(tcsetattr, int (*)(int, int, const struct termios *));
SIG(tcgetpgrp, pid_t (*)(int));
SIG(getpgrp, pid_t (*)(void));
SIG(getpid, pid_t (*)(void));
SIG(pthread_sigmask, int (*)(int, const sigset_t *, sigset_t *));
SIG(raise, int (*)(int));
SIG(kill, int (*)(pid_t, int));
SIG(atexit, int (*)(void (*)(void)));
_Static_assert(sizeof(pid_t) == 4 && sizeof(struct winsize) == 8 && offsetof(struct winsize, ws_row) == 0 &&
               offsetof(struct winsize, ws_col) == 2 && offsetof(struct winsize, ws_xpixel) == 4 &&
               offsetof(struct winsize, ws_ypixel) == 6, "winsize");
_Static_assert(sizeof(void *) == sizeof(SIG_DFL) && EIO == 5 && ENXIO == 6, "handlers, errors");
/* (sigaction, sigemptyset and sigaddset are macros too, and sigemptyset's type is checked by calling it) */
_Static_assert(__builtin_types_compatible_p(__typeof__(&(sigaction)), int (*)(int, const struct sigaction *, struct sigaction *)), "sigaction");
_Static_assert(__builtin_types_compatible_p(__typeof__(&(sigemptyset)), int (*)(sigset_t *)), "sigemptyset");
_Static_assert(__builtin_types_compatible_p(__typeof__(&(sigaddset)), int (*)(sigset_t *, int)), "sigaddset");
SIG(ioctl, int (*)(int, unsigned long, ...));
SIG(__error, int *(*)(void));
SIG(select, int (*)(int, fd_set *, fd_set *, fd_set *, struct timeval *));
_Static_assert(TIOCGWINSZ == 0x40087468, "TIOCGWINSZ");
SIZE(fd_set, 128);
_Static_assert(FD_SETSIZE == 1024 && sizeof(struct timeval) == 16 && offsetof(struct timeval, tv_usec) == 8, "select");
_Static_assert(sizeof(struct termios) == 72 && offsetof(struct termios, c_lflag) == 24 && offsetof(struct termios, c_cc) == 32 &&
               NCCS == 20 && offsetof(struct termios, c_ispeed) == 56, "termios");
_Static_assert(sizeof(sigset_t) == 4 && sizeof(struct sigaction) == 16 && offsetof(struct sigaction, sa_mask) == 8 &&
               offsetof(struct sigaction, sa_flags) == 12, "sigaction");

int main(void) { return 0; }
