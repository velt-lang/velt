/*
 * Startup code for programs linked with the bundled `ld.lld` for `*-linux-android`: what the NDK's
 * `crtbegin_dynamic.o` and `crtend_android.o` provide. The C library is the device's bionic, linked
 * through the kit's stub shared libraries (API level 29 and later).
 *
 * With `-DVELT_CRT_SHARED` it is the startup object of a shared library (the NDK's `crtbegin_so.o`): the
 * loader runs a library's constructors and destructors itself, so there is no entry.
 *
 * Compiled once per toolchain into `crt1.o` and `crt_shared.o` by `velt-kit build` with clang, as
 * `linux_gnu.c` is. It includes no header and references nothing but bionic. See
 * docs/internals/linking.md.
 */

#ifndef VELT_CRT_SHARED

typedef void (*fini_fn)(void);

/* What bionic's `__libc_init` takes (`structors_array_t`, libc_init_common.h). The dynamic loader has
 * run `.preinit_array` and `.init_array` by then, so a dynamic program gives its destructors alone;
 * the counts came with Android 15, for static programs. */
struct structors {
    void *preinit;
    void *init;
    fini_fn *fini;
    unsigned long counts[3];
};

int main(int argc, char **argv, char **envp);
__attribute__((noreturn)) void __libc_init(void *args, void (*onexit)(void),
                                           int (*entry)(int, char **, char **),
                                           const struct structors *structors);

/*
 * The program entry: the kernel starts here with argc, argv, the environment and the auxiliary
 * vector on the stack, whose address bionic takes.
 */
#if defined(__x86_64__)
__asm__(".text\n"
        ".globl _start\n"
        ".type _start,@function\n"
        "_start:\n"
        "  xorl %ebp, %ebp\n"
        "  movq %rsp, %rdi\n"
        "  andq $-16, %rsp\n"
        "  callq velt_crt_start\n"
        "  hlt\n");
#elif defined(__aarch64__)
__asm__(".text\n"
        ".globl _start\n"
        ".type _start,%function\n"
        "_start:\n"
        "  mov x29, #0\n"
        "  mov x30, #0\n"
        "  mov x0, sp\n"
        "  bl velt_crt_start\n"
        "  brk #0\n");
/*
 * Thread data of the executable starts right behind the thread pointer on arm64, where bionic has
 * slots of its own: 8 words of them. A program's segment for thread data must ask for an alignment of 64
 * bytes, which leaves that room, and bionic's loader refuses one that asks for less
 * (bionic's docs/elf-tls.md). The relocation keeps the empty section through `--gc-sections`.
 */
__asm__(".section .tdata,\"awT\",%progbits\n"
        "  .p2align 6\n"
        ".text\n"
        "  .reloc 0, R_AARCH64_NONE, .tdata\n");
#else
#error "no startup code for this architecture"
#endif

extern fini_fn __fini_array_start[];
extern fini_fn __fini_array_end[];

/* The program's destructors, last first. */
static void velt_crt_fini(void) {
    fini_fn *it = __fini_array_end;
    while (it > __fini_array_start) {
        /* Volatile: the compiler may not assume the linker's range empty. */
        fini_fn f = *(fini_fn volatile *)--it;
        if (f) {
            f();
        }
    }
}

/* bionic reads a list that starts with -1 and ends with 0. */
static fini_fn velt_crt_finis[] = {(fini_fn)-1, velt_crt_fini, 0};

__attribute__((used, noreturn)) static void velt_crt_start(void *args) {
    struct structors s = {0, 0, velt_crt_finis, {0, 0, 0}};
    __libc_init(args, 0, main, &s);
}

#endif

/*
 * `__dso_handle` identifies the executable to `__cxa_atexit` / `__cxa_thread_atexit_impl`: hidden
 * (each module has its own), and it points to itself.
 */
__attribute__((visibility("hidden"))) void *__dso_handle = &__dso_handle;

#ifdef VELT_CRT_SHARED
/* A library that is unloaded: what it registered with `atexit` runs now, not at the process's end. */
void __cxa_finalize(void *dso);
__attribute__((destructor)) static void velt_crt_unload(void) { __cxa_finalize(&__dso_handle); }
#endif

/* bionic has these in the startup objects, not in libc.so: each module registers with its own handle. */
int __cxa_atexit(void (*f)(void *), void *arg, void *dso);
int __register_atfork(void (*prepare)(void), void (*parent)(void), void (*child)(void), void *dso);

__attribute__((visibility("hidden"))) int atexit(void (*f)(void)) {
    return __cxa_atexit((void (*)(void *))f, 0, &__dso_handle);
}

__attribute__((visibility("hidden"))) int pthread_atfork(void (*prepare)(void), void (*parent)(void),
                                                         void (*child)(void)) {
    return __register_atfork(prepare, parent, child, &__dso_handle);
}

/* The note by which bionic knows the API level a program is built for (type 1, name `Android`). */
__attribute__((section(".note.android.ident"), aligned(4), used)) static const struct {
    int name_size;
    int desc_size;
    int type;
    char name[8];
    int api_level;
} velt_crt_ident = {8, 4, 1, "Android", 29};
