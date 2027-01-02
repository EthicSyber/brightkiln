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
#include <signal.h>
#include <sys/ioctl.h>
#include <termios.h>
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

/* xcb.rs: what a drag needs */
SAME(xcb_generate_id, uint32_t (*)(xcb_connection_t *));
SAME(xcb_flush, int (*)(xcb_connection_t *));
SAME(xcb_get_file_descriptor, int (*)(xcb_connection_t *));
SAME(xcb_poll_for_event, xcb_generic_event_t *(*)(xcb_connection_t *));
SAME(xcb_create_window, xcb_void_cookie_t (*)(xcb_connection_t *, uint8_t, xcb_window_t, xcb_window_t, int16_t, int16_t,
                                              uint16_t, uint16_t, uint16_t, uint16_t, xcb_visualid_t, uint32_t,
                                              const void *));
SAME(xcb_destroy_window, xcb_void_cookie_t (*)(xcb_connection_t *, xcb_window_t));
SAME(xcb_change_property, xcb_void_cookie_t (*)(xcb_connection_t *, uint8_t, xcb_window_t, xcb_atom_t, xcb_atom_t,
                                                uint8_t, uint32_t, const void *));
SAME(xcb_set_selection_owner, xcb_void_cookie_t (*)(xcb_connection_t *, xcb_window_t, xcb_atom_t, xcb_timestamp_t));
SAME(xcb_grab_pointer, xcb_grab_pointer_cookie_t (*)(xcb_connection_t *, uint8_t, xcb_window_t, uint16_t, uint8_t,
                                                     uint8_t, xcb_window_t, xcb_cursor_t, xcb_timestamp_t));
SAME(xcb_grab_pointer_reply, xcb_grab_pointer_reply_t *(*)(xcb_connection_t *, xcb_grab_pointer_cookie_t,
                                                           xcb_generic_error_t **));
SAME(xcb_ungrab_pointer, xcb_void_cookie_t (*)(xcb_connection_t *, xcb_timestamp_t));
SAME(xcb_change_active_pointer_grab, xcb_void_cookie_t (*)(xcb_connection_t *, xcb_cursor_t, xcb_timestamp_t, uint16_t));
SAME(xcb_grab_keyboard, xcb_grab_keyboard_cookie_t (*)(xcb_connection_t *, uint8_t, xcb_window_t, xcb_timestamp_t,
                                                       uint8_t, uint8_t));
SAME(xcb_grab_keyboard_reply, xcb_grab_keyboard_reply_t *(*)(xcb_connection_t *, xcb_grab_keyboard_cookie_t,
                                                             xcb_generic_error_t **));
SAME(xcb_ungrab_keyboard, xcb_void_cookie_t (*)(xcb_connection_t *, xcb_timestamp_t));
SAME(xcb_query_pointer, xcb_query_pointer_cookie_t (*)(xcb_connection_t *, xcb_window_t));
SAME(xcb_query_pointer_reply, xcb_query_pointer_reply_t *(*)(xcb_connection_t *, xcb_query_pointer_cookie_t,
                                                             xcb_generic_error_t **));
SAME(xcb_send_event, xcb_void_cookie_t (*)(xcb_connection_t *, uint8_t, xcb_window_t, uint32_t, const char *));
SAME(xcb_open_font, xcb_void_cookie_t (*)(xcb_connection_t *, xcb_font_t, uint16_t, const char *));
SAME(xcb_create_glyph_cursor, xcb_void_cookie_t (*)(xcb_connection_t *, xcb_cursor_t, xcb_font_t, xcb_font_t, uint16_t,
                                                    uint16_t, uint16_t, uint16_t, uint16_t, uint16_t, uint16_t,
                                                    uint16_t));
COOKIE(xcb_void_cookie_t); COOKIE(xcb_grab_pointer_cookie_t); COOKIE(xcb_grab_keyboard_cookie_t);
COOKIE(xcb_query_pointer_cookie_t);
_Static_assert(sizeof(xcb_generic_event_t) == 36, "a generic event");
_Static_assert(offsetof(xcb_grab_pointer_reply_t, status) == 1 && offsetof(xcb_grab_keyboard_reply_t, status) == 1, "grabs");
#define FIELD(t, f, n) _Static_assert(offsetof(t, f) == (n), #t "." #f)
FIELD(xcb_query_pointer_reply_t, same_screen, 1); FIELD(xcb_query_pointer_reply_t, child, 12);
FIELD(xcb_query_pointer_reply_t, root_x, 16); FIELD(xcb_query_pointer_reply_t, mask, 24);
_Static_assert((XCB_EVENT_MASK_BUTTON_RELEASE | XCB_EVENT_MASK_POINTER_MOTION) == (0x8 | 0x40), "event mask");
_Static_assert(XCB_KEY_PRESS == 2 && XCB_BUTTON_RELEASE == 5 && XCB_MOTION_NOTIFY == 6 && XCB_SELECTION_CLEAR == 29 &&
               XCB_SELECTION_REQUEST == 30 && XCB_SELECTION_NOTIFY == 31 && XCB_CLIENT_MESSAGE == 33, "events");
_Static_assert(XCB_KEY_BUT_MASK_BUTTON_1 == 0x100 && XCB_ATOM_ATOM == 4 && XCB_WINDOW_CLASS_INPUT_ONLY == 2 &&
               XCB_GRAB_MODE_ASYNC == 1 && XCB_GRAB_STATUS_SUCCESS == 0 && XCB_PROP_MODE_REPLACE == 0, "values");
FIELD(xcb_button_release_event_t, detail, 1); FIELD(xcb_button_release_event_t, time, 4);
FIELD(xcb_motion_notify_event_t, time, 4); FIELD(xcb_key_press_event_t, detail, 1);
FIELD(xcb_client_message_event_t, format, 1); FIELD(xcb_client_message_event_t, window, 4);
FIELD(xcb_client_message_event_t, type, 8); FIELD(xcb_client_message_event_t, data, 12);
FIELD(xcb_selection_request_event_t, time, 4); FIELD(xcb_selection_request_event_t, requestor, 12);
FIELD(xcb_selection_request_event_t, selection, 16); FIELD(xcb_selection_request_event_t, target, 20);
FIELD(xcb_selection_request_event_t, property, 24);
FIELD(xcb_selection_notify_event_t, time, 4); FIELD(xcb_selection_notify_event_t, requestor, 8);
FIELD(xcb_selection_notify_event_t, selection, 12); FIELD(xcb_selection_notify_event_t, target, 16);
FIELD(xcb_selection_notify_event_t, property, 20);

/* drag/x11.rs */
#include <X11/Xlib.h>
#include <X11/cursorfont.h>
#include <dlfcn.h>
SAME(XUngrabPointer, int (*)(Display *, Time));
SAME(XSync, int (*)(Display *, Bool));
SAME(dlopen, void *(*)(const char *, int));
SAME(dlsym, void *(*)(void *, const char *));
_Static_assert(sizeof(Time) == sizeof(unsigned long) && sizeof(Bool) == 4 && RTLD_NOW == 2, "Xlib and dl");
_Static_assert(XC_hand2 == 60 && XC_circle == 24, "the cursor font");

/* terminal/unix.rs and terminal/linux.rs: signals and modes come from the Rust file; here the structures and functions */
#include <signal.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/select.h>
#include <termios.h>
SAME(tcgetattr, int (*)(int, struct termios *));
SAME(tcsetattr, int (*)(int, int, const struct termios *));
SAME(tcgetpgrp, pid_t (*)(int));
SAME(getpgrp, pid_t (*)(void));
SAME(getpid, pid_t (*)(void));
SAME(pthread_sigmask, int (*)(int, const sigset_t *, sigset_t *));
SAME(raise, int (*)(int));
SAME(kill, int (*)(pid_t, int));
SAME(atexit, int (*)(void (*)(void)));
_Static_assert(sizeof(pid_t) == 4 && sizeof(struct winsize) == 8 && offsetof(struct winsize, ws_row) == 0 &&
               offsetof(struct winsize, ws_col) == 2 && offsetof(struct winsize, ws_xpixel) == 4 &&
               offsetof(struct winsize, ws_ypixel) == 6, "winsize");
_Static_assert(sizeof(void *) == sizeof(SIG_DFL) && EIO == 5 && ENXIO == 6, "handlers, errors");
SAME(sigaction, int (*)(int, const struct sigaction *, struct sigaction *));
SAME(sigemptyset, int (*)(sigset_t *));
SAME(sigaddset, int (*)(sigset_t *, int));
SAME(ioctl, int (*)(int, unsigned long, ...));
_Static_assert(__builtin_types_compatible_p(__typeof__(__errno_location()), int *), "__errno_location"); /* (its own type says "const" too) */
_Static_assert(TIOCGWINSZ == 0x5413 && POLLOUT == 4, "TIOCGWINSZ, POLLOUT");
_Static_assert(sizeof(struct termios) == 60 && offsetof(struct termios, c_lflag) == 12 && offsetof(struct termios, c_line) == 16 &&
               offsetof(struct termios, c_cc) == 17 && NCCS == 32 && offsetof(struct termios, c_ispeed) == 52, "termios");
_Static_assert(sizeof(sigset_t) == 128 && offsetof(struct sigaction, sa_mask) == sizeof(void *) &&
               offsetof(struct sigaction, sa_flags) == sizeof(void *) + 128 &&
               offsetof(struct sigaction, sa_restorer) == (sizeof(void *) == 8 ? 144 : 136), "sigaction");
