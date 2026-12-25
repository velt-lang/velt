// The loops of loops.velt in C, for `loops.sh`: `loops <function> <times>`.
#define _POSIX_C_SOURCE 199309L
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#define N 4096
#define LOOP(name, e)                                                  \
    __attribute__((noinline)) static void name(const float *restrict x, float *restrict o) { \
        for (int i = 0; i < N; i++) o[i] = (e);                        \
    }
// JavaScript's minimum, as `fminf` isn't it: NaN if either is, and -0 below 0.
static inline float js_min(float a, float b) { return __builtin_isnan(a) || __builtin_isnan(b) ? a + b : a < b ? a : b < a ? b : signbit(a) ? a : b; }
static inline float js_max(float a, float b) { return __builtin_isnan(a) || __builtin_isnan(b) ? a + b : a > b ? a : b > a ? b : signbit(a) ? b : a; }
static inline float js_round(float x) { float f = floorf(x); return copysignf(x - f >= 0.5f ? f + 1 : f, x); }
LOOP(do_sqrt, sqrtf(x[i]))
LOOP(do_abs, fabsf(x[i]))
LOOP(do_min, js_min(x[i], 5.0f))
LOOP(do_max2, js_max(x[i], o[i]))
LOOP(do_floor, floorf(x[i]))
LOOP(do_round, js_round(x[i]))
LOOP(do_sign, x[i] > 0 ? 1.0f : x[i] < 0 ? -1.0f : x[i])
LOOP(do_exp, (float)exp((double)x[i]))
LOOP(do_log, (float)log((double)x[i]))
LOOP(do_sin, (float)sin((double)x[i]))
LOOP(do_tanh, (float)tanh((double)x[i]))

int main(int argc, char **argv) {
    if (argc < 3) return 1;
    static float x[N], o[N];
    for (int i = 0; i < N; i++) o[i] = x[i] = (float)((i * 7919 % 10007) / 100.0 - 20);
    struct { const char *name; void (*f)(const float *restrict, float *restrict); } all[] = {
        {"sqrt", do_sqrt}, {"abs", do_abs}, {"min", do_min}, {"max2", do_max2},
        {"floor", do_floor}, {"round", do_round}, {"sign", do_sign}, {"exp", do_exp},
        {"log", do_log}, {"sin", do_sin}, {"tanh", do_tanh}};
    int times = atoi(argv[2]);
    for (int k = 0; k < 11; k++) {
        if (strcmp(all[k].name, argv[1])) continue;
        struct timespec a, b;
        clock_gettime(CLOCK_MONOTONIC, &a);
        for (int t = 0; t < times; t++) all[k].f(x, o);
        clock_gettime(CLOCK_MONOTONIC, &b);
        double sum = 0, ns = (b.tv_sec - a.tv_sec) * 1e9 + (b.tv_nsec - a.tv_nsec);
        for (int i = 0; i < N; i++) if (o[i] == o[i]) sum += o[i];
        printf("%s %.17g %.3f ns/value\n", argv[1], sum, ns / ((double)times * N));
    }
}
