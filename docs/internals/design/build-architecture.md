# Build architecture: units with interfaces

Status: partly implemented. Issue: [#2943](https://github.com/velt-lang/velt/issues/2943).

## Summary

A Velt program is built from **units**: the standard library, each package version it depends
on, and the app. Each unit is checked, lowered and compiled against the **interfaces** of the
units it imports, and never changed by the units that import it. That makes a unit's checked
form, IR and machine code cacheable on their own: std and packages are checked and compiled once
(std once per toolchain, a package once per version), and a build after an edit redoes only the
edited unit, a program-level specialization stage, and the functions whose inputs changed.

By default the whole program is one unit at every stage. This note describes the target
architecture, the rule that makes it sound, the pieces that exist (units in sema behind a flag, the frozen
boundary, stable type identity, the std identity oracle, the per-function caches), and the rest.

## Motivation

A build costs O(std + packages + app) whatever the edit. On `examples/todo_api.velt` after a
one-line edit in `main`, a debug build with a dev-profile compiler took about 1 s, and 69k of the
77k lines it loaded were std:

| stage | ms | why it is redone |
|---|---:|---|
| parse | 120 | every std file is parsed again |
| sema | 355 | std's checked meaning depends on the program; ownership passes are 45% of it |
| lower | 344 | lowering reads whole-program facts, so every function is lowered again |
| optimize | 41 | |
| codegen | 89 | nearly every function comes from the cache, which keys Cranelift IR: everything before it already ran |
| link | 67 | |

Sema cannot be cached as it stands because a function's checked meaning (ownership modes, error
set, vtable slots, representation) depends on code elsewhere in the program, std's on user code
included. An inventory of sema and lowering finds 83 such whole-program inferences and decisions.
Sema also has fixed points that discard the whole check and redo it, std included: grown error
sets of function types, grown union views, the sharing retry, and lazily checked std bodies
needed too late (the round loop in `crates/velt_sema/src/rounds.rs`).

Output caches cannot fix this: their input is the whole program, and an edit changes it. The more
of the runtime is written in Velt (the async executor, I/O), the more std source every build
checks, lowers and compiles.

## Design

### Units

A unit is std (one unit; finer splits are possible later), a vpm package version, or the app.

### The rule

A unit's **checked form** depends only on its sources, the **interfaces** of the units it
imports, and the options that change checking. Its **IR** depends on the same inputs. Its
**machine code** depends on its IR, the target and code options, and the program facts each
function read. Nothing a dependent does changes any of these.

The rule is enforced by structure, not by sampling: units are checked in dependency order, each
to completion, and a finished unit's definitions are frozen. The app's check reads std's
interface and cannot write to std's definitions. Every place that writes across the boundary
fails loudly and takes one of the modular forms in "Not yet implemented".

Whole-program facts live in exactly two places:

1. **Program tables and the glue unit**: class ids and ranges, vtables and interface tables,
   `any` dispatch, module-state layout, per-program hook bodies (`Program::glue_bodies` in
   `crates/velt_sema/src/hir/mod.rs`), class objects.
2. **The specialization stage**: representation choices made from the facts of the linked
   program, keyed per function.

### Stable identity

A unit's interface and cache keys must name types the same way in every program. A type's
canonical spelling (`crates/velt_sema/src/canon_key.rs`) is by structure and by qualified name,
never by `TyId`, `DefId`, alias name or load order. Unions order their members by it, so a union
std declares has the same variants in the same order in every program. A type that reaches
itself through a union (`type Json = … | Json[]`) is spelled `^` inside itself.

## Compilation

### Units in sema

`CheckOptions::units` (`crates/velt_sema/src/units.rs`) checks std as a unit of its own: std is
collected and every std body checked first, then std's definitions are frozen and the app is
collected and checked against them. `velt check`, `velt build`, `velt run` and `velt test` turn
it on with `VELT_UNITS` (`crates/veltc/src/driver/all_std.rs`); they then load every std file and
check nothing lazily. With `VELT_UNITS=1` the passes after the bodies (generated code,
ownership, throws) run once over every definition with the freeze lifted; with `VELT_UNITS=2`
std's unit is finished first and the app's stage runs them over the app with std's definitions
frozen.

A check or a debug build goes by units where a unit of std kept on disk serves the
program and that pays (below), and as a whole program otherwise, with the same answer and without a
word about it (`VELT_UNITS_SAY=1` says which). `VELT_UNITS=auto` has release builds do so too, and
with `VELT_UNITS=off` (or `0`, `no`, `false`) every check and build is whole-program and `velt cache
warm` makes no unit. `VELT_UNITS=always` is `auto`, also where it costs more, which tests of this way
ask for, and says on the error output when no unit is on disk. `velt` refuses any other value. A program built from the unit does
the same as one built without it but is not byte for byte the same, so builds of one source may
differ between machines, or before and after the unit is made: a release build is not to take it with
nothing asked for. A toolchain carries the unit of its std (`<prefix>/lib/std-unit`,
`driver/units_key.rs`). For any other std, a checkout's or an edited one, one is made
on the user's machine, in the build cache (`std-unit/`, the last used ones up to 200 MB) or in
`VELT_UNITS_DISK`, which is looked at first: by `velt cache warm`, or in the background by the first
build or check that lacks it (`driver/units_background.rs`). None waits for it. The key of one made there
has the compiler's executable, the contents of every std file, the build's conditions, what the source
scans found and the unit's format; it is written beside its place and renamed there. A file that
fails its checksum is none.

**A unit with a part of the packages.** A program may load more of its packages than the unit on disk has: two entries of a package, or two packages. It takes the
unit with the most of its modules, and checks the others with its own (`velt_sema` `units/disk.rs`
`part`). The names at a unit's head only say where to look. The unit is the program's when its file has the
name that the key of *those modules as this program loaded them* gives: their code after the rewrites and
`define`s, what their imports lead to, and std. So it is what a check of them would make, as with a unit of all
of them. Then:

- no module in the unit imports one outside it (`at::first_unit`): there is no cycle through both;
- the modules left outside count as the program's wherever a program may change what the unit's code was checked
  with: what is asked before a unit is loaded (`disk::shaped_by_program`: interfaces added to, class names
  std looks up, symbol brands, global namespaces, keys written directly) and after the check
  (`units/fit.rs`). Then the packages are checked with the program, and the next check doesn't try;
- the top levels run in the order of the imports, which doesn't depend on the unit.

The unit with all of them is made in the background, and serves from then on.

**A unit with packages made over std's** (`velt_sema` `units/over.rs`). The process that makes a unit with
packages doesn't check std again. It checks the packages as a program is checked, over std's finished unit,
and saves both as one unit. For `http-server` that takes 1.6 s in place of 3.8. Such a unit has to be the one a
check of both together makes, so its check answers as the making of a unit does wherever a program could
matter (`Ctx::makes_unit`): it notes what programs ask, and leaves open what one may change. Std's own notes are
taken over, as std's sources are left out of its unit.

A unit is made whole instead where that isn't known to be the same: the packages raise something of std other
than what an interface's methods change and what functions throw, or a list of the unit holds entries that no
comparison covered (`units/over_lists.txt`), or fewer than std's own unit has. So a list that somebody adds has
its packages' units made whole until it is looked at, and `units_packages_over.rs` says so for `http-server`.
With `VELT_UNITS_OVER=force` every unit with packages is made this way, also for a program: the tests of
such units are run so too.

Two things no list tells: a new fact kept in a definition itself (`FnInfo`, `AdtInfo`), and a new pass that asks
`units_stage == Stage::Std` where it means `makes_unit()`. A change that adds either runs the
`units_packages*` tests with `VELT_UNITS_OVER=force`.

An error a check by units finds after the bodies' check (locks, moves, what is thrown, what crosses
to another thread) rests on what the unit and the program make together, so the program is checked
once more, whole, and that check's errors are shown (veltc `driver/units_net.rs`). A program without
errors, and one whose errors are its own bodies', is checked once. Where the two differ the unit was
wrong: `VELT_UNITS_SAY=1` says so, and a compiler with debug assertions stops. `--timings` has a line
for such a second check. The editor doesn't check by units, and `velt dev` checks a program by units
only where it builds it from the start, the same way.

Whether it pays is one rule for builds and checks (`driver/units_pay.rs`, measured on #7066). What
the unit saves is the check of the std a program reaches, and a build's lowering of it: less than
reading the unit takes where the program uses few of std's functions. Only a check tells how many,
so each leaves the number in a note in the build cache (`rounds/`) for the next, and each way has a
limit of its own (`units_pay/bodies.rs`), as the two count differently: between them a program stays
with the way it went. One that loads very many of std's modules goes by the unit whatever it uses of
them, as a whole build or check loads them all. So does one with the executor's own modules (it waits for
work on the blocking pool, `await readFile(…)`, or for a process): most programs with `async` code call
the prebuilt executor by its hooks alone, while a whole build of this one loads all of it, 45,000 lines. A first build or check, and one after an edit that
brings the first regular expression or takes the last away (for a build also `JSON.parse` and
`JSON.stringify`), goes by the program's load: by the unit where its own code has one, or where the
load has many of std's modules, for a build together with an `async` function outside std, which
runs on the executor.

One whose check starts over many times costs more by the unit, a check alone when it takes over twice
the rounds of a whole one, so the note has the rounds too. A large program goes by the unit only once
such a note says that its last whole check took few, and only while it takes no more so than whole: each
round looks at all of its own code, whatever the unit saves of std's. The two ways load std differently: which it is to
be is guessed by words in the root file's text, a program guessed wrong is loaded a second time, and
the note tells the next one. A debug build by the unit links std's prebuilt hook objects as a whole one
does, one with `VELT_UNITS=1` or `2` none. One whose lowering meets what the unit left out is built
again whole-program.

A check that nothing lowers decodes few of std's bodies, so a small program costs about what it
does whole: a pass that looks for a rare thing in every body asks the unit instead, whose own
check noted the answer (`Summaries::shares_lock`, `union_uses`). One that reads them all makes
every check pay for all of std.

In the app's stage a pass that reads function bodies reads the app's and, of std's, only the code
the program has (`lazy_std::walks`, over the walk below), as std lazy std doesn't load isn't
there to read in a whole-program check; reading one of std's definitions decodes it from the
unit. The passes over every body that do: the generated code's demand (`generated/demand.rs`),
the instantiation sites (`inst_sites.rs`, which record keys, type-level and hidden-function
instances read), `undefined_args`, and the stores and `runs_code` of `ownership/exclusive`
(where a std function left out may replace anything and run anything, as one not known). Most
other passes over bodies run over the app's functions alone (`Ctx::unit_fns`), reading std's
results kept in the unit.

A build by units lowers the program that check produced, so the program built is the one checked
by units. std's unit holds every std module, so the app stage picks the std code the program
reaches (U5's program set): a walk from the program's own definitions over the unit's call edges
(`lazy_std::units_live_set`, `live_units.rs`) marks the std definitions, module slots and C
exports of the modules it loads. What std's generators wrote is no root (std's unit generates
for std's own declarations too, which would make JSON and reflection live for hello): an
instance's body is live once its generated function is (`generated::instances` keeps the
bindings in the context for the walk), and BigInt only when the walk loaded its module. From that
set:
- the hooks demanded are those of the constructs the reached std code has, as lazy std demands
  them (`HookSet::demanded_by`);
- module state keeps only reached std slots (`module_state::build`), so `velt_main` runs no
  initializer of a std module the program never reaches;
- the executor's, the host's, module blocks' and the off-task hub's hooks, and std's C exports,
  the walk didn't reach go into `hir.unchecked` (`lazy_std::units_unreached_hooks`): lowering calls
  a hook only where sema checked it and leaves out an unchecked export, so a program that starts
  no task builds no executor. Hello lowers about the functions it lowers whole
  (`crates/veltc/tests/units_program.rs`).

Lowering itself still gets all checked definitions unless `VELT_LIVE_CHECK=1` hands it the live
set: the walk misses a few helpers lowering may call (std's output flush), and lowering only
builds what it reaches anyway. The other differences from a whole-program build:
- It links no prebuilt std objects: those are built from the whole-program check's std, so std
  is compiled with the program.
- A source generator's host (`sess.generator_build`) is still built as one program, as a check
  by units builds it.

The nightly's `golden-units` runs every end-to-end test this way, and those of overrides and
classes with std and the program in one context (`VELT_UNITS=1`); the goldens that fail only by
units are listed `units` in `crates/veltc/tests/golden_known_failing.txt` (#2943's U6 list), or
`units=<mode>` when they fail in one mode only. Two more legs build the tests with async code as
debug builds with `VELT_UNITS=auto` do once the unit is on disk (`VELT_UNITS=always`); none may differ there.

The definition table (`crates/velt_sema/src/ctx/def_table.rs`) is indexed by `DefId` with a
frozen prefix: a finished unit's definitions. Every way to write checks the mark. A write below
it is a later unit changing a finished one; `VELT_UNITS_FREEZE=panic` stops with an ICE, and the
default counts each write by the caller's location and prints the counts at the end of the check,
so one run over the end-to-end tests lists every place that still writes across the boundary.

Some facts about std's definitions depend on the program, and a whole-program check writes
them during the passes after the bodies:
- an override or instance raises a std method's or a std generated function's pass modes
  (`ownership::mutation`'s groups);
- a program implementation raises a std interface slot's modes;
- a program's class implements an interface with a method or an accessor it inherits from std,
  whose modes stay as declared from then on (`Ctx::fix_modes`);
- a program member's errors join a std function's throw group (`throws::infer`).

The app's stage keeps these beside std's definitions instead (`units/raised.rs`). The app's
passes read them in place of the definitions' own (`modes_of`, the slot and throws readers),
and they are written onto the definitions once the freeze lifts to build the program, as a
whole-program check had written them by then. A saved unit holds none.

A std generated function whose instances always modify the same parameters, the generator's
output or input stream, says so with `@modifies` (`decorators/modifies.rs`; source-generators.md
"Std's generators"). Those parameters take their final mode where std declares the function, so
no program's instance raises them; that alone removes the raise nearly every program made (the
JSON writers' `w`). The list is a floor: an instance also runs the program's own code (a
`toJSON` that changes its object), which can still raise another parameter, kept beside the
declaration as above.

A program's override of a std method that has no vtable slot (`Map.get`) adds one to std's
class, which the app's calls through a std-typed receiver dispatch through
(`collect/program_slots.rs`, #3684). It is kept beside the class like the facts above
(`Ctx::vtable_of`, `vslot`) and written when the freeze lifts. Std's checked bodies keep their
slot numbers, so the slot goes after the longest vtable of the class's std subtree, and every
std class of the subtree gets it; the indices in between pad with an entry the class already
has, which the passes pairing a class's slots with its base's skip (`Ctx::vtable_entries`).
An override that gives a parameter another default adds the method's default-filling slots the
same way, also to a method std gave a slot but no fill slots (std's overrides keep its default);
when std has a fill slot taking fewer parameters, std's stays under another key for std's
checked calls and the program's calls use the wider one.

Std's own bodies were checked before that slot existed, so their calls of the method are direct
(`new Map(entries)` calling `this.set`, `Error`'s `toString` reading `this.name`). Once the
freeze lifts, such a call becomes a call through the slot (`units/std_calls.rs`) where the
program's override can run: not a `super.m()` call, not a receiver just constructed, and not a
receiver whose class no overriding program class extends. A call that left out arguments, or
wrote `undefined` for them, had std's defaults placed at the call. The check of std's bodies
records how many arguments such a call writes (`Summaries::left_out_calls`; a spread of a tuple
counts as its elements). The receiver's class is its static class, or for a value of a type
parameter the class bounding it. When the program adds the default-filling slot of that many
arguments to the receiver's class, the call becomes a call through it, so the override that
runs applies its own defaults (a rest parameter after them takes no elements). Some calls can't
be redone through a slot: one that passes a value that may be `undefined` among its written
arguments, one with a spread of an unknown length that may fill a parameter with a default, and
one through std's own general fill slot. They are listed (`Summaries::left_out_general`, `VELT_UNITS_RAISED`'s `unfillable
call` lines), and a test keeps std without one (`crates/veltc/tests/units_defaults.rs`, #3789). Without a slot the program
added, nothing changes. **The lowering cache's key** (U8) and prebuilt std objects must therefore
see this program fact. A std function whose calls are rewritten so takes into its lowering key
the program's set of overriding methods for those calls, and their defaults. Otherwise it is
lowered per program when the program overrides one. Overrides of std classes are rare, so only
those functions miss a cache. The default-filling methods the program adds to std's classes are
the program's definitions in std's modules, so a std object cache must not take them for std's
own.

Std's implementations of interfaces by the classes given the slot call the method itself; they
get entries that dispatch through it (`program_slots::dispatch_impls`), as a whole-program check
makes them.

Some of std's bodies are the program's: what they do depends on its classes, on what its code
throws or on a global it may not have. The app's stage checks those its code reaches again, for
the program (`units/glue.rs`), from the source the unit keeps of them, and every pass that skips
std's bodies takes them in (`Ctx::of_unit`):
- a dispatch over the program's classes (`String(x)` of an `any`, `x.constructor`, `speciesNew`)
  and a call through `any` std makes for the program (`glue_bodies`);
- a function with a `catch` whose `try` calls what the program makes throw more
  (`throws/std_callers.rs`, found by inference, checked again in the next round);
- one that asked whether the program has `Proxy` (`Summaries::proxy_bodies`), for a program that
  doesn't: std's unit holds `Proxy`, so std's stage is told yes.

Which std modules a program has is the load's answer. A check by units holds all of std, so a
module the program's own load doesn't reach is marked (`SourceModule::extra`): by the loader when
std's files are loaded as extra roots, by the driver on its stubs. A global loaded on demand
(`Proxy`, functions with a `this`, typed arrays) that the program doesn't name is not there for
it: the walk loads no such module unless live code reaches it, `Ctx::loads_def` says so to the
checks that ask, and in the program built the functions and constants of the modules not loaded
are absent (`hir::Def::Absent`) and their classes have no values (`AdtDef::absent`).

Other writes are still counted: #3543's other sites.

#### std's unit without std's files parsed

A check by units that loads std's unit from disk still has the loader read and decode every std
file (`driver/all_std.rs` adds all of them as roots; `Loader::add` parses each, from the
snapshot), though the unit holds std's checked definitions and the AST fragments their
signatures need (`units/codec/ast_refs.rs`). In a hello world's check from the unit on disk
that load is half the time (cachegrind, Linux: the parse stage 16.2 s of 33.9 s; 2,084M
instructions in all, about 220M of them decoding std's syntax, 60M checking its text is UTF-8,
and the hashing of its files for the keys).

The unit doesn't need std's syntax to load: `units::disk::load` matches the unit's modules to the
load's by path, and its definitions are its own. Lowering needs none either; it needs std's files
in the source map with their text (`velt_vir` `srcloc.rs` line tables, std diagnostics kept in the
unit). What still reads a std module's syntax in the app's stage:

1. **Import items.** Export resolution (`collect/exports.rs` `imports_of`, used by the export
   tables of re-exporting `index.velt` files, `export_walk.rs`, `imports.rs` and namespace
   lookups), module order (`module_state.rs` `evaluates`: a value import or a type-only one) and
   `js_api.rs` read std's `Import` items.
2. **Whole-program rewrites** run over every module before the check (`whole_check.rs`): overloads,
   generic arrows, alias expansion, namespaces, nested and closure groups. A unit loaded from disk
   gets std's share of their facts back from what the rewrites of this load found (`install`), and
   some take std's names as inputs for the program's code (`overloads::std_lookups`,
   `call_sigs.rs`, `generic_arrows/typed.rs`, `global_this/keys.rs`).
3. **Scans over every module's syntax:** `generated::has_generated_fns` and the generator's
   `declares_generated` (std declares generated functions), `any_exported_namespace`,
   `module_scripts::declare` and `script_tdz::check`, and `typeof` of a std extern
   (`collect/sigs.rs` `extern_sig`, which `FnInfo::extern_sig` in the unit answers).
4. **The disk key** hashes every std file's text (`driver/units_key.rs`); the snapshot's hash per
   file, checked by its size and time, gives the same key without reading them.

The design: when the driver finds std's unit on disk for the key, it loads the program's modules
only, and std's modules as stubs: path, file (registered with its text from the snapshot, which
is read, not parsed), and imports, from the std index the build cache keeps
(`velt_loader::std_index`, which has each module's imports and exports; it lacks the import
specifiers as written and the type-only flags, which it would add). The unit adds what the app's
stage reads of std's syntax:
- each std module's `Import` items, as fragments like the signatures' (1), which keeps
  `imports_of` and its readers as they are;
- std's share of the rewrites' facts, which `std_load::add_batch` already merges per batch (2),
  and the std names the rewrites look up for the program's code, as small lists;
- a flag for std's generated functions and std's namespace exports (3).

The program's own load is unchanged: a `velt/…` import resolves to a std path as now (file
existence, case, `std_modules::importable`); following the std module's own imports reads the
index instead of parsing it, and `#name` imports resolve from `std/imports.velt` and the target's
conditions. `velt check`'s comparison of the unselected variants of std's `#name` imports
(`conditional.rs`) depends on std alone and is skipped when the unit is served.

Steps, each measured on its own:
1. Done: the disk key from the hashes std's snapshot keeps (`LoadState::std_file_hash`), and
   no comparison of std's own `#name` variants in a check by units (`skip_std_variants`: `velt
   check --std` compares them, `bench_programs`' `all_of_std_checks_without_diagnostics`). A
   hello world's check from the unit on disk: 1,816M to 1,678M instructions (-7.6%).
2. Done: the modules of std the program does not reach are stubs (`driver/all_std.rs`
   `add_stubs`): path, file and text, no syntax. A stub can defer reading its text until a
   diagnostic or a line table needs it. On a first build the unit key hashes the installed
   file. When the hash matches the toolchain's snapshot and the settled size and time agree
   before and after the read, the stub can use that entry. A memo hit alone cannot confirm
   it. First use checks the installed file again. Later builds can use the local index,
   which records the installed size and time and points into the toolchain's snapshot.
   The unit keeps each std module's imports
   (`units/imports.rs`) and the facts file beside it what the rewrites read of all of std
   (`units/std_facts.rs`).
3. Done: the modules the program does reach are read as skeletons (velt_loader
   `std_skeleton.rs`): std's snapshot keeps, with each file's parse, the few of its items a check
   still reads (imports, re-exports, augmentations, overloaded, generated and unsafe functions'
   signatures, aliases of function types, string constants, names of classes), and a check that
   takes std from its unit decodes those. The loader's order, re-exports and export resolution
   work on them as on the parse, so nothing else changes, and a file the snapshot lacks is
   parsed whole. A check that can't take std from its unit loads std again, whole. Smaller than
   the index and the `Import` fragments above, which it replaces.

#### What a body of the unit takes for granted of a method it calls

A body in std's unit is checked before any program is known, and a program's class may override the
methods it calls, implement the interfaces it calls through and hand it functions. So the body
concludes nothing from std's own method that an override can make untrue. A method counts as one a
program may override (`ownership/by_program.rs`) when its class, or one that extends it, is exported by
the prelude or a module a program can import, and it isn't private. Not one
whose errors depend on a type parameter (`forEach`'s callback may throw any), which no class may
override, nor one named by a symbol std doesn't export. Each conclusion there is, and
where it is right for every program:

| the called method | in the unit |
|---|---|
| is the one that runs | the call goes through the slot the override adds (`units/std_calls.rs`), as do left-out arguments (`fill_defaults`) |
| leaves alone what the body holds a value in | assumed to replace anything, as a function value is: the body holds the value by a share (`exclusive/overlap.rs` `Replaced::all`, `stores.rs`, `let_borrow.rs`, `keeps.rs`, `runs_code.rs`) |
| doesn't keep a closure it is given | assumed to keep it: the closure owns what it captured (`kept_fns::may_keep_args`) |
| only reads its arguments and its object | the modes are raised beside the unit and the calls patched when the freeze lifts (`units/raised.rs`, `ownership/std_callers.rs`) |
| doesn't change a constant table it is given | refused when the unit is made: a table is read-only data, so std passes `TABLE.slice()` (`patch::table_args`) |
| gives a new value | assumed not to: converting its result as a new one is refused when the unit is made (`fresh_returns.rs`) |
| keeps to itself its object, or a closure it is given to fill a list with | assumed not to: the list isn't a new value then (`fresh_returns.rs` `keeps_this`, `fresh_returns/lent.rs`) |
| changes nothing, so that the call could go | never asked: every call counts as one that changes memory (`effects.rs`), and calls are inlined or dropped in the program's own code, after its overrides have their slots |
| leaves a field as a test before the call found it | never asked: after any call a use of a field tested for null or by its tag is checked again (`body/checked_copies.rs`) |
| has the body it has here | not where it asked something of the whole program (`units/asked.rs`, `units/glue.rs`): it is checked again for a program that answers otherwise, and its callers aren't. Such a body counts as one that may run and replace anything (`by_program::may_be_another`) |
| throws nothing, or what std's throws | inferred with the program (`throws::std_callers`); a body that gave a type those errors is checked again |
| suspends or not | its signature says: an override of an `async` method gives a promise, one of any other can't |
| runs under a lock, or with module state | summarized with the unit and settled with the program (`locked/of_unit.rs`, `Summaries::state_facts`) |
| stays on its task | the graph of what crosses to another thread is the program's (`ownership/local_async`), over the bodies of std it has; a closure of std it keeps on its task is marked beside the unit (`Ctx::raise_shares`). Three of std's own closures are marked in the unit, as their bodies need it (`websocket/keep_alive.velt`, `test/plan.velt`), and std hands them to nothing of a program's |

What the check asks of a class rather than of a method, the program's subclasses can change too:

| the class or one below it | in the unit |
|---|---|
| has a `[Symbol.dispose]`, which a drop runs | assumed for every class a program can extend (`by_program::may_extend`, `exclusive/may_dispose.rs`) |
| converts with a hook of its own (`toString`, `valueOf`, `toJSON`) | assumed for every class (`exclusive/runs_code.rs`); in a body's check a question (`units/asked.rs`: `ValueOf`, `ToPrimitive`, `ToJson`) |
| has a getter, a key, a constructor or a subclass of its own | a question, `Subclasses` or `Classes` (`units/asked.rs`) |
| may be the same object as a value of another class | no program changes it: a class extends one class, and an interface counts as any class (`exclusive/groups.rs`) |
| holds a `shared` value, which decides on locks | the summary goes when the program extends the class (`locked/of_unit.rs`) |
| can be copied to another thread, can be in a cycle | decided for the program, over the classes it has (`ownership/local_async`, `body/lazy_std/live_counted.rs`) |

`crates/veltc/tests/units_overrides.rs` has a program for each way to tell. A whole build refuses some programs
that a build from the unit runs as Node does: a `for...of` over `this.list` whose body calls a method
the program makes a changing one is an error in std's code there.

`VELT_STD_KEEPS=<file>` writes how often each std function a program reaches keeps a value by a share
or a copy, and how many of its variables and loops hold nothing. Kept less, or lent more, by the unit than in a whole build is a body that lends what the program may
replace: `crates/veltc/tests/units_keeps.rs` compares some goldens with every test run, and any shard of
them with `VELT_UNITS_SHARD=<i>/<n>` and `--ignored`.

#### Packages in std's unit

The packages a program has from a registry or a repository, whoever wrote them, are checked with std, in one
unit, before the program (velt_sema `units::at`), where a check or debug build starts from std's unit.
`VELT_UNITS_PACKAGES=off` leaves them out. `PackageGraph::stored` (vpm `graph/stored.rs`) says which: those
whose files are as the lock has them, with dependencies that are such packages too. One that can be edited here (a
path dependency, a workspace member) is checked with the program, and so is what depends on it
(`VELT_UNITS_PACKAGES=all` takes those too, for tests). No package is named anywhere in this.

That unit is made in the background by the first check or build that lacks it
(`driver/units_background.rs`), which goes over std's unit meanwhile: some seconds of work at the lowest
priority and 26 MB of the cache for each set of package versions and of what a program imports of
them. One is made at a time.

Some code can't be in a unit, as what it is checked to depends on the program:

- A package that converts a function to a type with other parameters, or makes functions of an `any`. The check of
  the program over std's unit alone sees that itself (`units::at::note_fit`), so nothing is tried: neither by
  that check nor by `velt cache warm-packages`. It is seen again by each check and written nowhere.
- What only the packages' own check finds (`units::fit`, errors in one of them, five minutes of work twice). That
  is tried once: the mark in the units' directory says `never`. Its name is of this velt and the packages'
  contents, so another version of either is tried again.
- What says nothing of the packages (a full disk, a program that writes a member std reads) stands for a day.

A program that changes what a package's code was checked with is checked over std's
unit alone, its packages with it (`units::fit`): the driver notes that for its next checks
(`driver/packages_left_out.rs`). How large a program is, which decides whether std's unit pays for it
(`driver/units_pay.rs`), leaves the source of packages out that fit in a unit, and counts that of those known not
to. In CI `cargo xtask check --part units` builds the goldens of `http_server` from such a unit.

**The key** is std's, and the package's files as the check reads them (`units::disk::packages_key`):
the files this program loads. Those follow from the entries it imports, so programs with the same
imports share a unit: of the example servers all but the chat take one, and it the second, as it
imports `velt/net/http/server/websocket` too. A package has as many units as sets of its entries are imported.

**What a unit leaves open.** A pass that decides over the whole program sees only the unit when the
unit is made. For std that is enough where std's code has nothing the program answers; a package's
often has: which of the program's objects an `any` it converts holds, whether the program's class has
a setter for a field it writes. Such a pass either doesn't run for a unit (`fits_made`) or keeps what
packages noted for the program's check (`Ctx::keep_of_packages`). With `VELT_UNITS_LISTS` a check
that makes a unit names each list a pass used up, and `crates/veltc/tests/units_packages_lists.rs`
fails for one with a package's entries that isn't explained there.

**One known difference**, of std's unit alone too: a dependency's function that nobody calls, and that
sorts a `(T | undefined)[]` through a generic function, is refused whole (#930, not supported yet) and
accepted by units, where `undefined_args` reads only std's code the program has. Once it is called both
refuse it, and so does a check of the package itself.

**Why not one unit for the whole package.** It would hold files a program doesn't import, and to that
program those must be as if they were not there. A whole-program check counts every function of the
files it loads, called or not: a write to a field in one refuses a copy that would miss it
(`object_copies::units_reached`), its classes are among those an `any` may hold, its top-level
statements run. With the websocket files in the unit of a program that never names them, that
program would be refused for a write it doesn't have. std's files a program doesn't load are kept out
by stubs and by what asks `lazy_std::exists`; a package's would need the same in each of those
places. It would save a unit of 26 MB (1.3 MB of it the package's) and no time that could be
measured: http_hello is checked as fast over the unit with the websocket files as over its own.

### The std identity oracle

`VELT_STD_SUMMARY=<file>` makes a check append a line per checked std definition: its name, the
hash of its interface (what callers see) and the hash of its whole checked form
(`crates/velt_sema/src/interface/std_defs.rs`, `crates/veltc/src/driver/std_summary.rs`). The
hashes canonicalize what differs between two checks of the same code: a `DefId` becomes the
definition's name, a `TyId` the hash of its type by structure, and source positions are left out.

`bench/compile/std_identity.sh` compares every end-to-end test's std definitions with those of
`velt check --std` and names each that differs. `VELT_STD_SUMMARY_SHOW=<part>` writes the hashed
form of matching definitions, to diff two checks. `VELT_STD_SUMMARY_EAGER=1` checks every std
file with the program, as a cached std unit would hold it, so differences that only lazy checking
makes drop out. Under the structural rule the oracle is a regression test of the frozen boundary,
not the method for finding dependencies.

### Caches that exist

`velt_build_cache` owns every compiled artifact on a machine (`<root>/v5/<kind>/`, content-keyed,
garbage-collected least-recently-used under a size limit, safe for concurrent writers). Units add
kinds and keys to it, never a second root. The stages it serves:

| Stage | Reused between builds | Kind and module |
|---|---|---|
| Parse of std files | per file | `std-ast` (`crates/velt_loader/src/std_ast.rs`) |
| std's module index | per std module | `pkg-interface` (`crates/velt_loader/src/std_index/`) |
| Generators | which instances, which code | `crates/veltc/src/generate/cache.rs` |
| std functions | per function, by its lowered code | `stdfn` (`crates/veltc/src/driver/std_cache/`, [std-object.md](std-object.md)) |
| LLVM codegen units (release) | per unit, by its IR text | `llvm` |
| Optimization to machine code (debug) | per function, by its lowered code | `fn` (`crates/veltc/src/driver/one_go/`) |
| Cranelift (debug) | per function, by its IR | `cl` |
| C libraries of packages | per package, by its sources, definitions, flags, zig and target; not with a Rust crate | `c-bundle` (`crates/vpm/src/native/c_build/kept.rs`) |
| Link | the link stamp, when nothing changed | `crates/veltc/src/driver/stamp.rs` |

A debug build looks for each function by its lowered code, before anything else is done with it
(`one_go/before.rs`): one that is found runs no debug pass and no verification and is neither
translated nor compiled. The key (`one_go/key.rs`) holds, apart from the code itself, all that the
steps after lowering read of anything else:

- the compiler, the target, the CPU and what the start-up check is told of it, and Cranelift's
  settings: what it found of a `native` CPU is in them;
- what is said of the function (linkage, start-up code, `stops_unwind`, attributes);
- what each function, extern and static it names is: a function's symbol, signature, linkage (one
  that a prebuilt object defines is imported) and whether its last parameter is an out-pointer, an
  extern's declaration, a static's contents. No step reads more of a callee: whether it throws,
  keeps an argument or never returns shows in the caller's lowered code (an unwind edge, a count,
  `unreachable`), or isn't used by a debug build;
- which of them are the same one, as two statics may be alike in all but their address;
- what the debug passes ask of the program (`velt_opt::Asked`): the constants every call passes, and
  whether the functions its calls turn into are there (the integers' formatters, the allocator's
  hooks);
- its variables, and the place of every statement.

The code is stored without a name or a number of the program (`velt_codegen_cl`, `kept/stored.rs`):
it refers to the *n*th of the things its lowered code names, and a function with the same key names
as many, each where the other does. A pass, a translation or a debug description that begins to
read something else of the program has to add it to the key. `VELT_KEPT_COMPARE=<directory>` finds
what is missing: each build writes there the hash of every part of each function's key and of what
was made of it, and `scripts/kept-compare.py` lists the keys with more than one result and, with
`--leave-out`, says how many functions each part alone tells apart.

`bench/compile/edit_loop.sh` measures the edit loop per stage (check, debug and release builds;
cold, warm and after a body edit) in wall-clock time and instructions.

## Runtime cost

A function compiled once for a unit is not inlined into callers in other units unless the unit
exports its body. The std cache shows the size of that cost: `bench/json/parse_typed.velt` built
with every std function served from the cache (`VELT_STD_OBJECT=1`) retires about 30% more
instructions than without it, because the reader's functions are linked instead of inlined into
the loop. Units therefore export bodies for callers (generic, `inline()` and small functions) and
release builds inline across units through them; a unit's cached code is used in release builds
only where run time stays within ±3% of a whole-program build.

## Alternatives considered

**Output caches only.** Caching each stage's output keyed by its input (the std cache, the
Cranelift and LLVM caches) reuses codegen but not the front end: the input of sema and lowering is
the whole program, so every edit misses. They remain as the code layer below units.

**Removing whole-program dependencies one at a time, as the oracle finds them in tests.** It is
slow, and a clean sample proves nothing about programs it did not run. The frozen boundary makes
every dependency fail where it happens.

**Conservative slot contracts.** Giving an overridable method's slot fixed, conservative modes
lets any override fit without adapters, but a slot's setter then cannot take ownership of its
argument and copies it. Measured in a prototype that gave `Error.name` a slot, a hot write through
the slot retired over six times the instructions of the direct field write even with
devirtualization, while reads and throw/catch were unchanged once devirtualized. So a slot's
contract is the declaring unit's own inferred one, and an override that needs another pays with
an adapter.

**Sealed classes or an `@open` marker for overridable std members.** Any class can be extended in
TypeScript; slots for every non-static method plus program-level devirtualization recover the
dispatch cost without a marker.

## Not yet implemented

### A unit's interface

Modelled on what Lean (`.olean` borrow flags), Koka (`.kki` borrow info), Go (escape tags in
export data), GHC (`.hi` demand signatures and unfoldings) and Swift (module interfaces, SIL for
`@inlinable`) store. Each item has its own hash, so a dependent records exactly what it read.

1. **Declarations and checked signatures**, with stable keys (`std/fs/files.velt::readFile`).
2. **A contract per function and per slot**, inferred bottom-up inside the unit:
   - parameter and receiver modes (Borrow, BorrowMut, Move);
   - the error set, in symbolic form: own errors plus the error variables of its function-typed
     parameters (Koka's effect polymorphism; std already writes `map<U, E>` by hand);
   - per parameter: retained, may cross threads, shares captures, may keep a borrowed function,
     may reach module state;
   - fresh return, `holds_promise`, async-ness.
3. **Slots of every overridable member.** Every non-static method of an exported class has a slot
   in the unit's IR, with the declaring unit's own contract. A slot reference is symbolic; the
   link numbers it.
4. **Bodies for callers**: generic functions, `inline()` and small functions (getters, leaf
   functions, worker/wrapper entries) and generator inputs, as versioned IR with an inline cost.
   Exported bodies are limited to what pays, because every exposed body turns a body edit into
   dependent rebuilds.

The interface is a versioned binary encoding, like `velt_syntax`'s `encode_module`.

### Three mechanisms

**A. Modular inference.** Ownership, error sets, sharing and thread facts are inferred per unit.
Fixed points stay inside a unit (or an import cycle within it). A dependent is checked against
the contracts and never changes them. Where it needs more, it adapts at its own boundary:

- an override or implementation whose modes differ from the slot's gets an **adapter thunk** in
  its own vtable entry (as Swift's vtable and witness thunks);
- a closure passed where a parameter's contract does not allow its errors is checked against the
  contract (or wrapped, when the contract says "may throw anything");
- diagnostics follow from contracts: "this closure modifies captured `i`; `enqueue`'s callback
  may run on another task" is stated by std's signature, not by a whole-program walk.

**B. The specialization stage.** Units are cached as checked, lowered IR with symbolic
references. At link time a program-level stage, a ThinLTO-style thin link over summaries:

- numbers classes, slots, statics and module state;
- devirtualizes a slot that every class of the receiver's family implements with the same
  method: Velt builds closed executables, so the link knows the full class set;
- makes the representation choices that need program facts (counted types, views, identity
  flags, lock modes);
- keys each function's machine code by its IR hash and the facts it read. Only functions whose
  facts changed compile again.

**C. Prebuilt std.** std's unit is checked, lowered and compiled once per toolchain and shipped:
interface, IR (for inlining and specialization) and objects. The toolchain is versioned as one,
so no resilience layer is needed. Packages are built once per version and cached.

An edit build then parses and checks the edited app unit against interfaces, lowers it, runs the
specialization stage (linear in the class table, incremental), compiles the functions whose IR or
facts changed, and links.

### Cache keys

A unit's entry key (`velt_build_cache::KeyHasher`, BLAKE3) covers everything its results depend
on: the compiler's identity; the unit's contents (std's files as read; a package's lockfile
integrity hash, plus the content hash of its files for a path or git dependency); the interface
hash of every unit it imports, in import order; the target triple, CPU and feature mask; the
options that change checking or code (release or debug, cell checks, debug info, backend,
`VELT_LLVM_OPT` for code only); and the build's conditions and the root package's `define`
constants (a package's own `define` is in its manifest, and so in its contents). Because the key holds the imports' interface hashes and not their contents, an edit to
a unit's function bodies that leaves its interface unchanged does not change its dependents' keys.

A function's code entry records the facts its lowering consulted (is this type counted? does the
program read a `shared` value? the tag of this union member?) with their answers, and is served
only when every recorded question has the same answer in this program. Several entries, one per
distinct fact record, can live under one function. Class ids and union tags differ between
programs by construction, so cached code refers to them by symbol and the program defines the
symbols. A function whose fact record never repeats across programs (heavy `any` glue) stays in
the program.

An object and its fact record are one entry, so no build can pair one program's object with
another's record; entries are written atomically, so concurrent builds both succeed and leave one
valid entry. Nothing is ever stale: a new compiler, an edited std file, a package upgrade or a
changed program fact changes the key or the fact answers, and the entry misses.

### Soundness of served code

Serving cached code is correct only if lowering read every whole-program fact through the
recorded interface. Two guards:

- **Structurally:** lowering's program-wide state (counted types, the shared flag, tag and
  class-id tables, parameter attributes) is reachable only through that interface, so any fact a
  function's code depends on is recorded by construction.
- **Differentially:** a verify mode lowers and compiles every served function anyway and fails
  the build on any difference between the served entry and the fresh one, naming the function
  and the first differing fact or statement. CI runs it over all end-to-end tests in debug and
  release.

### Rules at unit boundaries

- **Slots and contracts.** Every non-static method of an exported std class has a slot in std's
  IR; nothing is sealed. The slot's contract is std's inferred one. A downstream override adapts
  through a thunk where its modes or errors differ: Borrow to Move copies, Move to Borrow drops
  after the call, Borrow to BorrowMut on a class receiver needs nothing (class values are
  references). The link devirtualizes slots nothing overrides.
- **Program-wide flags** (generator throws, frozen reads, writes of `undefined`, record
  accessors) do not exist across units: a unit is checked as if the flag's feature may be used,
  and the specialization stage specializes when it is not.
- **Augmentation** (`declare module`, `declare global`) keys the augmented unit: a program that
  augments a std interface gets that unit checked with the augmentation, cached per augmentation.
  Members are ordered by key, not load order.
- **`extend` resolves lexically.** An `extend … implements` must be in the unit of the interface
  or of the type (an orphan rule); overlap is an error where both are visible.
- **Representation variants** per function, keyed by the facts it read.
- **Error sets of function types.** A function-typed parameter without `throws` is
  error-polymorphic: the callee's set includes what the argument throws. A function type in a
  stored position (field, collection element, interface method) without `throws` in a library
  unit may throw anything, so a stored callback's call is a throwing call. No error set grows
  after its unit is checked.
- **Proxy traps** throw `unknown`, as in TypeScript. The `any` and proxy hooks are compiled in
  two variants keyed by the program fact "a trap that throws exists".
- **Union views.** A union whose members are interfaces always has its view variant in the
  declaring unit, so its layout is fixed by the unit.
- **Analyses that need the whole program to accept code** (replaced holders, absent fields,
  object copies, function-shape crossing) decide from the unit and its imports' contracts. Where
  the whole-program analysis accepted code, the unit form accepts it too and lowering uses the
  defensive representation; it never adds an error.

### Targets

- **Units in sema by default:** every end-to-end test passes with std checked as a frozen unit,
  the round loop runs per unit, and the oracle reports no differences.
- **The std unit cached:** the frozen unit's interface and checked bodies in the build cache;
  the app is checked against it without parsing std. On a body edit of `examples/todo_api.velt`,
  the front end takes at most 30 ms.
- **Unit IR and the specialization stage:** code cached per function by IR hash and facts read,
  with the verify mode in CI. A debug edit build of `examples/todo_api.velt` takes at most 100 ms,
  with run-time benchmarks within ±3%.
- **Prebuilt std and packages:** release builds by unit, inlining across units through exported
  bodies; a release edit build takes under 1 s.
- **Incremental inside the app**, and a resident `velt dev` that keeps units in memory and
  hot-swaps changed functions ([dev-warm-front-end.md](dev-warm-front-end.md),
  [hot-reload.md](hot-reload.md)): edit to running under 50 ms.
