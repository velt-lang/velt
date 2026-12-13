// The package's own C: see gui.h.
#include "gui.h"

#include <dlfcn.h>
#include <stddef.h>
#include <string.h>

#define GLFW_EXPOSE_NATIVE_X11
#include "glfw/include/GLFW/glfw3native.h"
#include "x11/X11/Xlib.h"
#include "x11/X11/Xutil.h"

// GLFW calls every callback on the thread that waits for events, the process's first thread, so
// the queue needs no lock: the Velt side reads it on the same thread, between waits.
#define QUEUE 4096
static gui_event queue[QUEUE];
static int head, count;
static int64_t dropped;

static int running;

int32_t gui_begin(void) {
  if (running) {
    return 1;
  }
  running = 1;
  // A new app starts with an empty queue: what an earlier one left unread (an app ends without
  // reading what was queued since its last wait) is not this one's.
  head = 0;
  count = 0;
  dropped = 0;
  return 0;
}

void gui_end(void) { running = 0; }

static void push(gui_event e) {
  if (count == QUEUE) {
    dropped++;
    if (e.kind != GUI_CLOSE) {
      return;
    }
    // A window must stay closable: the newest event that is no close gives way, the closes
    // after it move up, and this one goes last. Only a queue of closes alone drops one.
    int i = count - 1;
    while (i >= 0 && queue[(head + i) % QUEUE].kind == GUI_CLOSE) {
      i--;
    }
    if (i < 0) {
      return;
    }
    for (; i < count - 1; i++) {
      queue[(head + i) % QUEUE] = queue[(head + i + 1) % QUEUE];
    }
    queue[(head + count - 1) % QUEUE] = e;
    return;
  }
  queue[(head + count) % QUEUE] = e;
  count++;
}

gui_event gui_next_event(void) {
  gui_event e;
  memset(&e, 0, sizeof e);
  if (count > 0) {
    e = queue[head];
    head = (head + 1) % QUEUE;
    count--;
  }
  return e;
}

int64_t gui_dropped(void) {
  int64_t n = dropped;
  dropped = 0;
  return n;
}

static gui_event event(GLFWwindow *w, int32_t kind) {
  gui_event e;
  memset(&e, 0, sizeof e);
  e.kind = kind;
  e.window = w;
  return e;
}

static void on_key(GLFWwindow *w, int key, int scancode, int action, int mods) {
  gui_event e = event(w, GUI_KEY);
  e.a = key;
  e.b = action;
  e.c = mods;
  e.d = scancode;
  push(e);
}

static void on_char(GLFWwindow *w, unsigned int cp) {
  gui_event e = event(w, GUI_TEXT);
  e.a = (int32_t)cp;
  push(e);
}

static void on_cursor(GLFWwindow *w, double x, double y) {
  gui_event e = event(w, GUI_MOUSE_MOVE);
  e.x = x;
  e.y = y;
  push(e);
}

static void on_button(GLFWwindow *w, int button, int action, int mods) {
  gui_event e = event(w, GUI_MOUSE_BUTTON);
  e.a = button;
  e.b = action;
  e.c = mods;
  glfwGetCursorPos(w, &e.x, &e.y);
  push(e);
}

static void on_scroll(GLFWwindow *w, double x, double y) {
  gui_event e = event(w, GUI_SCROLL);
  e.x = x;
  e.y = y;
  push(e);
}

static void on_size(GLFWwindow *w, int width, int height) {
  gui_event e = event(w, GUI_RESIZE);
  e.a = width;
  e.b = height;
  push(e);
}

static void on_focus(GLFWwindow *w, int focused) {
  gui_event e = event(w, GUI_FOCUS);
  e.a = focused;
  push(e);
}

static void on_close(GLFWwindow *w) {
  // The program decides: the window stays open until it closes it.
  glfwSetWindowShouldClose(w, GLFW_FALSE);
  push(event(w, GUI_CLOSE));
}

void gui_watch(GLFWwindow *w) {
  glfwSetKeyCallback(w, on_key);
  glfwSetCharCallback(w, on_char);
  glfwSetCursorPosCallback(w, on_cursor);
  glfwSetMouseButtonCallback(w, on_button);
  glfwSetScrollCallback(w, on_scroll);
  glfwSetWindowSizeCallback(w, on_size);
  glfwSetWindowFocusCallback(w, on_focus);
  glfwSetWindowCloseCallback(w, on_close);
}

const char *gui_last_error(void) {
  const char *text = NULL;
  glfwGetError(&text);
  return text ? text : "";
}

void gui_wake(void *context) {
  (void)context;
  glfwPostEmptyEvent();
}

void *gui_wake_fn(void) { return (void *)gui_wake; }

void gui_test_queue(GLFWwindow *window, int32_t kind, int32_t count) {
  for (int32_t i = 0; i < count; i++) {
    gui_event e = event(window, kind);
    e.a = i;
    push(e);
  }
}

// Xlib's functions, from the libX11 GLFW loaded (a second dlopen gives the same library).
typedef Status (*send_event_fn)(Display *, Window, Bool, long, XEvent *);
typedef int (*flush_fn)(Display *);
typedef KeyCode (*keycode_fn)(Display *, KeySym);
typedef Atom (*atom_fn)(Display *, const char *, Bool);

static void *x11(const char *name) {
  void *lib = dlopen("libX11.so.6", RTLD_LAZY | RTLD_NOLOAD);
  if (!lib) {
    return NULL;
  }
  void *f = dlsym(lib, name);
  // GLFW holds its own reference, which keeps `f` loaded until glfwTerminate.
  dlclose(lib);
  return f;
}

static int32_t send(Display *d, Window w, long mask, XEvent *e) {
  send_event_fn send_event = (send_event_fn)x11("XSendEvent");
  flush_fn flush = (flush_fn)x11("XFlush");
  if (!send_event || !flush || !send_event(d, w, False, mask, e)) {
    return 1;
  }
  flush(d);
  return 0;
}

int32_t gui_test_send_key(GLFWwindow *window, int32_t keysym, int32_t press) {
  if (glfwGetPlatform() != GLFW_PLATFORM_X11) {
    return 1;
  }
  Display *d = glfwGetX11Display();
  Window w = glfwGetX11Window(window);
  keycode_fn keycode = (keycode_fn)x11("XKeysymToKeycode");
  if (!d || !w || !keycode) {
    return 1;
  }
  XEvent e;
  memset(&e, 0, sizeof e);
  e.xkey.type = press ? KeyPress : KeyRelease;
  e.xkey.display = d;
  e.xkey.window = w;
  e.xkey.root = DefaultRootWindow(d);
  e.xkey.time = CurrentTime;
  e.xkey.same_screen = True;
  e.xkey.keycode = keycode(d, (KeySym)keysym);
  return send(d, w, press ? KeyPressMask : KeyReleaseMask, &e);
}

int32_t gui_test_send_close(GLFWwindow *window) {
  if (glfwGetPlatform() != GLFW_PLATFORM_X11) {
    return 1;
  }
  Display *d = glfwGetX11Display();
  Window w = glfwGetX11Window(window);
  atom_fn atom = (atom_fn)x11("XInternAtom");
  if (!d || !w || !atom) {
    return 1;
  }
  XEvent e;
  memset(&e, 0, sizeof e);
  e.xclient.type = ClientMessage;
  e.xclient.display = d;
  e.xclient.window = w;
  e.xclient.message_type = atom(d, "WM_PROTOCOLS", False);
  e.xclient.format = 32;
  e.xclient.data.l[0] = (long)atom(d, "WM_DELETE_WINDOW", False);
  e.xclient.data.l[1] = CurrentTime;
  return send(d, w, NoEventMask, &e);
}
