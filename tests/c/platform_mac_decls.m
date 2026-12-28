/* Checks what src/platform's drag/mac.rs, app.rs and fullscreen.rs ask of AppKit against Apple's SDK: its constants and structures, and for every
 * message it sends, the types of the method's result and arguments as the Objective-C runtime has them. Compiled and
 * run by scripts/check_platform_decls.sh on macOS. Keep it in step with them. */
#import <AppKit/AppKit.h>
#import <objc/message.h>
#import <objc/runtime.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>

_Static_assert(sizeof(NSPoint) == 16 && offsetof(NSPoint, y) == 8 && sizeof(NSRect) == 32, "NSPoint, NSRect");
_Static_assert(sizeof(NSInteger) == 8 && sizeof(NSUInteger) == 8 && sizeof(BOOL) == 1, "integers");
_Static_assert(NSEventTypeLeftMouseDown == 1 && NSEventTypeLeftMouseDragged == 6 && NSEventTypeApplicationDefined == 15,
               "event types");
_Static_assert(NSDragOperationCopy == 1, "NSDragOperationCopy");
/* The runtime's own calls take and give pointers alone, but for a size and yes or no. */
_Static_assert(sizeof(Class) == 8 && sizeof(SEL) == 8 && sizeof(IMP) == 8 && sizeof(id) == 8, "pointers");

/* One letter a type: @ object, v nothing, i a BOOL, q and Q integers, d and f floats, P a point, R a rectangle, * text, : a selector, s a short. */
static char letter(const char *t) {
  while (strchr("rnNoORV", *t) && *t) t++;
  if (strncmp(t, "{CGPoint", 8) == 0) return 'P';
  if (strncmp(t, "{CGRect", 7) == 0) return 'R';
  if (*t == 'B' || *t == 'c') return 'i';
  if (*t == '#') return '@';
  return *t;
}

static int same(NSMethodSignature *s, const char *want, const char *name) {
  char got[24] = {0};
  if (s) {
    got[0] = letter(s.methodReturnType);
    for (NSUInteger i = 2; i < s.numberOfArguments && i < 20; i++) got[i - 1] = letter([s getArgumentTypeAtIndex:i]);
  }
  if (strcmp(got, want) == 0) return 0;
  printf("%s is \"%s\", not \"%s\"\n", name, got, want);
  return 1;
}

int main(void) {
  @autoreleasepool {
    static const struct { const char *of, *name; int on_class; const char *types; } M[] = {
      {"NSView", "window", 0, "@"}, {"NSView", "convertPoint:fromView:", 0, "PP@"}, {"NSView", "isFlipped", 0, "i"},
      {"NSView", "beginDraggingSessionWithItems:event:source:", 0, "@@@@"},
      {"NSWindow", "mouseLocationOutsideOfEventStream", 0, "P"}, {"NSWindow", "windowNumber", 0, "q"},
      {"NSMutableArray", "array", 1, "@"}, {"NSMutableArray", "addObject:", 0, "v@"},
      {"NSWorkspace", "sharedWorkspace", 1, "@"}, {"NSWorkspace", "iconForFile:", 0, "@@"},
      {"NSURL", "fileURLWithFileSystemRepresentation:isDirectory:relativeToURL:", 1, "@*i@"}, {"NSURL", "path", 0, "@"},
      {"NSDraggingItem", "initWithPasteboardWriter:", 0, "@@"}, {"NSDraggingItem", "setDraggingFrame:contents:", 0, "vR@"},
      {"NSApplication", "sharedApplication", 1, "@"}, {"NSApplication", "currentEvent", 0, "@"},
      {"NSEvent", "type", 0, "Q"},
      {"NSEvent", "mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:",
       1, "@QPQdq@qqf"},
      {"NSApplication", "stop:", 0, "v@"}, {"NSApplication", "postEvent:atStart:", 0, "v@i"},
      {"NSApplication", "windows", 0, "@"}, {"NSArray", "array", 1, "@"},
      {"NSEvent", "otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:", 1,
       "@QPQdq@sqq"},
      {"NSNotificationCenter", "defaultCenter", 1, "@"},
      {"NSNotificationCenter", "addObserver:selector:name:object:", 0, "v@:@@"}, {"NSNotification", "object", 0, "@"},
      {"NSProcessInfo", "processInfo", 1, "@"}, {"NSProcessInfo", "systemUptime", 0, "d"},
    };
    int bad = 0;
    for (size_t i = 0; i < sizeof M / sizeof *M; i++) {
      Class c = objc_getClass(M[i].of);
      SEL s = sel_registerName(M[i].name);
      NSMethodSignature *m = M[i].on_class ? [c methodSignatureForSelector:s] : [c instanceMethodSignatureForSelector:s];
      bad += same(m, M[i].types, M[i].name);
    }
    /* the methods of the source's own class, as its protocol has them */
    static const char *const S[][2] = {
      {"draggingSession:sourceOperationMaskForDraggingContext:", "Q@q"},
      {"draggingSession:endedAtPoint:operation:", "v@PQ"},
      {"ignoreModifierKeysForDraggingSession:", "i@"},
    };
    Protocol *p = @protocol(NSDraggingSource);
    for (size_t i = 0; i < 3; i++) {
      SEL s = sel_registerName(S[i][0]);
      struct objc_method_description d = protocol_getMethodDescription(p, s, YES, YES);
      if (!d.types) d = protocol_getMethodDescription(p, s, NO, YES);
      bad += same(d.types ? [NSMethodSignature signatureWithObjCTypes:d.types] : nil, S[i][1], S[i][0]);
    }
    return bad != 0;
  }
}
