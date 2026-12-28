# Linking a Velt executable

An executable is `<program object(s)> + an object with the C main + the `velt_support` archive + native system
libs`. The program object defines `int32_t velt_main(void)`, and neither it nor the archive defines
`main`: `velt` links a small generated object that does (`velt_codegen_cl::emit_entry_object`), and
the command lines below name it `prog.entry.o`. To link an object of `velt build --emit obj`
yourself, compile this C file in its place, or call `velt_main` once from a `main` of your own:

```c
int velt_main(void);
int main(void) { return velt_main(); }
```

The archive is `velt_support.lib` (MSVC) or `libvelt_support.a` (Unix): mimalloc and, except on
MSVC, the compiler helpers LLVM's code calls: LLVM's compiler-rt builtins (`compiler-rt/`), on macOS
with the check that `@available` in C and Objective-C calls. Where
`long double` is 128 bits (Linux arm64, WebAssembly) C code's `long double` arithmetic uses
them too: their addition and subtraction follow the rounding mode `fesetround` sets, but
multiplication, division and narrowing conversions always round to nearest (libgcc's follow it: `1.0L / 3.0L` under
`FE_UPWARD` ends in `…5555` here, `…5556` with libgcc). A cargo build puts it in `target/<profile>/`, a
release toolchain in `lib/`.

`velt` links with the toolchain's bundled `lld` and its link kit for the target when the toolchain
has both, so no system linker, SDK or C compiler is needed (`crates/velt_link/src/lld.rs`,
`crates/velt_link/src/kit/`). Otherwise it uses the system linker with the command lines below
(`crates/velt_link/src/system.rs` holds the lists).

## Windows MSVC (x86_64-pc-windows-msvc)

```
link.exe /NOLOGO /SUBSYSTEM:CONSOLE /OUT:prog.exe prog.obj prog.entry.obj ^
    kernel32.lib advapi32.lib ws2_32.lib ntdll.lib synchronization.lib bcrypt.lib msvcrt.lib ^
    velt_support.lib
```

- The CRT's `mainCRTStartup` (from `msvcrt.lib`, the dynamic UCRT) calls the entry object's `main`. `/SUBSYSTEM:CONSOLE` selects it;
  `/ENTRY:mainCRTStartup` is optional (implied by the subsystem).
- `msvcrt.lib` (not `libcmt.lib`): the archive is built for the dynamic CRT. Program objects should
  not carry their own default-lib directives (Cranelift objects don't; C objects need `/Zl` or `/MD`).
- link.exe must run with the MSVC environment (`LIB` pointing at the MSVC + Windows SDK lib dirs),
  e.g. via `cc::windows_registry::find(target, "link.exe")` (sets the env) or a vcvars shell.
  Beware of Git-for-Windows' `/usr/bin/link.exe` shadowing it on `PATH`.
- `velt` adds `/INCREMENTAL:NO` and a stack size, `/DEBUG` for debug builds (a PDB), and
  `/OPT:REF /OPT:ICF` for release builds.

## Linux (x86_64/aarch64-unknown-linux-gnu)

```
cc -pie -o prog prog.o prog.entry.o -lgcc_s -lutil -lrt -lpthread -lm -ldl -lc libvelt_support.a
```

Newer glibc/rustc may print a shorter list such as `-lgcc_s -lc`; extra libs are harmless.
Link with `cc`/`gcc`/`clang` as the driver so crt1.o/crti.o provide `_start` → `main`. `velt`
adds `-Wl,--gc-sections -s` for release builds.

## macOS (x86_64/aarch64-apple-darwin)

```
cc -o prog prog.o prog.entry.o libvelt_support.a
```

`cc` always links libSystem, so `-lSystem` is left out (passing it again makes ld64 warn
about duplicate libraries). `velt` adds `-Wl,-dead_strip` for release builds. Frameworks
a package's C libraries need come from their `system` entries (`framework:Name`,
[c-ffi.md](../../docs/internals/design/c-ffi.md) "Where libraries come from"), so only programs
that call them link them.

## Verification

Every test that builds a program links it this way (`crates/veltc/tests/`, the goldens);
`crates/veltc/tests/support_archive.rs` checks what the archive defines and needs.
`crates/veltc/tests/stdout_tasks.rs` checks that a program's
output reaches a pipe while it idles in an `await`.

## Allocator

The archive holds mimalloc, compiled from C when the toolchain is built (`crates/velt_support`); it
needs no extra native libraries. Programs call its `mi_*` functions
([rt_abi.md](../../docs/internals/contracts/rt_abi.md) "Memory").
