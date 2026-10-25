/* Checks the IOKit and Core Foundation declarations in src/gamepad/iokit.rs against Apple's SDK headers: the type of
 * every function iokit.rs calls (in the headers' own types, whose sizes are asserted to be those of the Rust types
 * used), the callback types, the constants, the usages matched and the key strings. Compiled and run by
 * scripts/check_iokit_decls.sh on macOS. Keep it in step with iokit.rs. */
#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/hid/IOHIDKeys.h>
#include <IOKit/hid/IOHIDManager.h>
#include <IOKit/hid/IOHIDUsageTables.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#define SIG(f, ...) _Static_assert(__builtin_types_compatible_p(__typeof__(&f), __VA_ARGS__), #f " has another type")
#define SIZE(t, n) _Static_assert(sizeof(t) == (n), #t " is not " #n " bytes")
#define SIGNED(t) _Static_assert((t)-1 < 0, #t " is not signed")

/* The Rust side: CFIndex = isize, CFTypeID = usize, Boolean = u8, IOReturn = i32, options/cookie/type/usage/report
 * type/report id = u32, CFNumberType = CFIndex, CFStringEncoding = u32, run loop result = i32, seconds = f64. */
SIZE(CFIndex, sizeof(void *));
SIGNED(CFIndex);
SIZE(CFTypeID, sizeof(void *));
SIZE(Boolean, 1);
SIZE(IOReturn, 4);
SIGNED(IOReturn);
SIZE(IOOptionBits, 4);
SIZE(IOHIDElementCookie, 4);
SIZE(IOHIDElementType, 4);
SIZE(IOHIDReportType, 4);
SIZE(CFNumberType, sizeof(CFIndex));
SIZE(CFStringEncoding, 4);
SIZE(CFRunLoopRunResult, 4);
SIGNED(CFRunLoopRunResult);
_Static_assert(__builtin_types_compatible_p(CFTimeInterval, double), "CFTimeInterval is not a double");

_Static_assert(__builtin_types_compatible_p(IOHIDDeviceCallback, void (*)(void *, IOReturn, void *, IOHIDDeviceRef)),
               "IOHIDDeviceCallback");
_Static_assert(__builtin_types_compatible_p(IOHIDValueCallback, void (*)(void *, IOReturn, void *, IOHIDValueRef)),
               "IOHIDValueCallback");

SIG(CFRetain, CFTypeRef (*)(CFTypeRef));
SIG(CFRelease, void (*)(CFTypeRef));
SIG(CFGetTypeID, CFTypeID (*)(CFTypeRef));
SIG(CFNumberGetTypeID, CFTypeID (*)(void));
SIG(CFStringGetTypeID, CFTypeID (*)(void));
SIG(CFNumberCreate, CFNumberRef (*)(CFAllocatorRef, CFNumberType, const void *));
SIG(CFNumberGetValue, Boolean (*)(CFNumberRef, CFNumberType, void *));
SIG(CFStringCreateWithCString, CFStringRef (*)(CFAllocatorRef, const char *, CFStringEncoding));
SIG(CFStringGetCString, Boolean (*)(CFStringRef, char *, CFIndex, CFStringEncoding));
SIG(CFDictionaryCreate, CFDictionaryRef (*)(CFAllocatorRef, const void **, const void **, CFIndex,
                                            const CFDictionaryKeyCallBacks *, const CFDictionaryValueCallBacks *));
SIG(CFArrayCreate, CFArrayRef (*)(CFAllocatorRef, const void **, CFIndex, const CFArrayCallBacks *));
SIG(CFArrayGetCount, CFIndex (*)(CFArrayRef));
SIG(CFArrayGetValueAtIndex, const void *(*)(CFArrayRef, CFIndex));
SIG(CFRunLoopGetCurrent, CFRunLoopRef (*)(void));
SIG(CFRunLoopRunInMode, CFRunLoopRunResult (*)(CFRunLoopMode, CFTimeInterval, Boolean));
SIG(CFRunLoopStop, void (*)(CFRunLoopRef));
_Static_assert(__builtin_types_compatible_p(__typeof__(kCFRunLoopDefaultMode), const CFRunLoopMode), "mode");

SIG(IOHIDManagerCreate, IOHIDManagerRef (*)(CFAllocatorRef, IOOptionBits));
SIG(IOHIDManagerSetDeviceMatchingMultiple, void (*)(IOHIDManagerRef, CFArrayRef));
SIG(IOHIDManagerRegisterDeviceMatchingCallback, void (*)(IOHIDManagerRef, IOHIDDeviceCallback, void *));
SIG(IOHIDManagerRegisterDeviceRemovalCallback, void (*)(IOHIDManagerRef, IOHIDDeviceCallback, void *));
SIG(IOHIDManagerRegisterInputValueCallback, void (*)(IOHIDManagerRef, IOHIDValueCallback, void *));
SIG(IOHIDManagerScheduleWithRunLoop, void (*)(IOHIDManagerRef, CFRunLoopRef, CFStringRef));
SIG(IOHIDManagerUnscheduleFromRunLoop, void (*)(IOHIDManagerRef, CFRunLoopRef, CFStringRef));
SIG(IOHIDManagerOpen, IOReturn (*)(IOHIDManagerRef, IOOptionBits));
SIG(IOHIDManagerClose, IOReturn (*)(IOHIDManagerRef, IOOptionBits));
SIG(IOHIDDeviceGetProperty, CFTypeRef (*)(IOHIDDeviceRef, CFStringRef));
SIG(IOHIDDeviceCopyMatchingElements, CFArrayRef (*)(IOHIDDeviceRef, CFDictionaryRef, IOOptionBits));
SIG(IOHIDElementGetCookie, IOHIDElementCookie (*)(IOHIDElementRef));
SIG(IOHIDElementGetType, IOHIDElementType (*)(IOHIDElementRef));
SIG(IOHIDElementGetUsagePage, uint32_t (*)(IOHIDElementRef));
SIG(IOHIDElementGetUsage, uint32_t (*)(IOHIDElementRef));
SIG(IOHIDElementGetLogicalMin, CFIndex (*)(IOHIDElementRef));
SIG(IOHIDElementGetLogicalMax, CFIndex (*)(IOHIDElementRef));
SIG(IOHIDElementGetDevice, IOHIDDeviceRef (*)(IOHIDElementRef));
SIG(IOHIDElementGetReportID, uint32_t (*)(IOHIDElementRef));
SIG(IOHIDDeviceSetReport, IOReturn (*)(IOHIDDeviceRef, IOHIDReportType, CFIndex, const uint8_t *, CFIndex));
SIG(IOHIDValueGetElement, IOHIDElementRef (*)(IOHIDValueRef));
SIG(IOHIDValueGetIntegerValue, CFIndex (*)(IOHIDValueRef));
SIG(IOHIDValueGetLength, CFIndex (*)(IOHIDValueRef));

_Static_assert(kCFStringEncodingUTF8 == 0x08000100, "kCFStringEncodingUTF8");
_Static_assert(kCFNumberSInt32Type == 3, "kCFNumberSInt32Type");
_Static_assert(kIOHIDOptionsTypeNone == 0, "kIOHIDOptionsTypeNone");
_Static_assert(kIOHIDElementTypeInput_Misc == 1 && kIOHIDElementTypeInput_Button == 2, "element types");
_Static_assert(kIOHIDElementTypeInput_Axis == 3, "element types");
_Static_assert(kCFRunLoopRunFinished == 1 && kCFRunLoopRunStopped == 2, "run loop results");
_Static_assert(kCFRunLoopRunTimedOut == 3 && kCFRunLoopRunHandledSource == 4, "run loop results");
_Static_assert(kHIDPage_GenericDesktop == 0x01 && kHIDPage_Simulation == 0x02, "pages");
_Static_assert(kHIDPage_Button == 0x09 && kHIDPage_Consumer == 0x0c, "pages");
_Static_assert(kHIDUsage_GD_Joystick == 4 && kHIDUsage_GD_GamePad == 5 && kHIDUsage_GD_MultiAxisController == 8, "");
_Static_assert(kHIDUsage_GD_X == 0x30 && kHIDUsage_GD_Rz == 0x35 && kHIDUsage_GD_Hatswitch == 0x39, "GD usages");
_Static_assert(kHIDUsage_GD_DPadUp == 0x90 && kHIDUsage_GD_DPadLeft == 0x93, "GD d-pad usages");
_Static_assert(kHIDUsage_Sim_Accelerator == 0xc4 && kHIDUsage_Sim_Brake == 0xc5, "Simulation usages");
_Static_assert(kHIDUsage_Csmr_ACHome == 0x223 && kHIDUsage_Csmr_ACBack == 0x224, "Consumer usages");
_Static_assert(kHIDUsage_Csmr_Record == 0xb2, "Consumer Record");
_Static_assert(kIOHIDElementTypeOutput == 129 && kIOHIDReportTypeOutput == 1 && kIOReturnSuccess == 0, "rumble");
_Static_assert(kHIDPage_PID == 0x0f && kHIDUsage_PID_DC_EnableActuators == 0x97, "PID usages");

int main(void) {
    const char *keys[][2] = {
        {kIOHIDVendorIDKey, "VendorID"},
        {kIOHIDProductIDKey, "ProductID"},
        {kIOHIDProductKey, "Product"},
        {kIOHIDDeviceUsagePageKey, "DeviceUsagePage"},
        {kIOHIDDeviceUsageKey, "DeviceUsage"},
    };
    for (size_t i = 0; i < sizeof keys / sizeof keys[0]; i++) {
        if (strcmp(keys[i][0], keys[i][1]) != 0) {
            printf("key %s is \"%s\" in the headers\n", keys[i][1], keys[i][0]);
            return 1;
        }
    }
    printf("IOKit declarations match the SDK headers\n");
    return 0;
}
