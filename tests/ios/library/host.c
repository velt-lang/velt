// The host of main.velt: the system's loop on the first thread. A run loop source, which any thread
// may signal, is the library's wake, and a timer its next time.
#include <CoreFoundation/CoreFoundation.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

int velt_start(void (*wake)(void *), void *context);
int64_t velt_run_ready(void);
int velt_end(void);
bool app_done(void);

static CFRunLoopSourceRef source;
static CFRunLoopTimerRef timer;

static void wake(void *context) {
    CFRunLoopSourceSignal(source);
    CFRunLoopWakeUp(CFRunLoopGetMain());
}

static void turn(void) {
    int64_t ms = velt_run_ready();
    if (app_done()) {
        CFRunLoopStop(CFRunLoopGetMain());
        return;
    }
    // -1: not before the next wake. `main` may end on another worker, which wakes nobody, so the host
    // asks for it now and then.
    if (ms < 0 || ms > 50) {
        ms = 50;
    }
    CFRunLoopTimerSetNextFireDate(timer, CFAbsoluteTimeGetCurrent() + (double)ms / 1000);
}

static void on_source(void *context) { turn(); }
static void on_timer(CFRunLoopTimerRef fired, void *context) { turn(); }

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    CFRunLoopSourceContext context = {.perform = on_source};
    source = CFRunLoopSourceCreate(NULL, 0, &context);
    CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
    timer = CFRunLoopTimerCreate(NULL, CFAbsoluteTimeGetCurrent(), 1e9, 0, 0, on_timer, NULL);
    CFRunLoopAddTimer(CFRunLoopGetMain(), timer, kCFRunLoopCommonModes);
    printf("start %d\n", velt_start(wake, NULL));
    CFRunLoopRun();
    printf("end %d\n", velt_end());
    return 0;
}
