// What the trial's Velt program calls of its C side.
#ifndef TOUCH_H
#define TOUCH_H
#include <stdint.h>
/* The view's colour from now on (0xAARRGGBB). On the thread that called velt_run_ready. */
void touch_show(uint32_t argb);
#endif
