// A window of one colour, and the system's loop as the host of Velt's executor
// (src/main.velt). Every function but window_wake_fn's is for the first thread.
#ifndef WINDOW_H
#define WINDOW_H

#include <stdint.h>

/// UIApplicationMain: runs the app on this thread and never returns.
int32_t window_run(void);

/// `void wake(void *)`, which any thread may call: the loop takes a turn (`window_turn`) soon.
void *window_wake_fn(void);

/// The window's colour, each part from 0 to 255.
void window_color(int32_t red, int32_t green, int32_t blue);

#endif
