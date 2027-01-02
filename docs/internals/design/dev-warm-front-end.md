# A warm front end for `velt dev`

Status: partly implemented. Issue: [#2621](https://github.com/velt-lang/velt/issues/2621).

## Summary

`velt dev` hot-swaps only the functions that changed ([hot reload](hot-reload.md)), but without
help it builds the whole program again first, on every save. Its JIT host is a long-lived process
that already holds the running version, so it keeps the work that led there too: the checked
context, the final lowering pass, the optimizer's per-function facts and the counted types. A
save that edits function bodies and nothing else is checked, lowered, optimized and verified for
the edited functions from that kept state, with everything else fixed. The output is exactly what
the cold front end produces for the same sources; any edit the warm path cannot prove it handles
takes the cold front end, which stays the reference.

The goal is that a save that edits the program's own code reaches the running program in under
100 ms for programs the size of `examples/apps/*`.

## Motivation

The cold front end is a pure function of the sources, run from scratch per save. Nearly all of
its work is std and the packages, which do not change during a session: on
`examples/http_hello.velt` (about 20 lines of program code over std and the `velt/net/http/server`
package), sema's whole-program passes, `check_bodies` and lowering together take several hundred
milliseconds per save, while the program's own code is a few functions. `VELT_SEMA_TIMINGS`
prints sema's time per pass; `velt dev -v` prints the time of each stage of a reload, and which
functions it lowered again, or why all of them.

## Design

### The model: library and app, interface and body

A program in `velt dev` has two parts:

- the **library**: std and every package (`SourceModule::is_std`, `is_dependency()`), which
  essentially never changes during a session (an edit there, or of `package.velt` or the
  lockfile, takes the cold front end);
- the **app**: the program's own modules.

Every definition has an *interface*, what other code can observe of it (its signature, inferred
return type, error set, ownership pass modes, write effects, fresh returns), and a *body*. The
common save while iterating edits a function's body and nothing else. When a body edit leaves
the interface the same, nothing that depends on the definition has to be redone: passes that read
other definitions read their interfaces, which are the same by construction (early cutoff).

The host keeps everything in memory. Unlike the on-disk unit cache of
[build-architecture.md](build-architecture.md), nothing is serialized, so there is no encoder,
cache key or format version.

### When a save takes the warm path

`VELT_DEV_WARM=off` takes the cold front end for every save. Every cold build in `velt dev` keeps
its state for the next save. The warm path helps only while the program keeps
running: a program that exits is started again as a new process, with a full build.

A save takes the cold front end when:

- the change detection finds anything but body edits, a function it names is not found, or more
  than one declaration has its name (methods are named by kind: `T.get v`, `T.set v`,
  `T.static make`);
- what the source rewrites and scans find of the program differs from the kept check's: every
  rewritten module but the edited ones, whose bodies are checked as the rewrites leave them, and
  the scans' and rewrites' side outputs, such as which generators are thrown into;
- the program's source answers a question otherwise that the kept bodies went by (velt_sema
  `source_answers`): whether the program makes a `Proxy`, which traps their handlers may have, or
  whether a parameter somebody asked about is only called. Another edit of such code stays warm;
- the edit changes which array and object literals are written through `any` in code it did not
  touch: that code's checks read it;
- the edit moves any other definition of its file: the kept code of those definitions holds its
  old source positions, which lowering would resolve against the new text. A body whose length
  changes moves nothing as long as it stays within its room ("Room for edits" below);
- an edited function's inferred result type or what it throws (its throw sources, by kind and
  type) changes: other bodies' checks read them. Of a variable, that is its type, with what the
  closures named in it take, give and throw, whether it is kept in the module state, and its value
  where it is a function or a static atomic. The value of a constant that is an object or a call
  others don't read: they call the function that makes it (hot-reload.md "Module state"). Of any other
  constant they hold copies, and are checked again with it ("A. Change detection" below);
- the edit is the first to need a std module that can't be added to a check that has begun (one with a
  class that extends another, as those of `JSON` and regular expressions have). Any other is loaded for
  the reload, and what the edited code is the first to reach of std is checked ("The first use of a
  part of std" below);
- the edited bodies report any diagnostic (warnings included, which the cold build then shows),
  or the reload needs another round of the throws sets, the sharing retry, or generated code the
  kept check did not generate;
- a std file whose module is in the hook library in use (veltc `prebuilt_jit.rs`) isn't what the
  library was compiled from any more: the kept check loaded nothing of that module;
- the warm path fails with an internal error (a panic): the kept state is dropped and the cold
  build keeps a new one.

After a warm check, the lowering may still be done whole (step 3E below lists when). A warm
reload reports what a cold one would: the warnings of the code the edit left alone, kept in the
context, are printed again on every reload.

## Compilation

The warm path is made of parts that each fall back to the cold front end when unsure. Step 2 is
the counted types; step 3 is the body-edit fast path, parts A to E.

### Step 2: the counted types carried over

Lowering lowers the whole program again while a pass finds more types that must be counted
(`lower/boxing/`), so a cold lowering is usually two passes, the first one only to find them. The
dev host keeps the counted types of each version (`velt_vir::CountedSeed`, in
`crates/velt_vir/src/lower/boxing/seed.rs`: types by their stable spelling `Cx::type_key`,
definitions by qualified name) and hands them to the next version's lowering
(`LowerOptions::counted_seed`, `velt_vir::lower_seeded`), whose first pass then already uses them
and is the only one when the edit counts the same types.

An edit can change what a name is: an object literal of an interface is a struct while its methods
don't use `this`, and a class once one does, under one name. So each counted set takes a name only
when what it names belongs in that set now (`lower/boxing/set_kinds.rs`), and where several types have
one name, all that do. A debug compiler asks the same of every finished set.

Two builds of one program can count different types and both be right. The first pass of a build from
nothing copies an object that a later pass counts, and the copy's parts stay counted; over a start the
object is counted from the first pass on. So a set isn't proved by comparing it with another build's, but
by the last pass, whose code is the program's: what its facts ask for, closed from nothing, lies in the
set. A debug compiler checks that at the end of every lowering (`lower/boxing/needed.rs`), and
`VELT_DEBUG_COUNTED=1` prints it as `needed types`.

Counted sets only grow within a lowering, so a type an edit stops needing stays counted until the
host restarts: a representation the cold build would not pick, with the same behavior. The one
counted fact that is behavior, whether an `RwLock`'s `read` is exclusive (`lock_exclusive`), is
never seeded; a seeded lowering that ends with a lock that only a weak or proxy fact makes exclusive is
done again without the seed. What is weak-capable is carried, as the running program's objects are
so: an edit that drops the last `WeakRef` of a class leaves it so, or, where the program no longer
loads what releases such objects, is lowered without the seed and restarts. The types that may hold a
proxy are carried in a program without a lock value: each pass finds the ones that the types of the
pass before lead to, so a program that proxies its state took three passes and more to find them
again. A version that makes no proxy any more is lowered without the seed. Also carried is that
nothing observes the program's `await` steps, which only a whole pass can tell. The same seed
tells the host whether the running program's values fit the next
version's code (`CountedSeed::representation_change`, hot-reload.md "Classification").

`velt dev`'s first version starts from the counted types its last whole lowering of the program left in the
build cache, or the last debug build where there is none: one pass, where a start from nothing takes
two to four. A restart is such a start too. The entry is `velt dev`'s own, with the limits
of a build's below: its versions keep every entry of every table for the versions after them, so more
is counted, and a build that started from that would be larger than one from its own entry.

A debug `velt build` or `velt run` starts from the counted types of the program's last one, kept
in the build cache (`veltc`'s `driver/last_counted.rs`, `velt_vir::lower_started`), and lowers the
program once where a first build takes two to five passes. As in `velt dev`, nothing is taken out of
them: what an earlier version shared stays counted. The program does the same, but a debug build
after an edit may be larger than a first build of the same source. Two things can stay:

- **A type's counting**, about 3 KB for each class that is counted only for the older version (its glue
  and tables, with debug information), and the cycle collector, 60 to 70 KB, when no class forms a
  cycle any more. A program of 375 KB became 446, and one whose 30 classes and interfaces all
  lose their only sharing 584 instead of 440.
- **A part of std, or copies of functions.** Where a program held functions as `any` and wrote an object through one, and
  neither is left, 1,690 KB was built instead of 688, and later builds took 15 to 20% longer. An
  `RwLock` is alike: the functions built for its readers (`_K`) stay after the last one, 81 to 348 KB in four
  programs (22 to 35%).

These are measured cases, not a limit. (`crates/veltc/tests/last_counted.rs` holds a program of its
own, which keeps the collector, to 5% over sixty edits.) So both have an end:

- When the program's own code no longer does something with `any` that it did in the last build
  (`Cx::asks`: writes, calls, `in`, keys, functions held as `any` and so on), or nothing asks any more for a
  flag that something asked for then, or the last `RwLock` is gone, no start is kept: the next build lowers from nothing. The part of std stays for
  that one build. Another name read or called through `any` doesn't count.
- After 50 builds that started from another one, the next lowers from nothing, and at once when 10% more is
  counted than the last build from nothing counted. That second rule only stops growth: what the
  last build from nothing counted itself stays until the 50th.

The first build of a program in another place, a second checkout of its repository say, starts from what its
last build anywhere counted: the package's name and the file in it say which program it is
(`last_counted.rs` `Named`). That may be another version, or another program with the same name, so it
counts as a build from nothing: only what the program itself asks for is left for the next one, and a start
that names a part of std the program doesn't use is none.

A start numbers definitions that share a name, such as the object literals of one interface
(`Ctx literal#0`) and the interfaces made for literals of one shape (`boxing/seed/names.rs`), and lists the
types lowering made in the order it made them. So a debug build that follows a first build of the same
program counts each as that one did, and its code is the same, byte for byte. After an edit that takes
one build more: the first build after it can still hold what only the version before needed, and
the next one can be smaller; from then on they are the same. A definition of a shared name that the edit
adds, removes or moves shifts the numbers, so another one is counted without need, if it is of the set's
kind. `velt dev` compares the
running program's objects by these names, so its seed has no numbers. And a check by units puts all
of std's types in the table, so only types whose definitions a start's names mention are spelled
(`boxing/seed/wanted.rs`).

An edit that adds a closure, or a table of a class or an implementation, takes no pass for that alone: the
trace glue, which looks through them, is built when every other function of the pass is
(`late_answers/traces.rs`). A class the edit makes counted takes one.

An edit that takes the last weak map costs one more pass, which finds that no closure's environment is
traced. `velt clean --cache` or `VELT_BUILD_CACHE=off` gives a
build from nothing at any time.

The exceptions of the seed hold here too: where a lock's `read` is exclusive only by a weak or proxy
fact, or the program makes no proxy any more, the program is lowered from nothing. So it is where
lowering stops or reports an error with the old types: they may ask for a std function that this
version doesn't have. Release builds, source generators' hosts, `--emit` and builds that print their
key never start from another build, so they don't depend on what was built before. A comparison of
debug builds has to give both the same start.

### Step 3: the body-edit fast path

Per save:

1. Parse only the changed files (`velt_loader::reparse`, into the kept check's modules:
   `KeptCheck::reload_reparsed`) and compare each top-level definition with the running
   version's by its source text.
2. Check only the changed bodies, in the kept checking context, with every other definition's
   results fixed; then run the passes after the bodies' check.
3. Lower the functions of the edited files in the kept lowering context and splice them into the
   running version's program; verify and optimize only the changed functions, and hand them to
   the JIT, which compiles only what changed.

**A. Change detection** (`crates/veltc/src/dev/edits.rs`). Each top-level definition of the
program's files, and of those of the packages it uses by path, is kept as its *shape* (its source
text with every body cut out) and the text of each body, by name. The bodies (`velt_syntax::bodies`) are those of functions, methods and
constructors, and the initializer of a module-level variable or a static field: all of one that is an
object or a call (`const CARD = { gap: 5 }`, `const App = component(() => { … })`) or has no function
literal in it (`const GAP = 18`), of any other the function literals in it. A save
changed nothing, changed some bodies and nothing else, or changed something else (a signature, a
type, an import of another module, a definition added or removed), which takes the cold front end. With an edited constant
whose value the code that uses it holds a copy of (a literal, a list, what is computed of these) go
all bodies that name it or a constant computed of it, as if edited too (`edits/users.rs`): the check
wrote the value into them or decided by it (`case GAP:`), and lowering stored it with them. They are
found by name in the text, so one with a variable of its own of that name is checked for nothing and
none is missed; named outside a body, the constant's edit takes the cold front end. An import that names more or fewer
things of the same module (`import { Button, Switch } from "./ui"`) is an edit too (`edits/import_names.rs`): the
module is loaded, so the reload binds the names in the file's scope again (velt_sema
`kept_imports.rs`) and checks the bodies that name them, found by name in the text as well. The cold front end
takes an import line more or fewer, another path, an import for the module's effects, one that was for types
alone and is no longer (the modules' order may change), a namespace, a name that hides a global, and one named
outside a body or in a list of exports. Comparing source text is
conservative: a comment inside a body counts as a body edit, and one inside a type or a parameter list
as another change. A comment or a blank line between two definitions changes no code: the file's functions
get their new lines (below), and no body is checked again. A reload checks again the bodies changed since the kept check and those changed
since the running version (`located_since`): a body edited and then undone is the kept check's
text again, but the running version has the edit. `velt dev -v` reports what a save changed.

*A definition more.* A function, a constant, an interface or a type alias that a file has more than before,
wherever it is written (`edits/more.rs`), is an edited one too: the kept context, which never had it, collects it
after the declarations it has (`kept_more.rs`, `collect::collect_more`), so no item and no definition gets
another number, and its code is checked with the edited ones. The kept check stays the one without it, so each
later save makes it again from its text, and one that changes its type or name, or takes it out, is no other
edit than one of a body. Lowering lowers it with its file: only code that was edited can name it. A constant that is
kept in the module state (a component, an array) gets its slot where a cold check has it, by its place in the text;
that moves the slots after it, so the program is lowered whole, and it starts again, as with any slot more. The
cold front end takes:

- one whose name the file uses already or that means something there (a global, a type, a tag, a name it exports),
  since code that isn't checked again would mean the new one;
- an exported one in a module that is imported or exported whole (`import * as`, `export *`);
- `main`, a default export, a `let`, a class, an enum, and any in a file with top-level statements;
- one that is larger than the room before the next definition, and one that is taken out of the kept check;
- in a program that views objects as other types, an interface, a type alias and a constant that a call makes
  (`component<Props>(…)`): the program's facts tell of its views as one, so the check would be refused after
  all its work (`More::adds_views`).

*Room for edits.* The kept code names places by their byte offsets, so an edit must leave every
other definition where it was. A build that keeps its check therefore gives the program's own files
room (`velt_common::Room`, made by velt_loader's `EditRoom`): 4,096 blanks at the end of each body,
before the closing brace, or after an arrow's expression or an initializer (256 after a constant's that
is a literal or the like, and after an import's names), and 2,048 before each top-level definition and at the end of the file, for a comment or a
definition there. The source map holds the text with the
blanks, which is what is parsed. A reload fits the new text into the kept build's room: each body's
blanks shrink or grow by the edit's change in length, those before a definition by that of the comments above it, so what follows keeps its offset, and no kept
position is ever changed. Lines and columns leave the blanks out (`SourceMap::line_col`, lowering's
`LocMap`): there is no line break in them, and they count for nothing on their line, so panics, line
tables and diagnostics show the text as written. Lines are resolved from the new text when the
edited file's functions are lowered again, so those after the edit get the lines they have now, and
so are the functions of other files whose code has places of the edited one (a constant evaluated
where it is used). The expressions' numbers (`ast::NodeId`), which an added expression shifts, are
left out when definitions are compared. Each place with room is told from the others by the name of its definition, and a definition more takes its
place from the room before the next one. A body or a comment that outgrows its room takes the cold front end,
which makes new room.

Each line of code in a body has 32 blanks before it as well (`velt_syntax::bodies::starts`), so an edit moves
nothing after it in the same body either: the next lines' blanks take up what it adds, line by line, and the
body's own what is left. The check keeps places within a body too (a key that is a name, a nested function), and
whoever keeps one more has nothing to do for it. `Room::refit` tells the lines an edit adds or takes away from
those that stay by the text between them. Only a place in the edited line, or one so near after it that the blanks
between don't reach, moves: such a save takes the cold front end, once.

**B. Interface summaries** (`crates/velt_sema/src/interface/`). A hash per function of what other
code observes, and one per kind of program-wide fact a body can change, computed from the checked
HIR by structure and name (never by `TyId`, `DefId` or `Span`, which move when a body changes) and
compared between versions. After a body edit, `velt dev -v` says whether everything but the
edited functions and their closures kept its interface. What a fact says of single definitions is
kept apart from what it says of the program, so a comparison tells three things: the fact says
something of definitions only one version has (a type the edit made, a part of std it is the first to
reach); it says something else of std's definitions or of types without a name, which no code of the
program declares (a class of std's whose fields newly reached code assigns); or it says something else of
what the program declares. The last alone sends the save to the cold front end. Facts sema keeps out
of the HIR (which functions return fresh values) are not in the summaries.

*The first use of a part of std.* An edited body may name, or need, what no code of the program did.
- *Loading.* The kept check keeps the load's state, and a reload has a loader that goes on from it
  (`velt_sema::Late`): a std module the edited code demands is loaded and added as in a first check, and
  so is a global (`std/prelude/global/`) that it is the first to name (velt_loader
  `globals/in_reload.rs`). What was loaded stays with the kept check; the next reload adds it again
  without reading a file.
- *Lowering.* A kept function was lowered by the answers it got: that std has no such function here,
  that the program doesn't need a hook, that nobody assigns a type's objects. Lowering notes those
  questions (velt_vir `lower/not_there.rs`), and a splice compares the answers. Where one is another
  now, or a fact changed that no note covers (implementations, the tables of extra keys), the program is
  lowered whole; `velt dev --timings` says why.
- *Numbers.* Lowering makes types of its own, numbered after the program's. A type the edit brings is
  numbered after those (`kept_numbers.rs`), so the kept ones keep theirs.
- *Module state.* A module with a module-level `let`, or a constant that is made when the program
  starts, changes the state every version shares: the save is checked cold, as one that adds a `let`.

**C. A kept checking context** (`velt_sema`, used by the dev host only). The checked `Ctx` is
consumed and changed by the finishing steps (`crates/velt_sema/src/program.rs`: layouts merged,
readonly types erased, the definitions moved into the program), so the host keeps a clone made
before them.

- *C1, a cloneable context.* `Ctx` is `Clone` by derives: what it holds by value is copied, and
  the `Rc`s in it point to data that does not change. A clone shares what it borrows: the modules
  (unchanged) and the std modules loaded on demand (`StdLoads`, which only grows, so sharing it is
  sound). `VELT_SEMA_CLONE_CHECK=1` builds every program also from a clone and compares the two
  field by field (an `ICE` shows the difference), which shows that the clone holds what the
  finishing steps read and that nothing they change is shared
  (`crates/veltc/tests/clone_check.rs`). It does not show independence in general: a shared cache
  keyed by `TyId` passes it, since both builds intern types in the same order. Caches outside
  `Ctx` keyed by `TyId` or `DefId` (`locked_props::MEMO`) are reset by `module_state::build`,
  which every reload runs.
- *C2, an owning kept check* (`crates/velt_sema/src/kept.rs`). A `KeptCheck` holds the clone
  together with everything it borrows: the rewritten modules (the source rewrites' last copy),
  the loader's modules when it borrows them, the generated modules given with them, those
  generators made during the check, and the driver's `StdLoads`. The check offers it as a `PendingKept`; the driver hands over its vectors,
  and `PendingKept::adopt` takes them only if their heap addresses are the ones the clone
  borrows. An address cannot tell a vector from another allocated in its place, so `adopt` is
  `unsafe`, and its one caller says why the vectors are the checked ones. All the `unsafe` (the
  clone's lifetime erased, its drop first, `Send`, `adopt`) is in that one module.
  `borrows_only_what_it_owns` checks that every module the clone reads lies in a buffer the kept
  check owns. The clone shares no generator. A check in which generators
  ran is kept too, so the first edit after a start is warm; where their code needs a check of its
  own (`needs_rewrite`), the last check is the one kept. A script whose variables `script_locals`
  moved into `main` (another copy of the modules) keeps nothing.
- *C3, the reload* (`KeptCheck::reload`, `driver::compile_for_jit_warm` in
  `crates/veltc/src/driver/warm.rs`). The kept check holds the context from after the bodies'
  check (before the passes that follow it) and the final one; each reload clones the first, so
  nothing drifts from one reload to the next. In the clone, the edited bodies' first checks are
  undone together (`recheck::forget_all`), each body is given its declaration from the new text
  and checked again in the order of the first checks, the program's live code is walked again
  (`lazy_std::reach_again`), and the passes after the bodies' check run over the whole program
  (`kept_reload::reanalyze`). A variable whose initializer holds an edited function literal has its
  whole initializer checked again: the check records what each initializer's check added, as it
  does each body's (`recheck_records::record_global`). The refusals listed under "When a save takes the warm path" are in
  `crates/velt_sema/src/kept_reload.rs`.

- *C4, answers that still hold* (`crates/velt_sema/src/kept_rules.rs`). Between saves, once, a
  clone goes through the passes up to the mode inference, and what they answered is kept. Every
  reload starts from the kept check and checks all functions edited since again, so these answers
  are always the kept check's and no series of edits makes them stale. A reload runs the passes
  before the inference over the whole program. Where they leave every other function as they left it
  for the kept check, and the edit made no definition and no type, the inference
  (`ownership/again.rs`) visits only the edited functions, with their closures, in the kept check's
  finished surroundings, from their bodies as checked. What others can read of them (their modes,
  what they change; `answers` names every field of both records, so a new one doesn't compile
  without a decision) is compared with what the same visit gave of the kept check's body. The same:
  nobody else is asked. Another: those that read it are visited too, each from its body as checked,
  since an answer may have become weaker. Every other function is then as the inference left it for
  the kept check. A circle of calls (which can hold up its own answer), a changed method that shares
  a slot with others, a program that begins or ends to keep borrowed function values: the whole
  program is asked, as before. A debug compiler, or `VELT_RELOAD_CHECK=1`, runs the whole inference
  beside it and compares every definition and table.

  The clones share the definition tables (`DefTable::share`): each has an entry of its own from its
  first write on, and a write of the shared part stops the compiler.
  A pass that only reads a function is lent
  it where it is (`DefTable::lend`), so a function nobody wrote since is known to be the kept one.

- *C4a, the graph of the libraries* (`crates/velt_sema/src/ownership/local_async/graph/build.rs`). Which async
  closures stay on their task is found on a graph of where values flow, before the modes. Every check walks the
  libraries' functions first, then the program's own; the kept check has the graph as it is in between
  (`Libraries`), and a reload walks the program's own functions on a copy of it. It stands while the same functions
  of the libraries run, the implementations and the functions used as values are the same, and the passes before
  wrote of the libraries' definitions what they wrote then. All after the walk is done over the whole graph, so
  nothing of an answer is kept. A debug compiler makes the libraries' graph anew and compares every field.

- *C4b, passes over one body at a time* (`crates/velt_sema/src/kept_block.rs`). Soft moves, what may be moved, the
  uses after a move, and the shares and cells that come of them each read one function with its closures. Where
  the modes were asked of a few functions (C4), these passes look at those alone (`ForReload::only`, which
  `unit_fns`, `unit_defs` and `walked` go by), and every other function is put as it was after them in the kept
  check. Compared before: what functions throw, which is inferred in between, and the types and implementations. A
  check where these passes keep a constant keeps no answers of them. What is kept of the bodies is written out (`DefTable::written_out`): 14 MB in
  the largest app. What is written after them is written over it, so C5 has only the edited functions to look
  for. A debug compiler, or `VELT_RELOAD_CHECK=1`, runs them over the whole program beside it and compares.

- *C5, checks asked of what reaches an edit* (`crates/velt_sema/src/kept_checks.rs`). The clone of
  C4 goes on through the passes to the last check, and what three checks found is kept. In a reload,
  *other* are the functions that aren't, in body or record, as in the kept check where the first of
  the three begins; only those one of the two checks wrote are compared. *Reach* is the functions
  other and all that reach one, however far (`ownership/reach.rs`): by a call, a value, a constant
  that holds it, a closure its type names, a slot, a generated body. A function that isn't in reach
  has everything below it as in the kept check, so what is found of it from its body and from those it
  names is what was found.
  - `check_exclusive` (`ownership/exclusive/again.rs`) is asked again of reach. What it knows of each
    function (what a call of it may replace, which parameters reach a function value) is the kept
    check's where the functions other say what they said, and found anew over the program otherwise.
    It also looks sideways, where a call may run any function value or hook of the program: what such
    code may write is found anew and compared, and the functions whose check asked such a question
    are noted, and asked again every time.
  - `check_locked` and `module_state::check_locked_access` look downwards, at what runs below the
    callback of a lock. They are left out where none of that is other and the program as a whole says
    of locks what it said (`facts::Said`: where locks are taken, which functions are given to
    others, what is converted to an `any` or from it). What runs under a lock now and didn't before is
    named by a function below a lock, which would be other, or given to one that takes a function
    there.
  - What each function says is a record of its own (`crates/velt_sema/src/facts/`): a list of facts,
    each a kind and a hash of what it is about, made of names and structure and of no number or place.
    It is made when nobody waits, from the kept check's bodies as the modes leave them. A save reads it
    and never writes it, so it holds after a save that is refused, called off or taken back; a restart
    makes it anew. Things that share a name are told apart by their numbers, so the facts are good within
    one kept check and are not written to disk. Each save asks four functions the edit left alone, others
    each time, whether they still say what the record has: if not, the kept check is another program's, and
    the program is checked cold. A debug compiler, or `VELT_RELOAD_CHECK=1`, asks all of them, and compares the facts with the same made of the
    program's own numbers.
  - The whole program is asked where a class, a variable, a type or an implementation is other, where
    reach holds a function that runs without being named (a hook, a generator), and where anything is
    reported.

- *C6, the calls of generic code* (`crates/velt_sema/src/kept_calls.rs`). `record_keys`, `struct_tuples` and
  `undefined_args` carry what a generic definition needs to all that instantiate it, and report where a type
  doesn't do. They go by the calls and types the bodies have (`inst_sites::Uses`). A reload leaves them out
  where the program says the same calls and types (`facts/calls.rs`): what is about concrete types may be said
  by any function, what is about a function's own type parameters is its own. Of the kept check there is a
  count for each fact and a number for all that one function says; what an edited one said is asked again of
  its kept body. The functions asked are those the modes were asked of again (C4), as all others are as they
  were. The types these checks made in the kept check are made again, so that later ones get the same
  numbers. The whole program is asked where a type, an implementation, a function value or what a function
  throws is another. The JSON types' check, which runs between them, isn't left out: it notes places that the
  check of object copies reads.

- *C7, the views of objects* (`crates/velt_sema/src/view_refusal/kept.rs`). Which casts of an `any` make a view
  is looked for by type over the whole program: what it converts to `any` and from one, which fields it writes,
  deletes or tests. The kept check's answer is taken where the calls and types are the same (C6), the tables the
  look reads are (`tables`), and the edited functions say nothing for the first time and nothing for the last
  (`says.rs`, counted as in C6). A field that another function writes too is no news. Types are
  compared by their numbers. The passes before make types too, and a reload, which runs some of them over the edited
  functions alone, may make others: the answer is taken where the types it names, and all before them, are the
  same (`names.rs`). Taken again in every reload: which conversions are only read,
  the casts of records and of generic code, and who sees the object of a cast, as they follow a value from
  function to function. No answer is kept where the look adds to what it reads. The types the look made in
  the kept check are made again in the same order, as in C6, where those before them are the same. In a large
  program they often aren't, and the numbers are others already. They are made before the reload's own
  questions, which would make some in another order. A debug compiler, or `VELT_RELOAD_CHECK=1`, looks beside it over the whole program and compares.
- *C8, which closures change what they captured* (`crates/velt_sema/src/ownership/local_async/record/again.rs`).
  `record_changed_captures` walks what each closure's body and all it calls do with what it captured. A reload
  asks again the closures outside every other that reach an edited function (as C5), and those whose walk looked
  sideways: at the program's function values, or at what its literals store in a field. The others keep their
  answers, as long as what the walks know of the whole program is what it was: that is a list of facts for each
  definition (`record/says.rs`), by the same scans, with a count of how many say each. They are told by numbers
  of types and definitions, good within one kept check. What a function stores by key is said by its summary,
  in its own parameters, so a call more that stores nothing says nothing new (`keyed/said.rs`). Where the program
  says a fact for the first time or no longer, all closures are asked, and `-v` says what the fact is about. A
  debug compiler asks all of them each time, and compares.

- *C9, edits that stay within their functions* (`crates/velt_sema/src/kept_within/`). Most lines changed in a handler say
  nothing new to other code: they compute, ask and write numbers and texts, and read and set members of objects the
  function has anyway. Then no pass goes over the program. The kept check's context is kept once more, at the end of its
  passes (`Ended`); a reload takes a copy, puts the edited functions in as checked, and runs for them alone
  the passes that write a body: which closures borrow, the modes, the passes over one body, and
  the exclusive access. The program is built of that. Everything else in it is the kept check's.

  What a body says is two lists of numbers (`says.rs`). *Its own*: each object, function and array it makes, calls, gives
  on, stores or returns, as a whole expression with the variables it names; each variable it captures; what it reads
  and writes of the module's variables. The two versions have the same. *In common*: which fields it reads and writes a
  number or a text of, which types it converts, which functions it calls with these alone. One may come or go where
  another body says it too, by a count over the program. The functions whose calls are in common are std's that take and
  give numbers and texts and don't throw, and the program's own that keep to what they are given (`calm.rs`): they pass no object
  on. What is in neither list is the body's own: variables nobody captures, conditions, loops, the order
  of it all. Order matters to what a task is handed, to locks and to `await`, so a body that has one is refused.

  Compared besides, as no body says it: the order in which literals write their keys, what is reported, the code of the graphics
  card (`gpuCode` prints bodies), the value a field is given beside a `spawn`, and what has its
  place in the edited text though it is made for others. After the modes: what others read of the function (C4), and what a
  call of it may replace (`exclusive/stores.rs` `tell_others_the_same`). Anything else, and every other edit, goes over the
  whole program as above.

  The guard is that the same passes run first for the *kept* bodies of these functions and have to give what the kept
  context has: a pass that writes into one of them and isn't among these shows there, and the edit goes the other way. In tests each version is compared with a cold
  build. Whatever table such an edit leaves another than the kept check's sends it the other way too, but for those named (`NOTED`), of which it is known why. `VELT_KEPT_WITHIN=off` turns it off.
- *C10, the kept check made again* (`crates/veltc/src/driver/warm/renewed.rs`, `Carried::renew`). The answers are of the
  sources the kept check was made of. A save that says something new (C9) leaves them behind: every save after it says
  the same once more, and goes through all the passes. So once such a save is answered the program is checked again as
  it is now, by the cold front end and without a lowering, and that check is kept in place of the one before, whose
  answers are found anew (C4 to C9).
  It is taken only if it is the program that runs: `KeptCheck::stands_for` gives it the numbers of the finished
  program at hand (`kept_numbers::align`) and compares every definition with its places. Compiled code names a file by its id, so
  the check's files have those of the version that runs (`SourceMap::as_in`), and every file that no save changes holds
  what it held. Where anything is otherwise (a file changed meanwhile, a library of std's hooks that is there now) the kept check
  stays, and `-v` says why.
  Nobody waits for it: it runs on one core at the lowest priority (`velt_common::behind`). A save that comes ends it within
  milliseconds; what it made is dropped on its thread, which another check waits for, as part of what a check finds of std's
  libraries is the process's (`LastCheck`). At its height it takes as much memory again as the kept check, and gives it back.

**Literals alone** (`crates/velt_sema/src/kept_literals.rs`). Most saves of a program one looks at
while writing it change a text or a number in a body. After the edited bodies are checked again
(C3), they are compared with the running version's, as that version's check left them. When they
differ in the values of literals alone, which no check, pass or lowering reads, the passes would
answer as they did: the finished program, which the kept lowering holds, gets the new values and
positions (`LiteralEdit::apply`) and is lowered again for the edited files, without comparing or
making anew what lowering knows of the whole program.

A literal counts only where its value goes to the running program and nowhere else: an operand, a
value assigned, returned, stored or printed, an argument of one of the program's own functions or
classes or of a function value (`const count = signal(1)`), an argument of a method that the object's
table answers (an interface's, one with an override; a number alone where the object is std's), a number
given to a function of std's (`setTimeout(run, 100)`), a member of a union. A text between tags is one like a text in quotes.
Not a key, an index, a pattern, a format, or a text given to one of std's functions; and one whose type
changes with it (a literal type) makes another body. The bodies are compared by their whole text,
without the free literals and positions, so whatever else differs takes the way above; `velt dev -v`
says what differed first. Two checks read the value of a free literal, and are asked about the old
and the new body: whether a field that is assigned one has it already (a change after a `spawn`
counts, one that changes nothing doesn't), and whether a function of std's takes the number
(`toFixed(200)` fails, so a constant made of it is made once). Where the answer differs, the edit
takes the way above. So does an edit in a `@gpu` function or in one it may call: `gpuCode`'s
text of them, printed from their bodies, is in the finished program.

The value of a constant is such a literal too. That of one made by a function of its own (an object,
a call) is code of that function. Any other is written into the code that reads it, by the check or
by lowering; the bodies that name it are checked and lowered again with it (above), and its value
counts where each of them reads the constant as it would a literal that counts.

No body says in which order an object literal writes its fields, and the program lists an object's
keys by it, so that is compared apart (`kept_orders.rs`).

**Plain expressions** (`kept_plain.rs`). Where more than literals differs, the bodies are compared once
more without their plain expressions: a number or a truth value made of literals, variables, fields,
lengths and operators that can't fail (whole numbers are divided by a literal alone; `===` also of what
may be `null`), in the places where a literal counts and in conditions. Such an expression makes and gives away no object, calls,
stores and captures nothing, and no pass writes into it, so the finished program gets the new one in
the place of the old. What the passes do ask is which objects, texts, module variables and captured
variables a place reads (when a variable is let go, what another thread sees), so those must be the
same before and after in each expression, and so must the reads that can throw (a proxy's field). A
condition that is always true or false is none: it says what runs. The finished program must hold the
old expression as the check left it, or the edit takes the way above, and `velt dev -v` says why.
The copies a function has for calls that say which member of a union they pass (`call_copies.rs`) get
the new expressions with it. One that isn't in a copy was cut there with the code around it; an edit in
which `true` or `false` is written, by which a copy may be cut, takes the way above.

An optional field of an object literal that is given such a value, or is left out, goes the same way (a
property more in a page's `style`), but for a type whose layout is shared with one that adds fields
(`layout_merge.rs`), and only where the type's literals still agree on the order of its keys.

A new kind of expression belongs in the list only when no pass over the whole program asks for it: the
tests (`veltc` `warm_tests/plain.rs`) compare each version with a cold build.

What a reload can do before or after someone waits for it is done then: the clone of the kept
context is made once the host has answered the reload before (`KeptCheck::prepare`), and the used
one is dropped there.

**E. Splicing into the lowering** (`crates/velt_vir/src/lower/kept.rs`, `velt_opt`,
`velt_codegen_cl`). A dev build keeps its final lowering pass (`KeptLowering`), its optimized
program and what the debug optimizer learned (`velt_opt::DebugKept`). A warm reload's program is
spliced into the kept lowering: every instance of a function defined in a file edited since the
kept check or since the running version is lowered again, with what those newly reach, and only
the rebuilt functions come back (`Delta`). The delta is applied to the running version's
optimized program; only the changed functions are verified (`velt_vir::verify_changed`, with the
program-wide checks), optimized (`velt_opt::optimize_debug_delta`) and compared by the JIT
(`DevSession::reload_changed`). The session keeps the spellings of the running version's types and
statics and indexes over its facts (`dev/kept.rs`, made after a swap, when nobody waits), so only
the changed functions are fingerprinted and classified; where the program's tables did more than
grow, the facts are gathered whole again (`Facts::update`). `VELT_DEV_VERIFY=1` does both and
compares. The code is compiled from the part of the program it names (`dev/part.rs`).
A save that does not compile leaves all of this as it was, so the save that mends it lowers only
its own functions again.

The optimizer adds functions of its own after the lowering's, the allocator's wrappers
(`velt_opt::heap_calls`), and the kept functions call those by number too. The kept lowering leaves
them their numbers (`KeptLowering::leave_numbers`), so a function an edit first calls comes after
them.

What was lowered names types and definitions by their numbers, so a reload has to give each the
number it had. The bodies' check makes some and the passes after it make more, in the order they
meet things: one made too many by a body, or two in another order, gives all that follow another
number, and nothing can be spliced. So a body that is checked again makes what is its own in the
numbers it had (`crates/velt_sema/src/body/made_again.rs`: the class of an object literal used as an
interface, the interface of a literal with accessors, the adapters, deferred conversions and the
functions that list an object's keys, `expr/kept_lists.rs`), and
what it adds to the lists the passes walk stands where it stood (`body/recheck_places.rs`).
`unedited_bodies_of_a_program_come_to_the_same_types` (`warm_tests/same_types.rs`) checks this for any
program, one function at a time, and a refusal names the first type that differs.

An edit that adds a function literal, or takes one away, moves the number of everything made after it, in every
version since. So the finished program of a reload is given the numbers of the version before
(`KeptCheck::align`, `crates/velt_sema/src/kept_numbers.rs`), in one step between the check and the lowering:

- A definition is paired by its kind and name; several of one name by what other code sees of them, in their
  order. A type is paired by what it is made of, in the numbers of the version before.
- What is new comes after the end. A function that is gone leaves its place empty (`Def::Absent`); a type, and
  what a type is made of, stays in its place, where nothing names it, so one that comes back has its number.
  With more than 1,000 such places the numbers start anew and the program is lowered whole.
- An implementation is paired by all it is made of: one that is gone stays in its place if its type is gone too, and
  the order of two that may fit one type is as it was. Lowering asks about them by interface
  (velt_vir `lower/kept_impls.rs`): who asked for one that has more now is lowered again.
- The slots of the module state are laid out before, with the closures' numbers (`closure_names/slots.rs`), by the
  names of their variables: code reaches a slot by its place in the block and by a key that says when it is
  initialized, and both stay. A new slot comes after the end of the block, with a key between those of its
  neighbours; a gone one leaves its place, where nothing is made, if what it held needs no type of the program to
  be as large (a function, a text, a number, an array). Else they start anew. A splice builds again what is of all
  slots (the descriptor, the initializers of several, the drop, `lower/module_state/more_slots.rs`) and the
  functions whose params module state reaches now, or no longer (`Cx::reached_otherwise`).
- The numbers are given by the lists of fields that std's unit is saved by (`hir/numbers.rs`), so a field that
  holds one can't be forgotten. Where no number moved there is no step.
- What was paired is then compared, number by number: the parts of types, the implementations, and the code of
  the functions that the passes made and no edit is in. A difference lowers the program whole.

Two numberings live beside each other. The check's own is that of the kept check and what each reload adds to it:
the kept check, its answers for the modes, the constants it keeps and the bodies an edit of literals is compared
with go by it, and every reload starts from it. The program's is that of the first version lowered whole: the kept
lowering, its answers and the running program go by it. Only an edit of literals, which is put into the finished
program, is told the program's (`KeptNumbers`). Interfaces are compared by name and structure, and go by neither.

The splice is refused, and the program lowered whole (still from the warm check), when the type
table differs; an interface other than that of a closure of an edited file changes; lowering
learns a new fact (`boxing::Facts` only grow, so equal facts mean no other function lowers
differently; a closure more is none where values of its function type could already run code when they are given
up and refer to counted objects, or it brings neither); the counted types change (which closures the trace glue
looks into may: that glue is lowered again); a task becomes pinned; lowering reports a diagnostic; or
an answer lowering keeps between functions changes. Each such answer has a rule
(`crates/velt_vir/src/lower/kept_answers.rs`):

| Rule | Answers |
|---|---|
| taken out, answered anew from the new program, and compared (those about the whole program are kept when only literals changed) | about an edited function: whether it runs user code or is a known CPU check, an async function's state, a closure's environment, by-pointer params; about the whole program: the slots and globals code assigns, the params that may reach a function value |
| compared, and the functions that asked lowered again | what each function and direct callee stores, whether code assigns or writes a field, the closures trace glue looks into |
| taken out and made again for the edited function alone | what only the edited files' functions name, such as an async function's promise wrapper |
| kept | the rest, which depends only on declarations or on std |

What can throw ([errors](errors.md)) is an answer about the whole program that each function is compiled for. It
is not solved again where the bodies that may be others leave it what it was
(`crates/velt_vir/src/lower/can_throw/again.rs`, `renamed.rs`): their closures, whose numbers are others with each
check, are taken for the ones that are gone; a body that threw nothing must have come to nothing that throws, by
the answers there were, and one that throws must have kept a reason, or have another that was found before it
(two that throw because of each other are none). Values and promises are asked alike. Anything else is solved,
and compared for what the code that stays was compiled for. A debug compiler solves each time and compares.

The delta optimizer refuses when a helper inlined into callers, or a numrep parameter fact (a package's
functions, std's too, have none), would change. An internal error on the warm lowering builds the save
cold. Every refusal keeps a new lowering for the next save.

### Testing

`VELT_DEV_VERIFY=1` also builds every warm version cold in the host and compares the two, with their
diagnostics (`crates/veltc/src/dev/swap/compare.rs`). Where they differ `velt dev` says so and goes
on with the cold one. The reload goldens run in this mode and fail on such a line. One difference is
no fault: what a check found the whole program to need only grows in a kept check (std's `Construct`s,
such as a `%o`; the types frozen or read through views), so after an edit takes the last use away the
code still allows for it, as in a program that has the use elsewhere. The counted types are the same: the
code may take a string for one that is shared, which it no longer is. The check behind a version that was
handed over (`dev/swap/behind.rs`) therefore leaves out what the running version says of types and functions
its sources don't have (`CountedSeed::unlike`); it names anything else.

The random edits also run without the interface guard (`VELT_WARM_GUARD=off`), which is stricter than
`velt dev`. One edit is known to need the guard: a body with an object literal that has methods makes
the literal's type again, and the tables of its keys then differ from a cold build's.

`crates/veltc/src/dev/swap/warm_tests.rs` runs the whole warm path version after version, as the
dev loop carries it, and compares each program and its diagnostics with a cold build of the same
sources (aggregates, externs, statics and functions named by content): hand-written edits for
each refusal and random body edits of programs from the golden tests
(`warm_harness.rs`), of a few in every run and of all `lang` goldens in an ignored test, by shards. `crates/veltc/src/dev/swap/tests.rs` checks that the spliced and
delta-optimized program equals a cold build's VIR and that the warm path parses nothing again;
`crates/velt_sema/tests/kept_check.rs` checks a kept check's ownership.

## Runtime cost

Measured on a 10,000-line typed application (50 features), release compiler, a same-length edit
of one feature's function while the program keeps running, 10 saves each, save to swap: warm
0.30–0.34 s (median 0.325 s), `VELT_DEV_WARM=off` 1.07–1.16 s (median 1.12 s). Most of a warm
save is sema's whole-program passes after the bodies (`ownership_passes` alone is the largest);
the splice, optimizer and verifier take tens of milliseconds each.

Memory: a kept check of `http_hello` (375 modules, about 5,500 definitions) raises the host's
resident memory from about 230 MB to about 370 MB in a debug compiler. Most of it is the clone and
the moment the original and the clone are both alive during the finishing steps; keeping the
original and making the finishing steps leave it intact would save both. A clone of that context
takes 11–15 ms in a debug compiler. `velt dev -v` reports the kept check's size and the process's
memory.

A program's lowered functions are held as written bytes, not as lists: in a program of more than
256 functions each body is encoded in one block as soon as it is lowered (`LowerOptions::packs_after`,
`vir::Packed`), which takes far less room. What reads a body takes it out for that moment: `Function::whole`
for a look at one, `Program::whole` for a program that is compared or printed, `with_body` for a
pass that changes it. The parameters' locals stay beside the block, since a caller's code is made
from them. A pass that walks `Function::blocks` of a function that `is_packed` sees none, so a new
pass over a kept program asks for the whole one. The names of the program's types and functions,
which are only compared between two versions, are kept as hashes (`lower/boxing/seed/known.rs`).

## Limitations

- An edit that makes a body longer than its room (about a hundred lines more than it had) takes the
  cold front end once.
- Any change to an interface, a declaration, an import, std or a package takes the cold front end.
- `velt build` and `velt run` are fresh processes and gain nothing from the warm path; the
  [unit cache](build-architecture.md) is their counterpart.

## Not yet implemented

- **D. Per-function passes.** The other passes after `check_bodies` (the closures that stay on their
  task, throws, moves, exclusive access, the lock and thread checks) run for the edited functions
  with every other definition's results fixed, as the mode inference does (C4), instead of over the
  whole program. This is most of a warm save's remaining time.
- **Warm parse for every edit.** The host keeps each file's AST keyed by its contents' hash and the
  parse options (conditions, `define`s), with one source map for the session so unchanged files
  keep their `FileId`s; a reload that takes the cold front end parses only files whose hash
  changed.
- **Reused lowered functions for every edit.** A function's VIR depends on its checked HIR, the
  types it mentions and whole-program facts (counted types, union tags, class ids, parameter
  attributes). Keyed by a fingerprint of its HIR and the facts it read, as the specialization
  stage of [build-architecture.md](build-architecture.md) keys machine code, a function whose key
  holds in the new program reuses its kept VIR.
- **The library checked once per session.** The library is checked once as its own unit, frozen,
  and kept; a reload checks only the app's modules against it, plus the library bodies the app
  newly reaches ([build-architecture.md](build-architecture.md) describes the unit split). Each
  whole-program pass states what it reads of other definitions, with a test comparing its output
  after an app edit with the cold build's; a pass that cannot state it stays whole-program.
