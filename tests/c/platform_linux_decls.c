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
#include <xcb/xcb.h>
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

/* xcb.rs (Cookie = any cookie: one unsigned int; Raw = xcb_connection_t *) */
#define COOKIE(t) _Static_assert(sizeof(t) == 4 && offsetof(t, sequence) == 0, #t)
COOKIE(xcb_intern_atom_cookie_t);
COOKIE(xcb_get_property_cookie_t);
SAME(xcb_connect, xcb_connection_t *(*)(const char *, int *));
SAME(xcb_disconnect, void (*)(xcb_connection_t *));
SAME(xcb_connection_has_error, int (*)(xcb_connection_t *));
SAME(xcb_get_setup, const struct xcb_setup_t *(*)(xcb_connection_t *));
SAME(xcb_setup_roots_iterator, xcb_screen_iterator_t (*)(const xcb_setup_t *));
SAME(xcb_screen_next, void (*)(xcb_screen_iterator_t *));
SAME(xcb_intern_atom, xcb_intern_atom_cookie_t (*)(xcb_connection_t *, uint8_t, uint16_t, const char *));
SAME(xcb_intern_atom_reply, xcb_intern_atom_reply_t *(*)(xcb_connection_t *, xcb_intern_atom_cookie_t,
                                                         xcb_generic_error_t **));
SAME(xcb_get_property, xcb_get_property_cookie_t (*)(xcb_connection_t *, uint8_t, xcb_window_t, xcb_atom_t, xcb_atom_t,
                                                     uint32_t, uint32_t));
SAME(xcb_get_property_reply, xcb_get_property_reply_t *(*)(xcb_connection_t *, xcb_get_property_cookie_t,
                                                           xcb_generic_error_t **));
SAME(xcb_get_property_value, void *(*)(const xcb_get_property_reply_t *));
SAME(xcb_get_property_value_length, int (*)(const xcb_get_property_reply_t *));
_Static_assert(sizeof(xcb_screen_iterator_t) == sizeof(void *) + 8 && offsetof(xcb_screen_iterator_t, rem) == sizeof(void *), "iterator");
_Static_assert(offsetof(xcb_screen_t, root) == 0 && sizeof(xcb_window_t) == 4 && sizeof(xcb_atom_t) == 4, "screen");
_Static_assert(offsetof(xcb_intern_atom_reply_t, atom) == 8, "intern_atom_reply");
_Static_assert(offsetof(xcb_get_property_reply_t, format) == 1 && offsetof(xcb_get_property_reply_t, type) == 8 &&
               offsetof(xcb_get_property_reply_t, bytes_after) == 12 && sizeof(xcb_get_property_reply_t) == 32, "get_property_reply");
