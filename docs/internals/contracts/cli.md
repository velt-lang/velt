# `velt` CLI — CONTRACT

`velt` is written in Velt (`packages/velt-cli`, with the package manager in `packages/vpm`). Compiler
commands are the Rust program `veltc` beside it, which `velt` becomes; how the two work together is in
[install-record.md](install-record.md).

```
velt build --js <file> [-o <dir>] [--release] [--locked] [--json]
velt build [<file.velt>] [-o <out>] [--release] [-g] [--backend cranelift|llvm] [--target <triple> | --host <package>] [--threads] [--static] [--cpu <name>] [--emit vir|llvm|obj|lib|staticlib|exe] [--report numbers] [--locked] [--local <file>|none] [--no-generators] [--json] [-v] [--timings]
velt run   [<file.velt>] [--release] [-g] [--target <triple>] [--threads] [--static] [--cpu <name>] [--backend cranelift|llvm] [--report numbers] [--locked] [--local <file>|none] [--no-generators] [-v] [--timings] [-- <program args>...]
velt check [<file.velt>] [--target <triple>] [--perf [--deps]] [--fix[=safe|review]] [--json] [--locked] [--local <file>|none] [--no-generators] [-v]
velt check --ts-compat [<file|dir>...] [--fix[=safe|review]] [--json] [--locked] [--local <file>|none] [-v]
velt check --std [--json] [-v]
velt dev   [<file.velt>] [--exe [--release] [-g] [--cpu <name>] [--backend <name>]] [--js <file>] [--control] [--locked] [--local <file>|none] [-v] [--timings] [-- <program args>...]
velt test  [<file|dir>] [--filter <text> [--exact] [--pass-with-no-tests]] [--release] [--cpu <name>] [--locked] [--local <file>|none] [--jobs <n> | -j <n>] [--no-cache] [--no-fallback] [--watch] [-v]
velt test  [<file|dir>] [--filter <text> [--exact] [--pass-with-no-tests]] [--release] [--cpu <name>] [--locked] [--local <file>|none] --no-run [--json]
velt new   <name> [--template app|cli|api|websocket|lib] [--lib]
velt init  [--template <t>] [--name <name>] [--force]
velt init  --editor vscode [--dir <d>] # only .vscode/launch.json + extensions.json, kept if present
velt clean [--cache]
velt cache warm [--all] [--background]
velt cache hooks --out <dir> [--target <triple>]   # packaging: a toolchain's lib/hooks
velt cache generator-host --out <dir>              # packaging: a toolchain's lib/generate-host
velt cache std-snapshot --out <dir>                # packaging: a toolchain's lib/std-snapshot
velt cache std-unit --out <dir>                    # packaging: a toolchain's lib/std-unit
velt completions bash|zsh|fish|powershell
velt help  [<command>]                 # = velt <command> --help
velt add   [--dev] <pkg>[@<req>] [--path <dir>]   # --dev: to `devDependencies`
velt add   [--dev] <https-url> [--path <dir>]  # a release archive; velt add pins its sha256
velt remove <pkg>                      # takes it out of package.velt and installs
velt install [--locked] [--local <file>|none]
velt update
velt publish [--native-artifacts <dir>] [--native-only]
velt publish --workspace | -p <glob>...   # members of a workspace, dependencies first
velt manifest [--json]
velt native build [--target <triple>] [--archive <dir>]
velt native headers [--std]
velt target list | add <triple>... [--from <file> [--unverified]] | remove <triple>...
velt search <text> [--json]
velt login [<registry-url>] [--device | --token-stdin]
velt logout [<registry-url>]
velt yank <pkg>@<version> [--undo]
velt owner list <pkg> | add <pkg> <user> | remove <pkg> <user>
velt fmt [<file|dir>...] [--check]
velt lsp [--stdio]                     # language server (VS Code extension: editors/vscode)
velt playground [--port <n>] [--host <addr>]   # browser playground (default 127.0.0.1:8090)
velt doc [<file|dir>...] [--std] [--format html|json|types] [-o <dir|file|->]     # API docs (HTML, or JSON for the docs website), std's TypeScript declarations
velt registry serve [--dir <d>] [--port <n>] [--host <addr>]   # package registry server (default 127.0.0.1:8091)
velt registry user add|remove|token <name> [--dir <d>] [--open]
velt registry owner add|remove <pkg> <user> [--dir <d>]
velt doctor                            # checks toolchain setup + smoke test
velt tool  [<package> [<name> [<args>...]]]    # the tools the project's packages bring: lists them, or runs one
velt <name> [<args>...]                # the tool <name> of one of the project's packages, where it is no command above
velt toolchain list [--available] | install <v> [--default] | remove <t> [--force] | self-update | prune [--dry-run] | default [<t>] | which | link <name> <prefix> | unlink <name> | --version   # the launcher's
velt --version | -V | version          # velt <ver> (<git hash> <host triple>)
```
- **Single file**: `build <file>` writes `./target/velt/<stem>` (`.exe` on Windows) relative to the
  current dir, object file next to it. If the file lives inside a package, its deps are installed
  first. `run <file>` of a file in no package and in another directory than the current one builds
  in `./target/velt/run-<hash of that directory>/`, so that two files of one name are two programs.
- **Package mode** (no file argument): finds `package.velt` upward from the cwd, builds its entry,
  output `<pkg>/target/velt/<name>[.exe]`, where `<name>` is the package name's last segment. Library-only packages can't be run.
- `build --json`: instead of diagnostics on stderr, one JSON document on stdout:
  `{"executable": string|null, "debugInfo": bool|null, "lldbScript": string|null, "diagnostics",
  "errors", "warnings"}`. `executable` is the absolute path of the linked program (`null` on
  failure or with `--emit obj|vir|llvm`); `debugInfo` is whether the program has line
  information for debuggers: debug info was asked for and the backend emits it for the target
  (`false` for Cranelift builds for Windows linked by `link.exe` instead of the bundled lld:
  they carry no DWARF; `null` if the options could not be resolved);
  `lldbScript` is the absolute path of the LLDB formatters, `<prefix>/share/velt/lldb/velt_lldb.py`
  (in a checkout `editors/lldb/velt_lldb.py`; `null` if missing). The diagnostics are those of
  `check --json`, with a non-source failure (linker, missing runtime) as an error with
  `location: null`. Exit codes as for `build`. The VS Code extension's `velt` debug type relies on
  it.
- `build --report numbers` (also `run`): lists the `number` variables in loops that stay doubles.
  A build with `--report` writes no build stamp.
- **Tools of packages** (`packages/velt-cli/src/package_tools`; manifest.md `tools`): a word that is no
  command of Velt's is the name of a tool of a package in the `dependencies` or `devDependencies` of the
  package around the current directory. Velt's own words come first, always: a tool called like one is
  only reached as `velt tool <package> <name>`, and so is a name that two packages have, which the short
  form refuses. A package that is there only through another offers none; the error names it.
  **A tool runs only when somebody types its name.** No other command, no editor and no install builds or
  runs one; `velt --help`, `velt tool` and a mistyped word read names from the packages' manifests. None
  of this installs or fetches: where the packages aren't installed as `package.velt` and the lockfile
  have them (the install record isn't current), that is the answer, with `velt install`. The help outside
  a project, or in one with a mistake, leaves the tools out.
  A tool is built by `veltc tool` as a program of the project: its versions, its `allowNative`; its own
  imports are its package's. What is built is in `$VELT_HOME/tools/<hash of the project's path>/<package>/`,
  where no checkout or archive of a project can put one, and is built again when `velt build` would;
  `velt clean` removes it.
  `velt` then becomes the tool (`becomeProgram`): all after its name goes to it byte for byte, `--help`
  and `--` too, with the streams and the environment as they are; its exit code is `velt`'s. It starts
  in the project's root. `$VELT_TOOL_CWD` is the directory it was typed in, and `$VELT_TOOL_INFO` the
  path of a JSON file, `{ "format": 1, "velt", "version", "project", "packages": [{ "name", "version",
  "dir", "direct", "dev", "through" }] }`: the `velt` that runs, the project's root, and its packages;
  `through` has the names of the packages that depend on one. Exit codes of `velt` itself: 2 for a name
  it can't tell, 1 for a tool that doesn't build or packages that aren't installed.
- **Member selection**: `check`, `test`, `build`, `fmt` and `doc` take
  `--workspace`, `-p <glob>` / `--package <glob>` (repeatable; `-p=`/`--package=` too),
  `--affected [<base>]` (`--affected=<base>`) and `--fail-fast`; `run` and `dev` take `-p
  <member>` (`run`: only before its file, whose following arguments are the program's). A glob
  matches a member's name, or its last segment (`server` of `acme/server`). They are read before the
  command's own options (`commands::members::intercept`): outside a workspace they are an error,
  and so is a file argument with them. Without them, those five commands at a workspace root
  outside its packages select every member (`run`/`dev` there: an error listing the runnable
  members). One selected member: the command runs in its directory in this process (for
  `run`/`dev`, always exactly one), a relative `-o` resolved against the starting directory.
  Several: `--watch`, `-o` and `--json` are errors, and the workspace is installed once
  (`--locked` passed on; not for `fmt`), then `velt <command> <the other arguments>` runs in each
  member's directory, at most half the available cores at once, a member after the selected
  members it depends on, output captured and printed per member under `Member <name> (<dir>)` /
  `Failed …`, then `Finished `velt <cmd>` on <n> members: <p> passed`; with failures the line
  starts with `error:` instead and adds `, <f> failed (<names>)[, <s> skipped after a failure
  (<names>)]`, and `, <u> without a test that matches` for a `test --filter`. A failure stops starting further members only with `--fail-fast`. Exit code: the first failed member's, else 0. `build` skips members with no entry
  (libraries). `--affected` takes `git diff --name-only --relative <base>` plus untracked files
  below the workspace root, each owned by its innermost member except under its `target/` (the
  workspace file or lockfile: every member), plus the members that depend on them; without a base,
  `git merge-base HEAD @{upstream}`, and an error when `CI` is set.
- `test --filter <text>`: only the tests whose name contains `<text>` run (`--exact`: only the
  test named `<text>`; a file with none is skipped, unless it or a module it
  imports may register tests with `velt/test`, which only running it lists; no match at all prints
  ``no tests match `<text>` `` and exits 5, or 0 with `--pass-with-no-tests`, also spelled
  `--passWithNoTests`; on several members, only when none of them has a match). `test --no-run`: builds each test file's harness without running it,
  into `target/velt/test/debug/` (with variables for debuggers, as `velt build`), and prints the
  executables' paths; with `--json`, one document on stdout: `{"harnesses": [{"file",
  "executable", "tests", "env", "debugInfo"}], "lldbScript", "diagnostics", "errors", "warnings"}`
  (`file` the test file, `executable` the harness, both absolute; `tests` the test functions it
  runs, in order; `env` the variables to run it with, `VELT_SCRIPT` for `process.argv[1]`;
  `debugInfo` and `lldbScript` as for `build --json`). The diagnostics are those of every harness
  build and of test files that do not parse, as in `check --json`. Exits 1 when a harness did not
  build. `--json` needs `--no-run`, `--exact` needs `--filter`, and `--watch` does not go with
  `--no-run`. The VS Code extension's "Run test" and "Debug test" rely on it.
  `test --no-cache`: runs every test file, keeping and using no results. A `velt test` in a
  package that passed with every file kept writes `target/velt/test/member-stamp` (the build
  stamp's format; key over the command line after member selection, the `velt` binary and the
  `VELT_*` environment; `objects` = tests passed; entries = its harnesses' build-stamp entries
  from before the run and the directories discovery listed), and removes it otherwise; `velt test`
  on members (several, or one with `-p`) doesn't start a member whose member stamp for the same
  command is unchanged, printing `Unchanged <name> (<dir>): <n> passed`. `--watch` has no member
  stamp. Without `--no-cache`, a file whose harness is unchanged since all its tests passed, and
  whose tests reach nothing outside the program (the build stamp's `outside` record, per file of a
  harness), is not run: the runner prints its kept report after `running <path> (cached)`; a file
  whose tests do reach outside prints `running <path> (ran: not cacheable, it uses <what>)`, at most
  three of them and `and <n> more`. Kept
  in `<harness>.test-results.json`.
  The test files that only declare are built as one program. When it doesn't compile, a warning on
  stderr gives its first error on one line and the files are built apart: those the errors are in
  each alone, the others together (each alone when the errors are in none of them).
  `test --no-fallback`: that program's errors are printed instead, nothing runs, and the exit code
  is 1; it does not go with `--no-run`, which builds each file alone.
  `test --jobs <n>` / `-j <n>`: how many test files run at once (default: one per core); the
  output is the same for any `n`, in file order.
  Time limits: a test file's process that is still running `$VELT_TEST_TIMEOUT` ms (default
  600 s) after it started is killed; the test it was running fails as `FAILED <test> (timed out
  after <n> s with this test running)` and a new process runs the tests after it.
  With `VELT_RC_STATS=1` the process prints the marker line `<mark>done` after its last test and
  the `afterAll` hooks (`<mark>` holds a token made for each file's run, `$VELT_TEST_MARK`);
  one still running `$VELT_TEST_LEAK_WAIT` ms (default 120 s) after that line is killed and the
  file fails as `still running <n> s after its tests: a server, a connection or a timer left
  open`. The time the tests take does not count toward that wait. The runner itself is Velt code
  in `std/test/` (`plan.velt`, `timed.velt`).
- `new` / `init`: every template also writes `.vscode/launch.json` (one
  `{"type": "velt", "request": "launch", "name": "Debug"}` configuration) and
  `.vscode/extensions.json`, both kept if present. `init --editor vscode` writes only those, in
  `--dir` (an existing directory) or else at the root of the package around the cwd (or in the
  cwd outside one), never overwriting, and takes no other option.
- Backends: debug builds use `cranelift`; `--release` uses `llvm` when clang is found, else
  `cranelift` (with a one-line stderr note saying why). `--emit llvm` prints LLVM IR (no clang
  needed). The clang that compiles native IR is of one LLVM version on every OS, the pinned zig's
  (zig 0.17.1: clang and LLVM 22.1.8, `velt_toolchain::zig::LLVM_VERSION`;
  `velt_codegen_llvm::clang_zig`): a system clang that reports exactly that version (LLVM's, not
  Apple's, not a snapshot; among the search's candidates below, absolute `PATH` entries only, in
  its order, and compiling for the host), else the pinned zig's clang (`zig clang`, the same flags
  as a system clang), downloaded on first use as for C headers (`$VELT_ZIG` names one).
  `$VELT_CLANG` is first and final: neither is tried. When zig can't be had (offline on the first
  build, a failed download, a `$VELT_ZIG` of another version) or its clang doesn't answer or
  doesn't compile a small IR function for the host, the system search below is used, with a
  one-line stderr warning naming why and the clang it chose. The download waits 5 s to connect and
  10 s for silence (10 minutes in all while it arrives); a failure is kept as a stamp with its time
  in `$VELT_HOME/cache/zig/<version>/download-failed`, and for 10 minutes the builds after it don't
  try again. `velt doctor` downloads nothing: it names an installed zig, or says the first release
  build downloads it, takes back a failure stamp (the next release build tries again), and doesn't
  repeat the warning.
  The object keys and `velt doctor` name the clang used and its version (for zig's, zig's version
  with it). A zig bump is an LLVM upgrade. The search
  (`velt_codegen_llvm::clang_search`; `velt doctor` says which clang and why): `$VELT_CLANG`
  first and final. On macOS, every `clang` and `clang-NN` in an absolute PATH entry
  (an empty or relative one means the current directory, whose files this search must not run),
  Homebrew's `llvm` and `/usr/local/bin/clang`, ranked: any clang from LLVM above Apple's, then by
  version, the earlier on a tie; `/usr/bin/clang` last, not started when one from LLVM will do.
  Elsewhere the first usable in a fixed order: `clang` on PATH, the standard install dirs,
  `clang-NN` from new to old. A candidate counts if `--version` answers within 30 s with LLVM 16
  or newer (Apple clang 15); the one about to be chosen must also compile a small IR function for
  the host (not asked of `$VELT_CLANG`, which may be a cross compiler). One that fails is passed
  over for the next; if none compiles, the first is kept and the build reports it. Nothing falls
  back during a build: a clang that fails there on the small IR too is reported by name, as not a
  compiler bug, and asked again by the next build. A candidate that doesn't answer in time costs
  the build that wait and one line on stderr. The next build asks it again, since a first start
  can be slow (macOS checks a new executable); after a second timeout within the hour, builds
  leave it alone for an hour unless no other will do. `velt doctor` asks it regardless, and an
  answer ends that.
  Release builds run `velt_opt` (Speed) before either backend.
- Codegen units: the LLVM backend splits a large program into units compiled by parallel clang
  processes, at most one per core (`velt_codegen_llvm::emit_objects_timed`); the first unit's
  object is `<exe>.o` (`.obj`), the others `<exe>.cgu<N>.o` beside it, and all are linked; objects
  of higher-numbered units from an earlier build are removed. With `$VELT_CODEGEN_UNITS` unset,
  the split depends on the program only (not on the machine or the clang,
  `velt_codegen_llvm/src/units/mod.rs`): one unit below 80 000 VIR statements, and two more for
  the executor in a program with tasks (from 16 000 statements of it); above, one unit
  per 24 000 statements of std's code and one per 4 000 of the program's own and its packages',
  each function in the unit (of its kind) a hash of its call-chain group's first symbol picks,
  so a unit's contents depend on its own functions and an edit recompiles the units of the
  functions it changed (after inlining, which past the inliner's knee changes library functions
  too). `$VELT_CODEGEN_GROUPS` = N takes N such units, `0` the
  contiguous split by size instead (4; above 800 000 statements, one per 200 000, at most 16). `$VELT_CODEGEN_UNITS` = N overrides both (N contiguous units, at
  most the core count; `1`: no split).
  A WebAssembly release build is one unit for `opt` unless one of the two names a count (`size`
  for `$VELT_CODEGEN_GROUPS`: the split of a native build); `llc` takes the optimized module in
  parts of about 4 MB of text side by side (`velt_codegen_llvm/src/llc/parts.rs`), an object each,
  which changes no function's code. `$VELT_LLC_PART_KB` is another size for a part (tests), and
  `$VELT_CODEGEN_UNITS` = 1 means one part too.
  `--emit obj` always writes one object and removes none. The object defines `velt_main` and no C
  `main` (crates/velt_support/NATIVE_LIBS.md says how to link it).
- **Libraries**: `--emit lib` writes the program as a shared library (`lib<name>.so`), `--emit staticlib`
  as an archive (`lib<name>.a`), which a host starts and gives its turns with `velt_start`,
  `velt_run_ready`, `velt_fd`, `velt_end` and `velt_on_fault` ([design/library.md](../design/library.md)).
  No objects stay beside it, and it has no build stamp. A target without such a link is an error.
- **Threads in a browser**: `--threads` (`velt build`, `run`), else the root package's
  `build.wasm.threads`, makes a build for `wasm32-unknown-unknown` one for several threads
  (`commands::wasm::thread_target`; inside the compiler it is the target
  `wasm32-unknown-unknown-threads`). `--threads` with any other target, without one, or with
  `--host` is an error; the setting is not used by those builds. A browser build without threads
  names, in one note, the dependencies whose package.velt has the setting.
- **CPU**: `--cpu <name>` (`velt build`, `run`, `test`, `dev --exe`), else
  `$VELT_CPU`, else the root package's `build.cpu`, reaches both backends as
  `CodegenOptions::cpu` (`commands::cpu::resolve_cpu`). Names: `baseline` (alias `x86-64`),
  `x86-64-v2|v3|v4`, `native`, or a CPU name of the target's architecture (clang's names,
  `velt_codegen_cl/src/cpu_names.rs`), checked by `velt_codegen_cl::check_cpu` (a CPU of
  another architecture, or `native` for one other than the host's, is an error from `--cpu`
  and does not apply from the others; a name no architecture has is an error from all three;
  WebAssembly takes none). A value that looks like a source file (`.velt`, `.ts`, `.tsx`, or a
  path) is an error. `--cpu` without `--exe` is an error for `velt dev`. Unset, x86_64
  code is for `x86-64-v2` (`velt_codegen_cl::DEFAULT_X86_CPU`), other targets for their
  default; `velt run`/`velt test`/`velt dev --exe` without `--release` use `native`. LLVM gets
  `-march=<name>` (x86_64) or `-mcpu=<name>`; Cranelift the level's ISA flags, its preset of
  that name, or the baseline. LLVM code above the baseline checks at start-up that the CPU has
  the features it uses (rt_abi.md "CPU check": std's `cpuStart`, `velt_main`'s first step,
  compares the CPU's with `velt_simd_cpu_required()`, which the driver fills in, `--emit llvm`
  included): for a CPU name, what clang defines for `-march=<name>`
  (`velt_codegen_llvm::required_features`). Cranelift code can't read CPUID and is not checked.
  `velt dev`'s JIT always uses the host's features.
- **WebAssembly**: `--target wasm32-wasip1` (alias `wasm32-wasi`)
  and `--target wasm32-unknown-unknown` build `./target/velt/<stem>.wasm` (object `<stem>.o`) with
  the LLVM backend (always; `--backend cranelift` is an error) using LLVM's `opt`/`llc`
  (`$VELT_LLVM_BIN`, else rustup's `llvm-tools`, `PATH` or Homebrew's LLVM, else, unless
  `$VELT_LLVM_BIN` is set, the clang of the pinned zig, downloaded on first use),
  `wasm-ld` (`$VELT_LINKER`, the bundled lld, rustup's `rust-lld`, `wasm-ld` on PATH) and
  velt_support's `libvelt_support.a` (`$VELT_SUPPORT_LIB`, else cargo's `target/<triple>/<profile>/`, else
  `<prefix>/lib/<triple>/`, where a release ships the `wasm32-unknown-unknown` one, else, for
  WASI, `<prefix>/lib/targets/wasm32-wasip1/`, the target pack `velt target add wasm32-wasip1`
  installs). WASI builds also need wasi-libc (`$VELT_WASI_SYSROOT`, else beside the runtime, where
  the target pack ships it, else rustup's `wasm32-wasip1` target). `run` executes
  WASI modules with `$VELT_WASM_RUNNER <module> <args>` or `wasmtime run --dir=. <module> <args>`;
  browser builds also write the JS glue `velt_web.mjs` next to the module, and `run` executes them
  with `node velt_web.mjs <module>`.
  No TCP, HTTP server or child processes on WebAssembly (link error with a note). On
  `wasm32-unknown-unknown` (condition `js`) `fetch` goes through the host's own `fetch` (the
  glue's `velt:fetch`); on WASI it links but rejects with `IoError` `ENOTSUP` (no network), so
  code that only builds `Response`s runs.
- **`--host <package>`** (`velt build` only): a build for the JavaScript
  platform of host package `<package>`, one of the build's packages whose `package.velt` has
  `host` (manifest.md, [workers.md](workers.md)). The compiler names no platform: the package
  gives the target (`--target` with another triple: "`--host <p>` builds for `<t>`: leave out
  `--target <t2>`"), the condition added to the target's, the entry and the files to scaffold.
  Errors: "no package `<p>` among the build's dependencies (add it with `velt add <p>`)",
  "package `<p>` is not a host package", "`--host <p>` builds a package" (no package), a target
  the JavaScript glue doesn't run. Output: a directory (`-o <dir>`, else
  `target/velt/<name>-<condition>/`) that must be new, empty, hold only the host's scaffolded
  files, or be an earlier host build's (its `.velt-host`); else "`<dir>` holds files a `--host`
  build did not write". Warns without `--release`. A host module the program calls that neither
  the glue (`velt:…`, declared only by std) nor exactly one package declaring it provides is an
  error. `velt run --host` is an error ("`velt run` cannot run a `--host` build: …").
  `-p <member> --host <p>` takes `<p>` as the option's value.
- **`--static`** (`velt build`, `velt run`): a static Linux executable: the target becomes
  `<arch>-unknown-linux-musl`, of `--target <arch>-unknown-linux-gnu|musl`, else of this machine on
  Linux ([linking.md](../linking.md)). Needs that target's pack (`velt target add`). Errors:
  another OS without `--target` ("add `--target <arch>-unknown-linux-musl`"; `velt run` names
  `velt build --static --target …`), a target that isn't
  Linux, with `--host`. `velt dev` doesn't take it.
- **`--js`** (`velt build --js <file> [-o <dir>] [--release]`): the file, a page's first, and what it imports,
  written as JavaScript modules (`velt_js`; `commands::js`) into `<dir>`, else
  `target/velt/js/<stem>`: `<stem>-<hash>.js` with `.js.map` for each, where the hash covers the
  module and all it reaches, and `js.json`: `entry`, `files` (source, from the package's root, or
  `<package>/<module>`, to the module's name), `maps` (the source
  maps, which hold the sources: a server sends them only when it is told to) and `external` (packages left for whoever joins the
  modules). Modules a build before listed there are removed; other files stay. `--json` prints the
  list. The build has the condition `browser` (manifest.md) and no target's. What stays are the
  imports that are used as values, `import("./page")` among them. Three errors, the first two with
  the imports that lead there: a value of std; a file that a `#name` gives to another build,
  imported by its path or given as the first file; and whatever `velt check --ts-compat` finds in the
  files that must mean the same in both: those that the page shares with the program, and every
  `.velt` file. Not checked are the first file, what a `#name` gives to `browser`, and the `.ts` and `.tsx`
  files that only those import or that are another package's. A file that only the server imports, but
  that takes nothing of std and that no `#name` gives to a build, is like any other: a page that names it gets
  it. The TSX runtime (`jsx.importSource`)
  needs a form for a page; one that exports `template`, `block`, `child`, `spread`, `model`, `style` and
  `attributes` gets shapes (`velt_js::Tsx`), any other
  calls; one that gives `template` or `block` and not all seven is an error that names the ones it lacks.
  With `--release` the modules are written as a page ships them (`velt_js::How::small`): without comments,
  and with white space only between two tokens that need it and where the end of a line may end a
  statement; a text, a template's text, a regular expression and JSX text keep every character, and
  the maps lead from each token to its place. Without it what stays keeps its line and column. Refused with it: `--target`, `--host`, `--static`, `--cpu`, `--threads`, `--backend`,
  `--emit`, `-g` and `--report`; and no file.
- `playground`: serves a page where programs are edited, compiled
  on the server to `wasm32-unknown-unknown` (`POST /api/compile[?release=1]`, body = source →
  `200 application/wasm` or `422` diagnostics text with paths as `main.velt`; another method on
  that path → `405`) and run in the browser (Web Worker + `velt_web.mjs`). Only `velt/…` imports
  are accepted (a relative or package import would let a visitor read the server's files through
  the diagnostics' source excerpts). Needs velt_support's archive for the browser (`cargo build -p velt_support
  --target wasm32-unknown-unknown`).
- `doc`: HTML API docs from exported items, their public members,
  their signatures as written and the doc comment right above each declaration: a JSDoc
  `/** … */` comment or a block of `///` lines, with JSDoc tags (`@param`, `@returns`,
  `@throws`, `@example`, `@deprecated`, `@see`, `{@link}`); plain `//` is not a doc comment
  (`docs/internals/design/doc-comments.md`). A comment block at the top of a file, followed by a
  blank line, documents the module. No paths: the package's `src/` (its `.velt`, `.ts` and `.tsx`
  files, not `.d.ts`; `src/lib.velt` is named after the package) into `<pkg>/target/doc`; paths:
  those files and directories into `./target/doc`; `--std`: the standard library. `-o` /
  `--output` overrides the output directory. Writes `index.html`, one page per module, and a
  client-side search index.
  `--format json`: the same documentation as one JSON document, `api.json` in the
  output directory, or the `.json` file `-o` names, or stdout for `-o -`. It is
  `{ schemaVersion, title, modules }`; `schemaVersion` (1) goes up when a field changes meaning
  or goes away, and fields may be added without it. A module of the standard library with
  `internal: true` is a file no program can import (an inner file of a module, or `std/lang`):
  it is there for the items a public module exports again (`reexportedFrom`) and the links to
  them, and a page or catalog should not list it. The fields are in
  https://veltlang.com/docs/tooling/cli/ "JSON output"; the docs website renders its API pages,
  search index and std catalog from it.
  `--format types` (with `--std` only): the standard library's TypeScript
  declarations as the npm package `velt` (`package.json` with an `exports` map, an
  `index.d.ts` per public module, `globals.d.ts`) into `-o` (default `target/velt-types`);
  https://veltlang.com/docs/tooling/cli/ "TypeScript declarations".
- `registry serve`: serves a registry directory (default: `$VELT_REGISTRY` when it
  is a directory, else `$VELT_HOME/registry`) over HTTP (protocol in manifest.md "Remote
  registries"). `publish` uploads to the package's registry: by default the public registry
  https://registry.veltpm.com, and copies into a directory only when `$VELT_REGISTRY` names one
  and the package has no `registry` (manifest.md "The default registry").
- `registry user add|remove|token <name> [--dir <d>] [--open]`: the users of a registry
  directory (`<dir>/.auth/users.json`, token hashes only). `add` and `token` print the new token
  on stdout, once. A registry with users accepts writes only with a user's token
  (`Authorization: Bearer <token>`, see `login`); without the users file it is open. `remove` of
  the last user deletes the file (opening the registry) only with `--open` (which goes with
  `remove` only). `remove` also drops the user from every package's owners, and reports those
  packages, warning about any left without an owner.
- `registry owner add|remove <pkg> <user> [--dir <d>]`: an administrator's change of
  a package's owners, made in the registry directory without a token (may remove the last owner).
- `registry serve` exits 1 without serving when `$VELT_REGISTRY_TOKEN` is set and the registry is
  open: that variable does not protect a server, so an open registry would accept uploads from
  anyone; the error says to add a user with `velt registry user add`.
- Commands that install (`add`, `install`, `update`, `build`, `run`, `check`, `test`, `dev`) print
  `warning: `<name>` <version> is yanked (pinned by velt.lock.json)` for each yanked locked version
  whose index they read (a locked version already in the cache reads none: manifest.md "The
  default registry").
- `yank <pkg>@<version> [--undo]`: sets or clears the version's `yanked` flag in the
  package's registry (local, or remote: owners only). Resolution skips yanked versions unless
  `velt.lock.json` pins them; `add` without a version picks the newest stable version not yanked
  (the newest pre-release not yanked if there is no stable one).
- `owner list|add|remove <pkg> [<user>]`: a package's owners on a registry
  server; a name of one segment (`acme`) stands for its root, whose owners add packages under it
  (`acme/…`); `list` prints one per line on stdout; an error for a local registry.
- `add @scope/name[@<req>]`: the version's `@` is the one after the scope's.
- `add <url> [--path <dir>]`: an `https://` (or `http://`) URL of a release archive (any other
  scheme is an error pointing at `git` dependencies). It downloads the archive once, writes a
  `{ url, sha256 }` dependency (with `strip` and `path` as the archive needs) under the archive's
  own package name, refusing to replace a different existing entry silently, installs, and prints
  `Adding`, `Pinned sha256 <hash>[, strip <n>][, path <p>]` and a note that the hash was computed
  from this download, not checked against the publisher.
- `login [<registry-url>] [--device | --token-stdin]` / `logout [<registry-url>]` (the
  two flags together are an error): without a URL, the registry `publish` would use in the
  current directory (by default https://registry.veltpm.com; an error when that is a local
  directory). `login` first refuses a plain `http://` URL that is not loopback
  (rule below), before it reads or opens anything. Then:
  - with `--token-stdin`, or without a flag when stdin is not a terminal: it reads one line from
    stdin (nothing is asked of the registry);
  - otherwise it asks the registry for browser sign-in (`GET /api/v1/login`, `manifest.md`
    "Remote registries"). Any answer but a 200 with a `browser` page, and a registry that can't be
    reached (a warning), fall back to reading the token from stdin, prompting on stderr without
    echo (`--device` warns first);
  - with browser sign-in and no flag, the loopback flow: it prints the page's URL (with a hint
    about `--device`) on stderr, opens it (`open` on macOS, `xdg-open` on other Unix,
    `cmd /d /v:off /c start "" "<url>"` on Windows, where a URL with `%`, `!` or `"` is only
    printed), and waits up to 5 minutes for the browser's callback, then fails suggesting
    `--device`. A browser that can't be opened is not an error;
  - with `--device`: the device flow (an error when discovery says `"device": false`); it prints
    `Open <verification_uri> and enter the code <user_code>` on stderr, tries to open
    `verification_uri_complete`, and polls until signed in, declined, or `expires_in` (at most an
    hour) has passed.

  A sign-in prints `Logged in to <url> as <user> (token valid until <expires>)` on stderr; the
  token is never printed, and the terminal shows only fixed messages for the registry's `error`
  words. The token, pasted or signed in, is stored as the token of that registry in
  `$VELT_HOME/credentials.json`: `{"registries": {"<url>": {"token": "…"}}}`, keys with the scheme
  and host lowercased and no trailing `/`, written atomically (temporary file, synced, renamed),
  mode 0600 on Unix, an owner-only protected DACL on Windows; the terminal doesn't echo the
  token. `logout` first revokes the stored token on the registry (`DELETE /api/v1/token` with it:
  2xx revoked, 401 already invalid, 404/405 a server that keeps it, which is a warning, as
  is a failed request), then removes the entry either way. Writes to a registry server
  (`publish`, `yank`, `owner add|remove`) send `$VELT_REGISTRY_TOKEN` when
  `$VELT_REGISTRY` is that registry's URL, else the token stored for exactly that registry, else
  none. The URL in a manifest never says where the variable's token goes: when it was held back and the
  write is refused (401), the error says so. A token is never sent (nor stored) for a plain
  `http://` URL whose host is not loopback (a host part with `@`, `?`, `#` or `\` is never
  loopback); that is an error.
- `search <text> [--json]`: `name  version  description` lines on stdout (columns
  aligned; the description cut to the terminal's width with `…`, not cut when stdout is not a
  terminal) for the packages of the package's registry (or `$VELT_REGISTRY`; by default
  https://registry.veltpm.com) that match the text (several words are joined with spaces)
  by name, keywords or description (ranking in manifest.md "Search"), each with the version `add`
  picks: the newest stable version not yanked (the newest pre-release not yanked if it has no
  stable one). `--json` prints the registry's answer (`{"packages": [...]}`) instead.
- `check`: parse + sema, no lowering, codegen or link. Input resolution: with a file,
  that file and its imports (the file's package, if any, supplies dependencies); the root module
  need not define `main` (a library module; every function body is still checked), a `main` that
  is there is validated as for `build`, which, like `run`, requires one. Without a file, in
  a package: every source module (`.velt`, `.ts`, `.tsx`; not `.d.ts`) under `src/` and `tests/`
  (recursively, skipping `target/`, `node_modules/`, hidden and symlinked directories and nested
  packages, i.e. directories with their own manifest, whose `package.velt` is never a module; no
  other directory; `vpm::sources::walks_into`), loaded together in one front-end run with the
  package's root module: the entry (`package.entry`, default `src/main.velt`), which must define a
  valid `main`, or, when there is no configured entry and no `src/main.velt`, `src/lib.velt` as a
  library module. Every other module is a library module; one whose module path is taken or
  reserved (`src/std/x.velt`, a `src/util.velt` next to a dependency `util`) gets a name no import
  can write instead of an error (`build` does not load it). Files in one directory whose names
  differ only in the source extension (`src/dup.velt`, `src/dup.ts`) are an error per group,
  located in the first file and naming all of them relative to the package root. A configured
  entry that is missing is an error naming it (as for `build`). Package dependencies are
  installed. Every diagnostic the front end reports appears once, even for a module several roots
  import: all files' syntax errors, then the type errors of the modules without syntax errors.
  The modules with syntax errors report only those; a name imported from one (directly or through
  re-exports) that it doesn't declare but whose source has that word reports nothing, nor do its
  uses, as the parser may have dropped its declaration. `build` and `run` stop at syntax errors.
  Exit 0 without errors (warnings allowed), 1 with errors, 101 on an internal error.
  Diagnostics go to stderr as for `build`; `--json` prints instead one JSON document on stdout:
  `{"diagnostics": [{"severity": "error"|"warning"|"note", "message", "location", "labels":
  [{"location", "message"}], "notes": [string]}], "errors": n, "warnings": n}` where a
  `location` is `{"file", "line", "column", "endLine", "endColumn"}` (1-based; columns count
  bytes, as in the text output) or `null`. A non-source failure (unreadable input, broken
  package) is an error diagnostic with `location: null`. `-v` prints stage timings to stderr.
  Every JSON diagnostic also has `"code"` (the lint rule, such as `perf/<rule>` or
  `ts-compat/<rule>`; `null` for the check's own diagnostics), `"fixes"` (each `{"title",
  "applicability": "safe"|"review"|"manual", "edits": [{"location", "replacement"}]}`; empty for
  none; a `manual` one no `--fix` mode applies) and `"fix"` (the first fix that is not `manual`,
  when it is one edit, as `{"location", "replacement", "title"}`, else `null`).
  `--target <triple>` checks for that target (the `#name` variants it selects, the C functions it
  has; default the host). `--no-generators` runs no source generator; code that needs one is an
  error (also for `build`, `run` and `dev`).
- `check --std`: checks every file of the standard library and every definition in it, reached or
  not (for the standard library's own development). It runs no lint rules: `--perf` and `--fix`
  are errors with it.
- `check --ts-compat <file|dir>...`: checks exactly the given files (a directory: its
  source modules, found as for a package, recursively; a directory without any is an error; an
  explicit `.d.ts` path is an error) in one front-end run, the first as the root and the rest as
  extra roots, all library modules, inside their package (if any). All files must share one
  package root (the nearest directory above each with a manifest), or all have none; otherwise
  it fails (exit 1) with an error naming two of the files and their packages ("lint one package
  per run: …"). Each group of them with the same module path is an error, as in a whole-package
  check. Then it lints, with `velt_tscompat`, those of them that have no error diagnostic
  located in them (none when loading or parsing failed). Findings follow the check's
  diagnostics (in text, after a blank line), ordered by file and position. Text: each is a
  diagnostic (its severity, message and notes) whose last note is `ts-compat(<rule>)`. JSON: the
  same diagnostic with `"code": "ts-compat/<rule>"` and its `"fixes"` and `"fix"`. A relative
  import (`./`, `../`) of a file that is not among the given files is the finding
  `outside-import`. Exit 1 on any error (from the check or an error-severity finding), 0
  otherwise.
- `check --ts-compat` without paths: the paths are the
  `tsCompat` folders (`manifest.md`) of the package around the current directory, named relative
  to it, and their source modules are checked and linted as above (an empty folder adds none).
  It fails (exit 1, a `location: null` diagnostic with `--json`) outside a package ("… there is
  no `package.velt` …"), when the manifest has no `tsCompat` ("package `<name>` has no `tsCompat`
  folders to lint …"), when a listed folder is not a directory ("package `<name>`: `tsCompat`
  folder `<dir>` does not exist" / "is not a folder"), or when the folders hold no source
  module. Plain `velt check` never runs the ts-compat rules, `tsCompat` or not.
- Lint rules (docs/internals/design/lint-profiles.md). Each source file has a profile:
  portable (in a `tsCompat` folder), native (the package's other files, or every user file
  outside a package) or dependency (other packages', std's: never reported or fixed). The
  `perf/…` rules (`velt_lint::PERF_RULES`) have the level `lint` in `package.velt` sets
  ([manifest.md](manifest.md)), `hint` by default. Plain `velt check` runs the rules on the
  syntax tree and types only when one of them is at `warn` or `deny`; `--perf` runs them at any
  level but `off`, and the rules on the optimized program too, which build the program up to
  optimized VIR (a release build with line information, no code generation; a program that does
  not build gives a note without location instead). A hint is a `note`, `warn` a warning,
  `deny` an error (exit 1). In a portable file only fixes that stay TypeScript are kept, and a
  finding left without one is a note. Findings follow the check's diagnostics, ordered by file
  and position; each is a diagnostic whose notes end with a note naming its first fix
  and the flag that applies it (`fix: <title> (…--fix)`, or `--fix=review`), then
  `<family>(<rule>)`. `--deps` (only with `--perf`; an error otherwise) adds the optimizer's
  findings in dependencies as notes without fixes. A
  `// velt-allow(<code>[, <code>…]): <reason>` comment suppresses those codes on the next line
  with code (alone on its line) or on its own line (after code); `velt-allow-file(…)` in the
  whole file; `<family>/*` covers a family. A warning reports an allow without a reason, of an
  unknown code, or that suppressed nothing although its rules ran (for `<family>/*`: one of
  the family's rules); a `lint.rules` code that is no rule is a warning without location. The
  ts-compat findings honour the same comments and levels (`lint.rules` may set
  `ts-compat/<rule>`).
- `--fix` (`=safe`, the default) / `--fix=review`: check and lint, apply the first fix
  of each diagnostic that the mode allows (Safe; Review too) whose edits overlap no fix applied
  before, then check again. If the files no longer check (more errors than before), every fix
  is undone and they are applied one at a time, keeping each after which they still check. It
  prints `velt: fixed <n> problem(s) in <m> file(s)` (or `velt: nothing to fix`) and one `velt:
  not applied, the program did not check after it: <title> (<message>)` per undone fix to
  stderr, then the check and lint of the result as without `--fix`. JSON: the report of the
  result with `"fixed": {"fixes", "files", "undone": [string]}`. Not with `--std`; any other
  `--fix=<mode>` is an error.
- Linking: a program links `velt_support`'s archive (`libvelt_support.a` / `velt_support.lib`:
  mimalloc and compiler helpers), found at `$VELT_SUPPORT_LIB`, next to `velt`, its parent directory or
  `<prefix>/lib`, plus a generated `<stem>.entry.<o|obj>` holding `main`. The linker: the bundled lld
  (`<prefix>/lib/velt/lld[.exe]`, in a checkout the Rust toolchain's `rust-lld`) with the
  target's link kit (`<prefix>/lib/targets/<triple>/`, `kit.stamp` of the current format) when
  both exist, else the system linker (`link.exe` / `cc`); `$VELT_LINKER=bundled` makes a missing
  bundled linker an error, `$VELT_LINKER=system` uses the system linker, any other value is a
  linker program run with the system linker's arguments. Cross-OS targets link only with the
  bundled linker. A target other than the host's links statically against the runtime of
  its target pack, `lib/targets/<triple>/` (never the host's runtimes, whose file names it
  shares); without the pack the build fails naming `velt target add <triple>`. `velt run
  --target` accepts WebAssembly and targets of the host's OS only.
- `velt target list|add|remove`: `list` prints `<triple>  (this machine)`, then
  each installed pack (`(installed)` / `(broken: …)`; `.`-prefixed directories are an `add` in
  progress and not listed), then the other release targets (`(not installed: velt target add
  <triple>)`). `add <triple>...` (release targets only; the host's prints that it is built in)
  downloads `velt-<version>-target-<triple>.tar.gz` from
  `$VELT_INSTALL_BASE_URL/releases/download/v<version>/` (https, redirects followed) and checks
  it against `<prefix>/lib/targets/PACKS.sha256` (written by the release workflow), or, when the
  toolchain lists no hash for it, against the release's `SHA256SUMS` (fetched first), checked
  against `SHA256SUMS.sig` with the release keys (`packages/vpm/src/toolchain/signature.velt`: a signature by
  the signing key or the backup key passes; `$VELT_INSTALL_PUBLIC_KEY`, one or more hex keys
  separated by commas, replaces them); an unsigned release or a signature
  that does not match fails. It unpacks only regular files under `<triple>/` and installs the
  pack into `<prefix>/lib/targets/<triple>/` once its kit and runtime are complete and its stamp
  names this velt (`velt_link::kit::toolchain_id`), swapping a previous pack out whole. `--from
  <file>` (one triple) installs a local pack checked the same way, or against a `SHA256SUMS`
  beside it; `--unverified` (with `--from` only) installs one that cannot be checked. `remove`
  takes a release target's name only and deletes its pack; the host's target cannot be removed.
  Exit 1 with a message on any failure. A kit whose stamp names another velt is not used: the
  build falls back (host) or fails naming `velt target add` (other targets). Linux static links
  with the system linker use `-fuse-ld=mold`/`lld` when `ld.mold`/`mold`/`ld.lld` is on `PATH`
  (falling back to the default linker if that link fails). A link whose inputs (objects, runtime
  library, settings, the linker: `velt_link::linker_identity`) are unchanged since the executable
  was last linked is skipped (`<exe>.link-stamp` beside it). The linker writes
  `<stem>.link-<pid>-<n>` beside the executable, which is then renamed into place: a program
  started from its path while it is linked again (two `velt test` runs in one package) starts the
  old executable or the new one, never a file the linker is still writing. On Windows, an
  executable that cannot be replaced while it runs is renamed to `<exe>.old-<pid>-<n>` first and
  removed once nothing runs it.
- Objects of `velt build -o <program>`. What only the next build reads, the program's objects,
  `<object stem>.std/`, its lock, the build stamp and the link stamp, is in
  `target/velt/objects/<stem>-<hash of the program's path>/` of the input's package (of the current
  directory outside one), so that the folder `-o` names gets the program alone. Where that
  can't be made or written to, and without `-o`, they are beside the program, as the following says.
- Build stamp and build cache. `build`, `run` and `test` with `--emit exe`
  (the default) and no `--report` skip parsing, checking and codegen when `<exe>.build-stamp`
  matches: the compiler (version, executable size and time), the options, a generated root's
  source, the `VELT_*` environment (but `VELT_BUILD_CACHE`, `VELT_BUILD_CACHE_SIZE`,
  `VELT_BUILD_STAMP`, `VELT_CACHE_STATS`, `VELT_TEST_PLAN`, `VELT_JOBS`), clang for LLVM builds,
  every file the build read (the session's source map and the configuration files module
  resolution read) by content hash (the size and time it had when it was read first, not recorded
  when it was modified less than 2 s before it was read, and not trusted when not older than the
  stamp), what module resolution looked at (`vpm::probe`: every path probed is still a file, a
  directory or missing as it was, every directory listed has the same entries), the manifests and
  lockfile of the package graph, and by size and time the unit objects and the executable it
  wrote (so an output another build or tool rewrote is a change), extra link inputs, and the std
  cache's objects the link read (`std` lines; stamp format `velt-build-stamp 6`, whose paths name
  their directory from a table after the header, `d <dir>` and `~<n>/<name>`; a path holding a
  line break makes a stamp that never matches). The objects it names must exist; the link step
  then runs on the unit objects and the `std` objects (and checks its own stamp). The stamp ends
  with `end <entries>` and is renamed into place whole. Only builds without diagnostics write a
  stamp; a build that does not match removes it first, as does a build of the executable that
  writes none (`VELT_BUILD_STAMP=off`, `--report`). `VELT_BUILD_STAMP=off|0` disables it.
  Codegen goes through the build cache (`velt_build_cache`): `$VELT_BUILD_CACHE` (a directory, or
  `off|0|false|no|none`), default `$VELT_HOME/build-cache` (a `velt` in a cargo target directory,
  one holding cargo's `.rustc_info.json` or whose profile directory holds its `.cargo-lock`:
  `<target dir>/velt-build-cache`, limit 500M from `.cargo/config.toml`); the root gets a
  `CACHEDIR.TAG` on the first write when it is new, empty or holds only what the cache makes (a
  directory with other files is used, never adopted), and `velt clean --cache` and garbage
  collection act only on a root that has it, removing only layout directories, `warm/`,
  `generate-host/` (source generators' hosts, counted and collected by the time of their `lock`) and the
  marker (the root too when it is then empty); layout `v5/<kind>/` (keys are BLAKE3 hashes)
  with kinds `cl` (Cranelift compiled functions, Cranelift's incremental-cache key with the
  Cranelift version), `fn` (compiled functions of debug builds by their lowered code,
  docs/internals/design/build-architecture.md "Caches that exist"; `VELT_KEPT_FUNCTIONS=off`
  builds without them), `stdfn` (the std cache below: objects of single std functions, file
  entries), `stdfn-made` (the symbols of those stored for debug builds), `stdeh` (the exceptions' personality's object, for a release build that links std
  objects naming it while its own code has no pads), `stdhook` (prebuilt hook modules, below),
  `stdhooklib` (their library for `velt dev`, below), `llvm`
  (unit objects, keyed by clang's path, size, time, reported version (for zig's clang, zig's
  version with it) and arguments, whether it is zig's, the host triple and the IR),
  `std-ast` (std files' parses, `velt_syntax::encode_module`, keyed by the compiler identity,
  `AST_FORMAT`, plain TypeScript or not and the source's length, CRC-32 and 64-bit hash; only
  parses without diagnostics of files read from disk, never an editor's unsaved buffer; every
  command that loads a program uses them, `check` and the language server included), `counted`
  (the counted types of a program's last debug build, which the next one starts lowering from,
  `velt_vir::lower_started`: keyed by the compiler identity, the target, std's directory and the
  entry file's absolute path. A debug build after an edit may count more than a first build of the
  same source, so its executable may be larger, never do anything else; it starts from nothing after
  a build whose program no longer does something with `any` that the one before did, or has lost its
  last `RwLock`, after 50 builds, when it counts 10% more than the last one that did, and after
  `velt clean --cache`. Release builds never start from another), `header-digest` (the digests of C
  headers, keyed by path, size, number and times), and `clang-probe` (`clang --version`'s output,
  keyed by the candidate's resolved path, size and modification time, so a release build doesn't start clang to learn its version: only for a
  native program whose real file is named `clang…`; a script, or a link to something else, is a
  wrapper and is asked each build; and whether it compiles for the host, keyed also by its
  version; and that a candidate timed out once or is left alone, for `--version` and for the
  target check apart, keyed by the same three, its name and the hour, the value being the time it
  was written).
  Entries under 16 KiB are packed: 64 shards per kind by the key's first byte, each `<nn>.pack`
  (values) + `<nn>.idx` (56-byte records: key, offset, length, 8-byte checksum (CRC-32) of the
  value, minutes since 1970 of the last use; the last record of a key wins) appended under an
  exclusive lock of `<nn>.lock`; a value whose checksum does not match is a miss, and the next
  store appends it again. Larger ones are files, `<kind>/large/<2 hex>/<62 hex>`: the value's
  length (8 bytes) and checksum (8), then the value, synced and renamed into place, used at their
  modification time; one that fails its check is removed (a miss) and stored again. File entries
  (`Cache::put_file`/`path_of`/`touch`, for files a linker reads) are plain files in
  `<kind>/files/<2 hex>/<62 hex>` with the length and checksum in a `.check` sidecar, checked
  before the path is handed out; stored, and removed when damaged, under `<kind>/files.lock`.
  Their time of use is the sidecar's: the file keeps its size and time while it is cached. Limit
  `$VELT_BUILD_CACHE_SIZE` (`parse_size`: `500M`, `2G`, bytes; default 2 GiB) on the disk space
  the files take (allocated blocks), enforced when a command that compiled or checked and stored
  entries ends: each adds what it stored to the count in `size` (bytes, what the last collection
  left and when it was in minutes since 1970, under that file's lock), and one that finds it past the
  limit, or the last collection more than a day ago, collects, under `gc.lock`; once an hour
  (`gc-stamp`) only the packs' indexes are sorted and other layouts removed, so a filled cache costs a
  build no more than an empty one. A collection looks at every entry: entries used least recently, and the
  files a kind keeps itself (`<kind>/own/`, std's snapshots) by their modification time, which reading
  them renews, go until 3/4 of it, packs with a quarter unreferenced are rewritten, and other layout
  directories are removed. A file entry whose path was handed out in the last hour stays, as a build
  may still link it; if such files alone are past the limit, the next collection is when the cache has
  grown by a quarter of the limit, or an hour later. The count is then what the collection left; where
  it can't be written, only the hourly look remains. The limit holds between builds: one that runs may
  go past it. The
  directory must be writable only
  by trusted users: entries are used as they are. A hit refreshes its time of use
  when that is over an hour old. `-v` appends
  `(<n> of <m> functions|codegen units from the build cache)` to the codegen line, and a `stamp`
  stage, with `(unchanged: nothing to compile)` when it matched. `--timings` names the clang of
  a build by the LLVM backend under the codegen line (`compiled by <its version banner>`).
- Std cache with `VELT_STD_OBJECT=1` (every function it can serve). Release executables
  (`--emit exe`) built by LLVM without debug info (`-g`), with `VELT_STD_OBJECT=1`,
  take std functions out of the program: each std function that is not small (40 statements),
  not a `$dup` rename, reaches only statics with relocations or written (named by it or by a
  small function it may inline, and what their relocations reach) that can be named (no other
  static of the program has the same contents: such statics become `Export` statics named
  `_Vs<content fingerprint>`, vir.rs invariant 13, and the functions their relocations name
  are exported) and makes no indirect call is keyed by BLAKE3 over `velt std function
  1`, `build_cache::compiler_identity()` (version line, executable size and time), clang's path,
  size, time and reported version, clang's optimization flag (`VELT_LLVM_OPT`), the target, the
  CPU and the optimization level; then, for it and each small internal function it reaches
  through small ones (in that order), its symbol, `velt_vir::fingerprint::Canon::text`
  (`Mode::Link`) and its parameter attributes; then, for each function that code calls without
  compiling it (what its object declares), its symbol, params, return type and parameter
  attributes. A found entry is looked up again when linking; gone by then, the build falls back
  as below. Before optimization, each found key (kind `stdfn`, `Cache::path_of`), and each
  missing one when the missing functions come to at least 1,000 statements (else they stay in the
  program), makes the function an `Import` declaration; functions their objects may reference are
  made `Export`. After optimization the objects of the functions still declared, closed over what
  those objects call, are linked; a missing one is compiled then, alone (itself, the small
  functions it may inline with their bodies, declarations of what they call, the statics they
  name; optimized at `Speed`; LLVM, one unit; the entry declared, vir.rs invariant 5) and stored
  (`Cache::put_file`). If one fails, the build optimizes the program as lowered, without the
  cache. Each object is placed as soon as it is looked up again or stored, before codegen (builds
  of one output wait for each other on `<object stem>.std.lock`, saying `velt: waiting for another
  build of this output` on stderr; not `--host` builds, which use no objects), in `<object
  stem>.std/<n>.<o|obj>` beside the program's objects (hard links to the cache's files, copies
  where the file system has none, replaced by each build; MSVC's linker reads an input without an
  extension as `<name>.obj`); one gone from the cache by then makes the build fall back as above.
  The link reads those, and the stamp's `std` lines name them.
  The miss threshold is 1,000 statements unless `VELT_STD_OBJECT_MIN_MISSES` says otherwise.
  `VELT_STD_OBJECT_STATS=1` prints, on stderr, the std statements by reason (`served`, `small`,
  `$dup`, `statics with identity`, `callbacks`), each linked symbol (`velt: std cache: links
  <symbol> (<n> statements)`) and `velt: std cache: <n> found, <m> compiled, <k> no longer
  called`.
- Std cache in debug builds (`VELT_STD_OBJECT=0` turns it off). Debug executables
  (`--emit exe`, not `--report`, not WebAssembly, with either backend and with `-g`, for a CPU with
  everything the target's default CPU requires) look up every std function that is not one
  `velt_opt::debug_inlined` names, not a `$dup` rename, and reaches only statics that can be named
  (and, where Cranelift keeps thread-local values on thread keys, none of those),
  among those of which an object was stored (the symbols in the `stdfn-made` entry of the compiler and
  target). The key is as above with `velt std function digests
  1`, no clang (`llvm`), `cpu` unset, and BLAKE3 digests of each function's symbol, code and
  attributes in place of the texts. A found entry makes the function an `Import` declaration and
  its object is placed as above, before optimization; one that can't be placed, or isn't found,
  stays in the program. A debug build never starts clang or stores an entry, except with
  `VELT_STD_OBJECT_FILL` set (`velt cache warm`) and clang found: misses are then compiled alone
  (at `Speed`, for the default CPU) and stored, and one that fails stays in the program.
  `VELT_STD_OBJECT_STATS=1` ends with `velt: std cache: <n> found, <m> compiled, <k> left in the
  program`. Marked `@inline` counts as small in the release path too: such a function stays in
  the program and goes into its callers' objects; marked `@noInline` is never small, nor
  compiled into another function's object. The JIT host and generator hosts never use the
  cache. The stamp's `outside` line is worked out before functions become declarations.
- Std cache in release builds: by default none of it but the prebuilt hook modules below, so that a
  release program doesn't depend on what the cache holds (`VELT_STD_OBJECT=0` turns those off too,
  `=1` is the path above). Release executables as above, with `VELT_STD_OBJECT=noinline`, look up the
  std functions marked `@noInline` (`vir::Inline::Never`) that the path above would serve (it
  serves a small `@noInline` function too, never compiled into another function's object), and
  that are not an ordinary function checking a CPU extension (`velt_simd_has_<ext>`) itself or
  through what it references, nor gated with such a function among those its object declares,
  with its keys (the program's CPU, clang) but over every internal function reached through
  internal functions not marked `@noInline` in place of the small ones, preceded by a part that
  says so (`own copies of every callee up to @noInline`), when the cache has held
  any `stdfn` entry and the program has such a function; the key's last flag says release (a
  debug build's says debug, so neither serves the other). Its object has internal copies of its
  own of those functions, except those whose address it or a static it reaches takes, which are
  declarations keeping their bodies, and the program exports only those and what the object
  declares. Each function has two keys: with the program's parameter attributes, and without
  `noalias`, `readonly` and `frozen` (whole-program facts) for an object compiled with none of
  them; the first found is linked. A found entry is placed before optimization; the function
  keeps its body through velt_opt, which inlines into it but runs no per-function pass on it after
  the first (`velt_opt::optimize_served`), and becomes an `Import` declaration afterwards
  (`Served::take_out`), and what only it called is removed (`velt_opt::remove_unused_functions`),
  so every other function is optimized as without the cache; a miss stays in the program, and no
  clang starts for it, except with `VELT_STD_OBJECT_FILL` set and clang found (misses compiled
  alone for the program's CPU, at `Speed`, and stored under both keys where they differ). After
  optimization the objects of the functions still declared, closed
  over what those objects call, are linked; the others are removed from `<object stem>.std/`.
  `VELT_STD_OBJECT_STATS=1` prints the reasons (`inlinable` for the functions not marked), then
  `velt: std cache: <n> found, <m> compiled, <k> left in the program`, `velt: std cache: <n> found
  without whole-program attributes` when any were, each `velt: std cache: links <symbol> (<n>
  statements)` as its function becomes a declaration (`<n>`: its body as velt_opt left it, inlined
  into as the budget allowed but with no per-function pass after the first, so larger than its
  optimized code), and `velt: std cache: <n> no longer called`. The stamp's `outside` line is
  worked out before functions become declarations when one does, else after optimization, as
  without the cache.
- Prebuilt hook modules (`crates/velt_common/src/std_hooks/prebuilt.rs`,
  `crates/veltc/src/driver/std_cache/prebuilt.rs`; `VELT_PREBUILT_HOOKS=0` turns them off).
  Executables the std cache serves (above; not `VELT_STD_OBJECT=0`), WebAssembly executables
  (debug or release, not `--report numbers` or `--host`; the objects `prebuilt::for_target` picks:
  every module's but `NATIVE_ONLY`'s, one object of the executor for its modules and
  module_blocks.velt, and on a JS host none of `C_CALLERS`'; natively the executor's object is
  for debug builds only) and `velt check` (as a debug build)
  look up, for each on-demand std module with a `prebuilt` hook that the
  check calls by `hookCall`, its object in the build cache (kind `stdhook`), under a manifest
  `<cache>/warm/hooks/<hex>`: `<hex>` is BLAKE3 over the header `velt prebuilt hook module 1`,
  `build_cache::compiler_identity()`, LLVM's optimization flag, the target (an object serves only
  builds for its own target: wasm32-wasip1's never a JS host's), the CPU (a release
  build's; a debug build's and `velt check`'s is the target's default, and a debug build for a
  CPU without everything the default requires looks up nothing) and the std root, then the
  module's table entry. The manifest lists the object's key, each entry point's VIR signature
  (`entry <symbol> <params> -> <result>`) and every std file the object was compiled from as a
  build-stamp `file` line; a file whose size or time differs is hashed, the same contents rewrite
  the manifest with the new size and time, other contents find nothing. Found, the hook is called
  as the extern `velt_hook_<entry>` (the module is not loaded), the object is hard-linked (copied
  where the file system has none) into a temporary directory the build holds until it ends, so
  the cache losing it before the link changes nothing (one gone already is a miss), and placed
  for the link as `<object stem>.std/hook<n>.<o|obj>` after the std cache's objects; its std files
  go into the build stamp's inputs. Not found, the build loads the module as without this. A miss
  is compiled and stored (the object and its manifest) after the check with
  `VELT_PREBUILT_HOOKS=fill` or `VELT_STD_OBJECT_FILL`, and clang found. `VELT_STD_OBJECT_STATS=1`
  prints, on stderr, per module looked up `velt: prebuilt hooks: <module>: object found` or `velt:
  prebuilt hooks: <module>: no object` (`<module>` its specifier, `velt/lang/hooks/…`), a fill
  that failed as ``velt: prebuilt hooks: no object of `<entry>`: <why>``, and after optimization
  `velt: prebuilt hooks: <n> objects linked` when the program still calls into any.
  `velt dev`'s JIT looks objects up as a debug build does (`std_cache/prebuilt_jit.rs`), and fills
  none. At its check's first lookup it opens two shared libraries of the objects (`RTLD_NOW`, their symbols
  local), stored in the build cache (kind `stdhooklib`) under BLAKE3 over a header and each module's table
  entry and object key: the *lasting* one (`velt lasting hook library 1`) of every module whose manifest has a
  `held` line, or a `tls` line of a value such a module has too, and one of the others (`velt prebuilt hook
  library 1`). A found module is one a library
  holds, and the program calls `velt_hook_<entry>` there. The lasting library is taken by a process's first check that
  finds objects, or never; an edit of a std file of its modules restarts the program, which has them compiled
  in from then on. A library the cache lacks is linked by a detached process (its
  own process group, no inherited streams; started once per key per host, and once more if it fails), the internal
  `velt cache hook-library --target <t> --key <hex> [<tls symbol>...] [<word>=<bytes in hex>...] <object>...`, while that check compiles the
  modules in. On Unix its niceness is the host's plus 10, at most 19 (`nice`). It holds the
  lock file `<cache>/warm/hooks/<hex>.lock` while it links (a second
  one waits, then finds the library stored), removes link directories older than ten minutes
  (`$TMPDIR/velt-hook-lib-*`), links in a new private one (velt_link `link_hook_library`: the
  bundled lld on Linux, else the system's `cc` with `-nostartfiles`; `-undefined dynamic_lookup`
  on macOS) and stores the library. A host that exits, restarts or is killed doesn't stop it.
  When it ends, a thread of the host's opens the library, so the reload that takes it opens no
  file. While the host runs, `-v` prints
  `velt: std's prebuilt hook library is linked and open` (or why not, and `: it is linked once more`), and a reload that finds
  it open prints `velt: std's prebuilt hook library is open already`. The next start opens it.
  The library calls the mimalloc inside `velt`,
  which exports its functions dynamically (veltc `build.rs`). The std files of the
  library's modules are watched as the program's are, so an edit of one reloads. No build cache,
  no library yet, a link that fails or a library that doesn't open: every module is a miss, and
  `-v` prints ``velt: std's prebuilt hook modules are compiled in: <why>``, or ``velt: std's lasting modules are
  compiled in: <why>`` (their library is `the library of std's lasting modules` in the lines above). On Windows the
  library is a DLL that imports from `velt.exe` by name, which exports what it takes (#4281).
- The launcher (`packages/velt-launcher`, binary `velt-launcher`, installed as
  `<root>/bin/velt[.exe]`; `<root>` is the launcher's grandparent directory, else it exits 1).
  A first argument `+<toolchain>` is removed and selects that toolchain (reason `+<toolchain>`);
  a toolchain's own `velt` given one exits 1 saying it is the launcher's. For every command but
  `toolchain` it selects `+<toolchain>`, else `$VELT_TOOLCHAIN` (both: a full version is that
  version, a `[a-z]…` name a link, anything else a requirement read like a pin),
  else the `velt` requirement of the nearest `package.velt` above the cwd
  (`findPin` of `vpm`; a manifest that does not parse counts as no pin): the
  version the `velt` field of the `velt.lock.json` beside it records, as an exact toolchain
  (reason `velt.lock.json, with velt: "<req>" in <manifest>:<line>`), when the requirement
  accepts it and the command is not `update` (`lockedVersion`; a missing
  or unreadable lock or field counts as none); else the requirement, else
  `<root>/default`; none → exit 1 naming `velt toolchain install`. A requirement selects the
  newest installed version it accepts (`<root>/toolchains/<v>/` with a `bin/velt`). When none
  is installed: with `$VELT_TOOLCHAIN_AUTO_INSTALL` `0`/`false`/`no`/`off`, exit 1 naming
  `velt toolchain install <requirement or version>`; else an exact version, or the newest
  release of the signed index `$VELT_INSTALL_BASE_URL/releases/download/index/releases.json`
  (`release_index.velt`: format 1, checked against `releases.json.sig` with the release
  key) that the requirement accepts and that is not yanked (an exact requirement may name a
  yanked one; none → exit 1 listing the published versions that are not yanked), is installed
  (`installToolchain`: `SHA256SUMS` then
  `velt-<v>-<host>.tar.gz` of `releases/download/v<v>/`, checked, unpacked under
  `velt-<v>-<host>/`, swapped into place) after `velt: installing velt <v> (<reason>) from <base>`
  on stderr. It then runs `<prefix>/bin/velt` with the same arguments (Unix: `exec`; Windows:
  waits, exits with its code, ignores Ctrl-C itself, and puts it in a kill-on-close job object
  so killing the launcher ends it), unless that file is the launcher itself (exit 1, "is this
  launcher") or `$VELT_LAUNCHER_HOPS` (incremented for the child; a toolchain's `velt` clears
  it) has reached 3 (exit 1: launchers started one another), with `VELT_LAUNCHER=<launcher path>`
  and `VELT_TOOLCHAIN_SELECTED=<toolchain> (<reason>)` set; `<reason>` is `$VELT_TOOLCHAIN`,
  `velt: "<req>" in <manifest>:<line>`, `+<toolchain>` or `the default`. `velt doctor` reports
  both (`toolchain`), or "started directly". `velt toolchain` in a toolchain's own `velt` exits 1
  saying it is the launcher's. After installing a version (on first use or `velt toolchain
  install`), the launcher runs that toolchain's `velt target add <triple>`, once per pack and with
  its stdout sent to stderr, for the target packs of the newest installed older version of the
  same `major.minor` (`predecessor`, `installedTargetPacks`:
  `lib/targets/<triple>/kit.stamp` whose name is `[a-z0-9_.-]+` not starting with `-` or `.`,
  the host's excluded), after `velt: adding the target packs velt <old> had to velt <new>: …` on
  stderr; the packs that fail are named in a warning with `velt +<new> target add …`, and the
  install succeeds. Before running a release version, the launcher prints `velt: <notice>` on
  stderr when the index it last fetched (`<root>/index-cache.json`, written by every verified
  fetch; `noticeFor`) marks that version yanked or gives it an
  `advisory` (`security: true`: "has a security problem", also when it is yanked, the advisory
  after the yank reason), naming the newest release of the same minor with neither and ``
  (`velt update` in a package pinned to it, or `velt toolchain install <v>`) ``; at most once a
  day per version (`<root>/notices/<version>`). Yank reasons and advisories are printed through
  `displayText` (here and in `list --available`): control characters
  and bidi overrides (U+202A–202E, U+2066–2069) become `?`, line breaks and tabs a space, cut at
  200 characters with `…`. For `update` in a pinned package (the package's `velt` field, not
  `+<req>` or `$VELT_TOOLCHAIN`) it first takes the newest published version the requirement
  accepts from the index, installing it, unless an installed version it accepts is as new or
  newer (an unreachable index: a note, then as usual). `velt toolchain`
  (`packages/velt-launcher/src/commands/`): `list` prints a
  line per installed version (newest first) then per link (`<name> -> <prefix>`), each after two
  marker columns (`*` default, `>` selected here); `--available` prints the index's versions,
  newest first, `  (installed)` after installed ones and `  (yanked: <why>)` after yanked ones.
  Reading the index refuses one whose `generated` is older than the newest seen
  (`<root>/index-seen/official`, or under the first key of `$VELT_INSTALL_PUBLIC_KEY`), and prints
  ``velt: a newer velt launcher (<v>) is available (this one is <own>): run `velt toolchain
  self-update` `` on stderr when its `launcher` is newer than the running launcher. `install
  --from <file> [--unverified] [--default]`
  (`installFromFile`): `<file>` must be named
  `velt-<semver>-<host>.tar.gz`; unless `--unverified` (a warning on stderr), `SHA256SUMS` and
  `SHA256SUMS.sig` beside it are checked with the root's trusted keys and the archive against
  `SHA256SUMS` (refused unless UTF-8); the archive's top directory must be `velt-<v>-<host>`; then
  as `install`. When `<v>` is installed already it is kept and the file is not read (stdout
  `velt <v> is already installed; kept it …`). `install <spec>`: a full version is exact,
  anything else a requirement resolved against the index; the first installed toolchain (no
  `<root>/default`) or `--default` becomes the default. `remove` refuses the default without
  `--force`. `self-update`: the index's `launcher` when newer than the running launcher (else
  `the velt launcher is up to date (<v>)`), its toolchain installed first when missing (as
  `install`), and that prefix's `bin/velt-launcher` copied to `<root>/bin/.velt-new-<pid>`, run
  there as `toolchain --version` (it must print `velt-launcher <new>`, else the copy is deleted and
  the error says `the launcher of velt <new> (<path>) does not work here: …; kept the current
  one`), and renamed over `<root>/bin/velt` (on Windows the running `velt.exe` is first renamed to
  `.velt.exe.old-<pid>`); prints `updated the velt launcher: <old> → <new>`. It refuses unless the
  running launcher is `<root>/bin/velt` itself (canonical paths). Every launcher run deletes
  `<root>/bin/.velt*.old-*`, and `.velt-new-*` older than an hour. `prune` removes every
  installed version but the default, the version the cwd selects (`select` then `installed`),
  those whose directory is a link's prefix or contains it (`Root::linked_versions`), and per
  `major.minor` its newest release (its newest pre-release when it has none;
  `prunable`), printing `removed velt <v> (<n> MB)` per version and
  `freed <n> MB` (`--dry-run`: `would remove` / `would free`, nothing removed; none to remove:
  `nothing to prune: …`); a version that cannot be removed (in use) is reported and the others
  still go, and the exit status is then 1. `default <t>` requires it installed. `which` prints
  `<toolchain> (<reason>)` and the prefix, or `<wanted> (<reason>): not installed; …`. `link
  <name> <prefix>` (`name`: `[a-z][a-z0-9._-]*`) requires `<prefix>/bin/velt` and writes the
  absolute prefix to `<root>/links/<name>`.
- `--emit vir` prints VIR (`Display`) to stdout and stops. `-v` prints per-stage timings;
  `--timings` adds each optimizer pass and, with the LLVM backend, IR printing and clang (with
  Cranelift: `declare`, `functions`, `define`, `object`; the program is verified once after
  optimizing, not again in codegen), and each stage's line ends with the compiler's memory then
  (`(rss N MB, peak M MB)`). Debug builds run VIR verification's per-function checks, the
  optimizer's per-function passes and Cranelift's translation and compilation on
  `$VELT_JOBS` threads (a positive number, at most 4 per core; default: the available
  parallelism), summing a pass's time over the threads; the object is the same bytes on any
  number of threads.
- Debug info: debug builds always carry it; `-g` keeps it in a `--release` build (and links with
  debug settings: PDB on Windows, no `-s` strip on Linux). With the LLVM backend it is full line
  info (`.velt` file:line in debuggers and symbolizers); with Cranelift, DWARF line tables in ELF,
  Mach-O and COFF objects (the bundled `lld-link` keeps them in the `.exe`, beside the PDB; a
  build that `link.exe` links emits none, leaving function symbols).
- Panics print `panic: <msg> at <path>:<line>:<col>` (`<path>` as below) and exit 101;
  an uncaught error prints `Uncaught <Type>[: <message>] at <throw location>` and exits 1.
- A program calls its source files the same in every text and on every system, with `/`, and a built one
  names no folder of the machine that built it (veltc `driver/file_names.rs`, #7636):
  - the program's own files as they were given to the compiler; relative to the package's root (without
    a package, to the root module's directory) when they were given by an absolute path or one through `..`,
    and in a package built without naming a file;
  - a fetched package's (registry, git, URL) as `picky-0.1.0/src/lib.velt`, a workspace member's or path
    dependency's as `levels/src/lib.velt`;
  - a standard-library file as `std/<path below the std root>`.

  Two files that would have one name get two (`levels~2/src/lib.velt`). Debug builds that `velt run`, `velt
  dev` and `velt test` make to run here name what a terminal or an editor opens: a fetched package's file
  by its full path in the cache, others relative to the current directory. `import.meta.url`, `filename` and
  `dirname` are absolute, as in Node: a program that asks for them holds its folder. Debug info of a debug
  build has paths a debugger finds from the directory of the build; with `--release -g` it has the names
  above and `.` as the directory (tell the debugger where the sources are, or start it there). On macOS a
  program with debug info also names its object files, where that information stays; on Windows it names
  its PDB without a directory.
- `run` builds then executes the program with inherited stdio and **exits with the program's exit
  code**. Compiler errors → exit code 1, nothing executed. Internal compiler errors → 101.
  On Windows `velt` prints `velt: the compiler ended with 0x<NTSTATUS>` on stderr when `veltc`'s exit
  code is 0xC0000000 or more (a fault, which says nothing itself), but not for Ctrl-C (0xC000013A) nor
  for `run`, `dev` and `test`, whose code may be the program's; the exit code stays the same.
  Arguments after the file (or after `--`) are the program's, so `velt run a.velt --help` passes
  `--help` to the program.
- Diagnostics go to stderr as `Diagnostic::render` output.
- `dev` ([hot-reload.md](../design/hot-reload.md)): builds and runs like `run`, then stays up as a
  supervisor. It watches every file the build read (std and path dependencies included) plus
  `package.velt`/`velt.lock.json`, and new source files (`.velt`, `.ts`, `.tsx`) in their
  directories (OS file notifications, checked against mtime and length; polling every 10 ms where
  notifications fail or with `VELT_DEV_POLL=1`; reported after 30 ms of quiet, for a hot swap 2 ms; a file
  saved with the text the last build read is no change). The first start prints `velt dev:
  started in <n> ms`. On a change it builds the new version while the old one keeps running: a
  failed build prints its diagnostics and `velt dev: build failed (the previous version keeps
  running); waiting for changes`; a good one stops the old version (a stop request: SIGTERM on
  Unix, `stop` on the dev channel on Windows; the runtime drains for up to 1 s, and the program is
  killed after 1.5 s) and starts the new one: `velt dev: reloaded in <n> ms` (from the first file
  change). A program that exits prints `velt dev: program exited with code <n>; waiting for
  changes`; one that panics (exit 101) less than 10 s after it started is started again after 1,
  2, 4, … s (at most 30 s, or on a change), printing `velt dev: program exited with code 101 <n>
  ms after it started; restarting in <s> s (or on a change)`, and at once when it ran longer.
  Status lines go to stderr; the program's stdio is inherited. Runs until interrupted: Ctrl-C,
  SIGTERM or SIGHUP (console events on Windows) stop the program like a reload does, wait for it,
  and exit with 128 + the signal (130 on Windows); a second interrupt exits at once. On Windows
  programs also run in a job object that ends them with the supervisor.
  - Default mode (every platform): each version is a `velt dev --host` child (**internal**, not for
    users) that compiles to VIR, JIT-compiles it with Cranelift (debug settings, no link, no new
    executable) and runs it in-process; it reports its build
    over the dev channel and starts only after the old version stopped (rt_abi_async.md §13).
    `--timings` breaks its `jit` stage into `compile`, `finalize`, `unwind` and
    `debug info`; `VELT_DEV_DEBUG_INFO=0` skips the debug-info image it registers for
    debuggers.
  - Hot swap (default mode): while a host runs, a change goes
    to it first. It builds the new version beside the running program and swaps the changed
    functions in, so in-memory state, open connections and running tasks survive: new calls and
    requests run the new code, work already in flight finishes on the old code. Printed:
    `velt dev: hot-swapped <n> function(s) in <ms> ms`, and where a save changed no code (a
    comment) `velt dev: hot-swapped 0 functions (the code is the same) in
    <ms> ms`. Edits that live state could not survive
    (a struct/class layout or a closure's captures changed, a function's signature changed,
    `main` changed, a function live values may still call was removed)
    start a new host instead: `velt dev: restarted (<reason>) in <ms> ms`, e.g.
    `restarted (Point gained a field)`. A failed build keeps the program running, as above. A
    host that dies (or stops answering) while it takes a change is replaced by a new host
    running the change, and said so: `velt dev: the running program crashed during
    the reload (<how>); restarted it in <ms> ms`, `<how>` being `exit code 0x<NTSTATUS>` on
    Windows or `signal <n>` on Unix (`exited during the reload (exit code <n>)` and `stopped
    answering during the reload` for the other cases). On Windows x64 a host that faults with an
    access violation first prints where (faulting address, registers, stack) to stderr.
  - `--exe`: each version is a linked debug executable with its own file
    (`<target dir>/dev/<stem>-<n>`, numbered per session), so a running (on Windows: locked)
    executable is never overwritten; a version's files are deleted once its process has exited,
    leftovers of an earlier session at the start. `--release`, `-g`, `--backend` and `--cpu` are
    accepted only with `--exe`.
  - Listening sockets survive restarts: the supervisor owns them and hands them to each version
    (`VELT_DEV_SOCKET`), so no connection is refused during a reload and port 0 keeps its port.
  - `--js <file>`: a page's first file. What `velt build --js` would write of it is kept in a folder
    that programs find in `VELT_DEV_SCRIPT` and read with `velt/dev`'s `script` and `scriptChange`
    (hot-reload.md "A page's script"). Not with `--control`.
  - `--control`: for a program that starts it, an editor say: "velt dev --control" below.
- `test --watch`: runs the tests, then again after every change to a file the test builds read,
  a test file or the manifest/lockfile (each run discovers test files anew). Runs until
  interrupted.
- `test`: finds `*.test.velt`, `*.test.ts` and `*.test.tsx` (recursively, skipping `target/`,
  `node_modules/`, hidden and symlinked directories and nested packages below the searched
  directory); every `export function test_*()` and `export async function test_*()` (no
  parameters, no generics) is a test (the harness awaits an async one); a `test_*` function that
  is not exported or takes parameters is reported and skipped. Tests registered at run time with
  `describe`, `it` and `test` (`velt/test`, or `vitest`) run too. Prints `ok <name>` / `FAILED
  <name>` and a summary; exit 1 on any failure. Test binaries in `<pkg or cwd>/target/velt/test/`.
- `new` creates `<name>/` (for `acme/tool`, `tool/`) with `package.velt`, `src/main.velt` (or `src/lib.velt` with `--lib`),
  `.gitignore` and `.gitattributes` (`*.velt linguist-language=TypeScript`).
- **Templates**: `new --template <t>` (default `app`; `--lib` = `--template
  lib`) also writes `README.md` and `tests/*.test.velt`; every template builds, passes `velt test`
  and is `velt fmt`-clean (`packages/velt-cli/tests/create.test.velt`). `app`: hello world with a module
  and a test. `cli`: std/cli argument parsing, subcommands, `--help`, usage errors → exit 2. `api`:
  JSON HTTP API (routes, validation, `ApiError` subclasses → status codes, `shared<Mutex<…>>`
  state), tests with `fetch` against a server on port 0. `websocket`: chat server + terminal
  client (`serve`/`connect`). `api` and `websocket` depend on the `velt/net/http/server` package as a git
  dependency on the Velt repository, at the toolchain's release tag (on `main` for a toolchain
  built from another commit). `lib`: `src/lib.velt` exports with `/** */` doc comments for `velt
  doc`, and a manifest with a `description` to edit. Templates are in the toolchain's
  `share/velt/templates/`; `{{name}}` in them becomes the program's name (the package
  name's last segment), in a library the package name, and `{{directory}}` its directory's.
- `init`: the same files in the current directory; the package is named after the
  directory (lower-cased, each run of other characters → one `-`, a lone `_` kept) unless
  `--name`. Files the template would
  create that already exist are a conflict: nothing is written and the error lists them, unless
  `--force` (overwrites them). An existing `README.md` is always kept; the template's lines are
  appended to an existing `.gitignore` and `.gitattributes`. Refuses (without `--force`) inside
  another package.
- `clean`: removes `<package>/target` (found upward from the cwd like `build`) and
  prints `Removed <dir> (<n> files, <size>)`; no `target/` → `Clean nothing to remove (<dir> does
  not exist)`. `clean --cache` removes the build cache's directory instead (same output; the
  cache turned off → `Clean nothing to remove (the build cache is off: $VELT_BUILD_CACHE)`).
- `cache warm [--all] [--background]`: with the build cache on, builds each warm-up program (the
  files the `programs.txt` of the warm-up directory lists, in its order and relative to it, then the
  other `*.velt` files of the directory by name, but those its `all.txt` lists; the directory is
  `$VELT_SHARE/warm`, else `share/velt/warm` beside the std root's directory:
  `<prefix>/share/velt/warm`, or the checkout's) with a child `velt build <file> -o
  <tmp>/<n>[.exe]` (`VELT_BUILD_STAMP=off`, `VELT_STD_OBJECT_FILL=1`, no `VELT_CPU`): their objects
  serve builds for every CPU. Half as many are built at once as `VELT_JOBS` or the machine has cores, 1
  to 4. After them, for `--cpu native` and then without `--cpu`, come the servers, and a program that
  uses regular expressions: the `*.velt` files of `server/src` there, a package that uses the one at
  `../../../../packages/http-server`
  (`<prefix>/packages/http-server`, which packaging copies for this alone; without it they are left
  out). They are built without `VELT_STD_OBJECT_FILL`, so they store what a user's debug build does:
  most of the functions of another server; those for `--cpu native` with `VELT_DEBUG_VARS=off` (no
  variables described for debuggers), as `velt run` and `velt test` build. A build with it stores no LLVM codegen units, only `stdfn`
  entries, and the `stdhook` objects of the prebuilt hook modules it calls and misses. Before them,
  with clang found, it compiles, itself, the object of every module with a `prebuilt` hook that
  neither the cache nor the toolchain has (`stdhook`, with its manifest; above), whether a warm-up
  program calls its hooks or not (a module that fails is reported, exit 1, after the rest), for the
  target's default CPU: what debug builds and release builds without `--cpu` link. `--all`, with
  clang found, also builds the programs of `all.txt` and
  compiles those objects for `--release --cpu native` and for WebAssembly. Nothing is built with
  `--release`, which links no `stdfn` entry by default. It then writes the marker `<cache>/warm/<hex>` (BLAKE3 of the
  version line and the executable's size and time; `<hex>-objects` with clang found, whose builds
  store objects; `<hex>-all` with `--all`, which counts for a run without it too) and prints `velt: warmed the build cache with <n> programs in <s>s`. With the
  marker present it prints that the cache is warm and does nothing; one run per marker at a time
  (`<marker>.lock`). A program that fails to build is reported (exit 1) after the others ran; the
  marker is still written, naming the failed programs, unless every program failed. `--cpu
  native` is keyed as the word, not the host's CPU: a cache shared between machines (copied, or on
  a network) can link objects another machine built for its `native`, as the LLVM unit cache can
  for `-march=native`. `--background` starts it detached (own process group, lowest
  priority; on Windows `CREATE_NO_WINDOW`, `IDLE_PRIORITY_CLASS`) with `VELT_JOBS` at half of
  the cores, unless it is set, and returns; it does nothing when `$CI` is set (non-empty) or
  `$VELT_CACHE_WARM` is `off`. The cache off → a note, exit 0; no warm-up directory → an
  error that names it and `$VELT_SHARE`, exit 1, also with `--background`, which starts first (std's
  unit and table are made without one). The launcher runs `velt cache warm --background` after
  installing a toolchain, as do `scripts/install.*` and `scripts/get-velt.*` (ignoring
  failures).
  Not in the background, it first writes the cache's table of what std's functions throw
  (`std-known`, as `cache std-snapshot` writes a toolchain's) when neither the cache's nor the
  toolchain's is of the std as it is now, and prints `velt: std's functions are known (<s>s)`;
  a std that doesn't check is only noted.
  std's unit (velt_sema `units`), which it makes first where the toolchain's own doesn't serve, is
  also made without it: a debug build (`velt build`, `run`, `test`) or a `velt check` that would
  start from one and finds none for its std starts `velt cache make-std-unit --mark <file>`
  (internal), detached as above, as the last thing it does
  (`velt run`: before it runs the program). Nothing is printed of it but with `VELT_UNITS_SAY=1`.
  One runs at a time, one is started per compiler and std in ten minutes (three, when each ended
  without a word, as one that is killed), and a unit that could not be made is tried again after a
  day. None is started when `$CI` is set, with
  `VELT_CACHE_WARM=off` or `VELT_UNITS=off`, when `$VELT_BUILD_CACHE` is set and
  `VELT_CACHE_WARM` is not `on`, or without the memory for it (2 GB available, within the
  limits of a container; macOS: 8 GB in the machine), or while the machine runs on its
  battery and `VELT_CACHE_WARM` is not `on`.
- `cache hooks --out <dir> [--target <triple>]` (additive, #3262; for packaging a release, not in
  `velt help`): compiles the object of every prebuilt hook module from the std this `velt` finds,
  for `<triple>` (default: the host) and its default CPU, and writes `<dir>/<triple>/<module
  entry>.o` and `<module entry>.manifest`, `<dir>` being a toolchain's `lib/hooks`. The build
  cache is neither read nor written. It needs clang, as `velt cache warm`'s objects do. A module
  whose object cannot be made → `error: some prebuilt hook modules did not compile: …`, exit 1;
  otherwise `velt: wrote <n> prebuilt hook modules to <dir>/<triple>` on stderr. The test module
  of prebuilt hooks (`lang_hooks_prebuilt_probe`) is not written. The manifest: `velt shipped hook
  module 2`, `compiler <version line>`, `target <triple>`, `object <content hash of the .o>`,
  then `entry` and `tls` lines as a cached manifest has them, one `file <content hash>\t<path
  below the std root, /-separated>` per std file the object's world loaded (at least one), and
  `end`. An installed `velt` (`<prefix>/bin/velt` with `<prefix>/std`) that finds no object of a
  module in the build cache, or runs with the cache off, takes `<prefix>/lib/hooks/<target>`'s
  when the manifest is whole (it ends with `end`), its version line is this `velt`'s, the target
  is the build's, the object hashes as recorded and every listed file hashes as recorded, and
  links that file in place (with the cache on too: it is not copied into the cache). The
  statistics then say `velt: prebuilt hooks: <module>: object found (shipped)`.
- `cache generator-host --out <dir>` (additive; for packaging a release, not in `velt help`):
  builds one generator host with all of std's generators (JSON's, deep equality's)
  from the std this `velt` finds, in a build cache of its own (the user's is neither read nor
  written), and writes `<dir>/<host triple>/<source key>/host` (`host.exe` on Windows) and its
  `manifest`, `<dir>` being a toolchain's `lib/generate-host`; then `velt: wrote the generator
  host to <path>` on stderr. No host built, or one that lacks a generator std declares → `error: …`,
  exit 1. The manifest: `velt shipped
  generator host 2`, `compiler <version line>`, `host <content hash of the executable>`, one
  `serves <generator module> <function>` per generated function std declares, one `file <content
  hash> <path below the std root, /-separated>` per std file the host's build read, and `end`. An
  installed `velt` whose build cache has no host of its own for the std generators a program needs
  runs the toolchain's when the manifest is whole, it serves all of them, its version line is this
  `velt`'s, the executable hashes as recorded and every listed file hashes as recorded; it is
  never copied into the cache. One that does not run (this machine can't start it) is left for a
  host the build cache builds, with a line under `-v`, which also says when it doesn't serve the
  program.
- `cache std-snapshot --out <dir>` (additive; for packaging a release, not in `velt help`):
  parses every std file this `velt` finds (`*.test.velt` left out) and writes their sources and
  parses to `<dir>/std.snapshot`, `<dir>` being a toolchain's `lib/std-snapshot`, for this
  `velt`'s version line; then `velt: wrote the snapshot of <n> std files to <path>` on stderr.
  A load over `<prefix>/std` with the build cache on takes from it the std files the cache's own
  snapshot lacks, each only while the file's bytes are the entry's source, and the cache's
  snapshot keeps them from then on (velt_loader `std_snapshot.rs`).
  It also checks that std and writes what its functions throw to `<dir>/std.known`, then `velt:
  wrote what std's functions throw to <path> (<n> KB)`: `velt check` looks at fewer of std's
  bodies with it ([lazy std](../design/lazy-std.md)). A std that doesn't check is an error, exit 1.
- `cache std-unit --out <dir>` (additive; for packaging a release, not in `velt help`): checks std as
  a unit of its own and writes it to `<dir>`, a toolchain's `lib/std-unit`, under this `velt`'s
  version line and length, the target's conditions and the contents of std's files, removing one that was there;
  then `velt: wrote std's unit to <dir>` on stderr. No unit is an error, exit 1. An installed `velt`
  whose build cache has no unit of `<prefix>/std` as it is reads this one in place, wherever a check
  or build looks for std's unit (not with the build cache off). `cache warm` then makes none.
- `completions <shell>`: prints a completion script for bash, zsh, fish or PowerShell
  (`pwsh` accepted) covering commands, options, `--template`/`--editor`/`--backend`/`--emit`
  values, the actions of `registry` and `owner`, and files. The scripts are generated from the
  help table (`packages/velt-cli/src/help/`), as are the option lists behind "did you mean".
- Help: `velt --help` (or no arguments) lists commands, global options, templates and
  environment variables; `velt <command> --help` / `-h` (anywhere before `--`) and `velt help
  <command>` print usage, options and examples, exit 0. Usage errors exit 2 and end with
  `For more information, try `velt <command> --help`.`; an unknown command or option names the
  closest match (`did you mean `velt build`?`); a first argument that is a source file suggests
  `velt run <file>`, and one starting with `+` says that picking a toolchain is the launcher's.
- Colors: `error:`/`warning:`, status verbs, help headings and test `ok`/`FAILED` are
  colored when the stream is a terminal, unless `NO_COLOR` is set (non-empty) or `TERM=dumb`;
  `CLICOLOR_FORCE=1` forces colors (`NO_COLOR` wins over it).
- Errors for common mistakes: a package command outside any package names the
  `.velt` files in the cwd (`velt run <file>`) and `velt init`; a missing input file suggests
  `<name>.velt` or a similarly named file; a directory input says to build the package inside it.
- `add` edits `dependencies` in `package.velt`, keeping comments, then formats the file (latest
  published version if no req) and installs.
- `manifest [--json]` reads and validates `package.velt` (manifest.md). Without flags
  it prints one `Checked <path> (<name> <version>)` status line on stderr; `--json` prints the
  manifest as pretty JSON on stdout with defaults filled in. A manifest error exits 1.
- `fmt` without paths in a package that has only a `velt.toml` reports the migration error
  (manifest.md) instead of formatting.
- `install` resolves + fetches deps and writes `velt.lock.json`; `--locked` fails if the lock would
  change. `update` re-resolves ignoring the lock. `publish` uploads the package to its registry
  (or copies it into a local directory registry).
- Native libraries (native_abi.md): `build`, `run`, `check`, `dev`, `test` and the LSP
  install the C libraries packages build from `sources` or a `crate` for the target (prebuilt and
  verified, or built for path packages, and for missing targets as `$VELT_NATIVE_FROM_SOURCE` says:
  C sources with zig, a crate with cargo, which runs the crate's build scripts);
  the first build for a target with zig's cache prints
  `Building the C runtime for <triple>, kept for later builds (this can take a few minutes)`;
  `add`/`install`/`update` print one
  `Native: `<pkg>` <ver> runs native code (prebuilt, checksum verified, <triple>)` line per package
  with a prebuilt bundle. `native build` writes the current package's bundle
  to `<pkg>/target/velt-native/<triple>/` (default: the host). `native headers` checks the
  package's C declarations (its `tests/` aside) against their headers on every target and records the result in
  `c-headers.json`; `--std` checks the standard library's own and records nothing. `publish` adds
  a bundle for every `native.targets` entry, from `--native-artifacts <dir>/<triple>/` or
  `target/velt-native/<triple>/` (built with zig when missing), and fails if one is missing; without targets it publishes the
  sources only, which whoever installs the package builds; with `native.prebuilt` the package's release
  has them (native_abi.md);
  `--native-only` adds bundles for targets not yet published to the published version. The package's
  license files go with it (manifest.md "Archives") and are named: `License LICENSE-APACHE, LICENSE-MIT`;
  a workspace's member with none beside its `package.velt` goes out with those beside
  `velt.workspace.velt` (`… (the workspace's)`), one with any of its own with only those. A link to one
  of the workspace's asks for that one; another link, a file with a name like `UNLICENSE`, a folder
  `LICENSES`, or any of these in a folder between the two says that something else may hold, so nothing
  is added and a line says so. Without any license there is a warning; a link and a name that only begins like one are left out
  with a warning.
- `fmt` formats in place (no paths: the package's `package.velt` and the `.velt`/`.ts`/`.tsx`
  files of `src/`, or all `.velt` under cwd outside a package; a directory path: its `.velt`
  files, plus `.ts`/`.tsx` (not `.d.ts`) under a package's `src/` and `tests/`; skips
  `target/`, `node_modules/`, hidden dirs). `--check` writes nothing, lists unformatted files,
  exit 1 if any. Unparsable files → exit 1.
- Imports: `velt/x` → `<std root>/x.velt` or `x/index.velt`; `./x`, `../x` → relative `x.velt`,
  `x.ts` or `x.tsx`, else folder module `x/index.velt`, `x/index.ts` or `x/index.tsx` (two
  existing files among one of these triples: an error at the specifier naming them); `./x.velt`,
  `./x.ts`, `./x.tsx` → exactly that file; `./x.js` → `x.ts` or `x.tsx`, `./x.jsx` → `x.tsx`
  (TypeScript's resolution). Module paths drop the extension (`x.ts` → `x`). JSX in a `.ts`
  module is an error (jsx.md). Bare names → `paths` aliases of the importing package first
  (the target resolved like a relative path), then packages via `package.velt` (`pkg` →
  `src/lib.velt`, `.ts` or `.tsx`; `pkg/sub` → `src/sub.*` or `src/sub/index.*` with the same
  three extensions; a bare specifier with a source extension is an error). The names a
  specifier spells must match the disk in case on every OS (else an error naming the file on
  disk and the corrected specifier); a file module that hides a folder module whose `index` has
  another extension gets a warning. Root files may be `.ts` or `.tsx` too; a package without
  `entry` uses `src/main.velt`, `.ts` or `.tsx` (`src/lib.*` for a library).
  `std/prelude/*.velt` is loaded implicitly before everything else. Global modules in
  `std/prelude/global/*.velt` (`fetch`, `Response`, `URL`, `JSON`, …) join the prelude
  only when a non-std module mentions one of their names as a whole word, unless that module
  binds the name itself at the top level.
- Environment (`velt --help` lists the user-facing ones,
  `packages/velt-cli/src/help/environment.velt`):
  - `VELT_STD` (std root), `VELT_HOME` (default `~/.velt`), `VELT_SHARE` (the `share/velt`
    directory: the warm-up programs, `velt new`'s templates, the playground's page).
  - `VELT_REGISTRY` (an `http(s)://` URL or a directory; default the package's `registry`, else
    https://registry.veltpm.com), `VELT_REGISTRY_TOKEN` (the token of the registry server
    `VELT_REGISTRY` names, overriding `velt login`; for CI), `VELT_DENY_DEFAULT_REGISTRY` (set: no
    request goes to the public registry, however its URL is spelled; `.cargo/config.toml` sets it for
    this repository's tests), `VELT_CA_FILE` (a PEM file of extra CA certificates to trust
    for `https://` registries).
  - `VELT_SUPPORT_LIB` (the archive programs link),
    `VELT_LINKER` (`bundled`, `system`, or a linker program).
  - `VELT_CLANG` (clang for the LLVM backend), `VELT_CLANG_PROBE_LIMIT_MS` (how long a clang gets
    to answer `--version` or the small compile, default 30000: for tests of a clang that hangs),
    `VELT_LLVM_OPT` (clang `-O` level of release builds, default 3), `VELT_CODEGEN_UNITS` (codegen
    units of LLVM release builds; default from the program's size), `VELT_LLC_PART_KB`,
    `VELT_CPU` (above),
    `VELT_JOBS` (above).
  - `VELT_BUILD_CACHE`, `VELT_BUILD_CACHE_SIZE`, `VELT_BUILD_STAMP`, `VELT_KEPT_FUNCTIONS`,
    `VELT_STD_OBJECT`,
    `VELT_STD_OBJECT_FILL`, `VELT_STD_OBJECT_MIN_MISSES`, `VELT_STD_OBJECT_STATS`,
    `VELT_PREBUILT_HOOKS`, `VELT_CACHE_WARM` (above).
  - `VELT_KEPT_COMPARE` (a directory: each debug build writes there what the keys of its functions
    are made of, for `scripts/kept-compare.py`; it takes no function from the cache's `fn`).
  - `VELT_UNITS`: with nothing set `velt check` and debug builds start from std's checked unit where
    there is one for this compiler and std (the toolchain's `lib/std-unit`, or what `velt cache warm`
    left) and the program costs less so, and say and do the same as without. `off`: they never do, and `velt cache warm` makes none. `auto`: release
    builds do too. The other values are for tests (`docs/internals/design/build-architecture.md`).
  - `VELT_GENERATOR_TIMEOUT` (seconds one run of the source generators may take before it is
    stopped; default 30, `0`: no limit).
  - `VELT_EAGER_STD` (set: load up front the standard-library modules otherwise loaded when the
    check finds them needed, but for the executor in Velt's own (its hooks, its blocking pool, a
    debug compiler's cell check), which `velt build` and `velt run` still load on demand: a
    program loads some of them only when it calls them, which can't be known up front, and they
    would number its classes and statics differently; the program built is byte for byte the
    same), `VELT_CHECK_ALL_STD` (set: check every standard-library definition the program loads,
    not only those it reaches, and load as `VELT_EAGER_STD` does, the executor's modules up front
    too; docs/internals/design/lazy-std.md).
  - WebAssembly: `VELT_LLVM_BIN`, `VELT_WASI_SYSROOT`, `VELT_WASM_RUNNER` (above).
  - Tests: `VELT_TEST_TIMEOUT`, `VELT_TEST_LEAK_WAIT`, `VELT_RC_STATS` (above).
  - The launcher: `VELT_TOOLCHAIN`, `VELT_TOOLCHAIN_AUTO_INSTALL`, `VELT_INSTALL_BASE_URL`,
    `VELT_INSTALL_PUBLIC_KEY` (above).
  - `velt dev`: `VELT_DEV_POLL`, `VELT_DEV_DEBUG_INFO` (above).

  - Working on the toolchain: `VELT_COMPILER` (the compiler `velt` runs instead of the `veltc`
    beside it).

  Set by `velt` for its compiler: `VELT_CLI` (its own path).
  Set by `velt dev` for the program (not for users): `VELT_DEV_SOCKET` (a Unix socket path, or a
  named pipe `\\.\pipe\velt-dev-<pid>-<n>` on Windows), and with `--js` `VELT_DEV_SCRIPT` (the folder
  of the page's script). Set by the launcher for the toolchain:
  `VELT_LAUNCHER`, `VELT_TOOLCHAIN_SELECTED`, `VELT_LAUNCHER_HOPS`; like the launcher's own, they
  are no part of what a kept answer, a build stamp or a test stamp goes by (veltc
  `stamp::CHOOSES_VELT`). Set by the test runner for a harness: `VELT_TEST_PLAN`,
  `VELT_TEST_MARK`, `VELT_SCRIPT` (and the runner's own `VELT_TEST_FILE`, `VELT_TEST_FROM`,
  `VELT_TEST_FILTER`, `VELT_TEST_EXACT`).
- Lockfile (`velt.lock.json`, written by `packages/vpm/src/lock/lockfile.velt`,
  read by `crates/vpm/src/lockfile.rs`; generated JSON):
  `{"version": 1, "velt"?, "allowNative"?, "packages": [...]}`, each package `{"name",
  "version", "source", "checksum"?, "dependencies"?, "native"?, "overrides"?}` sorted by name.
  `source` is `"registry"`, `"path+<dir relative to the root package>"`, a workspace member's
  `"workspace+<dir relative to the workspace root>"`, or a git or URL source
  (`git+<url>…#<commit>`, with `&sparse=1` when the checkout is the dependency's `path` alone;
  `url+<url>…#sha256:<hash>`; manifest.md). `checksum` is
  `sha256:<hex>` of registry packages; `native` maps each published target triple to the checksum
  of its prebuilt library; `velt` is the toolchain version that builds the package (the launcher
  runs it when the package's pin accepts it). The root package itself is not listed.

## `velt dev --control`

For a program that starts `velt dev`, an editor say. It builds and runs only what a command asks for,
says what happened in a form a program reads, and ends when its starter is gone
(`crates/veltc/src/dev/control/`). Without the option nothing of it applies.

Commands are lines on `velt dev`'s input, events lines on its output: one JSON object a line, UTF-8 both
ways. Nothing else is written to the output. The program that runs reads an empty input, and what it
prints goes to `velt dev`'s error output as it is, as do `velt dev`'s own lines for people.

No code is built or run but by a command: nothing at the start, nothing when a file changes, no new
start after a panic. Package generators and installs run inside a build alone. A build takes every file
as it is on disk then, also one the starter didn't save itself.

| Command | |
|---|---|
| `{"do":"build","id":7}` | Builds what is on disk and brings it in: starts, swaps or restarts. `id`, any number, is in each event of the build. With `"restart":false` what can't be swapped changes nothing: the build ends with `needs_restart`. Where no program runs, it starts one all the same, but for one that was left (below). |
| `{"do":"restart","id":8}` | The same, always with a fresh start: the program's state is given up. |
| `{"do":"stop"}` | Ends the program, then `velt dev`, with exit code 0. The end of the input is the same. |

`"spare":true` in a `build` or `restart` allows a second host ahead of need; it is read and changes
nothing yet. A field that isn't known is passed over; a command that isn't gives `bad`. A line has at most
64 KiB.

| Event | Fields | |
|---|---|---|
| `hello` | `control`, `velt`, `commands` | The first line, before anything is read or built. |
| `building` | `id` | The build begins. |
| `read` | `id` | Every file of the build is read: one saved after this line is the next build's. One saved between the command and this line may be in or not. Std's own files are not meant. At most once a build, before its end. |
| `started` | `id`, `ms`, `pid` | No program ran; this one does. |
| `swapped` | `id`, `ms`, `functions` | The running program has the new code; 0 functions when it is the same. |
| `restarted` | `id`, `ms`, `pid`, `reason` | A new program took the place of the running one. |
| `needs_restart` | `id`, `ms`, `reason` | Only with `"restart":false`: nothing changed. |
| `failed` | `id`, `ms`, `diagnostics`, `running` | `diagnostics` is the list of `check --json`, by the same encoder and with the same paths; what has no place (a linker, a manifest) has `location` null. `running`: the version before still runs. |
| `superseded` | `id`, `swapped` | A later command took its place, or `stop` or the end of the input did. `swapped`: its code is in the running program all the same. |
| `exited` | `pid`, `code`, `signal`, `ms` | The program ended by itself, `ms` after its start. By a signal: `code` null and `signal` its name (`"SIGSEGV"`), else `signal` null. On Windows always a code, as an unsigned number. Never for a program that `velt dev` ended or replaced. |
| `local` | `files`, `later`, `message` | Before the end of a build whose `package.local.velt` files change something else than those of the build before: the `files`, and in `message` what they change. When one appears that the session doesn't use (below), it is in `later` instead. |
| `bad` | `line`, `message` | A line that is no command. |

Under control 1 these stay as they are: events and fields may be added, none is changed or removed. So
pass over what you don't know. A `velt` whose first line isn't `hello` is too old for the option (it ends
with an unknown option and exit code 1, having built nothing); `commands` says what it can be told.

- **Ends.** Each `build` and `restart` ends in exactly one of `started`, `swapped`, `restarted`,
  `needs_restart`, `failed`, `superseded`. Only the end counts. `ms` is since the command was read.
- **One build at a time.** A command that comes during a build takes its place. A build in a host of its
  own is ended at once. One the running program's host does can't be: the program lives there, so it goes
  on to its end, and may have been swapped in by then. So does a build of `--exe`.
- **`read` in a restart.** A build that ends in a restart reads twice, once in each host; `read` comes after
  the last. In the running host it comes once it is clear that no second is needed.
- **The program ends by itself during a build.** `exited` comes first. The build then ends in `started`,
  but for one that was left.
- **A program that was left**, one whose last end was by itself with exit code 0 (somebody closed its
  window, say), is not started again by a build with `"restart":false`: that ends in `needs_restart`, "the
  program has ended". It makes no difference whether the program ended before the command, during the build
  or while the build waited for another, since `exited` and `build` can cross in the pipes. The very first
  build and one after a crash start a program.
- **A restart** leaves the old program running until the new code is built. Then it is ended, and the new
  one starts once it is gone. When a restart is superseded after the old program was asked to end, and the
  next build fails, no program runs any more: that build's `failed` says so with `"running":false`, and no
  `exited` comes.
- **Ending a program**, for a restart, `stop` or the end of the input: the stop request of
  [rt_abi_async.md §13.2](rt_abi_async.md) (SIGTERM; on Windows the stop channel, and a program that never
  opened one is ended at once), then 5 s, then it is killed. After `stop` or the end of the input nothing
  starts any more. A build that runs is ended at once, with what it runs to build (Unix: the host's process
  group; Windows: the job object).
- **What isn't in `diagnostics`:** findings of the lint, which `check --json` adds. Warnings of a build that
  succeeds are in the error output only.
- **Paths** in diagnostics are as `velt` read the file: a relative one is from the directory `velt dev` was
  started in.
- **An output nobody reads** holds nothing up: events and `velt dev`'s own lines are written by threads of
  their own, and the end of the input is seen in any case. What the program prints goes straight to the
  error output: a starter that doesn't read it holds the program up, as any pipe does.
- **Pipes that don't block** are as good as others. An input that can't be read ends `velt dev` as one at
  its end does, and the error output says why.
- **A host that no longer takes changes in** (the compiler had an internal error in it) keeps its program:
  a build ends in `restarted`, or with `"restart":false` in `needs_restart`.
- **The end of the input is seen only when no process holds the other end of the pipe.** A starter that
  starts other programs later must not hand it on to them (close-on-exec; on Windows not inheritable).
- Ctrl-C and the like end it as without the option, with exit code 128 + the signal (130 on Windows).
- `--locked`, `--exe`, `-v` and program arguments go together with `--control`.

A starter in Node:

```js
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const dev = spawn("velt", ["dev", "--control", "src/main.velt"], { stdio: ["pipe", "pipe", "inherit"] });
let id = 0;
const build = () => dev.stdin.write(JSON.stringify({ do: "build", id: ++id }) + "\n");
createInterface({ input: dev.stdout }).on("line", (line) => {
  const event = JSON.parse(line);
  switch (event.event) {
    case "hello":
      return build();
    case "failed":
      return event.diagnostics.forEach((d) => console.log(d.location?.file, d.location?.line, d.message));
    case "started":
    case "swapped":
    case "restarted":
      return console.log(`${event.event} in ${event.ms} ms`);
  }
});
process.stdin.on("data", build); // Enter builds again
```
