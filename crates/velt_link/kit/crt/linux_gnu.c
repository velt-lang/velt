/*
 * Startup code for programs linked with the bundled `ld.lld` for `*-unknown-linux-gnu`: what
 * glibc's `Scrt1.o`, `crti.o`/`crtn.o`, gcc's `crtbeginS.o` and `libc_nonshared.a` provide when
 * `cc` links. The C library itself is the system's glibc, linked through the kit's stub shared
 * libraries (glibc 2.31 and later).
 *
 * Compiled once per toolchain into `crt1.o` by `velt-kit build`
 * (`cargo run -p velt_link --bin velt-kit`) with clang:
 * `-ffreestanding -fno-builtin -fno-stack-protector -fPIC -O2` (velt_link `kit/build.rs`).
 * It must not reference anything but glibc: the object is linked on its own, and includes no
 * header. See docs/internals/linking.md.
 */

typedef void (*init_fn)(int, char **, char **);

static void velt_crt_init(int argc, char **argv, char **envp) __attribute__((used));

/*
 * The program entry: the kernel starts here with argc, argv and the environment on the stack and
 * (from the dynamic loader) the loader's finalizer in rdx / x0. Hands everything to
 * `__libc_start_main(main, argc, argv, init, fini, rtld_fini, stack_end)`.
 */
#if defined(__x86_64__)
__asm__(".text\n"
        ".globl _start\n"
        ".type _start,@function\n"
        "_start:\n"
        "  xorl %ebp, %ebp\n"
        "  movq %rdx, %r9\n"
        "  popq %rsi\n"
        "  movq %rsp, %rdx\n"
        "  andq $-16, %rsp\n"
        "  pushq %rax\n"
        "  pushq %rsp\n"
        "  xorl %r8d, %r8d\n"
        "  leaq velt_crt_init(%rip), %rcx\n"
        "  movq main@GOTPCREL(%rip), %rdi\n"
        "  callq *__libc_start_main@GOTPCREL(%rip)\n"
        "  hlt\n");
#elif defined(__aarch64__)
__asm__(".text\n"
        ".globl _start\n"
        ".type _start,%function\n"
        "_start:\n"
        "  mov x29, #0\n"
        "  mov x30, #0\n"
        "  mov x5, x0\n"
        "  ldr x1, [sp]\n"
        "  add x2, sp, #8\n"
        "  mov x6, sp\n"
        "  adrp x0, :got:main\n"
        "  ldr x0, [x0, :got_lo12:main]\n"
        "  adrp x3, velt_crt_init\n"
        "  add x3, x3, :lo12:velt_crt_init\n"
        "  mov x4, #0\n"
        "  bl __libc_start_main\n"
        "  brk #0\n");
#else
#error "no startup code for this architecture"
#endif

extern init_fn __preinit_array_start[];
extern init_fn __preinit_array_end[];
extern init_fn __init_array_start[];
extern init_fn __init_array_end[];

static void run(init_fn *it, init_fn *end, int argc, char **argv, char **envp) {
    for (; it < end; it++) {
        /* Volatile: the compiler may not assume the linker's range empty. */
        init_fn f = *(init_fn volatile *)it;
        if (f) {
            f(argc, argv, envp);
        }
    }
}

/*
 * The `init` argument of `__libc_start_main`. glibc before 2.34 calls it instead of running the
 * executable's `.preinit_array` and `.init_array` itself (later versions run them when it is
 * null, and call it otherwise).
 */
static void velt_crt_init(int argc, char **argv, char **envp) {
    run(__preinit_array_start, __preinit_array_end, argc, argv, envp);
    run(__init_array_start, __init_array_end, argc, argv, envp);
}

/*
 * `__dso_handle` identifies the executable to `__cxa_atexit` / `__cxa_thread_atexit_impl`. Like
 * gcc's `crtbeginS.o`, it is hidden (each module has its own) and points to itself.
 */
__attribute__((visibility("hidden"))) void *__dso_handle = &__dso_handle;

/* ---- libc_nonshared.a ----------------------------------------------------------------------
 * Before glibc 2.33 these were small static wrappers around versioned entry points, linked into
 * every executable rather than exported by libc.so.6. */

#if defined(__x86_64__)
#define STAT_VER 1
#else
#define STAT_VER 0
#endif
/* `AT_FDCWD`. */
#define AT_FDCWD (-100)

int __xstat64(int ver, const char *path, void *buf);
int __lxstat64(int ver, const char *path, void *buf);
int __fxstat64(int ver, int fd, void *buf);
int __fxstatat64(int ver, int dirfd, const char *path, void *buf, int flags);
int __xmknodat(int ver, int dirfd, const char *path, unsigned mode, unsigned long long *dev);
int __cxa_atexit(void (*f)(void *), void *arg, void *dso);
int __register_atfork(void (*prepare)(void), void (*parent)(void), void (*child)(void), void *dso);

/* `struct stat` and `struct stat64` have the same layout on both 64-bit targets. */
int stat64(const char *path, void *buf) { return __xstat64(STAT_VER, path, buf); }
int stat(const char *path, void *buf) { return __xstat64(STAT_VER, path, buf); }
int lstat64(const char *path, void *buf) { return __lxstat64(STAT_VER, path, buf); }
int lstat(const char *path, void *buf) { return __lxstat64(STAT_VER, path, buf); }
int fstat64(int fd, void *buf) { return __fxstat64(STAT_VER, fd, buf); }
int fstat(int fd, void *buf) { return __fxstat64(STAT_VER, fd, buf); }

int fstatat64(int dirfd, const char *path, void *buf, int flags) {
    return __fxstatat64(STAT_VER, dirfd, path, buf, flags);
}

int fstatat(int dirfd, const char *path, void *buf, int flags) {
    return __fxstatat64(STAT_VER, dirfd, path, buf, flags);
}

int mknodat(int dirfd, const char *path, unsigned mode, unsigned long long dev) {
    /* _MKNOD_VER: 0 on both targets. */
    return __xmknodat(0, dirfd, path, mode, &dev);
}

int mknod(const char *path, unsigned mode, unsigned long long dev) {
    return mknodat(AT_FDCWD, path, mode, dev);
}

int atexit(void (*f)(void)) {
    /* `void (*)(void)` called with one argument it ignores, as glibc's own atexit does. */
    return __cxa_atexit((void (*)(void *))f, 0, &__dso_handle);
}

int pthread_atfork(void (*prepare)(void), void (*parent)(void), void (*child)(void)) {
    return __register_atfork(prepare, parent, child, &__dso_handle);
}
