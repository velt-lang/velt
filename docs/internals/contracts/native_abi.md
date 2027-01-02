# Prebuilt C libraries of packages — CONTRACT

How the C libraries a package builds from `sources`, or from a Rust `crate`
([c-ffi.md](../design/c-ffi.md) "Where libraries come from"), are published prebuilt,
installed, verified and linked. Implemented by
`crates/vpm` (`vpm::native`: bundles, checks, `c_build`), the compiler (`crates/veltc/src/native/`)
and `crates/velt_link` (`NativeLink`).

`declare c` is the only way to call native code. The Velt-specific native ABI that packages' Rust
crates used (the runtime function table `velt_native_init_<pkg>` received, `velt_<pkg>__` exports
with signature records, handle tables, row cursors and parameter sinks, the `velt_native` SDK) was
removed in [#2563](https://github.com/velt-lang/velt/issues/2563); a manifest or a bundle of one
is refused with an error saying to use `declare c`.

## Bundles

A bundle is one target's C libraries of one package version, a directory exchanged as a
`VELTPKG1` archive (`packages/registry-core/src/archive.velt`) restricted to these paths:

```text
native.json                        # package, version, target, abi (0), exports ({}), c
shared/libvelt_c_<p>__<lib>.so     # .dylib on macOS
static/libvelt_c_<p>__<lib>.a      # Linux and macOS
shared/velt_c_<p>__<lib>.dll       # Windows, with shared/velt_c_<p>__<lib>.dll.lib
```

`<p>` is the package's name with `_` for `-` and `.` for `/` (`velt_c_velt.db.sqlite__sqlite3`).

- `velt native build [--target <triple>]` compiles the package's `sources` with the pinned zig
  (`vpm::native::c_build`) and its crates with cargo (`vpm::native::crate_build`: `cargo rustc
  --lib --release --locked --crate-type cdylib,staticlib`, its target directory beside the
  bundle) into `<package>/target/velt-native/<triple>/`; a bundle is reused while the hash of
  its inputs is unchanged (c-ffi.md; with a crate, also cargo's and rustc's versions). A crate's
  shared library records its name in the bundle (soname, install name) and, when it calls other
  libraries of the package, a run path to its own directory; on Windows its import
  library is written again from the DLL's exports for that name (`zig dlltool`).
  A crate's DLL needs system DLLs and the Universal CRT only (linking.md "The C runtime").
- `native.json`'s `c` maps each library name the package's declarations give to its files,
  under exactly the names above (`vpm::native::c_library_files`): on Windows the DLL is copied
  beside the executable, so a bundle can't name another package's. Every file it names must be in
  the bundle. Checked on unpack, publish and load (`vpm::native::bundle::check_meta`).
- `abi` is 0 and `exports` empty: C libraries call no runtime function and have no init. Both
  fields stay so that an older velt reads the bundle. A bundle with no `c`, an `abi` above 0 or
  exports is a Rust crate's library: refused.
- The checksum of a bundle is the content hash of its files (`vpm::native::bundle::checksum`,
  the hash `velt.lock.json` records for packages).

## Install

For the build target (`InstallOptions::target`):
- A **registry** package with `native` checksums in the lockfile: the bundle for the target is
  fetched into `<cache>/native/<file name>-<version>/<triple>/`, after its checksum (and its
  `native.json`'s package, version and target) is verified in a staging directory; nothing
  unverified is ever where the compiler loads or links it. A cached bundle whose files changed is
  replaced. The index's `native_abi` above 0 is refused before download.
- A registry package with `native.prebuilt` has its bundles in its author's release (below); what the
  index and the lockfile say of `native` does not count for it.
- `$VELT_NATIVE_FROM_SOURCE` says what may be built here. Any value but these is an error:

  | | has a library | its file can't be downloaded | another file | no library for the target |
  |---|---|---|---|---|
  | not set | used | error | error | C `sources` are built, a Rust crate is an error |
  | `0` | used | error | error | error |
  | `1` | used | built, with a warning | error | built |

  Compiling C runs none of the package's code, and `allowNative` names the package before anything is
  downloaded or built; building a Rust crate runs its build scripts. A build happens when a program
  links the library, into the cache, once for a version and target.
- A **path** package (or the root package) builds its sources into
  `<package>/target/velt-native/<triple>/`; a git or url package only with
  `VELT_NATIVE_FROM_SOURCE=1`.
- The result is `vpm::GraphPackage::c_bundle`: `CBundle::Prebuilt` (a verified bundle) or
  `CBundle::FromSource` (where it builds). `velt add`/`velt install` list every package with a
  prebuilt bundle.

## In the author's release (`native.prebuilt`, #2473)

```ts ignore
targets: ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"],
prebuilt: { url: "https://github.com/o/db/releases/download/v{version}/db-{triple}.bundle" },
```

- `url` has `{version}` and `{triple}` once each, `{triple}` in the last part, no other placeholder, no
  query, fragment or user, and `https`. Plain `http` to this machine is for tests: an install and a
  publish refuse it when the registry isn't asked over plain `http` too. `prebuilt` needs `targets`.
- A file there is a bundle as a `VELTPKG1` archive: `velt native build --archive <dir>` writes one for
  each target (or `--target`'s) under the name its address ends in.
- `velt publish` downloads the file of every target, checks it as an install does, and puts
  `native-libraries.json` at the package's root, into what it sends and not into the author's directory:

  ```json
  { "format": 1, "libraries": { "aarch64-apple-darwin": { "checksum": "sha256:…", "archive": "sha256:…" } } }
  ```

  `checksum` is the content checksum of the files in the bundle, as above, which
  the cache is checked with. `archive` is the SHA-256 of the release's file: an install compares it
  before it reads anything in the file. The file has exactly the manifest's `targets`. Fields velt
  doesn't know are ignored, so one that a reader must not miss raises `format`; another `format`, or a
  checksum that isn't `sha256:`, is an error that says to update velt. It is one of the
  package's files, so the checksum in the index and in `velt.lock.json` covers it. It counts in a
  registry's package only.
- With `--native-artifacts <dir>`, a bundle built there must be the release's.
- An install downloads the bundle of the build's target: at most 256 MiB, at most 5 redirects, each to
  `https`, with no token or cookie. A file that isn't the one published stops the install and is never
  replaced by a build. Then it is in the cache as any bundle, for every project and without a network.
- A registry refuses, before it stores anything, `targets` without `prebuilt` where it serves no
  libraries itself, a `native-libraries.json` that is missing or doesn't fit, and one in a package
  without `prebuilt`. It downloads nothing.
- A newer velt may publish a package with targets and with keys in `prebuilt` that this one doesn't
  know. They are passed over in a package that is installed or uploaded, and are errors in one's own.
  A target is then any well-formed triple: three or four parts joined by `-`, each of `a`-`z`, `0`-`9`,
  `_` and `.` and starting with a letter or digit, 64 characters at most.
- A private release doesn't work, as no token is sent: `velt registry serve` keeps the libraries itself.
- Whoever may write in the cache can change a library after it was checked: don't share one between
  users who don't trust each other.

## Linking (`velt_link::NativeLink`)

Only the libraries a program's declarations name are linked, and those of the same package that these
call: a shared library names them (`DT_NEEDED`, a load command, the import table), so `native.json`
says nothing of it (`vpm::native::NativeLib::with_called`). It also names the system libraries
a crate was linked with, which a release links beside the static one (`system_libraries`).

| Build | Linux / macOS | Windows |
|---|---|---|
| debug | `-L<dir> -lvelt_c_<p>__<lib> -Wl,-rpath,<dir>` | import library; the DLL is copied next to the executable |
| `--release` | `static/libvelt_c_<p>__<lib>.a` after the program's objects: self-contained | as debug (no partial link with MSVC) |
| `velt dev` (JIT) | the shared library loaded with `RTLD_GLOBAL` | `LoadLibraryW` |

The bundled linker (lld with a link kit, [linking](../linking.md)) gets the same libraries
(`-rpath <dir>` instead of `-Wl,-rpath,<dir>`); a static musl executable
(`--target <arch>-unknown-linux-musl`) always takes the static library. The link stamp hashes
every library file (path, size, modification time). `velt dev` watches the C sources of
libraries built here and restarts (never swaps) when they change.
