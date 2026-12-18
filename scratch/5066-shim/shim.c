// #5066: counts a program's system calls by thread, without strace (no root on the machine): an
// LD_PRELOAD library wrapping the libc functions a velt server imports (nm -D: read, write, writev,
// recv, recvmsg, send, epoll_wait, epoll_ctl, syscall for futex, sched_yield, poll, usleep, sleep,
// accept4, close, shutdown, eventfd). read/write are split by what the descriptor is (socket, pipe,
// eventfd, other), futex by operation (wait, wake), epoll_wait by its timeout (0: a look, -1: until
// something comes, else with a time) and its result (something came or not). The time spent inside
// each call (CLOCK_MONOTONIC) is summed too: for calls that don't block it is their cost (mostly the
// kernel's), for waits it is the wait.
//
// A thread named "shim-dump" appends every thread's counts so far to $SHIM_OUT (default
// /tmp/shim.<pid>.txt) once a second: a "T <monotonic ns>" line, then "tid name kind calls ns" lines.
// It is not one of the program's threads: leave it out of thread counts.
//
// Build: clang -O2 -shared -fPIC -o shim.so shim.c -ldl -lpthread
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/futex.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>

enum {
  K_READ_SOCK, K_READ_EVENTFD, K_READ_PIPE, K_READ_OTHER,
  K_WRITE_SOCK, K_WRITE_EVENTFD, K_WRITE_PIPE, K_WRITE_OTHER, K_WRITEV,
  K_RECV, K_RECV_EMPTY, K_RECVMSG, K_SEND, K_SEND_PARTIAL,
  K_EPOLL_LOOK_GOT, K_EPOLL_LOOK_NONE, K_EPOLL_TIMED_GOT, K_EPOLL_TIMED_NONE, K_EPOLL_FOREVER,
  K_EPOLL_CTL,
  K_FUTEX_WAIT_WOKEN, K_FUTEX_WAIT_TIMEDOUT, K_FUTEX_WAIT_OTHER, K_FUTEX_WAKE_SOMEONE,
  K_FUTEX_WAKE_NOBODY, K_FUTEX_OTHER, K_SYSCALL_OTHER,
  K_SCHED_YIELD, K_POLL, K_SLEEP, K_ACCEPT, K_CLOSE, K_SHUTDOWN, K_EVENTFD_NEW,
  K_COUNT
};

static const char *NAMES[K_COUNT] = {
  "read_socket", "read_eventfd", "read_pipe", "read_other",
  "write_socket", "write_eventfd", "write_pipe", "write_other", "writev",
  "recv", "recv_nothing", "recvmsg", "send", "send_partial",
  "epoll_look_got", "epoll_look_nothing", "epoll_timed_got", "epoll_timed_nothing", "epoll_until",
  "epoll_ctl",
  "futex_wait_woken", "futex_wait_timedout", "futex_wait_other", "futex_wake_someone",
  "futex_wake_nobody", "futex_other", "syscall_other",
  "sched_yield", "poll", "sleep", "accept", "close", "shutdown", "eventfd_new",
};

#define MAX_THREADS 256
struct counts {
  pid_t tid;
  _Atomic unsigned long calls[K_COUNT];
  _Atomic unsigned long ns[K_COUNT];
};
static struct counts THREADS[MAX_THREADS];
static _Atomic int NTHREADS;
static __thread struct counts *MINE;

// What each descriptor is, learnt on first use: 0 unknown, 1 socket, 2 eventfd, 3 other, 4 pipe.
#define MAX_FD 65536
static _Atomic unsigned char FD_KIND[MAX_FD];

static ssize_t (*real_read)(int, void *, size_t);
static ssize_t (*real_write)(int, const void *, size_t);
static ssize_t (*real_writev)(int, const struct iovec *, int);
static ssize_t (*real_recv)(int, void *, size_t, int);
static ssize_t (*real_recvmsg)(int, struct msghdr *, int);
static ssize_t (*real_send)(int, const void *, size_t, int);
static int (*real_epoll_wait)(int, struct epoll_event *, int, int);
static int (*real_epoll_ctl)(int, int, int, struct epoll_event *);
static long (*real_syscall)(long, ...);
static int (*real_sched_yield)(void);
static int (*real_poll)(struct pollfd *, nfds_t, int);
static int (*real_usleep)(useconds_t);
static unsigned (*real_sleep)(unsigned);
static int (*real_accept4)(int, struct sockaddr *, socklen_t *, int);
static int (*real_close)(int);
static int (*real_shutdown)(int, int);
static int (*real_eventfd)(unsigned, int);

static unsigned long now_ns(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return (unsigned long)t.tv_sec * 1000000000ul + (unsigned long)t.tv_nsec;
}

static struct counts *mine(void) {
  if (MINE == NULL) {
    int i = atomic_fetch_add(&NTHREADS, 1);
    if (i >= MAX_THREADS) {
      i = MAX_THREADS - 1;  // shared overflow slot
    }
    THREADS[i].tid = (pid_t)real_syscall(SYS_gettid);
    MINE = &THREADS[i];
  }
  return MINE;
}

static void count(int kind, unsigned long since) {
  struct counts *c = mine();
  atomic_fetch_add_explicit(&c->calls[kind], 1, memory_order_relaxed);
  atomic_fetch_add_explicit(&c->ns[kind], now_ns() - since, memory_order_relaxed);
}

static int fd_kind(int fd) {
  if (fd < 0 || fd >= MAX_FD) {
    return 3;
  }
  int k = FD_KIND[fd];
  if (k != 0) {
    return k;
  }
  struct stat st;
  k = 3;
  if (fstat(fd, &st) == 0) {
    if (S_ISSOCK(st.st_mode)) {
      k = 1;
    } else {
      char path[64], link[64];
      snprintf(path, sizeof path, "/proc/self/fd/%d", fd);
      ssize_t n = readlink(path, link, sizeof link - 1);
      if (n > 0) {
        link[n] = 0;
        if (strncmp(link, "pipe:", 5) == 0) {
          k = 4;
        } else if (strstr(link, "eventfd") != NULL) {
          k = 2;
        }
      }
    }
  }
  FD_KIND[fd] = (unsigned char)k;
  return k;
}

static void dump(void) {
  const char *out = getenv("SHIM_OUT");
  char path[256];
  if (out == NULL) {
    snprintf(path, sizeof path, "/tmp/shim.%d.txt", getpid());
  } else {
    snprintf(path, sizeof path, "%s", out);
  }
  FILE *f = fopen(path, "a");
  if (f == NULL) {
    return;
  }
  fprintf(f, "T %lu\n", now_ns());
  int n = atomic_load(&NTHREADS);
  if (n > MAX_THREADS) {
    n = MAX_THREADS;
  }
  for (int i = 0; i < n; i++) {
    struct counts *c = &THREADS[i];
    char name[64] = "?";
    char cpath[64];
    snprintf(cpath, sizeof cpath, "/proc/self/task/%d/comm", c->tid);
    FILE *cf = fopen(cpath, "r");
    if (cf != NULL) {
      if (fgets(name, sizeof name, cf) != NULL) {
        name[strcspn(name, "\n")] = 0;
        for (char *p = name; *p; p++) {
          if (*p == ' ') {
            *p = '_';
          }
        }
      }
      fclose(cf);
    } else {
      snprintf(name, sizeof name, "ended");
    }
    for (int k = 0; k < K_COUNT; k++) {
      unsigned long calls = atomic_load_explicit(&c->calls[k], memory_order_relaxed);
      if (calls != 0) {
        fprintf(f, "%d %s %s %lu %lu\n", c->tid, name, NAMES[k], calls,
                atomic_load_explicit(&c->ns[k], memory_order_relaxed));
      }
    }
  }
  fclose(f);
}

static void *dumper(void *arg) {
  (void)arg;
  pthread_setname_np(pthread_self(), "shim-dump");
  while (1) {
    real_usleep(1000000);
    dump();
  }
  return NULL;
}

__attribute__((constructor)) static void start(void) {
  real_read = dlsym(RTLD_NEXT, "read");
  real_write = dlsym(RTLD_NEXT, "write");
  real_writev = dlsym(RTLD_NEXT, "writev");
  real_recv = dlsym(RTLD_NEXT, "recv");
  real_recvmsg = dlsym(RTLD_NEXT, "recvmsg");
  real_send = dlsym(RTLD_NEXT, "send");
  real_epoll_wait = dlsym(RTLD_NEXT, "epoll_wait");
  real_epoll_ctl = dlsym(RTLD_NEXT, "epoll_ctl");
  real_syscall = dlsym(RTLD_NEXT, "syscall");
  real_sched_yield = dlsym(RTLD_NEXT, "sched_yield");
  real_poll = dlsym(RTLD_NEXT, "poll");
  real_usleep = dlsym(RTLD_NEXT, "usleep");
  real_sleep = dlsym(RTLD_NEXT, "sleep");
  real_accept4 = dlsym(RTLD_NEXT, "accept4");
  real_close = dlsym(RTLD_NEXT, "close");
  real_shutdown = dlsym(RTLD_NEXT, "shutdown");
  real_eventfd = dlsym(RTLD_NEXT, "eventfd");
  pthread_t t;
  if (pthread_create(&t, NULL, dumper, NULL) == 0) {
    pthread_detach(t);
  }
}

ssize_t read(int fd, void *buf, size_t n) {
  unsigned long t = now_ns();
  ssize_t r = real_read(fd, buf, n);
  int e = errno;
  int k = fd_kind(fd);
  count(k == 1 ? K_READ_SOCK : k == 2 ? K_READ_EVENTFD : k == 4 ? K_READ_PIPE : K_READ_OTHER, t);
  errno = e;
  return r;
}

ssize_t write(int fd, const void *buf, size_t n) {
  unsigned long t = now_ns();
  ssize_t r = real_write(fd, buf, n);
  int e = errno;
  int k = fd_kind(fd);
  count(k == 1 ? K_WRITE_SOCK : k == 2 ? K_WRITE_EVENTFD : k == 4 ? K_WRITE_PIPE : K_WRITE_OTHER, t);
  errno = e;
  return r;
}

ssize_t writev(int fd, const struct iovec *v, int n) {
  unsigned long t = now_ns();
  ssize_t r = real_writev(fd, v, n);
  int e = errno;
  count(K_WRITEV, t);
  errno = e;
  return r;
}

ssize_t recv(int fd, void *buf, size_t n, int flags) {
  unsigned long t = now_ns();
  ssize_t r = real_recv(fd, buf, n, flags);
  int e = errno;
  count(r < 0 && (e == EAGAIN || e == EWOULDBLOCK) ? K_RECV_EMPTY : K_RECV, t);
  errno = e;
  return r;
}

ssize_t recvmsg(int fd, struct msghdr *m, int flags) {
  unsigned long t = now_ns();
  ssize_t r = real_recvmsg(fd, m, flags);
  int e = errno;
  count(K_RECVMSG, t);
  errno = e;
  return r;
}

ssize_t send(int fd, const void *buf, size_t n, int flags) {
  unsigned long t = now_ns();
  ssize_t r = real_send(fd, buf, n, flags);
  int e = errno;
  count(r >= 0 && (size_t)r < n ? K_SEND_PARTIAL : K_SEND, t);
  errno = e;
  return r;
}

int epoll_wait(int ep, struct epoll_event *ev, int max, int timeout) {
  unsigned long t = now_ns();
  int r = real_epoll_wait(ep, ev, max, timeout);
  int e = errno;
  int k = timeout == 0 ? (r > 0 ? K_EPOLL_LOOK_GOT : K_EPOLL_LOOK_NONE)
        : timeout < 0 ? K_EPOLL_FOREVER
        : (r > 0 ? K_EPOLL_TIMED_GOT : K_EPOLL_TIMED_NONE);
  count(k, t);
  errno = e;
  return r;
}

int epoll_ctl(int ep, int op, int fd, struct epoll_event *ev) {
  unsigned long t = now_ns();
  int r = real_epoll_ctl(ep, op, fd, ev);
  int e = errno;
  count(K_EPOLL_CTL, t);
  errno = e;
  return r;
}

long syscall(long nr, ...) {
  va_list ap;
  va_start(ap, nr);
  long a1 = va_arg(ap, long), a2 = va_arg(ap, long), a3 = va_arg(ap, long);
  long a4 = va_arg(ap, long), a5 = va_arg(ap, long), a6 = va_arg(ap, long);
  va_end(ap);
  unsigned long t = now_ns();
  long r = real_syscall(nr, a1, a2, a3, a4, a5, a6);
  int e = errno;
  int k = K_SYSCALL_OTHER;
  if (nr == SYS_futex) {
    int op = (int)a2 & FUTEX_CMD_MASK;
    if (op == FUTEX_WAIT || op == FUTEX_WAIT_BITSET) {
      k = r == 0 ? K_FUTEX_WAIT_WOKEN : e == ETIMEDOUT ? K_FUTEX_WAIT_TIMEDOUT : K_FUTEX_WAIT_OTHER;
    } else if (op == FUTEX_WAKE || op == FUTEX_WAKE_BITSET) {
      k = r > 0 ? K_FUTEX_WAKE_SOMEONE : K_FUTEX_WAKE_NOBODY;
    } else {
      k = K_FUTEX_OTHER;
    }
  }
  if (nr != SYS_gettid) {
    count(k, t);
  }
  errno = e;
  return r;
}

int sched_yield(void) {
  unsigned long t = now_ns();
  int r = real_sched_yield();
  count(K_SCHED_YIELD, t);
  return r;
}

int poll(struct pollfd *p, nfds_t n, int timeout) {
  unsigned long t = now_ns();
  int r = real_poll(p, n, timeout);
  int e = errno;
  count(K_POLL, t);
  errno = e;
  return r;
}

int usleep(useconds_t us) {
  unsigned long t = now_ns();
  int r = real_usleep(us);
  count(K_SLEEP, t);
  return r;
}

unsigned sleep(unsigned s) {
  unsigned long t = now_ns();
  unsigned r = real_sleep(s);
  count(K_SLEEP, t);
  return r;
}

int accept4(int fd, struct sockaddr *a, socklen_t *l, int flags) {
  unsigned long t = now_ns();
  int r = real_accept4(fd, a, l, flags);
  int e = errno;
  count(K_ACCEPT, t);
  if (r >= 0 && r < MAX_FD) {
    FD_KIND[r] = 1;
  }
  errno = e;
  return r;
}

int close(int fd) {
  if (fd >= 0 && fd < MAX_FD) {
    FD_KIND[fd] = 0;
  }
  unsigned long t = now_ns();
  int r = real_close(fd);
  int e = errno;
  count(K_CLOSE, t);
  errno = e;
  return r;
}

int shutdown(int fd, int how) {
  unsigned long t = now_ns();
  int r = real_shutdown(fd, how);
  int e = errno;
  count(K_SHUTDOWN, t);
  errno = e;
  return r;
}

int eventfd(unsigned init, int flags) {
  unsigned long t = now_ns();
  int r = real_eventfd(init, flags);
  int e = errno;
  count(K_EVENTFD_NEW, t);
  if (r >= 0 && r < MAX_FD) {
    FD_KIND[r] = 2;
  }
  errno = e;
  return r;
}
