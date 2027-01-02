# Fast dev loop and hot reload (`velt dev`)

Status: implemented.

## Summary

User documentation: [`velt dev`](https://veltlang.com/docs/tooling/dev/).

`velt dev` makes building an application in Velt feel like Node with `--watch` or Vite: save a
file, and the running backend reflects the change in well under a second, usually without
losing its in-memory state or its open connections, like Dart/Flutter hot reload. A supervisor
watches the sources and owns the listening sockets; a host process JIT-compiles the program
with Cranelift and, on each save, swaps the changed functions into the running program or
restarts it when live data could meet code built for another shape of it. Everything here is
dev-only: `velt build` and `velt run` output does not change.

## Motivation

The compiler is rarely the slow part of an edit-run cycle; producing and launching a new
executable is. `velt run` links every build with the system linker and the runtime library, and
on macOS every new executable pays the operating system's first-launch check (hundreds of
milliseconds, more under load). Restarting also drops every connection and all in-memory state,
which for a server under development means re-creating sessions, caches and test data after
every save.

## Design

The design is layered in phases; each is useful on its own, and the next builds on it.

### Phase 0: the macOS setting

Terminals listed under System Settings → Privacy & Security → Developer Tools skip the
first-launch check for programs they start. This is documented in
[Platforms](https://veltlang.com/docs/tooling/platforms/#macos-notes), and `velt doctor` reports
how long a new executable takes to start (`packages/velt-cli/src/tools/hello.velt`).

### Phase 1: watch, rebuild, restart, keep sockets open

`velt dev [<file>]` builds and runs like `velt run`, then stays up as a **supervisor**:

- It **watches** the files the loader actually read (plus `package.velt`, those of the packages that can be edited here, and the lockfile), not a
  directory glob, so imports into std or path dependencies are covered. A new source file
  (`.velt`, `.ts`, `.tsx`) in one of their directories counts too: it may be the module a failed
  build was missing. Changes come from OS notifications (the `notify` crate, each checked against
  the file's modification time and length, and its text against the hash of what the last build
  read: one saved with the same text is no change), or from polling every 10 ms where
  notifications are unavailable or `VELT_DEV_POLL=1`. A change that replaces the program is
  reported once the files have been quiet for 30 ms (`watch::SETTLE`), so an editor's
  write-rename-touch sequence triggers one rebuild; one for a hot swap after 2 ms
  (`watch::FIRST`), as the host makes sure of what it read (`crates/veltc/src/dev/watch/`).
- It **rebuilds while the old version keeps serving.** On a compile error it prints the
  diagnostics and keeps the old program; on success it replaces it.
- **Socket handover**: the supervisor owns the listening sockets, so a restart never refuses a
  connection; requests arriving during the swap wait in the kernel backlog. Ports are known only
  at run time, so the runtime asks the supervisor for them over a channel named by
  `VELT_DEV_SOCKET` (a Unix socket carrying the listener with `SCM_RIGHTS`; on Windows a named
  pipe carrying `WSADuplicateSocketW` records). The supervisor binds on the first request and
  returns the same socket to every later process (`crates/veltc/src/dev/handover/`). Each listener a
  program has open is a socket of its own, as without `velt dev`; after a restart they go by the order they
  are opened in (std/net/fd_handed.velt).
- The old process gets a stop request, drains in-flight requests, and is killed after a grace
  period of 1.5 s (`VELT_DEV_STOP_GRACE_MS` overrides it). Interrupting the supervisor (Ctrl-C,
  SIGTERM, SIGHUP; console events on Windows) stops the program the same way and waits for it
  before exiting. In JIT mode it doesn't wait for a version that is being built; in `--exe` mode it does.

The same supervisor serves `velt test --watch`.

### Phase 2: JIT dev backend (no link, no new executable)

The supervisor starts a **host** child, `velt dev --host` (the same `velt` binary, so the
operating system checks it only once). The host compiles the program to VIR, JIT-compiles it with
Cranelift (the object and JIT backends share one module builder), and calls the program's entry
point directly.

- The program takes mimalloc's functions (std's heap hooks allocate with `velt`'s own global
  allocator) and the words of std's process statics from `velt`, through a symbol table
  registered with the JIT (veltc `dev/process_statics.rs`). Everything else it calls is std code
  compiled with it, or the C library's.
- The host is a separate process rather than the supervisor itself because runtime panics and
  `exit` end the process, the executor in Velt is process-global with no shutdown, and there are
  process-wide statics (allocator, stdout buffers, panic hook). A crash ends only the host, and
  the supervisor starts a new one on the next save. A host that faults says where on stderr
  before it dies: on Unix one line for a `SIGSEGV` or a `SIGBUS` (macOS's signal for a write to
  a protected page) with the address touched, the instruction, the thread and the step of the
  reload it was in (`dev/fault_unix.rs`); on Windows x64 an access violation with registers
  and the stack (`dev/fault.rs`).
- Each version registers its unwind information with the system, so debuggers and backtraces
  walk through JIT frames: `RtlAddFunctionTable` on Windows x64 (`unwind/jit_windows.rs`), DWARF
  CFI through `__register_frame` on macOS and Linux (`unwind/jit_systemv.rs`). Line tables reach
  GDB and LLDB through the GDB JIT interface, an in-memory ELF image per version
  (`debug_info::jit`), so breakpoints on `.velt` lines stop in JIT code.
- JIT code is not position independent. Each module (each loaded version) allocates its code and
  data from one contiguous arena, so references inside it fit 32-bit PC-relative relocations.
  References to anything outside it (the runtime, C library functions, earlier versions) use
  absolute 64-bit addresses, because the host's own code can be gigabytes away.

### Phase 3: hot swap while the program runs (state survives)

The host keeps running and replaces changed code in place. In-memory data, open connections,
caches and running tasks survive.

**A slot per function, plus trampolines.** cranelift-jit has no hot-swap mode, so Velt provides
its own: each reloadable function key gets a slot (an atomic code pointer in host memory) and a
small per-architecture trampoline that jumps through it. In dev builds every reference to an
**entry point** resolves to its trampoline: direct calls and function addresses (vtable slots,
closure code pointers, function values). Each reload JIT-compiles the changed functions into a
new module and stores the new code pointers into the slots. Old code is never freed during a
session; after 200 swaps, once they keep 128 MB between them, the host restarts to reclaim it.

**Calls from an earlier version.** A caller waiting at a save can still pass `-1` after the
only call in the source has changed to pass `4`. For each function, the optimizer keeps the
range of arguments its callers could pass and widens it with the calls in the new version
(`velt_opt::DevParams`). Once unknown, an argument stays unknown. Only a version that runs
changes the ranges used for the next save.

The host fills new slots first. Existing functions that must accept more values come next,
callees before callers, including calls through new helpers. Until the other slots change,
their old bodies still make their old calls. A recursive call reaches its own new slot.
If two slots that must accept more values need each other first, or if the module state
descriptor must change too, the host restarts the program.

**What counts as the same type.** A definition both versions have is compared by what the source
says of it (velt_vir `lower/boxing/shapes.rs`): a class's, `struct`'s or interface's fields with
their names and types, in order, its base and its table's slots; an enum's members and their values;
a function's parameter, result and error types, and who keeps each argument; the type of a
module-level `let`. A named type inside another is compared once, at its own definition. The compiled
layouts are not enough: an object is a pointer whatever its class and an array three words whatever
its elements, so new code would read a `Count` as a `Text`. A save that changes who keeps an argument
restarts the program, even when only a function body changed.

**Who keeps an argument in an edited file.** In a file that is edited while the program runs, a function never takes
an argument over (velt_vir `lower/param_attrs/lent.rs`): the caller releases it after the call, and a function whose body
keeps it takes a share of its own when it is called. So the first `list.push(p)` changes nothing for its callers, and is
swapped in. It costs a count up and down for each call. These arguments are taken as in a build, and the first line that
keeps one restarts the program:
- a string, or what may be one: `s += t` grows a string in place only while nobody else has a share of it;
- what can't be shared (a lock, a C struct);
- a function value, and a param of a generic type.

What a build refuses, `velt dev` refuses too.

**Argument modes of declarations.** The comparison is by the symbol of
each function that got code. A declaration alone can have provisional argument modes. If a
name goes away and returns, a caller from before it went away may still reach its slot or use
its values. The host keeps the earlier signature, fields, captures and counting choices by name.
Removing the same name again adds no copy. A restart clears this history.
A new method, class or function and
another default value change no type. When in doubt it restarts: that
is always right, a swap is only faster.

A method has a slot in its class's table only where a loaded class overrides it. Std's classes would so have
another table with each std module that extends them (`TextEncoder` brings in the views of bytes, which extend
`ViewBytes`), though the program says nothing of them. Under `velt dev` they have the slots for all of std's
overrides from the start (velt_sema `collect/std_slots.rs`, a list its test compares with std). A built program
has the slots it needs alone.

**One table per type.** What an `any` or an interface value holds is told by the address of its
type's table, and a value one version's code made reaches another's: a request that waited during
the edit calls new code, and new code's result goes back to it. So a version doesn't define a table
the session has already, by contents (`Canon::static_fingerprint`): it imports that one
(`DevSession::tables`). Two tables of one program with the same contents are told apart by nothing
a later version could use, so those are not shared. An edit that changes the table of a type both
versions have restarts, as no code would take the values of both (#5220). A static that names glue and whose
address means nothing (`StaticData::address_free`) is no type's table: the text and the counts by which
a closure is asked about when a task gets it (`glue/closure_left.rs`) belong to the code that names
them, and are swapped in with it.

**Continuations are pinned to the version that created their state.** An async function's
`poll`/`drop` functions depend on its state layout, which comes from liveness analysis, so almost
any edit to the body changes it; and a parent state machine embeds the states of the children it
awaits directly. So `poll`/`drop` never go through trampolines: a future records its version's
`poll`/`drop` in its header when it is created, and a parent's `poll` calls the child `poll` of
its own version. Changing a child therefore recompiles the parents that embed it. After a save,
**new** calls (new requests, newly spawned tasks) run the new code, and futures already in flight
finish on the old code: the right behavior for a server.

**Which edits hot-swap.** The host has the old and new VIR in memory and compares them per function
key. It restarts when a type changed whose values may be alive ("What counts as the same type"), a
function's signature changed (old frames would call the new
code with the old ABI), `main`'s already-executed part changed, a key that live data may still
reference disappeared (a closure's counts its values: decision 6), a closure has the number of another, an ambiguous key changed, or a value would be
represented differently (a class one version counts and the other does not, closures that gain or
lose an identity). Everything else swaps: function bodies, handler logic, new functions and types,
string and constant changes, and async bodies (through pinning). Module state is kept, but for the
values whose initializers changed, which are made again (decision 2).

**Stable function keys.** A function's key does not depend on compilation order: generic
instances spell out their type arguments (`sum<i64>`), glue is keyed by its type's name, and
closures are `<fn>::{closure#N}`, which each keeps over the versions (below).
A type is spelled by what it is made of, never by a number a check gave it, and a larger part of it
that is mentioned again is written once: `{ p: #0={ … }; q: #0 }` (velt_vir
`lower/type_spelling.rs`).

### Phase 4: a warm front end

The host is long-lived, so it can keep the work of the previous build instead of running the
whole front end again on every save. An edit of function bodies alone is checked, lowered and
optimized from the running version's kept state; see [the warm front end](dev-warm-front-end.md).

## Decisions

1. **Stable function keys**: symbols never depend on type-interning order.
2. **Module state is kept; a value whose initializer changed is made again.** Module-level `let`s
   live in a process-wide block the runtime keys by the address of the program's module
   descriptor. A version whose module state has the same key as the running one (the descriptor's
   contents: size, slot names, init and drop functions, and the fingerprints of those functions,
   which spell the layout) uses the running block, so swapped-in code reads and writes the live
   values. In `velt dev` each slot's initializer is a function of its own (`velt_vir::SLOT_INIT`).
   When some of them changed, the version gets a descriptor of its own, which takes the running
   block over: at the first access through it, under the module lock, the changed initializers run
   and store over the old values (std/lang/hooks/module_blocks.velt `takeOver`,
   `crates/velt_codegen_cl/src/dev/refresh.rs`). With them run the initializers whose values were
   made of a changed one: that read it, themselves or in a function they called, or ran a function
   that names an edited constant, type or class. Not those that only made a closure that will read
   it (a component stays the one it is when a style changes), and not those that ran a function the save
   edited: that value was made by the old one, as every other object in the program.
   - They run only once every function of the version is in place. A reload stores the functions one
     after the other, and the running program may reach the new descriptor through the first of them:
     an initializer that ran then would call an old function, and nothing would make its value again.
     So the first access through a new descriptor calls the host, which comes back after the last
     store (`refresh.rs` `Told`), and every later access is as before. The reload's thread does nothing
     but the stores meanwhile. `VELT_DEV_SWAP_PAUSE=20` makes it wait 20 ms after each, for tests
     (`crates/veltc/tests/reload_in_place.rs`).
   - Which values an initializer read and which functions it ran, the program notes itself while
     the initializer runs (`crates/velt_codegen_cl/src/dev/notes.rs`): every function a session
     compiles asks one word when it starts, which is 0 when no initializer runs. Only the
     session's code has this; `velt run` and `velt build` compile without it. Nothing else could
     say: a search from the initializer through everything it may call reaches, through its calls
     of function values, most of a large program. An initializer that has not come to its end, and
     one that started a promise or a task, which may read more later, counts as having read
     everything, and so do all once the list is full (1.5 million notes): they run again when a
     value or a constant is edited.
   - What changed is asked of the source, not of the compiled code alone (veltc
     `dev/edits/touched.rs`): the definitions whose text differs, those that name one of them, in
     turn, and the functions that name one of all these. A parameter's default is compiled into
     the callers that leave it out, so an edited one, or one that names an edited constant, counts for
     them: `const D = rep()` is made again when `function rep(n = 3)` becomes `rep(n = 4)`, though not
     when `rep`'s body changes. An initializer runs again when its code or
     that of a function it ran differs *and* is among them. Code differs for other reasons: a save
     that brings in more of std, or tells the compiler more of a function's callers, compiles the
     same source otherwise, std's own functions among them, and running the initializers again
     for that would throw away what the program has put in its values since.
   - A function that differs only in how it reaches std's hooks, in the program or in the hook
     library (veltc `prebuilt_jit.rs`), makes the values it made before and starts nothing again
     (`FunctionFacts::makes`): the reload that takes the library compiles many of std's again.
     Code that calls a hook may differ by more, as such a call can't unwind through the library's
     entry; where that would restart the program (`main` is such code), the reload is built again
     without the library, which the next start takes (`prebuilt_jit.rs` `decline`).
   - What an initializer did outside its value, it does again (a second registration in another
     module's list, a second connection), when it runs again; the others do nothing. An imported
     module's top-level statements that would run again restart the program (`top-level statements
     would run again`).
   - One that throws is reported (`Uncaught …`) and leaves its slot as it is; the next version
     runs it again. A fault that no `catch` could take, as an index out of bounds, ends the program,
     as anywhere.
   - A constant without a slot, evaluated at each use, is a function of its own in a program for
     `velt dev` where it makes an object or calls something (`crates/velt_vir/src/lower/constant_fn.rs`):
     an edit changes that function, and none that uses the constant, so that `main`'s loop
     shows it too. A literal is written where it is used, and `main` using an edited one restarts.
   - A module-level `let` whose initializer reads a value that is made again starts again too, also
     when the program has assigned it since.
   - Not one that top-level statements changed: `w += 1;`, inside an `if` or a loop too, or a call of its method for
     what that does (`routes.push(home);`, `app.get(a).get(b);`). They ran at the start and won't again, so the program restarts, which
     runs them all in order (veltc `dev/edits/written.rs`, by the source). What a function did to a variable is
     the program's state, though a top-level statement called it, and so is what `main()` did, which runs once as
     they do: `function main() { all.push(9); }` is not seen, nor is a change through another name of the value
     (`const it = all; it.push(1);`), or by a call whose value is taken (`const n = all.push(1);`).
   - A replaced value is not dropped: code that runs since before the save may hold it uncounted,
     as nothing assigns a module `const`. So that this is bounded, a save that would replace one
     when the process has grown by 512 MB since the first was replaced restarts it (`reclaiming the
     memory of replaced module-level values`). Not with `VELT_DEV_VERIFY=1`, whose cold builds
     take more than that.

   A module-level variable more, one fewer or one renamed leaves the others where they are (velt_sema
   `closure_names/slots.rs`), and a block has room at its end: the descriptor's size under `velt dev` is the next
   multiple of 4096 with at least 1 KB to spare. So such a version takes the running block over as well
   (`facts.rs` `ModuleState::takes`), with the same values in it, and runs the initializers of the variables that are
   new. What stood in the place of one that is gone stays there, as code that runs may hold it. An initializer that
   runs for the first time and throws leaves its variable without a value, which no code may read: the program
   stands still there (`takeOver`), and is restarted as for old code that stays (decision 6): `` `pair` threw when it
   was made for the first time ``. So may an initializer that could throw be swapped in, as
   `component<Props>(…)` is in most programs. Under `velt dev --control`, where nobody restarts it behind, one that
   may throw restarts at once. It restarts where a
   worker may have a copy of the block, where there is no room (`module state gained a slot`), and where a slot's type changes (`the type of a module state slot changed`); one in the root
   file is initialized by `main`, which ran (`main changed (it already ran)`); see
   [the Reference](https://veltlang.com/docs/reference/variables/#module-state).
   In a program whose workers have copies of the block (velt/task `installOnWorkers`) an initializer that would run again
   restarts it too (`` `made` would be made again, and workers have copies of it ``), and so does another set of
   variables (`workers have copies of the module state that the edit changes`): the copies stay as they are.
   State in `shared(...)` or in class instances owned by `main` or handlers carries over. So do a
   static atomic (`const X = new Atomic<T>(literal)`, not module state) and a `ThreadLocal`'s
   key: the session owns one word or key per constant, named by its qualified name and type,
   which every version imports (`crates/velt_codegen_cl/src/dev/mod.rs`); an edit changing the
   type gets a new one.
3. **Runtime rule: no cached code pointers.** Only vtables (through relocations) and future
   headers store code addresses, and runtime APIs that take callbacks keep them replaceable the
   same way ([rt_abi_async.md §13.5](../contracts/rt_abi_async.md)).
4. **Futures stay pinned to their version**: the future header holds the `poll`/`drop` of the
   version that created it.
5. **Handler state survives**: closure environments (such as `shared` counters) carry over a hot
   swap when the environment layout is unchanged, the common case.
6. **Old code never runs on without a word.** A closure that captures something else than before, or that
   is gone, is swapped too: values made before keep their environment and their code, new ones get the
   new. The program counts the values of each of its closures (velt_vir `lower/closure/living.rs`: one
   word per closure, more where an environment is made or copied, less where its memory is given back;
   only in code for `velt dev`). The body of an async or generator closure goes on without the value it
   was called by, so each of its states counts too, until it is finished. When no old one is left a
   second after the swap (a page drawn again makes its handlers anew), nothing is said. While some are,
   `velt dev` says which closure it is and makes the restart ready beside the running program (veltc
   `dev/swap/stale.rs`, `dev/restart_behind.rs`), as if the save had restarted it; if the last old one
   ends first, that is given up. A save in between gives it up too, and the old ones of all versions
   count from then on, each with its second from the swap that left it. The count never says too few:
   what is not given back in the way of all others counts for good. A closure that is taken out and put
   back is another one, with a number that no version has used. A function that is gone and captures
   nothing has no environment, so how many values of it live isn't known. Whether its old code still runs is
   seen: a value calls it through its trampoline, and a second after the swap the slots of those that are gone
   lead to a stub that notes a call and goes on to the old code (velt_codegen_cl `dev/gone.rs`). The first one
   noted is said, by the function and its file, and the restart made ready as above; until there is one nothing
   is said, and no other function's slot is touched. Code that runs at the save and goes on without a call can't
   be seen so: where a function that is gone waits (an async one, a generator), or calls something in a loop,
   the save restarts at once. So it does under `velt dev --control`, where the editor says when to restart.

## Compilation

**Stable keys** (`crates/velt_vir/src/lower/keys.rs`): a function's key is its symbol, and no
symbol contains a type-table index. Generic instances append the type arguments as written
(`sum<i64>` demangles back); glue names its type the same way; closures are
`<fn>::{closure#N}`; a repeated symbol gets `$dup<n>`, and such keys are "ambiguous". A unit test
lowers the same program with a shifted type table and gets the same symbols.

**Naming policy, not a lowering hook.** The Cranelift module builder takes a naming policy. A dev
version declares, per function, a *reference* (what calls and function constants resolve to) and
optionally *code* to define:

- **Entry points** (everything not pinned): the reference is the key's trampoline, defined by the
  first version that has the key; the code is `<key>$impl`. Trampolines hold the absolute address
  of their slot, so they need no relocation and can be any distance away:
  `movabs r11, slot; jmp [r11]` on x86_64 (13 bytes), `ldr x16, lit; ldr x16, [x16]; br x16`
  plus a literal on aarch64 (24 bytes) (`crates/velt_codegen_cl/src/dev/trampoline.rs`).
- **Pinned** functions (async `$poll` and `$drop`, the others a generator's table names, `$return`
  and `$close` among them, the value wrappers' `$value_poll` and
  `$value_drop`, and the `Promise.all`/`allSettled` glue;
  `crates/velt_codegen_cl/src/dev/roles.rs`): the reference is the code itself; a later version
  that does not recompile one imports the newest address.

**Classification** (`crates/velt_codegen_cl/src/dev/classify.rs`; the fingerprint is
`velt_vir::fingerprint`, `Mode::HotReload`): each function key gets a 128-bit fingerprint of its
code that does not depend on ids (async state aggregates are fingerprinted by name, so code
embedding a child's state is recompiled through its reference to the child's pinned `poll` instead).
A text that says where in the source something is (`StaticData::position`: the place an index error
names, say) counts as a text and not by what it says, so an edit that only moves a function's lines
leaves its code alone, `main`'s too. The code reads such a text through an object of its own, which a
version of `velt dev` makes writable, and the swap writes the moved places into the objects of the
running code (`dev/positions.rs`): its messages name the lines the source has now.
Before classification, the `veltc` host compares lowering's counted types and the weak and proxy
sets, and the types, it records for this comparison (`CountedSeed::representation_change`: `class
Node is now counted`, `the identity of function values changed`). Then the restart rules run in
order, each with its message:

| Rule | Message |
|---|---|
| an ambiguous key changed | `` `k` has an ambiguous name `` |
| a field's type, its place or a member changed | `the type of Holder.part changed`, `the fields of Holder changed` |
| a layout name lost a structure and gained another | `Point gained a field` |
| the table of a type changed (its entries, or its class's number) | `the table of Point changed` |
| the module state's layout changed | `module state gained a slot` |
| the signature of a function whose address live data may hold changed | `the signature of greet changed` |
| one of `main`'s keys changed | `main changed (it already ran)` |
| a key of the program's own whose address was taken disappeared, or is used no more (a warm version keeps it), and its code may run on without a call (decision 6) | `f was removed, but live values may still call it` |
| a function, a layout or a type's table that earlier versions had is there again, and otherwise | as of one that changed |
| a closure's code is now what another one's of its function was (the names below were not kept) | `closures in main were added or reordered` |

**Functions called otherwise.** Old and new code share a function's slot, so one that takes or returns other
machine values can't be put behind it: a frame that still runs calls it the old way. That a function may
throw doesn't always show in the machine values: a text or an object comes back where a pointer says, with or
without the tag of an error in front. So the signature holds the size of what each pointer leads to, which the tag
makes larger (`facts::signature`; not for an async function's step, which only gets frames of its own version). A
promise's result has the same two forms, and is read by whoever holds the promise, for as long as anyone holds it. So
the form is part of an async function's signature as well (`facts::result_form`), and where it changes the program
restarts, unless the function's state only ever lies in its caller's. A function that is only
called by name gets a slot of its own in the version that changes it, with all its callers compiled again; the
old slot keeps the old code (`Left::resigned`). A frame that calls it goes on with that code, which is right for a call
that ends. A loop may never end, and no later edit of the function would show in it; so where any version so far
calls the function by name in a loop (`rounds.rs`, an async function's and a generator's steps included), the
program restarts, and says so. Where an earlier version took its address a value may call it,
and the program restarts.

**Code nobody uses any more.** What an edit leaves of std's functions, or of those the compiler makes for a type of
std's or a built-in one, without a use (the clone of an `Error`, once no `throw` is left) needs no restart: values made before still
call it, and it stays as the old code of a changed function does, until 200 swaps keep 128 MB. A function of
the program's own restarts, as a handler that was taken out would go on being called with no word; so does what is
made for a type of the program's own, as values of the type before the edit would live on. By name the
session remembers how each that is gone was called and laid out (`velt_codegen_cl/src/dev/left.rs`): where the
name comes back otherwise, old values would meet the new, and the program restarts. `velt dev -v` says how many
such functions there are.

Otherwise the changed and new keys are compiled, plus every function that refers to a recompiled
pinned function, plus the functions the module state's block is reached through when an
initializer runs again (decision 2).

**Closures keep their numbers.** A new version's closures are numbered in the order of the source by
the check, and renamed before it is lowered (velt_sema `closure_names.rs`): one with the text and the
captures of one the version before had takes that one's number, wherever it is now; one declared by
the same name (`const tick = () => …`, the only one of that name in the function) is that one, edited;
and so is one that is the only closure edited, added or taken out between the same two neighbours
directly in the same closure (an edit of a handler is one of the closure around it as well, and each
is told where it stands). Any other gets a number no version has used in that function, and so does one
that captures something else than before, or holds it otherwise: its environment has another layout. So a closure
written before others leaves them alone, and a value made before runs its own code. One taken out leaves
the values made of it with their old code (decision 6), and one that may be either of two counts as taken
out: a handler without a name that is edited in the save that also writes another beside it. The warm
and the cold check of a save are given the same numbers.

**Supervisor and host** ([rt_abi_async.md §13](../contracts/rt_abi_async.md)): after `go`, the
host keeps its build-report connection; on a change the supervisor sends `reload` there, the host
builds on a background thread while the program runs, and answers `swapped <n>`,
`restart <reason>` or `failed`. The request comes at the first notice of a change, so an editor
may still be writing. A version one of whose files holds another text by the time it is built is
not swapped in but built again. A failure or a restart is answered only once every file the build
read has been quiet for 30 ms and holds what was read, and a file that was missing is still not
there, so a half-written or half-renamed file shows no error
(`crates/veltc/src/dev/swap/settled.rs`).

**The host ends with its supervisor**, also when that is killed: on Windows by a job object
(`dev/job.rs`), elsewhere by a thread that asks for the parent's process id five times a second
(`dev/orphan.rs`). The program is asked to end first, as for its next version, and killed after 1 s.
(An executable of `--exe` has no such thread on macOS and Linux.)

**A version handed over** (`crates/veltc/src/dev/handed.rs`). To find out that a save restarts the program the
running host has built the new version: checked, lowered and optimized. It sends it with its answer, and
the supervisor gives it to the next host, which makes machine code of it and starts. So a restart takes
the time of the code alone, not of the front end.

- **What crosses** is a list of named parts: the VIR program (`velt_vir::vir::codec`), its counted types whole
  (`CountedSeed::written`; what a debug build leaves for a later start lacks what versions are compared by),
  the argument ranges the optimizer used, its closures' numbers, std's hook library that it was
  built against or that there is none, every source
  file with a hash of what was read, and what its generators read. No value, address or thread of the
  running program does. The parts come after the identity of the compiler, as it was when the host
  started (`velt` may be replaced while it runs), and a checksum; both are asked before anything is read,
  and the VIR is verified before code is made of it. Whatever doesn't hold: the host builds the version
  itself, and `-v` says why.
- **No file.** The bytes go through the dev channel, and the supervisor gives them only to the process it
  started for them. It keeps them until the next save, so a version that ends in a panic starts again
  from them too. `velt` may be replaced while `velt dev` runs, so a supervisor
  says to each host that it takes versions (`VELT_DEV_TAKES`), and an answer that carries one has a line of
  its own (`hands`): with a `velt` on either side that knows of none, a restart is one that builds.
- **The check behind it** (`dev/swap/behind.rs`). The new host has nothing a reload builds on, so it builds the
  sources once more, cold, while the program runs. That keeps a check as every cold build does. Before
  anything of the running version is touched the two are compared by content
  (`velt_codegen_cl/src/dev/alike.rs`): the code of every function that is reached, with the tables it uses,
  its lines, the counted types, the closures' numbers and the
  hook library. It ends in one of seven ways:
  - the *same*: the next save goes on from it;
  - *other sources* were read: a file was saved meanwhile, and the host tells the supervisor, in case its
    watcher was not there yet, which builds them once until the next save. A program that isn't the same
    counts as this too where one of its files is gone or holds something else by then, or was read by only one of
    the two builds (std's mostly are by none), so that nobody knows whether it changed;
  - *stopped* by a save;
  - *not asked*: the program has changed its directory or the variables the compiler reads, which are the
    ones of its own process. It is asked before the build and after it, as the program runs meanwhile;
    `-v` says so, and the next save is built;
  - *brought to its sources*: where the two differ, the version the sources give, which the check has built, is
    taken in by the swap any save built from nothing goes through, and the next save goes on from it. A kept
    check still has what uses of std needed that were taken out since (classes, cases, an error a function may
    throw), so such a version is seldom a fault. `main` stays as it already ran, and a line says so where the
    sources give another. Another function of the program's own that differed is said, always, to be reported. A save that has come meanwhile goes first, and is built;
  - *runs on*: that swap isn't possible, as values that live would be of two kinds. No function of the program's own
    differs, all types the sources count are counted, types both know are laid out the same (velt_vir
    `CountedSeed::beyond`) and functions both have are called the same (velt_codegen_cl `Whole::is_called_as`). A
    line says so and why, to be reported; the next save is built from nothing;
  - *another program of the same sources*, anything else, or with `VELT_DEV_VERIFY=1` any difference: a fault of the compiler's. That version doesn't run on: the
    supervisor drops it, says so, always, and stops the program before it builds, as that may fail; from
    then on this `velt dev` hands nothing over. Where the supervisor doesn't answer that it heard, the
    program's process ends itself.
- **A save meanwhile.** One that changes only bodies waits for the check, once that has read the sources: the
  rest of it is never longer than another. Any other stops it (`velt_common::stop`, asked between two
  functions) and is built at once; nothing of a stopped check is kept.
- **C code**: the names of the libraries go along, and the new host loads them itself before it takes over, as one
  that builds does. Once they are built and before any is loaded it asks whether the headers that the
  program's constants come from, and what its generators read, are as they were: if not, it builds.
- **Not handed over**: a program that changed its directory or the variables the compiler
  reads, `velt dev --control`, and with `VELT_DEV_HANDS=off`.

**A version kept on disk** (`crates/veltc/src/dev/kept_start.rs`). The version that runs is written for the next
start of `velt dev`, which runs it when nothing changed: the front end's work, most of a start, is not done again.
The bytes are those of a version that is handed over, with each function's body as `Function::pack` keeps it, so
none is read before its code is made; and from there on all is as above, the check behind the program too.

- **When it is written**: behind the program, as soon as a version that this process built runs; after a save once
  nobody has saved for 30 s; and once a version that was handed over is checked. On a thread of its own, which on
  Linux stands back for others.
- **How**: into a file beside its place, which is then renamed. A process that is killed leaves the old file, the
  new one or none. The version has a checksum, and so has what stands before it. A file that isn't whole is
  removed.
- **Where**: in the build cache (`dev-start`), one file for a program, named by its input. All of them take a
  quarter of the cache's limit at most; the oldest go first.
- **When it is run**: its key is this start's (the compiler, std's place and import map, the packages as they are resolved, the options, the directory,
  the `VELT_*` variables but `VELT_DEV_*`, and those a C compiler reads); what the build looked at is as it was
  (where imports were looked for, manifests, lockfiles, the workspace, std's files by size and time, what generators
  and C headers were read: a build's stamp); and every source file holds what was read of it.
- **An edited program is built**, as ever: the version before the edit is never shown.
- **Its warnings** are written with it and said again.
- **Not kept**: a version with std's hooks compiled in while their library is being linked (the next start has it);
  one whose manifest, lockfile or workspace had changed less than 2 s before its start, as after an install (the
  packages may be those from before; the next start's is kept);
  what is not handed over either (above). `VELT_DEV_KEEP=off` keeps none and runs none; `-v` says what was kept, and
  why a version that is there isn't run.

**Code made behind the program** (`crates/velt_codegen_cl/src/dev/late.rs`, `entry_stubs.rs`). A start of a
large program calls about a tenth of its functions. A process that runs a version it didn't build itself (handed
over, or kept on disk) makes the code of those before the program starts, and the others' while it runs.

- **Which ones**: those the last start called. A slot of the version a process starts with points at a stub first,
  which notes the call and puts the function's code there, so only the first call goes through it. The list is
  written beside the version kept on disk, 2 s and 6 s after a start. It only gives an order: it needn't be of the
  same program, and without one all code is made first. The functions no slot stands for (above, "pinned") and
  those that reach the module state always go first. So do std's handlers of signals and faults and the exit's flush of
  standard output, with what they call: they may run anywhere, and must never wait.
- **A call of a function without code** waits: its slot points at a stub that keeps the arguments, asks for the
  function and blocks its thread until it is there. It goes before the others, with up to 256 it names, called or
  as closures. What is new to a program (a click on a page nobody opened) calls hundreds of such functions one
  after the other, so for 50 ms after one nothing else is begun. `-v` says how many calls waited, and the longest.
- **In pieces** of about 40,000 statements, each a module of its own. The first defines all of the program's
  statics, and the others name them by address, so a type has one table, as when all code is made at once.
- **Beside the check of the version**, on one core less than there are. A save needs both; what a reload compares
  with is gathered once all code is there.
- **It can't fail quietly**: where code can't be made the process ends at once with the error (exit code 101),
  without what an exit runs.
- `VELT_DEV_LATE=off` makes all code first.

Where nothing is handed over a restart runs the front end twice, once in the running host to decide, once in
the new one. There the next host may start beside the
running one, ahead of its answer. The running one says before it builds whether one may, and whether
it expects a restart (`dev/ahead.rs`): when the save changed what ran at the program's start, the statements
of `main` or of a script without the code of the functions written there, and more than the bodies of
functions (`edits/runs_once.rs`; the kept check tells the restart of an edit of `main` alone at once). Then
one starts; and, not on Windows, after a reload that restarted, as the same kind of edit likely follows. On
Windows one for every such save made hot swaps about 4× slower, because of process creation and the
on-access scan. The running host decides as ever: on `swapped` or `failed` the one started ahead is killed
before it ran any user code. So is one whose report names a file that holds another text by then, or
whose generators' own files are other ones by then (the code they wrote is no file, and not in the
report otherwise).

A host started ahead starts no process and loads no library until it may go on: a C library's constructor
runs when it is loaded, and what a compiler or a generator started would be left when the host is killed. A
version that needs one of these ends as one that did not build, and is built once more where that
shows. None starts for a program that has C code, where not twice the memory is available that the running
host took at its most or the system doesn't say, or with `VELT_DEV_AHEAD=off`; `-v` says why. On macOS
available are the free and the inactive pages, and nothing while its memory pressure isn't normal.

One started ahead prints nothing about its build (`VELT_DEV_QUIET`; the running host reports the same
build). The supervisor tells its build report from a stale one by the peer's process id (`SO_PEERCRED`,
`LOCAL_PEERPID`, `GetNamedPipeClientProcessId`), and takes no report whose sender the system doesn't name.

**Runtime audit**: the only stored code pointers are vtables and future headers, plus the drop
glue kept with a value in flight (a join's or a spawned task's result), which matches a layout a
swap does not change. Callbacks in std modules are compiled Velt code, never function pointers the
runtime keeps.

**Tests**:
- `VELT_DEV_REASONS=1` prints every reason a save has to restart (`velt dev: restarts, as ...`), where `velt dev` says
  the first alone: to measure what a change of the rules frees. It compares the whole program once more.
- `velt_codegen_cl` `src/tests/hot_swap.rs` (hand-built VIR: old code reaching new code through
  direct calls, function values and a pinned entry; restart reasons; repeated swaps) and
  `src/tests/hot_swap_state.rs` (which module state descriptor swapped code reaches);
- `veltc` `src/dev/swap/tests.rs` (real sources: body, async-body and generic edits swap; layout,
  signature and `main` changes restart); `src/dev/swap/warm_tests/closures.rs` (numbers of closures, also where
  they capture something else) and `src/dev/swap/stale.rs` (when old code asks for a restart); `tests/reload_old_code`
  (the restart behind a swap: made, called off, overtaken by a save; every way a function value ends is counted); `tests/reload_outdated`
  (what `outdated` answers of a setup, a kept function, a helper's and a package's after each kind of save);
- the reload tests in `tests/reload/`, run by `crates/veltc/tests/reload.rs` in JIT and `--exe`
  mode, with a probe asserting that no connection is refused. Each case is a sequence of saves
  with the expected outcome: swaps that keep state (`shared_counter`'s count continues,
  `module_state_kept`; `moved_lines` adds lines above a running `main`), restarts with their reasons (`struct_field`, `signature_change`,
  `closure_captures`, `closure_removed_whole`, `counted_change`, `fn_identity_change`), a fix after a failed build, and
  `in_flight` (a slow request started before the swap answers from the old code while new
  requests get the new code).

Hot swap runs on Windows x64, macOS and Linux (aarch64 and x86_64) from the same code; the
trampoline bytes are unit-tested per architecture. On Windows, each version's unwind table is
aligned to 16 bytes: Windows reads an odd base address's unwind data as a chained entry. JIT
frames on Windows arm64 have no registered unwind information.

## Telling the program

A program that draws only when something changes goes on showing what its old functions drew.
`velt/dev`'s `swaps()` counts the swaps, and `onSwap(wake)` adds a C function of the program
(`CFunction<() => void>`, which can capture nothing and reads no module state) to those called after
each, in the order they were added; what it returns takes it off again. The count and the function
to call are words of std/dev/swaps.velt, static atomics, which the session owns
(`static_atomic_words`): once the functions, the module state and the moved positions of a swap are
in place, the host writes the count and calls the function, on its own thread (`dev/told.rs`). That
one is std's: it calls the program's functions from a list that is never changed, only replaced, so
one added or taken off during the calls counts from the next swap.
A version that compiled nothing doesn't count. Without `velt dev` they are a load and a store.

A library that keeps functions of the program makes them anew after a swap (decision 6), and `outdated(f, since)`
tells it which: `f` was itself made by a version whose closure was left, or the code of `f` made such a closure, at
any depth, that still lives and that a swap after number `since` left (the last one, if left out). It looks at the
two words of the function value. The host keeps a sorted table of addresses (`dev/outdated.rs`), whose own address is
in a static atomic of std/dev/outdated.velt:

- the function that gives back the environments of a closure that was left: an environment names it in its first word;
- every function and closure it was written in (`LeftClosure::within`, as its name has the function alone), with the swap that left it and the word that counts its living values;
- the closures lowering makes to give a function another type. One that holds the function says where, and is asked
  as that function is; one that calls it by name (`mount(App)`, where `App` takes fewer parameters) has the entries of the
  function (`Session::stand_for`).

A table is replaced, never changed or freed, as a thread may be reading it; only a swap that leaves a closure, or
one after it, makes one, and only for a program that uses `outdated`. A program that gave `onSwap` a function has
three seconds instead of one until its old code asks for a restart, as such a library mends itself first.

## A page's script

`velt dev --js src/page.tsx` keeps what a program sends to a browser as current as the program
(`dev/script.rs`). A thread of the supervisor reads the page's modules, writes them as `velt build
--js` does, and does so again after a save of one of them. It shares no work with the program's own
rebuild, so neither waits for the other; a file that both have goes both ways.

The texts are in the folder `VELT_DEV_SCRIPT` names, by `js.json`, which is replaced whole once all it
names is there: `number` (of the newest change), `changes` (`[number, addresses]` of each that brought modules, one
before those that import it), `from` (the changes after this number are in the list), `error`, `entry` and
`files` (address → text; its source map is that name and `.map`). An address is written as a browser asks for it, percent-encoded (`/src/my%20list.tsx`). A folder and not calls, so that it is the
same in JIT and `--exe` mode, and an address, which comes from a network, is looked up in a list and never
opened as a path. A package's module `tiny/list` is at `/@/tiny/list`, where the program has no page of its
own. What the script imports and Velt hasn't (an npm package) keeps its name, and is named once in the output: the
page gives its address in an import map. A module that changed gets a new address, `/src/list.tsx?v=<number>`, and so do all that
import it, directly or by others, as a browser loads one address once. A page is always sent with the
first address of its first file: once that has a newer one, the first gives a module that only exports
what the newest does.

`velt/dev` gives a program all this (std/dev/script.velt): `script(address)` the module, `scriptChange(since)` what
changed after a number, and `onScript(wake)` has a C function called after each change, as `onSwap` does. It
starts a thread that connects to the dev channel and says `watch-script`: `ok`, then the number there is, then one
after each change. Without `velt dev --js` they give null, and nothing is called.

A server asks with the number each page has, as two changes may wake it once: those after it come as one, each module
once, by its newest address. A page is never told "nothing changed" when something did. Numbers begin with
the time `velt dev` started, in milliseconds, so one that an earlier `velt dev` gave is lower than all of this
one's; and the last 100 changes are kept, with the texts a page from after them may ask for. For any other number
the answer is `reload`: the page is loaded again. `error` is of now alone.

A file with a mistake leaves the script as it was, with `error`. The files that the page shares with the
program are checked after the new text is there, by a `velt build --js` in a process of its own that the
next save ends: `error` then says what it found. `velt dev` prints both.

From a save to the new list: 5 to 7 ms for six modules with a debug `velt`; the check took about a second.
From the save to the picture in Chromium, with a page that asks its server every 5 ms: 24 ms, the median of 20.

## Runtime cost

Save to first new response is measured by `bench_save_to_first_response` in
`crates/veltc/tests/reload.rs`; results are in
[bench/reload/RESULTS.md](../../../bench/reload/RESULTS.md). With the cold front end, on an
Apple M4: hot swap 57 ms median, JIT restart 91 ms, `--exe` restart 419 ms. On Windows x64
(i9-12900HK, a shared machine): hot swap 64 ms, JIT restart 378 ms, `--exe` restart 2.6 s; process
creation is the difference. The 30 ms settle delay is part of every figure. Starting a spare host
with the `reload` request after a restart cuts a JIT restart from 107–114 ms to 93–95 ms on Linux
x86_64 and leaves hot swaps unchanged. For a large program the front end dominates a reload,
which the [warm front end](dev-warm-front-end.md) addresses.

Dev builds pay for the trampolines: every call to an entry point is an indirect jump through its
slot. `velt build` and `velt run` never use them.

## Limitations

- The cycle collector's list of types (`Cx::cycle_table`) is the one `main` gave at the start: a type
  that a save adds isn't on it, and a cycle through a value of it is freed only after a restart.
- A cycle through a closure that a save takes out is not collected in the running program, as the new code no
  longer looks into that closure's environment. Such a closure counts as old code in use, so the program restarts.
- Code that is already running keeps running old code: a future in flight (by design), `main`'s
  remaining body, an endless loop inside one async function. The functions they call do swap.
- Editing an async function that `main` awaits directly, outside a loop, restarts (`main changed`):
  `main`'s state embeds the child's, so `main::$poll` refers to the child's pinned `poll` and is
  recompiled with it. Swapping instead would be useless: the running `main` future and the
  child's state inside it stay pinned to their version, and `main` never creates the child again,
  so the edit would reach only other callers. Migrating the in-flight child's state to the new
  layout is not possible in general (the layout comes from liveness analysis). The restart is
  therefore the behavior that makes the edit take effect.
- In a loop (`while (true) { draw(await frame()); }`) the child is called again. The running code
  holds the child's state and calls its code directly, both of the version it was compiled with, so
  lowering for `velt dev` gives an `await` of the program's own async function in a loop a second way
  (velt_vir `awaits_anew`): each async function notes at its start how many swaps there were
  (`tls::SWAPS_WORD`, which the host writes once a swap is in place, `dev/told.rs`), and a round that
  finds another count calls the child through its entry, as a promise value with a state of its own,
  which is the newest version. Until a swap it costs a load and a comparison a round; after one, the
  loops that were running then pay an allocation a round. In an inline `Promise.all` in a loop, and
  where a parameter is passed another way than the state stores it, every round goes through the
  entry. The fields of a state are numbered in the order of the locals and not by size, so the
  running code doesn't change when only the size of the child's state does.
- A generator made in a loop (`for (const x of parts())`, `yield* parts()`, `for await`) is made again each round as
  well. In a file that is edited the loop holds it as a generator object then, not in its own state (velt_vir
  `makes_anew`), so each round's is of the newest version. A generator that is under way goes on with the version it
  began with, as any code that runs.
- Where a script declares `main` and starts it itself (`main();`), its statements are what
  `velt_main` starts, and `main` counts with them: an edit of its body restarts too.
- Edits to functions that ran only during startup are swapped but do not run again.
- Out of scope: browser-side hot module replacement for frontends, and production zero-downtime
  deploys.
