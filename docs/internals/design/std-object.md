# Compiling std's Velt code once

Status: partly implemented. Issue: [#1728](https://github.com/velt-lang/velt/issues/1728).

## Summary

Standard library code written in Velt would otherwise be compiled again inside every program that
uses it. The **std cache** compiles std functions once, optimized by LLVM, keyed by their
canonical code, and stores the objects in the build cache; a program whose lowered std function
has the same key links the object instead of compiling the function. Release builds use it for
the functions std marks `@noInline`, debug builds for every function the cache holds, so debug
programs run std's code optimized. **Prebuilt hook modules** go further for std modules that
replace runtime code: their objects are linked without the module being loaded or checked at all.

## Motivation

Code in the Rust runtime is compiled once, when Velt is built, and only linked
([Linking](../linking.md)). Each move of std code from Rust to Velt (the JSON engine, number
formatting, the scheduler) adds compile time to every program that reaches it: a release build
that prints a non-integer number compiles the float formatter, and a program that uses the HTML
escaper compiles it, in every build. Debug builds also get std's code unoptimized, compiled by
Cranelift without optimization, which makes a std port much slower in debug than the Rust it
replaces.

## Design

### Which builds use the cache

`crates/veltc/src/driver/std_cache/mod.rs` (`wanted`) decides:

| Build | Std cache |
|---|---|
| Release, LLVM, no `-g` | Prebuilt hook modules only (below): no function kept for itself |
| The same with `VELT_STD_OBJECT=noinline` | Also the functions std marks `@noInline` (`no_inline.rs`) |
| Release with `VELT_STD_OBJECT=1` | Every function the cache serves, compiling and storing misses |
| Debug (either backend, with or without `-g`) | Every function the cache holds (`serve.rs`); a miss stays in the program |
| `--emit obj`, `--emit vir`, `--emit llvm`, `--report numbers`, `--host` | Off: the output must be self-contained, or reads std's code |
| WebAssembly | Off (it links prebuilt hook objects only, below); a release build with `VELT_STD_OBJECT=1` uses it |
| `velt check`, `velt fmt`, `velt lsp`, `velt doc` | Never build or read objects (they stop before code generation); `velt check` looks up prebuilt hook objects as a debug build would |

`VELT_STD_OBJECT=0` compiles all of std in the program everywhere, for debugging std itself and
for A/B measurements. `VELT_STD_OBJECT_STATS=1` prints what the cache did and why std code stayed
in the program.

### std's functions in the toolchain

After the optimizer, most of a small `--release` program is std's code, and the same code in every
program: of one that reads a file, nearly all, whose compiling took clang 2 s. A toolchain
carries them compiled (`lib/std-functions/<target>.bin`, `crates/veltc/src/driver/std_functions.rs`), and
clang is given the rest (`crates/velt_codegen_llvm/src/units/ready.rs`).

- **Found by its text.** Each function of std (and glue that names no other module's code) is printed as a
  module of its own. The key is a hash of that text, of the bodies beside it, and of the target and CPU. So
  nothing is assumed of a program: one with other facts, or whose optimizer made another function of it,
  doesn't find it, and the function is compiled with the program.
- **As fast as in one module.** Bodies up to a weight of 400 stand beside the function and beside the program's
  code, for LLVM to inline (`available_externally`), and what a function alone calls is compiled with it. Not
  linked but compiled with the program are the small functions its code calls, and all functions of std
  that read or write a static which the program's own code does: of a static that another object names LLVM
  doesn't know every use, and code that reads it in a loop gets slower.
- **For size** is what runs once or beside the program: the start-up checks, the monitor, reports.
- **Linked from one archive**, of which the linker takes what is called.
- **Made when a toolchain is packaged**, by `velt cache std-functions`, from the programs in
  `share/velt/warm/functions`, small ones: what two of them have is kept.

`VELT_STD_FUNCTIONS=<file>` takes another file (`off`: none), `VELT_STD_FUNCTIONS_SAY=1` says which functions a build
compiled itself. A debug build, `-g`, `--cpu` and WebAssembly take none.

### The std cache

#### Keys

After lowering, every std function the cache may serve gets a key
(`crates/veltc/src/driver/std_cache/key.rs`): its canonical code (`velt_vir::fingerprint`,
`Mode::Link`) and parameter attributes, those of every function compiled into its object, and who
compiles it for what (`build_cache::compiler_identity`, clang, target, CPU, optimization level,
and whether a release or a debug build links it). Std's code includes what std's source
generators write for a program (`JSON.parse<T>`'s reader of `T`), served like a generic instance.

The link-mode fingerprint names functions and externs by symbol, statics by their whole
relocation graph and aggregates by their whole structure (async state aggregates included), and
includes the throw location an `Uncaught …` report records, each extern's declaration and the
function's gated target. Source locations and debug variables are left out; panic texts are
statics and so are included. Std paths in texts compiled into programs are relative to the std
root (`crates/velt_vir/src/lower/srcloc.rs`), so a key is the same in every checkout and install.

Code with a key is the same in every program that makes that key, so whole-program facts (class
ids, layouts, counted types) that show in the code are covered by the key. **The parameter
attributes that depend on the whole program** do not show in the code: `noalias`, `readonly` and
`frozen` (`crates/velt_vir/src/lower/param_attrs.rs`) differ, for example, in a program that sorts
an array of a class holding a string with a comparator, where `string` parameters lose
`readonly frozen`. A release build therefore keys each object two ways (`key::Assumed`): with the
program's attributes, and without those three for an object whose program of its own used none of
them (`compile::program_of`). Leaving an attribute out only takes a fact away from the optimizers,
so that object is right in every program with the same code and the same other attributes. A
build links the first key if the cache has it, else the second; an object compiled with an
attribute is never linked into a program without it. Debug builds key with the program's
attributes only.

`--cpu native` is keyed as the word, not the host's CPU, as the LLVM unit cache keys
`-march=native`, so a cache shared between machines can link objects another machine built for
its `native`. Debug objects are always keyed for the target's default CPU, so `velt run` and
`velt test` (which build for `native`) link the same objects as `velt build`; a program for a CPU
lacking what the default requires links none.

#### What is served

`crates/veltc/src/driver/std_cache/select.rs` decides. Every function defined in std may be
served, generic, caller-tracking and frozen instances included, except:

- in a release build, **small functions** (under 40 statements, velt_opt's `SMALL_COST`) and those
  marked `@inline`, which stay where callers can inline them; they are compiled into the cached
  functions that call them and so are in those functions' keys. A debug build inlines only the
  helpers `velt_opt::debug_inlined` names and keeps only those;
- in a release build by default, every function std does not mark `@noInline`: the optimizer may
  inline or specialize any other into its callers, so only a function it never inlines runs the
  same from an object;
- **renamed duplicates** (`$dup`), which are not the same function in every program;
- functions whose code reaches a **static with identity that cannot be named** (below);
- in a release build, functions that **call through a function pointer**: in the program
  `const_fields` specializes them for the closure their caller passes and inlines it, which an
  object compiled once cannot;
- in a debug build, code that shows **a place in the program's own files** (a caller-tracking
  instance per call site): its key holds that absolute path, so no other program could link it;
- in a release build by default, functions the optimizer would **clone for a function gated on a
  CPU extension** (`gated_clones`), and gated functions whose object would call one: in the
  program the clone has the extension check folded away;
- **never served**: in a release build, the functions `select::NEVER_SERVED` names. It is a
  tool for std's authors, beside `@noInline`: a `@noInline` function whose callers, inlined into
  the program, pass it constants LLVM specializes it for (`fixedText`, which `toFixed(2)` calls
  with a constant `digits`), or one the optimizer calls in the program's loops and has the
  backend inline there (`charCodeAtFrom`, velt_opt's `char_cursor`). Each entry says why, and a test fails on a name std no longer
  defines. Constants std itself passes are better fixed in std, with an `@inline` body under
  `@noInline` entry points.

#### Identity of statics

A static with relocations (vtables, type descriptors, `any` tables) or
one the program writes (module state, static atomics) is compared or written by address, so an
object cannot carry a copy. Such a static, and what its relocations reach, is named instead
(`crates/veltc/src/driver/std_cache/statics.rs`, vir.rs invariant 13): `_Vs<content
fingerprint>`, the same in every program with the same static. The program defines it (`Export`,
exporting the functions its relocations name), and the function's own program declares it
(`Import`, with its contents, so the code is optimized as it would be in the program). Only two
statics of one program with the same contents cannot be named.

### Release builds

By default a release build links no std function kept for itself. Which ones the cache holds depends
on the programs that filled it, and each brings copies of what it calls, so the same program came
out up to a quarter larger on one machine than on another (#7417). The prebuilt hook modules
(below) are the same everywhere, as a toolchain carries them. What it costs is a program's first
release build over a warmed cache: LLVM compiles std's `@noInline` functions with the program,
0.9 s for a small async program; the builds after it take them from the cache of codegen units.

#### The `@noInline` functions

With `VELT_STD_OBJECT=noinline` a release build serves them (`no_inline.rs`).
The optimizer never inlines a function std marks `@noInline`, so its object holds the code the
program would have compiled for it, and the program's clang no longer compiles it: the HTML
escaper's entry points, for example. Every other std function stays in the program, where it can
be inlined and specialized. Such a build:

- looks in the cache only when the cache has held a std function entry and the program has a std
  function marked `@noInline`; otherwise it does nothing a build without the cache would not do;
- links what it finds and leaves a miss in the program, starting no clang for it;
- compiles each object with copies of its own of every function the served function reaches
  through functions not marked `@noInline`, whatever their size, all in its key
  (`select::Depth::Whole`), because velt_opt and LLVM inline large callees into it in the program
  too. A function whose address is taken stays the program's, with one address, and so do the
  `@noInline` functions it calls;
- takes a served function out of the program after velt_opt has optimized it, not before
  (`Served::take_out`). While velt_opt runs, the served function occupies the inliner's
  program-wide budget (`Budget::for_program`) as it would without the cache, so the rest of the
  program is inlined the same way. A clone velt_opt makes of a served function (`const_fields`,
  `null_exits`) is the program's own;
- has velt_opt leave a served function's body to the inliner (`velt_opt::optimize_served`): the
  first per-function pass works on it before inlining, and the inliner inlines its callees into
  it, so its calls count and keep alive what they call, but no later per-function pass
  (`constfold`, `sroa`, `dce`, `bounds`, …) spends time on a body that is then dropped. The
  release VIR of the end-to-end tests and the std benchmarks is the same with this skip as
  without it, apart from what is served.

A build with `VELT_STD_OBJECT_FILL` beside it stores these objects; `velt cache warm` doesn't, and
builds its programs in debug only.

#### Cleanup pads

A function's key is the same in a program that catches panics and in one that doesn't, unless
lowering gave it pads. The optimizer adds pads of its own to a program that catches (it keeps
promoted memory current where a call unwinds), and the pads name the unwinder, which the link takes
from the C compiler's library. So where a kept function's object has such pads, its file holds the
object without them as well (`compile::alone`, `prebuilt_pair.rs`), and a program links the one
that fits it: only a program that catches a panic contains the unwinder.

### Debug builds

A debug build (`std_cache/serve.rs`):

- links what it finds. A miss stays in the program and Cranelift compiles it with the rest, so a
  build costs the same or less. A debug build never starts clang, which may not be installed, and
  stores nothing: `velt cache warm` stores objects (`VELT_STD_OBJECT_FILL`, with clang present);
- looks only for functions an object was stored of, by their symbols (`std_cache/made.rs`): a server
  reaches thousands of std's functions, and working out the key of each took longer than all the
  objects save;
- serves more than a release build: small functions and those marked `@inline` too, and functions
  that call through a pointer, since a debug build specializes no closures. An object is compiled
  with the small functions it calls (`select::Depth::Small`);
- places each object before the function comes out of the program, so an object that has gone
  from the cache since is one more miss and no build starts over;
- shares the program's thread-local values with the objects: Cranelift's `velt_tls_data_<id>` are
  `hidden`, as LLVM's are. Where Cranelift keeps them on thread keys instead (arm64 Windows), code
  reaching one stays in the program;
- works out what the program reaches outside itself (`outside::reaches`) before functions become
  declarations, which would hide it. A source generator host and the `velt dev` JIT host, which
  has no link, stay whole.

With `-g`, a debugger steps over std as it steps over the runtime: the objects have no line
information. A stack trace names the functions it finds by symbol; a helper inlined into an
object has no frame of its own.

### Prebuilt hook modules

The objects above replace code generation only: sema, lowering and velt_opt of a served function
still run in every build. For std code that replaces runtime functions, the front end is most of
the cost. So an on-demand hook module whose `prebuilt` hooks (`crates/velt_common/src/std_hooks/
prebuilt.rs`) take and return only numbers, `bool`s and strings is compiled once, with everything
it reaches, into one object (`std_cache/prebuilt.rs`, `prebuilt_object.rs`):

- **Front end skipped.** When a check meets a `hookCall` of such a hook and the cache holds its
  module's object, sema types the call against a declared function `velt_hook_<entry>`
  (`crates/velt_sema/src/body/lazy_std/hook_stubs.rs` `declared`), as it would any
  extern; the module is never loaded, checked, lowered or optimized, and the link adds the object.
  A `lowered` hook its constructs demand is declared the same way (`declared_lowered`), and
  lowering's builder calls the declared function as an extern (`crates/velt_vir/src/lower/
  hook_calls.rs`). Without the object the build loads the module as for any hook, so no output
  depends on the cache.
- **No program facts.** Numbers and `bool`s cross by value (a `bool` as both backends pass it, a
  zero-extended byte); a `&string` as the address of the caller's string, borrowed; a `string`
  result through a trailing out-pointer the callee fills (the runtime string externs'
  convention). Nothing a program decides reaches the object's code, which is compiled in a world
  of its own: a root calling each hook once, everything internal but the entry points. A fact of
  the program its code reads (`stdUsed`, which other std code turns on with `noteStdUse`: the
  executor's Node timer order) is on in that world (`prebuilt::facts_on`): the general path, right
  for every program; compiled off, the object would hang a program with a timer. Its key
  names the compiler, LLVM's optimization flag, the target, the CPU (the default one for debug
  builds), the std root and the module; a manifest under it lists the std files the world loaded
  (hash, size, time), which a build checks and which go into the program's build stamp. Refused:
  an entry not lowered as the convention says, and code sharing state with the program (module
  state, thread-local values, static atomics, named statics) outside the module's private
  modules, and calls of functions outside the object but the writer's (below).
- **One copy of what they share.** Each object is compiled with everything it calls, so `appendSlow`
  is in most of them. Before it is optimized, such a function is named for what it does
  (`std_cache/share.rs`): its symbol and a hash of its lowered code and of all it reaches, the
  target, the CPU and whether the code has pads. It is an export of the object that LLVM emits
  `linkonce_odr hidden`, as C++'s inline functions (on Windows in a comdat of its own, without which
  the link takes the second copy for a duplicate symbol), and the link keeps one of the copies, any
  of which does what the others do. The whole-program parameter attributes the code assumes are in the
  hash too, so objects share a copy only where each found the same facts for its own calls. Private to
  its object stay a function whose address is taken, one that reaches a word the object owns, and
  the ones that are inlined (small, or called from one place there); and all of the start-up check's object, whose code is the
  baseline CPU's, where another object's copy may be the build's. On Linux each constant has a section of its own too, so a
  table comes with the function that reads it, not with the object. The executor's object and
  WebAssembly's are as they were.
- **State of its own.** A module may keep thread-local values and static atomics in its *private*
  modules (`prebuilt::private`: modules nothing else imports, such as the weak core's
  `weak*.velt`, and module_blocks.velt, whose blocks of module state are refused in every other
  module's object). The object keeps the static atomics; the manifest lists the thread-local values'
  externs, and a build linking the object adds them to its program, whose unit defining
  `velt_main` defines their storage (vir.rs invariant 5: code compiled to link into a program
  declares them). Sema calls no object for a program that loads a private module itself, which
  would hold a second copy of the state; and where a debug build's backend has no thread-local
  storage an object can share, an object with thread-local values is a miss. An entry point must
  not take its caller's location (`track_caller.rs`), so such a module's code has no panic but its
  internal errors'.
- **Calls out to the program's writer.** The buffers of stdout and stderr (std/lang/hooks/
  stdout.velt and its writer, #2196) are the program's state, and nearly every world reaches
  them: the number writers print through them, the allocator's and the panics' reports write to
  stderr, and every exit flushes first. A copy in the object would be a second buffer, so the
  world does not compile the writer: the hooks of `prebuilt::calls_out` (`writeStr`, `writeByte`,
  `flushForExit`, `initOutput`, an explicit list in velt_common `std_hooks/prebuilt.rs`) become declarations
  under their own symbols (the mangled qualified name) before the world is optimized
  (`prebuilt_object.rs` `declare_calls_out`), so the object holds only a call of each and none
  of the writer's thread-local values or static atomics, and `shares_nothing` refuses as before.
  An object calls nothing else outside itself but the runtime (`calls_nothing_else`). Each of
  those hooks crosses as an entry point does, and is lowered on every native target whatever
  the program calls (`velt_vir` `lower/stdout.rs` `seed_calls_out`); a build that may link an
  object exports them before its optimizer runs, with no facts about their pointers from the
  program's calls (`prebuilt.rs` `export_calls_out`), and one linking an object without them
  is an internal compiler error. The program's own calls may still inline them.
- **The TLS engine.** One object holds the TLS engine and all of the crypto (`prebuilt.rs` `TLS`), behind
  the plain functions of `std/net/tls/engine_handle.velt`, `engine_client.velt` and
  `engine_server.velt` on a handle: numbers, strings and addresses. The sockets, the waits and the
  promises stay in the program (`fd_conn.velt`), so the object needs none of the executor; no
  function it reaches may be `async` (`direct_stream.velt` is why none is). Debug builds link it:
  `examples/apps/chat` leaves a sixth of its functions to it. A release build compiles the
  engine in. As in every object without cleanup pads, a panic in it (an internal error of the engine:
  what a peer sends or a caller passes is an `IoError`) ends the process, also in a program that
  catches panics; without the object the catch gets it, and the connection fails.
- **The engine of regular expressions.** `prebuilt.rs` `REGEX`: the plain functions of
  `std/text/regex/engine.velt` on the address of a block that holds a compiled pattern. Positions
  come back as the address of a block of words (`words.velt`), which `RegExp` reads in place and
  frees. Native builds link it, debug and release, and debug builds for WebAssembly (a program with one regex compiles 269 functions with it, 695
  without). A release build for WebAssembly compiles the engine in.
- **What a hook is lent.** A `&string` stays its caller's. A hook that keeps one (stores it, or hands
  it to a function that does) is inferred to take it, and from source its callers adapt; a program's
  call of an object can't, and both would release the string. `velt cache hooks` refuses such a hook
  by name (`prebuilt_crossing.rs` `keeps_no_argument`): it gives what it calls a `clone()`.
- **The writer itself.** Behind those hooks, std's writer on a native target is a prebuilt
  module of its own (std/lang/hooks/out_native.velt, its entries `out_write_str` and the rest in
  velt_common `std_hooks/stdout_hooks.rs`): its buffers, lock and counts are its private
  modules' (stdout_buffer.velt, stdout_shared.velt, stdout_block.velt, `#stdout-os`' and `#out-libc`'s), and stdout.velt's hooks reach
  it through out_hooked.velt's `hookCall`s alone. Every program has stdout.velt's few lines; a
  build that links the writer's object neither loads nor compiles the writer, which otherwise
  every program would, and the program defines the object's thread-local values as for any
  object. The writer reads no state of std's outside them: `errno` in place, not velt/os/rt's
  slot; whether stdout is a terminal from the OS, kept in its own atomic, not velt/process/tty's
  cache; and the OS's clock, not `#clock`, whose buffer is a thread-local value (the exit flush's
  wait for its lock is timed).
- **The executor** (`prebuilt::EXECUTOR`, #3905, #5249): one object serves the executor in Velt's
  modules, which share its state (`prebuilt::object_of`). It takes some 24,000 lines of std out of
  an async program's check and compile. Natively only debug builds link it
  (`prebuilt::executor_object`): a release build compiles the executor in, whose code inlines it.
  The blocks of module state and the writer have objects of their own there, which programs without
  the executor link too, so the executor's object calls their entry points
  (`prebuilt::calls_objects`) and a program that links it links them. Its private modules are
  imported by some std modules outside them (`AbortSignal`'s, the sockets', child processes'). On
  WebAssembly a program that loads one loads the executor too and calls none of the object;
  natively it calls the object's entries.
  The object is compiled as a release build: the executor of a debug program runs without the
  checks a debug build of std has (its cell checks are lowered in the program and still run,
  through the object's hooks). A build that may link it lowers the same whether it finds it or
  not (`LowerOptions::executor_object`): the executor's hooks track no caller, and
  `performance.now()`'s origin, the environment's lock and the off-task hub's link are process
  statics under their symbols (`prebuilt::shares_static`), which stay the program's internal
  statics in every other build. On arm64 Windows, whose debug backend shares no thread-local
  storage, it is a miss.
- **Entries** (`prebuilt.rs` "Entries", #5249): the executor's native object also defines std's
  plain functions, so a server's debug build leaves out most of the std code it reaches. Of the
  modules in `std_hooks/entry_modules.rs`, every free function that crosses as a hook does, throws
  nothing and is neither generic nor `async` is an entry. Sema takes a live one as a stub, its
  body never checked (`velt_sema` `entries.rs`), and lowering declares it like any imported
  function: calls, function values and `fnAddress` name the object's. The rest of its module is
  compiled into the program and works on the same state: the words of static atomics go by
  symbols the program defines (`velt_word_<id>`), as thread-local values do. A function stays out
  when a second copy of what it uses would differ from the program's (`prebuilt_entries.rs`):
  a word holding a reference (whose class the program lays out), an object of a class kept at an
  address (`slotPut`), a function std tells by its address that is no entry, a symbol, `async` code,
  the catch of a panic. A program that holds the state of an object the executor's calls (std's
  writer's), or asks for the pauses of std's own tests (`prebuilt::TESTS_ONLY`), calls none of it. A constant initialized
  through an entry is decided by the function's real body (`entries::keep`). The world of the
  object is the general program's: every fact (`stdUsed`) its code reads is on; the facts it notes
  hold for the program that calls it (`fact:` entries of the manifest). It comes in two versions in
  one file (`std_cache/prebuilt_pair.rs`): with cleanup pads, for a program that catches panics,
  and without, for any other, which the pads would make link the unwinder (#5514). A program needs
  a small part of it, so each function has a section of its own and its code is made for size
  (`velt_codegen_llvm::emit_parts_object`); a debug link drops what the program doesn't call.
- **Pinned.** Once sema has called the entry points the build must link the object, so a build
  hard-links (or copies) the object it finds into a temporary directory it holds until it is done;
  another build's garbage collection or `velt clean --cache` cannot fail it. An object that
  cannot be pinned is a miss.
- **Filled** by `velt cache warm`, which compiles every prebuilt module's object for the default
  CPU where the toolchain has none, and by `VELT_PREBUILT_HOOKS=fill` after a build that missed.
  Of several builds at once one makes an object, and the others go on without it (`prebuilt_fill.rs`).
  `VELT_PREBUILT_HOOKS=0` turns prebuilt objects off. `velt cache warm --all` also fills the objects
  of `--release --cpu native` and those WebAssembly builds link (below), for wasm32-wasip1 and
  wasm32-unknown-unknown; a build that misses one compiles the module's code into the program.
- **WebAssembly** links the objects of every prebuilt module as native builds do, compiled for
  its target, except module_blocks.velt's: the executor's object serves it there, in debug and
  release builds alike, so that a program holds one copy of the executor's state and of the blocks of module state. The other
  objects call the program's writer and end of a panic (`prebuilt::calls_out`), which the
  program exports as natively; so does the executor's, as the writer is std's with its buffers
  on both WebAssembly targets (out_hooked_wasi.velt: what one thread leaves of it, its idle and
  bounded flushes through `flushForExit`; a JS host's writes are the glue's, out_js.velt).
- **Under `velt dev`** (`prebuilt_jit.rs`): the JIT looks the objects up as a debug build does and
  links them into two shared libraries per std state, stored in the build cache, which the host opens and the
  program calls into; the libraries call the mimalloc inside `velt`, which exports `mi_*`.
  - A module of whose object a running program holds something (`held` lines: state of its own, or a
    function whose address it gives away), or that shares a thread-local value with one, is in the
    library of the *lasting* modules (`prebuilt_lasting.rs`): the executor, stdout's writer, the slow path
    of a mutex, the blocks of module state. A process takes it with its first check or never, so there is one copy of that
    state for all versions of a program. A save that edits one of these std files restarts the program.
  - The others are in the library a reload may replace.

  A start that finds no library links it in the background and compiles the modules in, so no
  start waits for a linker; the next start opens it, or for the second kind the next reload. The objects are
  looked for beside the parse of the program (`prebuilt_ahead.rs`). Their std
  files are watched. Anything that fails compiles the modules in (`-v` says why).
- **Carried by the toolchain.** A cached object's key names the machine (the compiler
  executable's size and time, the absolute std root, each file's size and time), so it cannot be
  handed to another one, and a build before the warm-up, without clang, in CI or with the cache
  off compiled the module into the program. A release therefore carries the objects for each
  target's default CPU in `lib/hooks/<target>` (`std_cache/shipped.rs`), made when it is packaged
  (`velt cache hooks`, from `scripts/package.*`). Their manifest names nothing of a machine: the
  compiler's version line, the target, and each std file as its content hash and its path below
  the std root. An installed `velt` that finds no object in the cache takes the toolchain's when
  the version line is its own and every listed file hashes as recorded, which is what keeps it
  from linking an object against std sources that were edited. It links the toolchain's file in
  place, with the cache on or off, and the first build makes the hash check (each std file read and
  hashed once per process however many manifests list it) and records in the cache the sizes and
  times that checked out, which later builds compare (with the cache off, every build hashes): a copy in the cache cost a first build
  more than the check saves the builds after it. A `--cpu native` release build still needs the
  cache's own object.

## Compilation

**VIR.** A served function becomes a `Function` with `Linkage::Import` (vir.rs invariant 11):
defined elsewhere, never emitted, treated by passes like `Export`. A pass may change a function's
signature or parameter attributes, or assume facts about its callers, only for an `Internal`
function. Before optimization, each served function becomes an `Import` and the program's
functions its object may call become `Export`, so velt_opt takes no facts about them from the
program's calls. After optimization the program links the objects of the declarations it still
calls (the optimizer drops a declaration nothing calls, as it would have dropped the function),
closed over what those objects call.

**Objects.** A miss under `VELT_STD_OBJECT=1` is compiled on its own, with unknown callers, in a
program of its own (itself, the functions it may inline, declarations of what they call, the
statics they name), and stored in the build cache (`velt_build_cache`, kind `stdfn`, a file
entry). If a function cannot be compiled on its own, the build optimizes the program as it was,
without the cache: the cache costs speed, never correctness. A build compiles its misses only when
they come to 1,000 statements or more, because each costs a clang process; below that they stay in
the program this time, and a larger build or the warm-up stores them.

**Linking.** The build stamp records the objects a build linked, and the fast path links them
again. The link reads them through hard links (or copies) named like object files,
`<program>.std/<n>.o`, so MSVC's linker, which reads a name without an extension as `<name>.obj`,
takes them too, and a build keeps linking what it was built with whatever the cache's garbage
collection does. Builds of one output take turns on `<program>.std.lock`
(`std_cache/turn.rs`), since each replaces that directory; a build that has to wait says so. On
Windows a debug link passes the objects through a response file once their paths no longer fit a
command line.

**Calling convention.** Both backends give every VIR function the target's C convention on
scalar-only signatures, so a Cranelift debug program calls an LLVM-built object directly.

## Runtime cost

A served function is compiled without its callers' facts: its object cannot see constant
arguments a program would fold into it, which is why `NEVER_SERVED` exists, and in a debug build
std's code runs optimized instead of unoptimized. A release build
with `VELT_STD_OBJECT=noinline` serves only functions the optimizer never inlines, so the program's
own code is unchanged. At compile time, a hit removes the function's code generation; a debug miss
costs nothing extra, and a release build starts no clang for a miss.

## Alternatives considered

**One object for all of std.** Building every non-generic std function into one object, in a
world that loads all of std, links only a fraction of the std code programs compile: whole-program
facts, above all which types are counted, differ between that world and a program, and adopting
the world's facts would box `f64[]` and `u8[]` in every program. Fixing class ids and headers in
tables for every program would only partly align them. Cached one by one, keyed by their code,
std functions serve most of it, and what a program links is exactly what it would have compiled.

**Incremental compilation of all code.** Caching every function's object under a hash of its VIR,
for user code too, is more general, but each function becomes its own object and the cache churns
with every edit. Std is the part that does not change between builds.

**ThinLTO summaries or LLVM bitcode.** Only the LLVM backend could use them, and each link runs
LLVM's optimizer on the imported code: the code-generation time comes back at link time.

**Keeping a Rust copy.** Compiling std's hot parts in Rust means calls the program cannot inline
and a second implementation to keep in step.

## Limitations

- Cached objects carry no line information, so release builds with `-g` do not use the cache.
- `velt dev`'s JIT host compiles std in the program, but for the prebuilt hook modules, which it calls in
  shared libraries: it resolves symbols from a table and cannot load an object file.

## Not yet implemented

- **Prebuilt objects in the toolchain.** Release packages and target packs carry std objects for
  the default CPU, as .NET's ReadyToRun images do, so a first build links optimized std code
  without `velt cache warm` and without clang.
- **The JIT host keeping std compiled** across reloads.
