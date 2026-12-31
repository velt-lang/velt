// A closed-loop HTTP/1.1 load generator: keep-alive connections, one request at a time on each.
//   load <port> <threads> <connections> <ms> <path> [<heavy path> <every>]
// With a heavy path, one request in <every> asks for it (spread over the connections by a seeded
// generator). Every answer's body length must be that of the first one of its path.
// LOAD_RATE=<requests/s>: instead of asking again at once, requests are due at random times (Poisson,
// each connection its share of the rate) and latency counts from when a request was due.
// Prints: requests/s, p50, p99, p99.9 of the path in us, and the same latencies of the heavy one.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <netinet/tcp.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>
#define BUF (512 * 1024)
#define STEPS 200000 // 5 us each: up to one second
typedef struct {
  int fd, heavy, busy;
  double sent, due;
  size_t have, need; // need: head + body, 0 until the head is whole
  char head[4096];
  uint64_t seed;
} Conn;
static int port, conns, threads, every, ms;
static char request[2][256];
static size_t request_len[2];
static size_t length_of[2];
static double begin, warm, rate;
static uint32_t hist[2][STEPS];
static long total;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static double now(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return t.tv_sec * 1e6 + t.tv_nsec / 1e3;
}
static void die(const char *why) {
  fprintf(stderr, "load: %s (%s)\n", why, strerror(errno));
  exit(1);
}
static void ask(Conn *c) {
  c->seed = c->seed * 6364136223846793005ull + 1442695040888963407ull;
  c->heavy = every > 0 && (c->seed >> 33) % every == 0;
  c->have = c->need = 0;
  c->busy = 1;
  c->sent = rate > 0 ? c->due : now();
  size_t n = request_len[c->heavy];
  if (write(c->fd, request[c->heavy], n) != (ssize_t)n) die("write");
}
// When the connection's next request is due.
static void later(Conn *c) {
  c->seed = c->seed * 6364136223846793005ull + 1442695040888963407ull;
  c->busy = 0;
  c->due += -log(((c->seed >> 11) + 1) / 9007199254740993.0) * conns / rate * 1e6;
}
static void *run(void *arg) {
  long id = (long)arg;
  int mine = conns / threads + (id < conns % threads);
  Conn *cs = calloc(mine, sizeof *cs);
  uint32_t(*h)[STEPS] = calloc(2, sizeof *h);
  char *buf = malloc(BUF);
  int ep = epoll_create1(0);
  for (int i = 0; i < mine; i++) {
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(port)};
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    cs[i].fd = socket(AF_INET, SOCK_STREAM, 0);
    if (connect(cs[i].fd, (void *)&a, sizeof a) != 0) die("connect");
    int one = 1;
    setsockopt(cs[i].fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
    fcntl(cs[i].fd, F_SETFL, O_NONBLOCK);
    cs[i].seed = id * 1000003 + i * 7919 + 17;
    struct epoll_event e = {.events = EPOLLIN, .data.ptr = &cs[i]};
    epoll_ctl(ep, EPOLL_CTL_ADD, cs[i].fd, &e);
  }
  for (int i = 0; i < mine; i++) {
    cs[i].due = begin;
    if (rate > 0) later(&cs[i]);
    else ask(&cs[i]);
  }
  long done = 0;
  struct epoll_event es[256];
  double end = begin + ms * 1e3;
  for (;;) {
    if (rate > 0) {
      double t = now();
      for (int i = 0; i < mine; i++)
        if (!cs[i].busy && cs[i].due <= t) ask(&cs[i]);
    }
    int n = epoll_wait(ep, es, 256, rate > 0 ? 0 : 100);
    if (now() >= end) break;
    for (int k = 0; k < n; k++) {
      Conn *c = es[k].data.ptr;
      for (;;) {
        ssize_t r = read(c->fd, buf, BUF);
        if (r < 0 && errno == EAGAIN) break;
        if (r <= 0) die("the server closed a connection");
        if (c->need == 0) {
          size_t take = r;
          if (c->have + take > sizeof c->head - 1) take = sizeof c->head - 1 - c->have;
          memcpy(c->head + c->have, buf, take);
          c->head[c->have + take] = 0;
          char *stop = strstr(c->head, "\r\n\r\n");
          if (stop) {
            if (memcmp(c->head, "HTTP/1.1 200", 12) != 0) die("not a 200");
            char *l = strcasestr(c->head, "content-length:");
            if (!l || l > stop) die("no content-length");
            size_t body = strtoul(l + 15, NULL, 10);
            size_t before = __sync_val_compare_and_swap(&length_of[c->heavy], 0, body);
            if (before != 0 && before != body) die("a body of another length");
            c->need = (stop - c->head) + 4 + body;
          }
        }
        c->have += r;
        if (c->need && c->have > c->need) die("more than the answer");
        if (c->need && c->have == c->need) {
          double t = now();
          if (c->sent >= warm) {
            long at = (t - c->sent) / 5;
            h[c->heavy][at < STEPS ? at : STEPS - 1]++;
            done++;
          }
          if (rate > 0) later(c);
          else ask(c);
          break;
        }
        if (r < BUF) break;
      }
    }
  }
  pthread_mutex_lock(&lock);
  total += done;
  for (int k = 0; k < 2; k++)
    for (int i = 0; i < STEPS; i++) hist[k][i] += h[k][i];
  pthread_mutex_unlock(&lock);
  return NULL;
}
static double at(int k, double share) {
  uint64_t all = 0, seen = 0;
  for (int i = 0; i < STEPS; i++) all += hist[k][i];
  for (int i = 0; i < STEPS; i++)
    if ((seen += hist[k][i]) >= share * all && all) return i * 5 + 2.5;
  return 0;
}
int main(int argc, char **argv) {
  if (argc < 6) return 2;
  port = atoi(argv[1]), threads = atoi(argv[2]), conns = atoi(argv[3]), ms = atoi(argv[4]);
  every = argc > 7 ? atoi(argv[7]) : 0;
  rate = getenv("LOAD_RATE") ? atof(getenv("LOAD_RATE")) : 0;
  for (int k = 0; k < (every ? 2 : 1); k++)
    request_len[k] = sprintf(request[k], "GET %s HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", argv[5 + k]);
  begin = now();
  warm = begin + ms * 200; // the first fifth isn't counted
  pthread_t t[64];
  for (long i = 0; i < threads; i++) pthread_create(&t[i], NULL, run, (void *)i);
  for (int i = 0; i < threads; i++) pthread_join(t[i], NULL);
  printf("%.0f %.0f %.0f %.0f", total / (ms * 0.8 / 1e3), at(0, .5), at(0, .99), at(0, .999));
  if (every) printf(" %.0f %.0f", at(1, .5), at(1, .99));
  printf("\n");
}
