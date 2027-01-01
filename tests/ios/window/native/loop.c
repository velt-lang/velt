// The run loop's source and timer that give Velt its turns (src/main.velt), on the first thread
// between the system's events.
//
// A run loop source of our own (developer.apple.com/documentation/corefoundation/cfrunloopsource)
// may be signalled from any thread; CFRunLoopWakeUp makes the loop look at it. Both are in the
// common modes: turns go on while a finger scrolls, when the loop is in another mode.

#include <CoreFoundation/CoreFoundation.h>

#include "native/window.h"

/// Velt's turn (src/main.velt): runs what is ready and gives the ms until it next needs one, -1
/// for not until something wakes it.
extern int64_t window_turn(void);

static CFRunLoopSourceRef source;
static CFRunLoopTimerRef timer;

static void turn(void) {
    int64_t ms = window_turn();
    CFAbsoluteTime next = CFAbsoluteTimeGetCurrent() + (ms < 0 ? 1e9 : (double)ms / 1000.0);
    CFRunLoopTimerSetNextFireDate(timer, next);
}

static void on_source(void *info) { turn(); }
static void on_timer(CFRunLoopTimerRef fired, void *info) { turn(); }

static void wake(void *context) {
    CFRunLoopSourceSignal(source);
    CFRunLoopWakeUp(CFRunLoopGetMain());
}

/// The source is made here, before the program hands the wake to other threads.
void *window_wake_fn(void) {
    CFRunLoopSourceContext context = {.perform = on_source};
    source = CFRunLoopSourceCreate(NULL, 0, &context);
    CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
    // Due at once: the loop's first turn.
    timer = CFRunLoopTimerCreate(NULL, CFAbsoluteTimeGetCurrent(), 1e9, 0, 0, on_timer, NULL);
    CFRunLoopAddTimer(CFRunLoopGetMain(), timer, kCFRunLoopCommonModes);
    return (void *)wake;
}
