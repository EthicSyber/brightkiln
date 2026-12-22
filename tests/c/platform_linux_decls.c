/* Checks the Linux declarations of src/platform against the C library's headers: the structures and functions restated
 * here, and every numeric constant, whose assertions scripts/check_platform_decls.sh generates (BK_RUST_CONSTS).
 * Keep it in step with the Rust files. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/eventfd.h>
#include <sys/inotify.h>
#include <unistd.h>
#include BK_RUST_CONSTS

#define SAME(f, ...) _Static_assert(__builtin_types_compatible_p(__typeof__(&f), __VA_ARGS__), #f " has another type")

/* watch/inotify.rs */
SAME(inotify_init1, int (*)(int));
SAME(inotify_add_watch, int (*)(int, const char *, uint32_t));
SAME(eventfd, int (*)(unsigned int, int));
SAME(poll, int (*)(struct pollfd *, nfds_t, int));
SAME(read, ssize_t (*)(int, void *, size_t));
SAME(write, ssize_t (*)(int, const void *, size_t));
SAME(close, int (*)(int));
_Static_assert(__builtin_types_compatible_p(nfds_t, unsigned long), "nfds_t");
_Static_assert(sizeof(struct pollfd) == 8 && offsetof(struct pollfd, events) == 4 && offsetof(struct pollfd, revents) == 6, "pollfd");
_Static_assert(sizeof(struct inotify_event) == 16 && offsetof(struct inotify_event, mask) == 4 &&
               offsetof(struct inotify_event, len) == 12, "inotify_event");
_Static_assert(IN_CLOEXEC == O_CLOEXEC && EFD_CLOEXEC == O_CLOEXEC, "CLOEXEC");
#if !defined(__sparc__)
_Static_assert(O_CLOEXEC == 02000000, "CLOEXEC");
#endif
