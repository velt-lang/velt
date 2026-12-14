// The package's own C (gui.c): GLFW's callbacks queue events here, read by the Velt side after
// each wait, so no Velt code runs inside GLFW's event processing; the loop's wake; and synthetic
// X11 input for the tests.
#ifndef VELT_GUI_H
#define VELT_GUI_H

#include <stdint.h>

// No OpenGL header: the package makes windows without a GL context.
#define GLFW_INCLUDE_NONE
#include "glfw/include/GLFW/glfw3.h"

// What an event is (`kind`), and what its fields hold.
enum {
  GUI_NONE = 0,
  GUI_KEY = 1,          // a: GLFW key, b: action (0 release, 1 press, 2 repeat), c: mods, d: scancode
  GUI_TEXT = 2,         // a: the code point
  GUI_MOUSE_MOVE = 3,   // x, y
  GUI_MOUSE_BUTTON = 4, // a: button, b: action, c: mods; x, y: where
  GUI_SCROLL = 5,       // x, y: the offsets
  GUI_RESIZE = 6,       // a: width, b: height
  GUI_FOCUS = 7,        // a: 1 focused, 0 not
  GUI_CLOSE = 8         // the close button (or the window manager's close)
};

typedef struct gui_event {
  int32_t kind;
  int32_t a;
  int32_t b;
  int32_t c;
  int32_t d;
  double x;
  double y;
  GLFWwindow *window;
} gui_event;

// An app starts: 0, or 1 when one already runs (GLFW is one per process). First thread only.
int32_t gui_begin(void);
// The app that started ended.
void gui_end(void);

// Sends `window`'s events to the queue.
void gui_watch(GLFWwindow *window);
// The oldest queued event, taken off the queue; kind GUI_NONE when there is none. A full queue
// drops new events (counted), except a close: the newest other event gives way to it, and only a
// queue of closes alone drops one.
gui_event gui_next_event(void);
// Events dropped because the queue was full, since the last call.
int64_t gui_dropped(void);
// GLFW's last error's text, or "" (glfwGetError's description).
const char *gui_last_error(void);

// The foreign loop's wake (`ForeignLoopWake.callback`): `void (*)(void *)`, safe on any thread.
void gui_wake(void *context);
void *gui_wake_fn(void);

// Tests: synthetic X11 events sent to the window, as the X server would (X11 only; 0 when sent).
int32_t gui_test_send_key(GLFWwindow *window, int32_t keysym, int32_t press);
int32_t gui_test_send_close(GLFWwindow *window);
// Tests: `count` events of `kind` for `window` queued at once, as GLFW's callbacks queue them.
void gui_test_queue(GLFWwindow *window, int32_t kind, int32_t count);

#endif
