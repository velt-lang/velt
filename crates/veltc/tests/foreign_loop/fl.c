/* A small foreign event loop, as a GUI toolkit's or a game's: it owns the thread it runs on until
   it is told to quit, waits in poll() for its own wake, its own events and (when given) the
   executor's descriptor, and calls Velt's handlers by name: fl_on_wake whenever it wakes (which
   runs ForeignLoop.runReady() and returns the timeout to wait next), fl_on_event for an input
   event another thread of its own posted. */
#include "fl.h"
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <unistd.h>

int64_t fl_on_wake(void);
void fl_on_event(int32_t n);
void fl_from_thread(int32_t n);

/* Each of the loop's descriptors is a pipe: it polls the read end, a wake writes the other. */
static int wake_fds[2] = {-1, -1};
static int event_fds[2] = {-1, -1};
static int modal_fds[2] = {-1, -1};
static volatile int quit = 0;
static volatile int modal_quit = 0;
static volatile int32_t pending_event = 0;

static void open_pipe(int fds[2]) {
  if (pipe(fds) != 0) return;
  for (int i = 0; i < 2; i++) {
    fcntl(fds[i], F_SETFL, O_NONBLOCK);
    fcntl(fds[i], F_SETFD, FD_CLOEXEC);
  }
}

/* Sets the loop up: the descriptor its wake is written to. */
int32_t fl_init(void) {
  open_pipe(wake_fds);
  open_pipe(event_fds);
  open_pipe(modal_fds);
  return wake_fds[1];
}

int32_t fl_modal_fd(void) { return modal_fds[1]; }

void fl_quit(void) { quit = 1; }

void fl_quit_modal(void) { modal_quit = 1; }

static void drain(int fd) {
  char buf[64];
  while (read(fd, buf, sizeof buf) > 0) {
  }
}

/* The loop: until fl_quit. As a toolkit's, it runs the executor's ready work only when the
   executor asked for it (its wake, its descriptor, its timeout); an event goes to its handler
   alone, and the loop sleeps again. */
int64_t fl_run(int32_t extra_fd) {
  int64_t turns = 1;
  int64_t timeout = fl_on_wake();
  while (!quit) {
    struct pollfd fds[3] = {
        {wake_fds[0], POLLIN, 0}, {event_fds[0], POLLIN, 0}, {extra_fd, POLLIN, 0}};
    int n = poll(fds, extra_fd >= 0 ? 3 : 2, (int)timeout);
    int ready = n == 0;
    if (fds[0].revents) {
      drain(wake_fds[0]);
      ready = 1;
    }
    if (extra_fd >= 0 && fds[2].revents) ready = 1;
    if (fds[1].revents) {
      drain(event_fds[0]);
      fl_on_event(pending_event);
    }
    if (ready) {
      timeout = fl_on_wake();
      turns++;
    }
  }
  quit = 0;
  return turns;
}

/* The turns of the modal loop running (its calls of fl_on_wake so far, the one under way included). */
static volatile int64_t modal_turns = 0;

int64_t fl_modal_turns(void) { return modal_turns; }

/* A modal loop (a dialog's), with a wake of its own: the main loop's events wait meanwhile. */
int64_t fl_run_modal(void) {
  modal_turns = 1;
  int64_t timeout = fl_on_wake();
  while (!modal_quit) {
    struct pollfd fds[1] = {{modal_fds[0], POLLIN, 0}};
    poll(fds, 1, (int)timeout);
    if (fds[0].revents) drain(modal_fds[0]);
    modal_turns++;
    timeout = fl_on_wake();
  }
  modal_quit = 0;
  int64_t turns = modal_turns;
  modal_turns = 0;
  return turns;
}

/* Waits 10 ms. */
void fl_nap(void) { usleep(10000); }

/* A toolkit's wait that asks its handler whether to go on: 0 when it never said so (10 s). */
int32_t fl_wait_for(int32_t (*ready)(void *context), void *context) {
  for (int i = 0; i < 1000; i++) {
    if (ready(context)) return 1;
    fl_nap();
  }
  return 0;
}

/* The handler called directly from Velt code, under a task's poll. */
int64_t fl_run_ready_now(void) { return fl_on_wake(); }

static void *poster(void *arg) {
  pending_event = (int32_t)(intptr_t)arg;
  uint64_t one = 1;
  (void)write(event_fds[1], &one, 8);
  return 0;
}

/* An input event posted by another thread of the loop's. */
int32_t fl_post_from_thread(int32_t n) {
  pthread_t t;
  if (pthread_create(&t, 0, poster, (void *)(intptr_t)n) != 0) return -1;
  pthread_join(t, 0);
  return 0;
}

static void *caller(void *arg) {
  fl_from_thread((int32_t)(intptr_t)arg);
  return 0;
}

/* Another thread of the loop's calling into Velt. */
int32_t fl_call_from_thread(int32_t n) {
  pthread_t t;
  if (pthread_create(&t, 0, caller, (void *)(intptr_t)n) != 0) return -1;
  pthread_join(t, 0);
  return 0;
}

/* The loop's thread-safe post, as a C callback with its context. */
static void wake_callback(void *context) {
  uint64_t one = 1;
  (void)write(*(int *)context, &one, 8);
}

void *fl_wake_fn(void) { return (void *)wake_callback; }

void *fl_wake_context(void) { return &wake_fds[1]; }

static void *ready_caller(void *arg) {
  (void)arg;
  fl_on_wake();
  return 0;
}

/* The executor's ready work asked for from another thread of the loop's (a misuse). */
int32_t fl_run_ready_from_thread(void) {
  pthread_t t;
  if (pthread_create(&t, 0, ready_caller, 0) != 0) return -1;
  pthread_join(t, 0);
  return 0;
}
