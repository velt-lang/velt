/*
 * Startup code for programs (and DLLs) linked with the bundled `lld-link`
 * for `x86_64-pc-windows-msvc`: what Visual Studio's CRT objects (`msvcrt.lib`'s static part,
 * `vcruntime.lib`) provide when `link.exe` links. The C runtime itself is the Universal CRT
 * that ships with Windows 10 and later (`ucrtbase.dll`, imported through the kit's `ucrt.lib`).
 *
 * Compiled once per toolchain by `velt-kit build` (`cargo run -p velt_link --bin velt-kit`) with
 * clang into `velt_crt.obj` (executables) and, with `-DVELT_CRT_DLL`, `velt_crt_dll.obj` (DLLs):
 * `--target=x86_64-pc-windows-msvc -ffreestanding -fno-builtin -fno-stack-protector -O2`
 * (velt_link `kit/build.rs`). It must not reference anything but the Windows DLL imports below:
 * the object is linked on its own, and includes no header. See docs/internals/linking.md for why
 * each piece is needed.
 */

typedef void (*pvfv)(void);
typedef int (*pifv)(void);
typedef void (*tls_callback)(void *, unsigned, void *);

__attribute__((noreturn)) static void fastfail(unsigned code) {
    __asm__ volatile("int $0x29" : : "c"(code));
    __builtin_unreachable();
}

static void dyn_tls_init(void *module, unsigned reason, void *reserved);

/* ---- Initializer tables -------------------------------------------------------------------
 * The linker sorts `.CRT$X??` sections by name and merges them into `.rdata`: C initializers
 * (`.CRT$XI?`), C++ constructors (`.CRT$XC?`, mimalloc is compiled as C++ by MSVC), dynamic
 * thread-local initializers (`.CRT$XD?`) and TLS callbacks (`.CRT$XL?`) lie between these
 * markers. */

#define MARKER(type, name, sec, value)                                                           \
    __attribute__((section(sec), used)) static type name = value

MARKER(pifv, __xi_a, ".CRT$XIA", 0);
MARKER(pifv, __xi_z, ".CRT$XIZ", 0);
MARKER(pvfv, __xc_a, ".CRT$XCA", 0);
MARKER(pvfv, __xc_z, ".CRT$XCZ", 0);
MARKER(pvfv, __xd_a, ".CRT$XDA", 0);
MARKER(pvfv, __xd_z, ".CRT$XDZ", 0);
MARKER(tls_callback, __xl_a, ".CRT$XLA", 0);
MARKER(tls_callback, __xl_c, ".CRT$XLC", dyn_tls_init);
MARKER(tls_callback, __xl_z, ".CRT$XLZ", 0);

/* ---- Thread-local storage -----------------------------------------------------------------
 * The TLS directory: the loader copies `.tls` (from `_tls_start` to `_tls_end`) for every
 * thread and stores the module's slot in `_tls_index`. C++ `thread_local` and the program's
 * thread-local values compile to `.tls$` data addressed through `_tls_index`. */

__attribute__((used)) unsigned _tls_index = 0;
__attribute__((section(".tls"), used)) char _tls_start = 0;
__attribute__((section(".tls$ZZZ"), used)) char _tls_end = 0;

struct tls_directory {
    const char *start;
    const char *end;
    const unsigned *index;
    const tls_callback *callbacks;
    unsigned zero_fill;
    unsigned characteristics;
};

/* `IMAGE_TLS_DIRECTORY64`; the linker points the PE TLS data directory at this symbol. */
__attribute__((section(".rdata$T"), used)) const struct tls_directory _tls_used = {
    &_tls_start,
    &_tls_end,
    &_tls_index,
    /* The callback list starts after the `.CRT$XLA` marker and ends at the null `.CRT$XLZ`. */
    &__xl_a + 1,
    0,
    0,
};

/*
 * MSVC's on-demand initialization of C++ `thread_local`s (`/Zc:tlsGuards`): code reads the
 * thread's `__tls_guard` byte and calls `__dyn_tls_on_demand_init` while it is 0.
 */
__asm__(".section .tls$,\"dw\"\n"
        ".globl __tls_guard\n"
        "__tls_guard:\n"
        "  .byte 0\n"
        ".text\n"
        ".p2align 4\n"
        "velt_crt_tls_guard:\n"
        "  movl _tls_index(%rip), %eax\n"
        "  movq %gs:0x58, %rcx\n"
        "  movq (%rcx,%rax,8), %rcx\n"
        "  leaq __tls_guard@SECREL32(%rcx), %rax\n"
        "  retq\n");

unsigned char *velt_crt_tls_guard(void);

static void run_pvfv(pvfv *it, pvfv *end) {
    for (; it < end; it++) {
        /* Volatile: the compiler would otherwise assume the markers null and the range empty. */
        pvfv f = *(pvfv volatile *)it;
        if (f) {
            f();
        }
    }
}

void __dyn_tls_on_demand_init(void) {
    unsigned char *guard = velt_crt_tls_guard();
    if (*guard != 0) {
        return;
    }
    *guard = 1;
    run_pvfv(&__xd_a, &__xd_z);
}

static void dyn_tls_init(void *module, unsigned reason, void *reserved) {
    (void)module;
    (void)reserved;
    /* DLL_PROCESS_ATTACH, DLL_THREAD_ATTACH */
    if (reason == 1 || reason == 2) {
        __dyn_tls_on_demand_init();
    }
}

/* ---- /GS stack cookies ----------------------------------------------------------------------
 * C code compiled by MSVC (mimalloc, a package's C sources) uses `/GS` by default. */

#define DEFAULT_COOKIE 0x00002B992DDFA232ULL

__attribute__((used)) unsigned long long __security_cookie = DEFAULT_COOKIE;
__attribute__((used)) unsigned long long __security_cookie_complement = ~DEFAULT_COOKIE;

/* kernel32.dll */
void GetSystemTimeAsFileTime(unsigned long long *time);
int QueryPerformanceCounter(long long *counter);
unsigned GetCurrentThreadId(void);
unsigned GetCurrentProcessId(void);

void __security_init_cookie(void) {
    if (__security_cookie != DEFAULT_COOKIE) {
        return;
    }
    unsigned long long time = 0;
    GetSystemTimeAsFileTime(&time);
    long long counter = 0;
    QueryPerformanceCounter(&counter);
    unsigned long long cookie = time ^ (unsigned long long)GetCurrentThreadId() ^
                                (unsigned long long)GetCurrentProcessId() ^
                                ((unsigned long long)counter << 32) ^ (unsigned long long)counter;
    cookie ^= (unsigned long long)&cookie;
    cookie &= 0x0000FFFFFFFFFFFFULL;
    if (cookie == DEFAULT_COOKIE) {
        cookie += 1;
    }
    __security_cookie = cookie;
    __security_cookie_complement = ~cookie;
}

__asm__(".text\n"
        ".globl __security_check_cookie\n"
        ".p2align 4\n"
        "__security_check_cookie:\n"
        "  cmpq __security_cookie(%rip), %rcx\n"
        "  jne 2f\n"
        "  retq\n"
        "2:\n"
        /* FAST_FAIL_STACK_COOKIE_CHECK_FAILURE */
        "  movl $2, %ecx\n"
        "  int $0x29\n");

/*
 * Exception handler of functions with both `/GS` cookies and SEH/C++ EH: the real one checks
 * the frame's cookie before unwinding through it; the function's own epilogue still checks.
 */
int __GSHandlerCheck(void *record, void *frame, void *context, void *dispatcher) {
    (void)record;
    (void)frame;
    (void)context;
    (void)dispatcher;
    return 1; /* ExceptionContinueSearch */
}

__attribute__((noreturn)) void __report_rangecheckfailure(void) {
    /* FAST_FAIL_RANGE_CHECK_FAILURE */
    fastfail(8);
}

/* ---- C++ support MSVC-compiled objects reference --------------------------------------------- */

static void type_info_never_called(void) { fastfail(7); }

/*
 * `type_info`'s vtable (`const type_info::vftable`): MSVC's exception type descriptors point to
 * it; exception matching compares type names, so the vtable is never called.
 */
__attribute__((used)) const pvfv type_info_vftable[1] __asm__("??_7type_info@@6B@") = {
    type_info_never_called,
};

/*
 * `std::get_new_handler()`: mimalloc's C++ `operator new` asks for the handler to call when
 * allocation fails; there is none.
 */
void *get_new_handler(void) __asm__("?get_new_handler@std@@YAP6AXXZXZ");
void *get_new_handler(void) { return 0; }

/* MSVC's "this program uses floating point" marker, which objects using floats reference. */
__attribute__((used)) const int _fltused = 0x9875;

/* ---- atexit ------------------------------------------------------------------------------------ */

struct onexit_table {
    void *first;
    void *last;
    void *end;
};

/* ucrtbase.dll */
void _set_app_type(int kind);
int _configure_narrow_argv(int mode);
int _initialize_narrow_environment(void);
char **_get_initial_narrow_environment(void);
int *__p___argc(void);
char ***__p___argv(void);
__attribute__((noreturn)) void exit(int code);
int _crt_atexit(pvfv f);
int _initialize_onexit_table(struct onexit_table *table);
int _register_onexit_function(struct onexit_table *table, pvfv f);
int _execute_onexit_table(struct onexit_table *table);

#ifdef VELT_CRT_DLL
static struct onexit_table module_onexit;

/* A DLL's atexit functions run when it is unloaded, from its own table. */
int atexit(pvfv f) { return _register_onexit_function(&module_onexit, f); }
#else
int atexit(pvfv f) { return _crt_atexit(f); }
#endif

/* ---- Entry points ------------------------------------------------------------------------------ */

static int initialize(void) {
    __security_init_cookie();
    for (pifv *it = &__xi_a; it < &__xi_z; it++) {
        pifv f = *(pifv volatile *)it;
        if (f && f() != 0) {
            return 0;
        }
    }
    run_pvfv(&__xc_a, &__xc_z);
    return 1;
}

#ifndef VELT_CRT_DLL
int main(int argc, char **argv, char **envp);

/* Executable entry point (`/SUBSYSTEM:CONSOLE`). */
unsigned mainCRTStartup(void) {
    _set_app_type(1);          /* _crt_console_app */
    _configure_narrow_argv(1); /* _crt_argv_unexpanded_arguments */
    _initialize_narrow_environment();
    if (!initialize()) {
        return 255;
    }
    exit(main(*__p___argc(), *__p___argv(), _get_initial_narrow_environment()));
}
#else
/* DLL entry point. */
int _DllMainCRTStartup(void *module, unsigned reason, void *reserved) {
    (void)module;
    (void)reserved;
    switch (reason) {
    case 1: /* DLL_PROCESS_ATTACH */
        _initialize_onexit_table(&module_onexit);
        return initialize();
    case 0: /* DLL_PROCESS_DETACH */
        _execute_onexit_table(&module_onexit);
        return 1;
    default:
        return 1;
    }
}
#endif
