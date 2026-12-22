/* Checks the macOS declarations of src/platform against Apple's SDK headers: the type of every function (in the headers'
 * own types, whose sizes are asserted to be those of the Rust types used), the structures and the constants. Compiled
 * by scripts/check_platform_decls.sh on macOS. Keep it in step with the Rust files. */
#include <CoreFoundation/CoreFoundation.h>
#include <CoreGraphics/CoreGraphics.h>
#include <CoreServices/CoreServices.h>
#include <dispatch/dispatch.h>
#include <stddef.h>
#include <stdint.h>

#define SIG(f, ...) _Static_assert(__builtin_types_compatible_p(__typeof__(&f), __VA_ARGS__), #f " has another type")
#define SIZE(t, n) _Static_assert(sizeof(t) == (n), #t " is not " #n " bytes")
#define VALUE(c, n) _Static_assert((c) == (n), #c " is not " #n)

/* The Rust side: CFIndex = isize, Boolean = u8, CFStringEncoding = u32, FSEvent ids = u64, flags = u32, time = f64 */
SIZE(CFIndex, sizeof(void *));
SIZE(Boolean, 1);
SIZE(CFStringEncoding, 4);
SIZE(FSEventStreamEventId, 8);
SIZE(FSEventStreamEventFlags, 4);
SIZE(FSEventStreamCreateFlags, 4);

/* watch/fsevents.rs */
SIG(CFRelease, void (*)(CFTypeRef));
SIG(CFStringCreateWithBytes, CFStringRef (*)(CFAllocatorRef, const UInt8 *, CFIndex, CFStringEncoding, Boolean));
SIG(CFArrayCreate, CFArrayRef (*)(CFAllocatorRef, const void **, CFIndex, const CFArrayCallBacks *));
SIG(FSEventStreamCreate, FSEventStreamRef (*)(CFAllocatorRef, FSEventStreamCallback, FSEventStreamContext *, CFArrayRef,
                                              FSEventStreamEventId, CFTimeInterval, FSEventStreamCreateFlags));
SIG(FSEventStreamSetDispatchQueue, void (*)(FSEventStreamRef, dispatch_queue_t));
SIG(FSEventStreamStart, Boolean (*)(FSEventStreamRef));
SIG(FSEventStreamStop, void (*)(FSEventStreamRef));
SIG(FSEventStreamInvalidate, void (*)(FSEventStreamRef));
SIG(FSEventStreamRelease, void (*)(FSEventStreamRef));
SIG(dispatch_queue_create, dispatch_queue_t (*)(const char *, dispatch_queue_attr_t));
SIG(dispatch_async_f, void (*)(dispatch_queue_t, void *, dispatch_function_t));
_Static_assert(__builtin_types_compatible_p(FSEventStreamCallback,
                                            void (*)(ConstFSEventStreamRef, void *, size_t, void *,
                                                     const FSEventStreamEventFlags *, const FSEventStreamEventId *)),
               "FSEventStreamCallback");
SIZE(FSEventStreamContext, 5 * sizeof(void *));
_Static_assert(offsetof(FSEventStreamContext, info) == sizeof(void *) &&
               offsetof(FSEventStreamContext, copyDescription) == 4 * sizeof(void *), "FSEventStreamContext");
VALUE(kCFStringEncodingUTF8, 0x08000100);
VALUE(kFSEventStreamEventIdSinceNow, 0xffffffffffffffffULL);
VALUE(kFSEventStreamCreateFlagNoDefer, 0x2);
VALUE(kFSEventStreamCreateFlagWatchRoot, 0x4);
VALUE(kFSEventStreamEventFlagMustScanSubDirs, 0x1);
VALUE(kFSEventStreamEventFlagHistoryDone, 0x10);
VALUE(kFSEventStreamEventFlagRootChanged, 0x20);
VALUE(kFSEventStreamEventFlagUnmount, 0x80);

/* monitor.rs */
SIZE(CGDirectDisplayID, 4);
SIG(CGDisplayCopyColorSpace, CGColorSpaceRef (*)(CGDirectDisplayID));
SIG(CGColorSpaceCopyICCData, CFDataRef (*)(CGColorSpaceRef));
SIG(CFDataGetLength, CFIndex (*)(CFDataRef));
SIG(CFDataGetBytePtr, const UInt8 *(*)(CFDataRef));

int main(void) { return 0; }
