# Linking

`velt build` compiles in-process (Cranelift, or LLVM through clang) and then links the program's
objects with `velt_support`'s archive (mimalloc and compiler helpers) into an executable. Released toolchains bring their own linker,
so no system linker or SDK (Visual Studio Build Tools on Windows, Xcode's command line tools on
macOS, `build-essential` on Linux) is needed: **LLVM's `lld`** and, per target, a **link kit** that
stands in for the SDK ([#803](https://github.com/velt-lang/velt/issues/803)). This page explains how
the pieces are chosen and how they are made. Users' view:
[Platforms](https://veltlang.com/docs/tooling/platforms/#the-bundled-linker).

Code: `crates/velt_link` (`bundled.rs` chooses the linker, `lld.rs` builds lld's arguments,
`kit/` describes and builds kits, `src/bin/velt-kit.rs` is the tool that builds them and
refreshes their lists), `crates/velt_link/kit/` (the kits' sources).

## Choosing the linker

`velt_link::link` uses the bundled linker when the toolchain has both `lib/velt/lld[.exe]` and a
complete kit for the target (`lib/targets/<triple>/kit.stamp` of the current format), and the system
linker (`link.exe`, `cc`) otherwise. `$VELT_LINKER` overrides: `bundled` (an error when it is
missing), `system`, or a path to a linker program given the system linker's arguments. In a source
checkout there is no `lib/velt/lld`; the Rust toolchain's `rust-lld` is the same program and stands
in for it, so a kit written into `target/lib/targets/<host>` (`cargo run -p velt_link --bin velt-kit
-- build --target <host> --out target/lib/targets/<host>`) is enough to try the bundled linker.
`velt doctor` reports the choice and, for the system linker, why the bundled one was not used. The
link stamp includes the choice, so switching relinks.

The system linker on Linux is `cc`, with `-fuse-ld=mold` or `-fuse-ld=lld` when `mold` or
`ld.lld` is on `PATH` (`fast_ld.rs`): GNU ld takes several times as long. lld under a versioned name alone (`ld.lld-18`
without `ld.lld`: Debian's and Ubuntu's `lld-18` package, GitHub's Ubuntu runners) is used too:
`cc -fuse-ld=lld` looks for the name `ld.lld`, so the link gets a directory of its own that holds
that name as a symbolic link to the newest versioned one, passed as `-B<directory>` and removed
after the link. A link that fails with the flag is retried without it; a `$VELT_LINKER` program
is run as given.

The system linker on Windows is `link.exe`, or `lld-link.exe` when that is on `PATH` (LLVM's
installer puts it there): it takes `link.exe`'s arguments, runs in the environment `link.exe` was
found with, and links the static runtime in about half the time. A link that fails with it is
done again by `link.exe`.

The system linker on macOS is `ld`, run with the arguments the compiler driver (`cc`) would give
it (`macos_ld.rs`): the driver takes 20 to 35 ms to work out the SDK, the platform version, the
libraries every program links and where `ld` is, none of which depends on the program. It is
asked once (`cc -###` prints the `ld` command of a link), and that command without the link's
own arguments is kept in `~/Library/Caches/velt/ld`, per driver, architecture, deployment target
and developer directory, with the size and time of the `ld` it names, so another or an updated
toolchain is asked again. A link with an argument this does not translate, a driver that is not
clang, and a direct link that fails all go through `cc`, as every link did before.

The bundled lld also links WebAssembly (`-flavor wasm`), ahead of `rust-lld` and `wasm-ld`.

## lld

One executable links all formats; `velt` runs it with `-flavor link|gnu|darwin|wasm`.

- **Built from source** by `scripts/build-lld.sh` / `build-lld.ps1` (LLVM 23, the version
  rustc's `rust-lld` has): only the `lld` target, the X86, AArch64 and WebAssembly backends, no
  zlib/zstd/libxml2, the C++ runtime linked statically (Linux: `-static-libstdc++`; Windows:
  `/MT`). It depends on nothing but the C library: `libSystem` and `libc++` on macOS (part of the
  OS), glibc 2.31+ on Linux (built in Debian 11), system DLLs on Windows. About 55 MB.
- Not `rust-lld`: on Linux and macOS it is a thin executable loading rustc's `libLLVM` shared
  library (140 MB); on Windows it is a 120 MB static build of all of LLVM's targets.
- Not LLVM's release archives: they are 0.8–1.9 GB, ship lld linked against a shared `libLLVM`
  on some platforms, and have no x86_64 macOS build.
- `.github/workflows/lld.yml` builds it per release target (25–60 minutes) and caches it until
  the scripts change; `release.yml` packages the result.

## Windows (`x86_64-pc-windows-msvc`)

The kit holds import libraries and Velt's startup object; executables import only system DLLs
and the Universal CRT (`ucrtbase.dll`, part of Windows 10 and later).

**Import libraries.** `crates/velt_link/kit/windows/*.def` list every export of the DLLs the
runtime imports (kernel32, ntdll, advapi32, ws2_32, bcrypt, userenv, dbghelp, secur32, psapi,
shell32, user32, the `api-ms-win-core-synch` API set for `WaitOnAddress`), of a few more that
native packages commonly use (ole32, oleaut32, crypt32, ncrypt, iphlpapi), and of
`ucrtbase.dll` (`ucrt.lib`). `velt-kit lists windows` reads them from `System32` (exports outside
executable sections are marked `DATA`); `velt-kit build` turns them into `.lib` files with
`lld -flavor link /lib /def:`. Lists of export names are what mingw-w64 ships too; no Microsoft
library file is redistributed. Programs link with `/NODEFAULTLIB`: the `/DEFAULTLIB` directives
the runtime's objects carry (`msvcrt`, `msvcprt`, `oldnames`, `uuid`) name Visual Studio's
libraries.

**The C runtime.** The runtime is a `*-windows-msvc` build with the dynamic CRT (`/MD`). With
generated import libraries and `ucrtbase.dll` imported, a link with lld-link leaves the symbols
below undefined (`_fltused` only when `velt.exe` itself is linked); Rust's MSVC panics need
nothing more, since `ucrtbase.dll` exports `__CxxFrameHandler3` and `_CxxThrowException`. They
are what Visual Studio's CRT startup objects provide, and `kit/crt/windows_x86_64.c` provides them
(a freestanding C file that includes no header, compiled by clang; `velt_crt.obj` for
executables, `velt_crt_dll.obj` for DLLs with `-DVELT_CRT_DLL`):

| Symbols | Needed by | What the startup object does |
|---|---|---|
| `mainCRTStartup` | the executable's entry | sets up the UCRT's `argv` and environment (`_configure_narrow_argv`, `_initialize_narrow_environment`), runs the C and C++ initializers (`.CRT$XI*`, `.CRT$XC*`), calls `main`, `exit` |
| `_DllMainCRTStartup` | a DLL's entry | the same initializers, and the DLL's own `atexit` table |
| `_tls_used`, `_tls_index` | every `thread_local` (Rust's and C++'s) | the TLS directory: template bounds (`.tls`, `.tls$ZZZ`), index slot, callbacks (`.CRT$XL*`) |
| `__dyn_tls_on_demand_init`, `__tls_guard` | mimalloc, which MSVC compiles as C++ | runs C++ `thread_local` initializers (`.CRT$XD*`) once per thread |
| `__security_cookie`, `__security_check_cookie`, `__GSHandlerCheck`, `__report_rangecheckfailure` | mimalloc, and packages' C code compiled with MSVC's default `/GS` (such as the `velt/db/sqlite` package's) | a random cookie at start, `__fastfail` on mismatch |
| `` type_info::`vftable' `` | Rust's MSVC panic type descriptor | a vtable never called (exception matching compares names) |
| `std::get_new_handler` | mimalloc's `operator new` | no handler |
| `atexit` | the runtime's C code | `_crt_atexit` (executables), the module's table (DLLs) |
| `_fltused` | Rust objects using floating point (`velt.exe`) | the marker value |

The runtime does not use the static CRT (`/MT`, `crt-static`): it would need Visual Studio's
static CRT libraries at every link. The `*-windows-gnullvm` target (mingw ABI) is not used
either: it would change the runtime's triple, debug info format and native package ABI.

**veltc.exe** is built with Visual Studio (`/MD`) like any Rust
program, which makes it import `vcruntime140.dll`. `scripts/package.ps1` links it again with
the bundled lld-link and the kit (`cargo rustc -- -C linker=lld-link -C link-arg=/NODEFAULTLIB
…`), so the toolchain runs on a machine without the Visual C++ redistributable.

**A package's crate** is linked by cargo with the machine's Visual Studio, not with the kit. Its DLL has
Visual C++'s part of the runtime in it and imports the Universal CRT (`crates/vpm/src/native/c_runtime.rs`):
the crate is built with `-C target-feature=+crt-static`, so the `cc` crate compiles C and C++ with `/MT`,
and the DLL is linked with `/NODEFAULTLIB:libucrt.lib /DEFAULTLIB:ucrt.lib`. One Universal CRT means one
heap, `errno` and set of open files for the program and all its libraries. An author who names
`crt-static` in rustc's flags (`RUSTFLAGS`, a `.cargo/config.toml`) gets what they say. A crate whose link
or build script fails this way is built again with the DLLs' runtime. `velt` warns when it builds a DLL that
needs the redistributable. The library `velt` links on Windows is this DLL, in a release too.

## Linux, glibc (`*-unknown-linux-gnu`)

Executables are dynamically linked against the system's glibc, as `cc` links them, and run on
glibc 2.31 or newer (the release toolchains' baseline, Debian 11).

- **Stub libraries.** `kit/linux/<arch>.txt` lists every exported symbol of `libc.so.6`,
  `libm.so.6`, `libpthread.so.0`, `libdl.so.2`, `librt.so.1`, `libutil.so.1`, `libgcc_s.so.1`
  and the dynamic loader, with its default version, type and (data) size, from Debian 11
  (`velt-kit lists linux`, `--root` reads an unpacked image of another architecture). `velt-kit
  build` writes an ELF object defining them (`object` crate) and links it into a shared library
  with lld (`-soname`, a version script): the executable records the same `NEEDED` entries and
  symbol versions a real link records.
- **`crt1.o`** (`kit/crt/linux_gnu.c`, compiled by clang with `-fPIC`): what `Scrt1.o`,
  `crti.o`/`crtn.o`, gcc's `crtbeginS.o` and `libc_nonshared.a` provide:
  - `_start`, which calls `__libc_start_main` with an `init` function running
    `.preinit_array` and `.init_array`. glibc before 2.34 does not run them itself.
  - `__dso_handle` (hidden), for `__cxa_atexit` and thread-local destructors.
  - The `libc_nonshared.a` wrappers glibc 2.31 links statically: `stat64`/`fstat64`/
    `lstat64`/`fstatat64` and the non-64 names (→ `__xstat64` …), `mknod`/`mknodat`, `atexit`,
    `pthread_atfork`.
- Arguments: `-pie --dynamic-linker <loader> --eh-frame-hdr -z relro -z noexecstack
  --hash-style=gnu --build-id`, the stubs `--as-needed`. `--allow-shlib-undefined`, because a
  package's shared library may bind newer versions.
- **Other system libraries** (`links: ["z"]`) are the host's: `-L` for `$LIBRARY_PATH` and the
  directories distributions keep 64-bit libraries in (`host_libs.rs`), given only for the host and
  only when the program names a library the kit has no stub for. glibc still comes from the kit,
  whose files are named by path. Linking needs the development package's `lib<name>.so`.
- **Outline-atomics helpers (arm64).** LLVM's code for arm64 Linux calls `__aarch64_cas4_acq`
  and its like (`-moutline-atomics`). velt_support's archive has them (compiler-rt's
  `aarch64/lse.S`, one object per helper); the kit has `libgcc_s.so`'s stubs, not `libgcc.a`. A link names the archive
  last, after the C libraries (`cc` links too): the linker takes only the members defining a
  symbol still undefined. Before libm, a program's `fmod` would come from the archive.

## Linux, musl (`*-unknown-linux-musl`)

Fully static executables: `velt build --target x86_64-unknown-linux-musl` (or `aarch64-…`).
The kit is musl's `crt1.o`, `crti.o`, `crtbegin.o`, `crtend.o`, `crtn.o`, `libc.a` and
`libunwind.a` as the Rust toolchain ships them (`lib/rustlib/<triple>/lib/self-contained`), plus
`velt_support` built for musl (`libvelt_support.a`, where `velt` looks for a non-host target's runtime).
The program's objects are the same as for glibc. musl is a target pack (`velt target add x86_64-unknown-linux-musl`), not part of the
Linux toolchain archives.

`velt build --static` (and `velt run --static`) is the documented way to ask for one: the musl
target of this machine's architecture, or of `--target`'s when that names a Linux target
(veltc `cli/build.rs` `static_target`); off Linux without a Linux `--target` it is an error.
glibc stays the default (#5224: the owner's choice). An idle hello server is about 2.2 MB
resident against 4-5 MB with glibc, but a static executable gives up what the system's C
library does at run time:
- **Name lookups:** musl's resolver reads `/etc/hosts` and `/etc/resolv.conf` only. There are
  no NSS modules: `.local` names (mDNS), `myhostname`, LDAP/SSSD users, and systemd-resolved
  only through its stub resolver address.
- **Shared libraries:** no `dlopen`, and native packages link their static libraries only.
  A package that needs a distribution's shared library (OpenSSL, libpq, …) doesn't link.
- **Locales:** musl's locale support is minimal (UTF-8 and C).
`scripts/smoke-clean.sh` builds and runs a hello HTTP server with `--static` where the
host's musl target pack is installed (release.yml).

## Android (`x86_64-linux-android`, `aarch64-linux-android`)

Executables for API level 29 (Android 10) and later, dynamically linked against the device's C library,
bionic. Level 29 is the first whose loader has real thread data (bionic's `docs/elf-tls.md`). The kit
holds no file of the SDK or the NDK:

- **Stub libraries.** `kit/android.txt` lists the symbols of `libc.so`, `libm.so` and `libdl.so` that an
  app may call at that level, with their versions. `velt-kit lists android --root <bionic>` reads them
  from bionic's own export maps (`libc/libc.map.txt`, `libm/libm.map.txt`, `libdl/libdl.map.txt`), in a
  checkout of `android.googlesource.com/platform/bionic`; the stubs are made as glibc's are. The maps
  give no sizes of data, so a program may not copy any (`-z nocopyreloc`): code reads it through the
  global offset table.
- **`crt1.o`** (`kit/crt/android.c`): `_start`, which hands the stack's address to bionic's
  `__libc_init` with the program's destructors (the loader has run its constructors), `__dso_handle`,
  `atexit` and `pthread_atfork`, and the note that names the API level. On arm64 it aligns the thread
  data to 64 bytes: that leaves room for bionic's own slots behind the thread pointer, and the loader
  refuses a program without it.
- **`crt_shared.o`**, the same source without an entry: the startup object of a shared library, which
  an app loads. Its link exports the names the program gives its host alone and
  binds the library's own calls inside (`-Bsymbolic`).
- **The runtime** (`libvelt_support.a`) is built for the target with the headers of bionic, and has
  LLVM's unwinder in it, from the sources in Rust's `rust-src` component: bionic exports one from API
  level 30 on only. Its thread data is of the general model, as Android's loader has no room for the
  `initial-exec` one in a library loaded later; in a program the linker makes it the same code.
- Arguments: those of glibc's link with bionic's loader (`/system/bin/linker64`) and segments aligned to
  16 KB (`-z max-page-size=16384 -z common-page-size=16384`), the page size of newer devices; such a
  program runs with pages of 4 KB too
  ([page sizes](https://developer.android.com/guide/practices/page-sizes)).

- **`liblog.so`**: a stub with the one function std calls of Android's log
  ([logging](https://developer.android.com/ndk/reference/group/logging)). Where stdout or stderr leads
  to `/dev/null`, as in an app's process, each line is an entry of the log
  (`std/lang/hooks/log_lines.velt`, `log_android.velt`); a program started from `adb shell` prints as on Linux.

The kit is enough for a program in Velt alone. What a package brings of C needs Android's NDK, the one
`ANDROID_NDK_HOME` or `ANDROID_NDK_ROOT` names or the newest in `$ANDROID_HOME/ndk` (`velt_common::ndk`):
its clang reads the headers for `declare c const` and compiles C sources and crates, and its stubs of the
system's other libraries (`links: ["android"]`) are linked with. Only a build for Android looks for one.

No system linker can stand in for the kit: without one the link is an error. std's files for Android
are Linux's, with a variant where bionic differs (`android` in `std/imports.velt`, before `linux`).

## macOS (`*-apple-darwin`)

`ld64.lld` with the kit as the SDK (`-syslibroot`): `usr/lib/libSystem.tbd` and the `CoreFoundation`
and `SystemConfiguration` frameworks' `.tbd` (for packages whose C libraries list them as
`framework:` system libraries: the runtime itself needs only libSystem), TAPI text stubs that Velt writes from
`kit/macos.txt`: the names of every symbol those libraries export (`libSystem` with the libraries it
re-exports, about 9 500 names; the frameworks, about 4 100), which `velt-kit lists macos` reads from
the SDK's stubs. Programs need more than the runtime imports: compiled code calls `libSystem`
directly (`fmod` and the other math functions, `memcpy`, …). The stubs hold names only (no code, no
other content of Apple's SDK files); whether the list of names may be shipped is the same question
as for Zig, which ships Apple's `.tbd` files themselves. lld signs arm64 executables ad hoc, as
Apple's `ld` does. A library or framework the kit has no stub for comes from the SDK of the command
line tools or Xcode, as a second `-syslibroot` after the kit (`host_libs.rs`). lld refuses a stub that
names a target it doesn't know (`arm64e.x1-macos` in the macOS 27 SDK), so the stubs the program
needs, with those they re-export, are first copied without such targets (`macos_sdk.rs`). `-platform_version macos <min> <min>` with the runtime's minimums (11.0 arm64,
10.12 x86_64), or `MACOSX_DEPLOYMENT_TARGET` when it is newer.

A native package's library that needs another system library or framework fails to link with
the bundled linker; `VELT_LINKER=system` links it with Xcode's tools.

## iOS (`aarch64-apple-ios`, `aarch64-apple-ios-sim`)

Programs for iPhones and iPads, and for the iOS simulator of a Mac with Apple silicon. A Mac with Xcode links them, and no other machine (`velt_link::refuse_link_here`;
`--emit obj` works everywhere): a program for a phone calls UIKit, and its stubs, the simulator and
the signing are Xcode's. There is no link kit that stands in for the SDK, and nothing of it is
copied.

- **The linker** is Xcode's clang, `xcrun --sdk iphonesimulator clang -target
  arm64-apple-ios17.4-simulator` (`ios.rs`; for a device `iphoneos` and `arm64-apple-ios17.4`), or `$VELT_LINKER` with the same arguments after the
  SDK's.
- **The target pack** (`lib/targets/aarch64-apple-ios-sim/`, and the device's in the same way) is the runtime library and the stamp
  (`KitKind::Ios`). From a checkout, on a Mac: `rustup target add aarch64-apple-ios-sim`, `cargo build
  -p velt_support --target aarch64-apple-ios-sim`, then `velt-kit build --target
  aarch64-apple-ios-sim --runtime target/aarch64-apple-ios-sim/debug/libvelt_support.a --out
  target/lib/targets/aarch64-apple-ios-sim`. Releases have none yet.
- **The oldest system** is iOS 17.4 (`velt_common::target::IOS_OLDEST`), the first with
  [`os_sync_wait_on_address`](https://developer.apple.com/documentation/os/os_sync_wait_on_address),
  the public one of the calls a sleeping worker waits with, or `$IPHONEOS_DEPLOYMENT_TARGET` when it
  is newer. clang is told it in the triple, which also has to say `-simulator`: it takes the `-sim`
  of Rust's triple for a device.
- **std** uses its macOS files (`darwin`) but where `std/imports.velt` names an `ios` one: no child
  process starts (`ENOTSUP`), and `platform()` is `"ios"`.
- **The log:** where stdout or stderr leads to `/dev/null`, as in an app nobody started from a console
  or a debugger, each line is an entry of the system's log, by `syslog`
  (`std/lang/hooks/log_ios.velt`): a notice from stdout, an error from stderr, where a panic's text goes.
- **The processor:** code for the simulator is for a Mac's, M1 and later; for a device it uses what
  every iPhone and iPad has (clang's default, ARMv8.0), or what `--cpu` names (`apple-a12`).
- **A device** runs only signed code, and signing is not velt's: the program goes into an app, which
  Xcode or `codesign` signs with a certificate and a provisioning profile of its author's. It also runs
  no code made on the device, so `velt dev`, whose programs are compiled in memory, has no target.
- **Running one:** `xcrun simctl spawn booted <program>` starts it in the booted simulator, without an
  app around it. `scripts/ios-sim.py` runs goldens this way.
- **An app** is a directory with the program and an Info.plist: `scripts/ios-app.py` makes one, runs
  it in the simulator and keeps its screen. `tests/ios/window` is a program for it: UIKit's loop on
  the first thread in `ForeignLoop.run`, with one window, and the executor's turns from a run loop
  source and timer.

## Refreshing the lists

| List | Command | Where |
|---|---|---|
| `kit/windows/*.def` | `cargo run -p velt_link --bin velt-kit -- lists windows` | Windows |
| `kit/linux/<arch>.txt` | `velt-kit lists linux [--root <unpacked debian:bullseye>] [--arch …]` | Debian 11 |
| `kit/android.txt` | `velt-kit lists android --root <checkout of bionic>` | anywhere |
| `kit/macos.txt` | `velt-kit lists macos` | macOS with Xcode or its command line tools |

Every list holds all exports of its libraries, so it changes only with the baseline (glibc 2.31,
the Windows and macOS versions the lists were read from), or when the runtime starts using
another system library.

## Testing

- `crates/velt_link`: unit tests of the choice, the kits and every argument list;
  `tests/link_host.rs` links and runs a program with the system linker, with a kit it builds and
  the Rust toolchain's `rust-lld`, and through a `$VELT_LINKER` program.
- `release.yml` `clean-machine`: the packaged toolchain in `debian:bookworm-slim` (no
  `build-essential`; glibc and musl targets), in a Windows Server Core container (no Visual
  Studio, SDK or Visual C++ runtime) and on macOS, with `VELT_LINKER=bundled`, builds and runs
  hello and `examples/http_hello.velt` in debug and release mode (`scripts/smoke-clean.*`).

## Cross-linking

lld links every format on every host, and the kits are plain files built from the checked-in
lists, so nothing in them depends on the build machine. A **target pack** is a kit plus the
target's runtime library (`velt-<version>-target-<triple>.tar.gz`, a release asset made by
`scripts/package.*` on each host, and for musl on Linux); `velt target add` installs it into
`lib/targets/<triple>/` (`packages/velt-cli/src/target_packs/`). For a target other than the
host's, `velt_link` takes the archive from there only (`host.rs`: same architecture, OS and C
library as the host, the vendor field ignored). Code generation needs nothing more: both backends take the target triple, and
the standard library picks its per-platform and per-processor code at compile time from the
target's import conditions (`vpm::imports::conditions`: `darwin`/`linux`/`win32`, `x64`/`arm64`).

`release.yml` checks it end to end: `cross-build` installs every other target's pack into the
Linux x86_64, macOS arm64 and Windows toolchains and builds hello and `examples/http_hello.velt`
for those targets (debug and release), and `cross-run` runs the results on each target's own
runner (`scripts/cross.sh`).
