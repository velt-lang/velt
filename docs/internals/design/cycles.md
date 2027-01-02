# Reference cycles: cycle-capable types, a collector for them, and `weak`

Status: partly implemented. Issue: [#3119](https://github.com/velt-lang/velt/issues/3119).

## Summary

Objects, arrays, maps and closures are shared references with a count
([semantics.md](semantics.md) "Compilation"). A count never reaches zero inside a cycle, so a
cyclic graph the program lets go of stays allocated, where Node frees it. Velt closes that gap
in three parts:

- the compiler finds the **cycle-capable types**: the counted types that can lie on a cycle of
  the program's ownership graph (implemented);
- a **synchronous cycle collector**, per task and written in std, looks only at objects of those
  types; every other object is freed at its last reference as before, and a program without
  cycle-capable types compiles to the same code as without the collector;
- **`weak T`** fields and variables take a type out of the collector's set for the cycles a
  program knows about, and a `hint`-level lint says where.

## Motivation

```ts
class Button {
  listeners: (() => void)[] = [];
  onClick(f: () => void) { this.listeners.push(f); }
}
class View { clicks = 0; button = new Button(); }
function mount() {
  const v = new View();
  const b = v.button;
  b.onClick(() => { v.clicks += 1; });   // the closure holds the view that holds it
}
```

Each `mount()` leaves the view, its button, the listener array and the closure's environment
allocated: each is referenced from inside the cycle. Node frees all of them. (The direct form
`v.button.onClick(() => { v.clicks += 1; })` is refused by the exclusivity rule, "this call may
modify `v.button` through another argument"; that is a separate TypeScript-compatibility gap.)

The cycles real programs make are of a few shapes, and most go through a closure, not a field:

| Shape | Example | Issues |
|---|---|---|
| A closure stored in the object it captures | listeners, callbacks, `onTick` | [#2688](https://github.com/velt-lang/velt/issues/2688) |
| A `const` used by its own closures | `const app: App = { use(p) { p(app); return app; } }` | [#1291](https://github.com/velt-lang/velt/issues/1291), [#1298](https://github.com/velt-lang/velt/issues/1298), [#1576](https://github.com/velt-lang/velt/issues/1576) |
| A function that holds itself | `f.self = f`, `const factory: any = function () { return factory; }` | [#1780](https://github.com/velt-lang/velt/issues/1780) |
| A data structure with back-references | parent and child, doubly linked lists, graphs | [#11](https://github.com/velt-lang/velt/issues/11) |
| A copy of a captured cycle per call | an async closure handed to an unknown callee | [#2438](https://github.com/velt-lang/velt/issues/2438), [#2726](https://github.com/velt-lang/velt/issues/2726) |
| A strong cycle through a weak key | `raw.self = proxy(raw)` | [#955](https://github.com/velt-lang/velt/issues/955), [weak-refs.md](weak-refs.md) |
| An ephemeron cycle across maps | `m1.set(a, b); m2.set(b, a)` | [#989](https://github.com/velt-lang/velt/issues/989), [weak-refs.md](weak-refs.md) |
| A cycle behind an opaque trace | a `WeakMap` value whose handler closure captures the key | [#989](https://github.com/velt-lang/velt/issues/989), [weak-refs.md](weak-refs.md) |

`weak` fields alone fix only the fourth row, and only in code that writes `weak`. Ported
TypeScript never does: UI frameworks with listeners and server renderers rely on the collector
Node has. Valid TypeScript runs as it does in Node, so a program Node runs in bounded memory must
run in bounded memory in Velt too.

## Design

### Goals

1. **No leak without annotations.** A program that frees a cyclic graph in Node frees it in
   Velt, whatever shape the cycle has (fields, closures, interface values, `any`, weak maps).
2. **Nothing for types that cannot form cycles.** The cost is confined to the counted blocks
   that can be part of a cycle. A program without them compiles to the same VIR as without the
   collector. Many programs have cycle-capable types only through dynamic values and closures
   (HTTP servers, `fetch`, `any` and proxies, JSX, timers, database clients), which is why the
   analysis splits closures and interface values as finely as soundness allows.
3. **Determinism.** Acyclic garbage is freed at its last reference, and `[Symbol.dispose]()`
   runs there. Cyclic garbage is freed at a collection point of the task that owns it.
   Collection points depend only on what the task did, never on time or on other threads, so a
   program prints the same output on every run.
4. **No pause for other tasks.** Each task collects its own objects on its own thread, between
   two of its own operations. Nothing stops the world.
5. **`weak` as the explicit tool.** A `weak` field or variable keeps a type out of the collector
   and reads as `null` once its target is gone, like Swift's `weak`.

Not goals: a tracing collector; collecting cycles that go through `shared` values (each side is
a separate copy with an atomic count); `FinalizationRegistry`.

### Cycle-capable types

A cycle needs an object with two owners, one inside the cycle and one that let go, so every
cycle contains at least one **counted block**: an object of a counted type, or one of the
blocks that are counted whatever their type: closure environments on the heap, captured
variables' cells, and the boxes interface values share their data in ([semantics.md](semantics.md)
"Which types are counted", "Closures and captured variables"). The last kind matters:
`const app: App = { use(p) { p(app); return app; } }` counts no type at all, yet forms a cycle,
because the method's environment holds the cell of `app`, which holds the literal. Uniquely
owned values are never in a cycle on their own, but one can sit on a cycle's path (a counted `A`
owns an uncounted `U` that refers back to `A`), so the analysis walks through uncounted types
without stopping there.

**The graph.** Its nodes are the types of the program after the counted types settle
(`lower_program`'s fixed point). An edge `A -> B` means "a value of `A` may own a strong
reference to a value of `B`":

| Type | Edges to |
|---|---|
| class | the types of its fields; for a class with subclasses, every built subclass (an object of that type may be one, with more fields); never the class itself or a base class, since "is a" is not "owns" |
| object type, tuple, struct, `T \| null`, union, `Result` | their parts |
| `T[]` | its elements |
| a generic class, struct or union `G<A>` | besides its parts, `A` for each type parameter that none of its fields or payloads mentions: `G` keeps it where its fields don't show, behind the runtime's pointers (std's channel core keeps its items in a block). A parameter a field mentions has its edges through that field, so one only a `shared<T>` or `weak` field mentions adds none (`Map<K, V>` and `Set<T>` keep theirs in fields) |
| function value of type `F` | the *closures of `F`'s key* (below) and the *generic closures*: environments, counted blocks, with edges to what they capture (a captured variable's cell is counted too) |
| generic function value | the closures of its interface's key, the generic closures, and its interface's node |
| interface value of type `I<A>` | the *`I<A>` node*, one per instantiation: its value, possibly a counted box, with edges to every concrete type an `I<A>` table was built for (an implementation is of one instantiation, fixed by the type it is for) and to the nodes of the interface types converted to `I<A>` |
| `any`, `unknown`, `object` | the *dynamics* node: edges to every type an `any` table was built for, the nodes of every instantiation of the interfaces converted to `any`, and the generic closures |
| closure environment, in a program that writes properties of functions through `any` | the dynamics node: its properties are `any` values it owns (`f.self = f`; std/lang/hooks/fn_props.velt) |
| `Promise<T, E>` | `T`, `E` |
| generator object (`Generator`, `AsyncGenerator`) | its fields, and every local of the generator functions made at that class type (the state of the function it runs) |
| `shared<T>` | none: a shared value is a copy with an atomic count |
| `WeakMap<K, V>`, `WeakSet<T>`, `WeakRef<T>` | their own fields and a subclass's, not their entries (the runtime's); a weak map adds `K -> V` from every type a key may be (the class `K` and its built subclasses, or the concrete types behind an interface, `object` or `any`): an entry keeps its value while the key object lives, the ephemeron edge |

**A pending promise** also owns the state of the async call that settles it and its reactions
(`.then` callbacks, the awaiter's waker). It is not garbage while it is pending: the task that
drives it holds it, so it is freed when it settles or its task ends. The graph has no edge for
that state.

**The set.** A counted type is **cycle-capable** when it lies on a cycle of this graph: in a
strongly connected component with more than one node, or with an edge to itself. So are the
closure environments of a key (with their cells) and an interface's or `any`'s boxes when their
node is. Classes are decided per hierarchy (by root class), as counting is, since a release
through a base class type may release a subclass object.

**Closures by key.** Each closure environment is filed under the key of the function type its
closure was made at (the closure expression's type, substituted). The key is sound because sema
never uses a function value as one of another type as it is
(`crates/velt_sema/src/body/expr/fn_widen.rs`): every conversion that changes what a function
takes, returns or throws makes a wrapper, a closure of the target's key capturing the source. The
few retypes sema makes without a wrapper keep the key equal by its definition: error-set
variables (`TyKind::Op`) are one marker, a `never` result is `void`, a generic function value's
key is its interface alone, and readonly twins, `unknown` and `any`, brands and the two forms of
an object type are one type. Closures whose own type is not a function type of fixed types
(generic closures) have no key, and every function value and dynamic value may lead to them.
Without keys, sema's wrappers (a closure that does not throw, converted to a function type that
may) would make every program with a wrapper cycle-capable, since "any closure" would capture
"any closure".

A wrapper and the function it wraps have one key where nothing thrown tells their types apart: a
function type whose values never throw is one type, whatever its `throws` clause says. The capture
of the wrapped function is then no edge. It was made before the wrapper and is never replaced in it,
so no cycle consists of such captures alone, and any other edge of the wrapped function's is the
key's own. Only in a program with closures without a key it stays an edge, as one may be wrapped.

**Interfaces by interface.** An interface value leads to the types its own tables were built for
and to the interfaces converted to it (`Upcast`), not to every implementation of every
interface.

**Acyclic classes.** A type can hold itself without its objects ever forming a cycle: a
copy-on-write tree edits a node only while no other reference reaches it and copies it
otherwise, so a node is never added below itself. By type such a tree is cycle-capable, and
every shared release of one of its nodes would go through the collector: a chain of a million
JSON nodes walked by `x = x.at(0)` (`tests/golden/std/json_value_deep_build.velt`) ran 61% more
instructions, 13 G of them buffering and tracing nodes that are never garbage of a cycle. std
marks such a class `@acyclic()` (std/lang/intrinsics/decorators.velt, as Nim's `{.acyclic.}`),
with a comment at the class saying why it holds; the analysis gives the class's node no edges
of its fields (`boxing/cycles.rs` `owned`), so neither it nor what reaches itself only through
it is cycle-capable. Only std can write it (sema: a class declared in std; a program can't
import the intrinsics), and a marked class that the program extends is analysed as any other,
since a reference of its type may hold a subclass with fields of its own. An entry of a weak map
keyed by one keeps its ephemeron edge. Marked: `JsonTree` (std/encoding/json/tree.velt), which
also takes `TreeObject` out; a regular expression's syntax tree `Node` and its compiled
`Program` (std/text/regex), each made over parts made before it and never added to after, whose
shared reads while a pattern compiles would otherwise go through the collector (a regex
program's startup ran 8% more instructions).

## Compilation

The analysis is `crates/velt_vir/src/lower/boxing/cycles.rs` (the graph and the set),
`cycles_keys.rs` (closure keys), `cycles_scc.rs` (Tarjan's strongly connected components, linear
in the graph) and `cycles_sites.rs` (where each type's values are made). Every build records the
facts it reads (closure environments by key, interface tables, generator states), and a build
that asks for the set computes it when each pass of the counted-types fixed point closes
(`Boxing::cycles`), so that the next pass's code can depend on it as it depends on the counted
types. No code generation reads it yet, so only the report and the lint ask (`Cx::cycle_facts`):
on every build the analysis cost 2.3% of a debug build's lowering at 10k lines and 8.8% at 100k
(the build-speed yardstick, #5278). The collector's lowering will ask on every build and pay
that, and its measurements include it. Until then the set takes no part in the fixed point's
comparison (`ClosedCycles`): a program compiles to the same code, in the same passes, as without
it. Where each type's values are made is recorded only for the report and the lint.
With `VELT_DEBUG_COUNTED` set, `velt` prints, next to the counted and weak-capable types, the set
of the program it builds (never of a build the compiler makes for itself, a source generator's
host or a prebuilt std object: `LowerOptions::debug_report`, #3633):

```text
velt: cycle-capable types: …
velt: cycle-capable sites: class View: src/view.velt:12:13, …
velt: cycle-capable cycle: <entry>: <a shortest cycle through it, node by node>
```

`crates/veltc/tests/cycle_capable.rs` checks the set on the shapes of the motivation table, on
programs that must have none, and on each edge kind, split and wrapper.

**Trace glue for closures.** The collector and the weak core find cycles the same way: by asking
each object which counted objects it owns, through trace glue ([rt_abi.md](../contracts/rt_abi.md)
"Weak references"). A function value's glue visits its environment
(`crates/velt_vir/src/lower/glue/trace_env.rs`). An environment's trace (`Work::EnvTrace`) walks
the same captures as its drop (`closure.rs` `build_env_drop`: owned value captures, and captured
variables' cells, counted blocks traced like a weak map's boxed value). The environment header
has no trace entry, which would change every environment's layout and the runtime's own
three-word environments (std/lang/hooks/fn_props_env.velt); the glue dispatches on the drop entry instead, one
function per closure instance (`Work::EnvDrop`). It compares it with the drop entries of the
closures made at the value's function type (`Boxing::env_traced`, by key) and visits the
environment with the matching closure's trace; an environment that matches none (made by the
runtime or std, or a drop entry a function property replaced) is left out, a leak at worst. In a
program with the collector there is nothing to compare: each such closure is in the program's table
(below) by its drop entry, and the glue asks std's `cycleEnvTrace`, which looks the entry up, for
the trace to visit it with. That is the same for every function type, so it stands where a value is
traced and no function type has trace glue of its own. What drops, copies and hands over a function value where
it lies, or an optional one, is one function for all types too (`one_for_functions.rs`), so a class
with a function type nobody else has costs its closure's glue and nothing for the type. Inside a
shape-shared instance the drop entry comes from the dictionary, per concrete type, so it is the
one the comparison names. Environments and cells on a path back to a weak key get `RC_WEAK`, so
in a program with such glue their releases take the weak-capable sequence (`Boxing::weak_envs`,
program-wide, so no shape question depends on it), and the transfer glue gives up a shared
environment through its drop entry instead of a raw decrement. An uncounted object (a class
instance with one owner, which the compiler does not count) is walked inline: its fields'
references are reported as its owner's, since the owner holds the only reference, so a closure
that reaches a key through an uncounted object holding a function value is traced too.

A generic closure has no key of its own, but its value does: it is filed under each generic function
type a table was built for it at (`closures_by_key`). Such a value is an interface value whose data
is a box holding the closure, as is a function held as `any` or `unknown`. The box is a counted
block, so the glue visits it (`Glue::FnBoxTrace`) and goes on from it to the environment; an `any`
table of a function type names that glue in its trace word, as the table of an object type does.
A box that the reference leading to it is the only one of is walked in place, as an array is.
With weak maps, or in a program with a lock set, a box belongs to its value alone and is walked in
place.

**Trace glue for class hierarchies and interface values**
(`crates/velt_vir/src/lower/glue/trace_dyn.rs`). An object of a class with a vtable may be any class
of its hierarchy, so the walk follows the fields of every built class of it
(`Boxing::built_classes`), and its glue calls the glue its class table holds in `SLOT_TRACE` (slot
−8, the walk of exactly that class's fields, `Glue::ObjTrace`). Every hidden slot of a table is
taken and the runtime reads some at fixed offsets, so the trace entry uses the one slot class tables
leave empty (interface tables of value structs keep their `BitsEq` there). An interface table has no
free slot, so an interface value's glue compares its table with those built for classes implementing
the interface (`Boxing::iface_traced`, from the tables lowering builds) and visits the object with
that class's glue, as a function value's glue compares drop entries.

**Trace glue for generator states** (`crates/velt_vir/src/lower/async_fn/gen_trace.rs`). A
generator's state holds what its function had live at its suspension, in places spill.rs chooses
after the poll function is built. So the trace runs in the poll function, as the close path does:
the case `TRACE_BIT | k` of each `yield` (and of the state before the start) visits the drop
entries the close path of `k` would drop, with their flags, and `f$trace` in the generator's
table runs it for a suspended generator. The weak-capable walk takes every local of the generator
functions made at a generator class type (`Boxing::gen_types`, from the `gen_frames` fact,
recorded in programs with weak references). Weak maps find cycles through handler closures,
class hierarchies, interface values and generators with it ([weak-refs.md](weak-refs.md)).

## Alternatives considered

**`weak` only, no collector.** Ported TypeScript never writes `weak`, so every program with
listeners or self-referencing constants would leak, against the rule that a program Node runs in
bounded memory runs in bounded memory in Velt.

**An opt-in collector, off in benchmarks.** An opt-in collector leaves the same programs leaking,
and benchmarks with the collector off would not measure what users run. The collector is per type
already (the compiler decides, `weak` opts a type out), and the 3% gate covers its cost.

**An incremental collector with bounded pauses.** It needs a write barrier on every pointer store
of a cycle-capable type, a cost on the hot path of every such program instead of only at
collections, and a far larger runtime. A program that cannot wait for a whole collection asks for
one in steps instead ("A collection in steps" below), which needs no barrier: its search only
guesses, and each group it finds is checked in one go.

**Keeping resurrected objects** (CPython's PEP 442: run the disposes, look again, keep the
resurrected objects with a "disposed" mark). It costs a fourth count-word bit and a mark check on
every dispose, for a pattern no known program uses; Node never runs a dispose for garbage at all.
A panic can become this later without breaking a working program.

**A tracing collector.** It would give up deterministic freeing of acyclic garbage and add a cost
to programs that have no cycles.

## Limitations

- Cycles through `shared` values are not collected: each side is a separate copy with an atomic
  count.
- The analysis is conservative where static types say little: a function value leads to every
  generic closure, and an `any` to every type an `any` table was built for.

## Not yet implemented

The cycle-capability analysis and the trace glue above are built, and so are `weak T`'s syntax and
checks (`velt_sema` `weak_types`: where it may go, its target, its `null`), its formatting, its
`velt doc` TypeScript output, its `--ts-compat` rule (`weak-type`), its slots in the weak core and
the lowering of a class's `weak` field and of a function's `weak` variable whose target is a class
(`velt_vir` `weak_fields`), also captured by a closure (`weak_captures`: the capture holds the slot
with a reference of its own, and a function value that captured one stays on its task), and of a
module's `let` (`weak_globals`: its module state slot holds the slot, used by one task at a time
under the module lock), and the `perf/cycle-capable` lint below. Other `weak` references (object
type and interface members, interface, array and map targets, a field declared with `?`) are
reported as not implemented yet,
and so are a transfer or a `clone()` of a value with a `weak` field and a destructuring of one.
They, the collector and `clone()` of cyclic graphs are accepted design, described here.

### The collector

Synchronous cycle collection by trial deletion (Bacon and Rajan 2001; the scheme of Nim's ORC),
restricted to cycle-capable types. The weak core's ephemeron trial ([weak-refs.md](weak-refs.md))
is this algorithm over one small subgraph; the collector generalizes it to a root set and shares
its graph code.

**Built:** the collector in std (`std/lang/hooks/cycles.velt`, `cycles_collect.velt`,
`cycles_garbage.velt`, `cycles_callback.velt`, `cycles_blocks.velt`, `cycles_roots.velt`, `cycles_slots.velt`, `cycles_table.velt`, `cycles_due.velt`, `cycles_owner_sched.velt`), with its tests on hand-built objects (`cycles.test.velt`,
`cycles_test_objects.velt`); the task's set word (`T_CYCLES`) and its collection at the task's end
in the executor (`sched_cycles.velt`): the executor's object is prebuilt for every program, so it
reads no fact of the collector and never links it. It zeroes the word at a spawn, tests it when a
task's root is done and when it finishes (not at every poll), and calls the collector through the
word after it (`T_CYCLES_END`), which the collector sets with the set. Lowering tracks the
cycle-capable classes (`boxing/cycles.rs` `tracked_class`) that no weak map's key or value leads to,
lock-set or freezable, whose count words carry other marks, a class with a table with its whole
hierarchy (below); the others keep their release, and a cycle of them stays allocated ("What stays allocated" below).

**Classes with a table.** A release, a trace and a free of an object reached through a base class or
an interface have to be those of its own class, which its table says. For a tracked class the table's
`SLOT_TRACE` holds the class's descriptor, whose first word is the trace glue the slot has otherwise
(`Glue::ObjTrace`): `trace_dyn.rs` loads one word more, and the first shared release takes the
descriptor from the table (`Cx::cycle_desc_of`), so an object needs no word of its own for it. Every
visit of such an object passes its own class's glue, by which the collector finds the descriptor.
Tracking is decided for a hierarchy as a whole (`Cx::collected`).

A hierarchy with links to itself pays what a single class with such links pays, also when it makes no
garbage: the first release that leaves an object shared adds it to the set, and collections walk what
is alive. A tree of 1,000,000 objects with a link to the parent takes 3.5 times the instructions to
build, twice the time and 23% more memory (#6963).

**Object types.** An object of a program's object type or interface that is stored as a counted box is
tracked as one of a class is (`CycleCapable::objects`, by type and not by hierarchy: there is none), so a
props object whose callback reads the props is freed. Its descriptor's glue drops the box's value, its
block is zeroed as it is made, and it leaves its set before it is freed (`FnLower::boxed_free`). Not
std's own object types: nearly every program has some, and none makes a cycle by itself. Nor an object
that its holder keeps in place or alone, as most are: it is no block of its own, and what holds it is
traced through it.

**Arrays.** Many programs share some array, and few make a cycle of one, so an array type is tracked only
where it lies on a cycle that no tracked class or object type is on, and no dynamic value (`walked_roots`
looks once more at what those leave): a list whose function reads the list. Its box is an object type's in
every other way. The type says what may be in it, not what is: an emitter whose `emit` has the type of its
handlers has a tracked list, though nobody puts `emit` into it. Nor an array that may be a view, nor any in
a program that holds `undefined` as an array (`undefined_array.rs`).

`Map` and `Set` are classes of std, which the collector tracks anyway: sema asks for it where their type
arguments lead back to them (`live_counted.rs` `Node::Of`), by which a cycle through the values of one goes.

**Captured variables.** A variable that closures share is a cell, a counted block, and a cell that gets its
value once a closure is made may come to hold that closure: `let f = null; f = () => f()`, two constants
whose functions call each other (the first is made while the second has no value), `let p = { call: () =>
p.n }`. Sema marks such a capture (`Capture::late`: a `let`, or a `const` whose initializer is running) and
asks for the collector where one leads back to a closure that captures it (`live_counted.rs`
`Node::Cell`). Lowering tracks the cell itself, by the type of its value, only where the cycle is one that
no tracked class or object type is on (`walked_roots`, the third look; `CycleCapable::cells`,
`Cx::cycle_cell`), and its value is no tracked array (`held_by_cell` looks at that one): its count word has a slot as an object's, its descriptor (`cycle_cell_desc`) drops the
value, and the end of its scope is the release that adds it to the set (`release_tracked_cell`). Before
such a variable gets its cell a due collection may start, as before an object literal. Never a cell the
weak core may come to, whose count word gets its marks: one of a closure that a weak map's key or value
leads to, and so every variable of that type (`Boxing::weak_cells`, listed by the walk of `close_weak`).
In a program with a `WeakMap<Key, string>` all are tracked; with a `WeakMap<Key, () => number>`, none of
the variables of any type that a `() => number` captures.

A function that puts itself into what it captured (`const me = () => { kept.push(me); }`) makes a ring that
no variable is on: `kept` has moved into the function's environment, which holds the list, which holds the
environment. Nothing releases such a list while others hold it. So what a function captures that reads itself
as a value, not only to call itself, stays in cells where it may hold a function (`ownership/own_rings.rs`),
and the end of their scope adds them. Not a list whose elements it only calls, nor where it only gives itself to a
declared function: it can't get into the list there, and a cell would cost at each call.

*Past the task's end.* An object that a task leaves alive joins another task's set at its next release. A cell has
none: its scope let go of it, and closures let go of it only as they end. So a handler that a server's request put
into a store, and that is taken out much later, would never be looked at. The cells that are left at the end of a task which
reached module state join one set of the program (`cycles_kept.velt`). Each poll of such a task holds the module
lock, its end too, and that lock guards the set and all that its cells lead to, as it does for the task's own set.
The set is searched in steps (below), eight at the end of each such task that leaves a cell, once it has grown by what the
last search left, at least 32: with 100,000 such handlers alive the longest stop is a few milliseconds, where a
whole collection took 120. What a search makes join leaves the set again at the end of it, so the objects of a class keep
joining, and ending, where they did. A task that leaves no cell pays nothing; one that does, its share of the search.
A worker's isolate has its own module state and no lock, and its tasks' cells stay in no set.

**Interface values.** An interface value holds an object of a counted type, or a value in a box: an object literal of
methods (`subject.add({ next: (v) => { subject.n += v; } })`), an object of a class that nothing shares. The
trace glue finds which by the value's table (glue/trace_dyn.rs). What is in a box belongs to the interface value, so its
references are visited as its holder's. Where several interface values share the box it has a count, and with more than one
it is visited as a block of its own (`cycles_blocks.velt`), so that what it holds is accounted for once. In a program with weak
maps, whose core knows no such block, a shared box counts as held from outside.

A tracked class also has to lie on a cycle the collector can walk, one of links its trace glue reports
between classes it traces (`boxing/cycles_walked.rs`). The type graph has more: a class whose only way
back to itself is a closure would cost at every release and free nothing.
A cycle also needs an object that got a reference after it was made: a proxy's target, and the values
an array's method was bound to, are older than the object that holds them, so those alone close none
(`Cx::holds_older`). And a dynamic value leads to the types one is held at (`Facts::dyn_held`), not to
those code only compares one with (`x as any[]`).

And one of the cycle's links has to be written once others see the object it is in (`Link::later`,
`boxing/refs.rs`): an array's element, a captured variable's cell, a field that some code writes
after the constructor or that the constructor writes once it gave `this` away
(`Cx::field_given_late`; a move out of the field is none, as it leaves no reference). Any other link, a field only constructors set or a value a closure captured,
leads to an object that was there before its holder was known, and a cycle can't have only those. So
an iterator helper (`src.keys().map(f)`), whose class holds closures it was made with, costs nothing
until one is stored where its closure finds it (`this.walk = src.keys().map((k) => this.size(k))`).

Sema decides whether a program has the collector at all, before lowering knows which classes are
counted (`lazy_std/live_counted.rs`, `Construct::Cycles`): where a live class or object type lies on a
cycle of them by the types of their fields, or leads to one. Its edges are the same links, so a program
whose classes hold one another in one direction only, or hold callbacks, loads,
checks and links nothing of the collector. A dynamic value leads to every class that live code puts
into one (`Lazy::dyn_held`), so a program has the collector too when such a class, or one it leads to,
has a field that may hold an `any` (`counted::note_demand`). The owner's module (`cycles_owner_sched.velt`) finds the
running task through `worker_here.velt`, which imports nothing of the executor: a program with the
collector that runs no task loads none of the executor.

The collector is a prebuilt object (velt_common `std_hooks/prebuilt.rs`): its entries take machine
words, and it reads nothing of a program but the table of descriptors it is given. A build that
finds the object checks, lowers and compiles none of the collector. The test before each `new`
(`cycles_due.velt` `cycleSafepoint`) is compiled with the program, which inlines it; the object
shares its thread-local word. A program that loads one of the collector's modules itself (its own
tests), and one for a JS host, compiles the collector instead.

**Tracked sets.** CPython's scheme, without its cost at every allocation: a tracked object joins
its owner's set (the running task's, or its thread's outside every task) only at its first release
that leaves its count above zero. Only such a release can leave a cycle behind (the release of a
cyclic garbage group's last reference from outside leaves its member shared), so the set holds at
least one member of every garbage group; a collection adds the rest as it counts (below). An
object whose references are all moved, never released while shared, never joins.

A captured variable's cell is a counted block, not a tracked object, and it may be the only holder outside
a cycle: of `const a = new A(() => a.n)` only the cell is ever released while shared. So a scope that
ends and leaves such a cell to a closure adds the tracked object in it to the set
(`FnLower::held_by_cell`, rc_tracked.rs), for a class whose cycles go through a closure that captures
one (`held_in_cells`, boxing/cycles_parts.rs). Where only such cells can hold an object of the class on a
cycle (`CellHeld::only`), one with a count above 1 is held from outside as well, and
the release of that holder adds it: rows that go into a list with a closure of their own variable join
nothing. Where nothing shares the objects of such a class it would not
even be counted, and the cycle would have no object to track; the analysis has it counted then
(`held_by_cells`, boxing/cycles_parts.rs).

```text
c = *rc
if c == 1      { drop the fields; empty its slot if it has one; free }   // the last reference
else           { *rc = c - 1; if it has no slot { cycleAdopt(obj, desc) } }               // std, cold
```

A tracked object is as large as any counted one: its count word holds the count in its low 34 bits
and above them the **number** of its **slot** in its set, 0 in none (rt_abi.md "Cycle collector").
The class's word has room for it, as only lock-set and freezable classes and those of weak maps have marks
there, and those are not tracked. A word of its own for the slot made the 100,000 objects of
`bench/typical/graph.velt` 40 bytes instead of 32, and the program 10% to 16% slower (#5544).

A set is a list of chunks of slots, so
slots never move except when a collection compacts the set and writes each moved object's new
number. A slot is two words, its object's address and its descriptor's. No address in a process
uses their upper 16 bits, which together are the count a collection keeps for the object; the set
is in the chunk's header, which a slot's number finds, as a chunk is 256 slots from a number that
is a multiple of 256. Slots of four words made a program touch 3.2 MB for 100,000 objects. The object's free empties its slot with one store, inline, without finding its owner; so
does a transfer that moves it in place to another task, which also clears its number (the receiving
task adopts it at its own shared release). Slots are in segments that never move
(`cycles_slots.velt`), 32,768 slots (512 KiB, whose pages the system gives as they are used) in each,
so a slot is found from its number with one load from a table of segments, on any thread and with
no lock. A join costs no more than a slot: it adds a word of its chunk to the slot's address for
the number, and is counted only where the chunk ends or the threshold is reached (`TS_LIMIT`). A
chunk a set gives back serves another set; the segments stay with the process. There are 2^28 numbers, and
an object that finds none left stays in no set. Uniqueness tests and transfers compare the count
without the number.

**Descriptors.** Each cycle-capable type gets a static descriptor
`{ trace, dispose, drop_fields, block, hides, gone }`: the drop glue split where `obj_drop_body`
(`crates/velt_vir/src/lower/glue/drop.rs`) separates the dispose call from the field drops, and
the bytes and header of the object's block, by which std gives it back (a function to free it would be
one more per class). The weak core's trace function is the descriptor's first field,
so weak maps work with either. A class without a dispose has 0 there.
`hides` has 1 for a class that may hold references its trace glue does not report (a function, an
`any`, an interface value, a promise), which only the recount after a dispose reads (below), and 2 for
one whose drop may run a dispose, which the search at the end of a lock's callback reads.

**Which blocks a collection may touch.** A trial reads every count in its graph and frees what it
finds dead, so it is sound only while no other thread reads or writes those counts. The rule: *a
collection runs on the task that owns its tracked set, inside one of that task's polls, and
traverses only blocks with plain counts that no other task can reach while it runs. Every other
block it meets is external: never entered, never counted as internal, never decremented, never
freed.* A wrong "external" only keeps garbage; it never frees a live block.

- **`shared<T>` and atomically counted values** (strings, values that crossed threads): trace
  glue never reports them, so no graph contains them.
- **Frozen read-only shared state** (module state and handler captures only read after
  initialization): freezing marks a block in its header before another task can see it (an
  immortal count), and the trial reads the header with an atomic load and stops at a marked
  block.
- **Written shared state behind a lock** (`Mutex.with`, `RwLock.write`, an exclusive `read`): what the
  lock holds is changed by whichever task has it, so it is in no task's set. While a task holds such a
  lock (between `cycleLocked` and `cycleUnlocked`, cycles_due.velt; lowering calls them in a program
  with tracked classes, where the lock's value has a counted part), an object released while shared
  joins a set of the lock's or of the callback's (cycles_callback.velt), and no collection of a task's
  set starts. An object that the callback takes along is transferred before the lock is taken, which
  takes it out of its owner's set, and so is the value a lock is made with when it goes into its
  `shared(...)`. What the callback returns is a copy, or has left the set with its last reference in the lock.

  *The lock's set.* A lock keeps a word beside its value (`suspects`) for a set of its own, which only the
  thread that holds the lock alone reads or writes. The objects in it stay there between callbacks, so
  nothing that may be garbage is forgotten: the set is searched before an unlock when it has grown by its
  threshold, twice what the last search left, at least 64 (doubled up to 512 while nothing is freed). It is made at the lock's 8th callback
  that lets go of a shared object; before that the callbacks' own sets do. Any task that holds the lock next
  may look at what is in it, so an object may join only if nothing but this lock leads to it. That holds for
  a **closed** callback, one that can't get at a tracked object outside its lock:

  | Another way in | Why it is closed, or not |
  |---|---|
  | module state, a static field, also through a function it calls | sema refuses it (`module_state.rs`) |
  | an object it takes along | transferred before the lock is taken: only the callback has it |
  | an object it captures by reference | not closed, unless it only reads fields that lead to no tracked object (`this.limit`) and no proxy may stand for it (velt_vir `async_fn/lock_sets.rs`) |
  | a captured function, interface value, `any`, promise, or a `WeakRef` or map of a tracked class | not closed |
  | a callback that is no literal and no function's name | not closed |
  | what another lock's callback returned, or a channel gave | a copy, or its only reference: it lives where it is put |
  | `AsyncLocalStorage.getStore()` | says so when it runs (`cycleOpens`): from there on the callback isn't closed, nor is one around it, which may be given the object |
  | code of the program that a drop runs (a dispose, a generator's `finally`) | the same: `cycleHold` says so |
  | a shared `read` of an `RwLock` | not closed: other readers are at the value too |

  When the lock is freed its set is given up, and the objects join the set that a release there joins:
  only the lock's value and one another refer to them. A copy of a lock's bytes has no set: the set
  names the word it belongs to. Nor has a lock that may move, one in a variable or an array before it goes
  into `shared(...)`: its callbacks count as not closed.

  A set takes a 4 KiB chunk of slots, so only the first 2,048 locks have one if fewer than 64 objects are behind them;
  the callbacks of the others search all that is there.

  *The callback's own set.* What another callback lets go of may live behind this lock, behind an outer one
  or be the task's own. It joins a set of the callback, which is searched when the callback has
  returned and the lock is still held, and given up: its objects are in no set again. Until the unlock this thread has
  all of them to itself, and no other thread sees the set. Each callback of nested locks has its own
  set; an object in an outer one stays there. A panic gives the set up without a search. So does a `with`
  in a drop (`cycleHold`) or a transfer.

  - The search adds a bounded number of objects in no set, from a budget of the thread's: an object
    looked at costs 1, one freed earns 16, so garbage pays for looking at it and a large live graph soon
    isn't looked through. An object with
    more references left than the search could account for isn't traced. What lies further counts as
    referenced from outside, so a large cycle that is dropped by such a callback long after it was built may
    stay allocated.
  - Freeing garbage may let go of others, which join the set, and it is searched again.

  For both:

  - No code of the program runs: an object whose drop may run a dispose or a generator's `finally`
    (`D_RUNS` in the descriptor) counts as referenced from outside, and stays allocated. For a field that holds a function, an
    interface value or an `any`, that is asked of what the program puts into such fields, when all of
    it is lowered (velt_vir `glue/drop_code.rs`); a promise counts in a program that has such code at all.
  - What the caller holds without a count is held as at any call, so a `with` is no new place where
    a function's values may go.
  - The longest hold is one search of what is behind the lock.
- **Blocks moved to another task** (spawn arguments, channel messages, promise results): a
  transfer moves a block in place only when its count is 1, and then takes it out of the
  sender's set (its slot emptied, its number cleared); otherwise it deep-copies it, the
  copy in no set, and the sender's reference is released on the sender.
- **Tasks that move between workers**: the tracked set is a word of the task block, found through
  the worker's current task (`E_CURRENT`, std/lang/hooks/worker_here.velt) at each cold call and each
  collection, never cached in a thread-local across polls, so it moves with the task. Code
  outside any task uses its worker block's set.
- **`RwLock` read mode** shares objects between readers with the lock-set bits. An object that a
  reader makes of a tracked class, and links into a cycle, would be found after the read, when nobody
  knows that the reader didn't count the lock's objects it holds. In a program where a lock's readers
  may make one (of a class that can hold what the lock does, or the cell of a variable on a ring of closures: velt_vir `boxing/reads_built.rs`), a
  `read` of that lock is between `cycleLocked` and `cycleUnlocked` too, beside the other readers, with a set
  of the callback's own. The search at its end runs in read mode: the glue that drops garbage lets go of
  nothing of the lock's, which was not counted, and touches no count of it either, as a class that a
  shared-read lock's value may hold is tracked by no collector. No other `read` is changed by the collector.

**A collection** is due when the objects that joined a set since its last collection reach the
set's threshold: twice what the last collection left, at least 4,096, so a long-lived graph is
traversed a bounded number of times however long it lives.

*A release never collects.* It may be one of a drop, whose object still lists the fields it freed,
or of a container's change (`Map.clear`, a replaced record), whose live owner still reaches what it
released: tracing either reads freed memory. The release only sets a bit, and the next `new` of a
tracked class in the program's own code collects, before it allocates (`cycleSafepoint`, one
compare of a thread-local word when nothing is due). There every object is whole or still zero.
A call that copies what its closure captured asks as well, before it copies (an async closure's state,
a function in `shared(...)`; `cycle_safepoint_copying`): the copy of a cycle is garbage when the call
is over, and a program that only calls such a function, a server's request handler say, makes no
`new` of a tracked class itself. It is as good a place as a `new`: the callee's first statement might
be one, and sema takes the call for code that may be.
An object literal of a tracked type asks too, as its type may have no class and its program no `new`.
Sema doesn't take a literal for code of the program, so where a collection may run some
(`Cx::collections_run_code`) it asks with `cycleSafepointKeeping`: garbage whose end may run code of the
program (its descriptor says) and what that holds count as live, and wait for one of the other places.
Such a collection leaves a mark (`KEPT`, and `TS_KEPT` of its set): the next of the other places collects
what was left whatever joined since, and literals start no more until the set reached its threshold anew.
While a drop runs code of the program (a dispose, the `finally` of a dropped generator), which may
itself allocate, collections are held off (`cycleHold`; an unwind pad lets go after a panic).
std's own `new`s are no safe points: its hooks allocate where the compiler takes them as running no
code of the program.

*A `new` may then run any dispose of the program*, which may change any object it reaches. sema
needs no rule of its own for it: every `new` already counts as code that may replace what a borrow
without a count reads (`ownership/exclusive` `elems_stay.rs`, `stores.rs`), and a class that a
dispose or a `finally` writes is never a read-only parameter (`runs_code.rs` `code_written`). A
release has no such rule, one more reason why it never collects.

It also runs when the task ends (until
it frees nothing; what is left stays allocated, in no set but for captured variables, below). At exit, the process collects only
when `VELT_RC_STATS` is set (leak-checked tests must balance) or when a tracked object, or one it
holds, may have a `[Symbol.dispose]()` the program can observe (`Cx::end_of_any_is_seen`); otherwise
it exits with its sets as they are, as
Node runs no finalizers at exit.

1. Compact the set (drop the emptied slots), and take each object's count.
2. Subtract the references among the set's objects through trace glue. A child in no set joins the
   set (its count less this reference) and is traced in its turn, so a cycle only one of whose
   members joined at a release is counted whole. A child of another set (its chunk's set word) is
   a reference from outside: never counted, decremented or freed.
3. An object whose count exceeds its internal references is referenced from outside: it is
   live, with everything it reaches.
4. The objects left are cyclic garbage. Free them in three passes, so a cycle is never seen half
   freed:
   1. **Pin** each (count + 1).
   2. **Dispose**: run each one's `[Symbol.dispose]()`, in the order the set holds them
      (deterministic, unspecified). A dispose sees the other members alive, and may rewire them,
      attach new objects or drop references. If any dispose ran, the references of the set are
      counted again (steps 1 to 3, less the pins). What the disposes attached and is garbage too
      joins the group, pinned and disposed of in turn. If a member is live now, a dispose stored or
      moved it outside the garbage (resurrection): the program panics, the way Swift traps an
      object retained during `deinit`. Not where a member of the garbage holds a block that refers
      to objects of the set (the program may hold it too, `keep.xs = this.xs` in a dispose) or is
      of a class that `hides` references (a closure a dispose made captures a member, and its
      references count as from outside): the live members then stay allocated, disposed of and
      pinned for good, and the rest is freed. So a dispose may hand
      an array of the garbage, or a closure over a member, on to a live object. A `Map` or `Set`
      that can hold members may not be handed on: it is an object of the garbage itself, and the
      program stops.
   3. **Drop the fields** of each: references to other members only decrement (they are
      pinned); references out of the cycle are ordinary releases. Then free every block.

Releases caused by a collection's own disposes and drops join objects to the set for the next
collection; a collection never starts inside another. The members keep their slots until they are
freed, so the releases among them join nothing. A tracked object is allocated zeroed, so
every field trace glue reads holds a live pointer or 0, even before its constructor has written
them all. A cycle across two owners' sets (an object that joined its thread's set before `main`'s
first `await`, in a cycle with one of the task's) is kept until one owner gives its objects up
(at its task's end), and freed by the other's next collection.

**Weak references.** A class that only `WeakRef`s and `weak` fields or variables refer to is tracked like
any other: the sign bit of its count word (`RC_WEAK`) is above the slot's number. A last release
clears the weak references to the object before its dispose runs (std's `weakGone`), and a collection
those to all of its garbage before the first dispose (`gone` in the descriptor, 0 for a class none refer
to), so `deref()` never gives an object of the garbage back. A `deref()` before that is a reference like
any other: a collection, or the check of a group between two steps, finds its object live. The classes of a
weak map's keys and values, and what they lead to, are the weak core's, which finds the cycles
through an entry by itself ([weak-refs.md](weak-refs.md)), and are not tracked.

**A collection in steps.** `cycles` of `velt/mem` (`std/mem/cycle_control.velt`) lets a program say when its
task collects (#6206):

- `cycles.hold({ maxGrowth })` holds off the collections that start by themselves until it is
  disposed of. Each hold is a record of its own in a list of the task's set (`TS_HOLDS`,
  `cycles_holds.velt`), and a collection is held off as long as one of them wants it. It runs in spite
  of a hold once `maxGrowth` objects (1,000,000) joined since the last one, so a forgotten hold costs
  a pause, not the memory. A hold may end on another task: that marks its record, and the owner takes
  it out when it begins another hold or asks next.
- `cycles.collect()` collects until nothing is freed; `cycles.collect({ maxMs })` runs steps until the
  time is up, and the next call goes on. A search starts only once half the threshold joined, so
  a call in every frame costs next to nothing.
- `cycles.stats()` counts collections, freed objects, their time and the longest pause.

The search (`cycles_steps.velt`) looks at 64 objects a step, with the passes of a whole collection:
move the set's objects down and note their counts, subtract the references among them, mark what is
left with references and all it reaches, list the rest, join those that refer to each other into
groups. The notes are in the slots, where a whole collection keeps its counts. The program runs
between two steps and may change any of this, so **the search decides nothing**: a reference it
subtracted may be gone, an object it marked may be garbage by now, one it listed may be live. Each
group is then counted again from the objects as they are (`cycles_group.velt`), less the references
among its members, and what still has one, with what that reaches in the group, stays. The rest is freed
before the program runs on, in the three passes above. This is sound whatever the search found:
an object is freed only if every reference to it is from objects freed with it. It is also complete:
garbage is not reached by the program, so nothing changes it while the search looks, and what became
garbage later is found by the next search. An object that joins meanwhile takes no part.

A search ends early when a collection of the whole set starts, or the set is given up at its task's
end. The bound is on the search, not on a group: a dead ring of 100,000 objects is counted and freed in one
step. Live objects never are in one, unless the program changed them between two steps, and then the check
costs what the group holds.

The collector has no clock, as it is compiled apart from the program: `velt/mem` reads the time between
two steps, and gives the collector its clock (`cycleClock`) at its first use, which times the collections
that start by themselves from then on. On a JS host there is no collector, and `cycles` does nothing.
For sema, a call of `collect` is code it doesn't know, as a dispose may write any object
(`std/mem/collector.velt`).

**What a dispose sees.** Every dispose that can reach the garbage runs in the dispose pass, while all
of it is whole. A member's own does. An object only one owner refers to is a part of that owner, freed
as the owner's fields drop, so its dispose would run after some of them are gone. A class with a
`[Symbol.dispose]()` is therefore counted when it lies on a path of the ownership graph from a tracked
class to one (`boxing/cycles_parts.rs`). On a cycle itself, its objects are then members like
any other. On the way to a second cycle they are references from outside to that one, which a later
collection frees.

**Arrays.** One alias of an array anywhere in the program (`const ks = n.kids`) makes every array of
that type a counted block, a map's or a shaped record's own too. Trace glue that meets such an array
reads its count: at 1 the reference that led there is the only one, and the elements are visited as
the owner's (`Cx::traced_in_place`). An array with more references is visited itself (below). A program with weak references visits every
counted array itself: the weak core walks the same glue and marks the blocks on the way to a key.

**Blocks.** A closure's environment, a captured variable's cell, a shared array (one alias anywhere in the program, `const ks = n.kids`, makes every array
of that element type counted), a shared record and a shared object of an object type are counted
blocks of their own, of no class: no slot, in no set. A collection looks through them. Their trace
glue has an entry in the program's table with the word 1 in place of a descriptor (`BLOCK`; lowering
lists the types trace glue reports that lead to a tracked class, but no lock-set one). The first time
the subtraction meets such a block it takes the block's count and traces what it holds; each reference
to it found lowers that count, as an object's. A block with a count left is referenced from outside, so
what it holds is live. The collection keeps these counts in a table by address
(`cycles_blocks.velt`), made when it meets the first block and dropped before anything is freed (a block with one reference
needs no count: it is traced as a part of what refers to it, each time that is traced): a
collection that meets none, and a program that collects nothing, allocate nothing for it. A block is
never freed by the collection itself: the garbage objects that hold it release it as their fields drop.

**Dynamic values.** An `any`, `unknown` or `object` is its data and the `any` table of its type. Where
a cycle a collection can walk goes through one (`CycleCapable::any_walked`, closed with the pass),
every `any` table has one word more: the trace glue of the type whose object the data points to, 1 for
an object that refers to nothing, 0 for a value that is no counted object (a number, a string, a boxed
tuple or function). It is the word that says so where `object` is a weak key (lower/weak_object.rs).
Trace glue then visits what a dynamic value holds as a field of that type; elsewhere it stops there,
and the tables are as they were.
An object literal that no code writes to and nothing shares is no counted object: the value keeps it in a box of its
own or of its copies' (any_borrowed.rs), as it keeps a function. There the word is the glue that walks what
the box holds (`Cx::value_box`), which goes on from a box with one reference and visits one with more as a
block. The keys that a literal's type lacks are not asked about: one that nothing writes to has them from the
start, so they close no cycle.

**What stays allocated.** A collection frees a cycle whose every link is a field, an array, a map, a
record, a tuple, a dynamic value or an object its holder keeps between objects of tracked classes and object types, once one of those
objects was released while shared. These cycles are not freed yet (#3119 step D):

| Cycle through | Why |
|---|---|
| arrays alone that hold each other through a dynamic value (`const a: unknown[] = []; a.push(a)`), also when a tracked object hangs off the cycle or holds it | they are in no set, so no collection starts from them, and one that frees their holder leaves them |
| tracked objects, when only a block of the cycle was released while shared (`return a.kids` out of the function that made the cycle, and the array dropped later; a function of the cycle sent to another task, and dropped there; an interface value's box that outlives the task, where nothing holds an object of the cycle itself) | as above: no member joined a set |
| an object that two captured variables hold, both captured by its own closures, where nothing else on the cycle can hold one (`const a = new A(() => a.n + b.n); const b = a`) | the count of one cell looks like a holder outside |
| closures and the variables they capture alone, where a weak map's key or value leads to a closure that captures a variable of the same type (`new WeakMap<Key, () => number>()` and `let f: (() => number) \| null = null; f = () => f!()`) | the weak core may come to such a cell and mark its count word, so none of that type is tracked |
| a class whose dispose is also called explicitly or may keep `this`, as one does that makes a closure over it, and every class of its hierarchy | not tracked: its objects change their table when the dispose has run (`dispose_keeps.rs`) |
| a `using` variable that a closure its object holds has captured, written after that (`using r = new R(); r.f = () => r.n; r.n = 5`) | the closure and the variable share a cell, which keeps the object for whoever else has the closure (`ownership/cells.rs`), and its class counts as one disposed of explicitly. A `[Symbol.dispose]` that clears the field (`this.f = null`) frees it, as does the block when it does so at its end |
| a function in an `any`, in a program where any object may be a weak map's key (`WeakMap<object, V>`) | every type an `any` holds is weakly held there, so none of its classes is tracked |
| objects of object types only, in a program that makes no tracked class and copies no closure, where what the collection would free may run code of the program: a callback of the same type captures something with a dispose | no place to run it at: a literal is none, so it waits for the task's end |
| a promise, also one in a list, whose value or callback leads back to what holds it (`ps.push(Promise.resolve(() => ps.length))`) | its frame is not traced (#8464) |
| a list of a type that a `WeakRef` refers to anywhere in the program (`WeakRef<F[]>`) | not tracked: what refers to it weakly has its count word |
| a generator object (`a.g = gen(a)`) | not tracked |
| objects a `Mutex` or an `RwLock` holds when their cycle is dropped | they are in no set, as another task may change them next |
| a lock-set or freezable class, one whose objects are a weak map's keys or values, and every class such a one refers to, through others too | its count word carries other marks |

**In std.** The collector is written in std next to the weak core it generalizes
(`std/lang/hooks/weak*.velt`), not in `velt_rt`. Lowering reaches it through std hooks, as it
reaches the weak core (`crates/velt_common/src/std_hooks/weak_hooks.rs`): `cycleAdopt(obj, desc)`
at a release that leaves an object in no set shared, `cycleSafepoint()` at a `new` and at a call that copies its captures, it or `cycleSafepointKeeping()` at an object literal, `cycleHold()` and `cycleUnhold(before)` around code a drop runs, `cycleLocked(at, open)` and `cycleUnlocked(before)` around a `with`,
`cyclesExit()` at exit, `cycleStep()`, `cycleCollectAll()`, `cycleHoldBegins(growth)`, `cycleHoldEnds(hold)`,
`cycleClock(f)`, `cyclePaused(ns)` and `cycleStat(which)` for `velt/mem`, and
`cycleTableSet(at, n, slots)` with the program's descriptors; the executor calls the task's end through
`T_CYCLES_END`. Like the weak core, it uses the std-only intrinsics for memory at an address
(`addressLoad`, `addressStore`, `addressAtomic*`) and calls trace glue through `addressCall3`
([intrinsics.md](intrinsics.md)).

### `weak T`

```ts
class TreeNode {
  parent: weak TreeNode | null = null;
  children: TreeNode[] = [];
}
const self: weak View | null = this;            // a closure capturing `self` holds it weakly
button.onClick(() => self?.refresh());
```

- **Syntax.** `weak` is a type operator, a contextual word parsed like `keyof`, binding tighter
  than `|`: `weak Node | null` is a weak reference to a `Node`, or `null`. It is the operator
  only before a type name or `(` on the same line, so TypeScript that names a type `weak` keeps
  parsing, written without semicolons too (`a: weak` then `b: number` on the next line,
  `x as weak as T`). It is allowed in the type of a class field (a constructor's parameter
  property included: its parameter takes the type without `weak`; and an abstract property,
  whose getter and setter do), an object type or interface
  member, and a `let`, `const` or `var` (which Velt reads as `let`); anywhere else (parameters,
  results, elements, type arguments) it is an error naming the places it may go.
- **Typing.** The target is a type whose values are objects with an identity: a class, an object
  type, an interface value (an interface with methods: a reference to an object and its table,
  which the weak field keeps beside the slot), an array, a map or set. A struct, an interface of
  fields only (stored by value), a type parameter, and the dynamic types `any`, `unknown` (which
  may hold a number or a string) and `object` are not. The written type must include
  `null`: `parent: weak Node` is an error with a fix-it to `weak Node | null`. A read has the
  type `T | null` and yields a counted reference; a write takes `T | null`. Sema narrows nothing
  through a weak field, since the target may be gone between two reads: the "possibly null" error
  after `if (n.parent) n.parent.x` gets a note showing `const p = n.parent; if (p) p.x`.
  `n.parent?.x` works as written.
- **Representation.** A weak field holds a pointer to its target's **slot**, a counted block
  `[count][target]` shared by every weak reference to that target (Swift's side table). The
  target's weak-core record holds one reference to its slot and each weak field or variable one
  more, and keeps it until the target is freed, which sets `slot.target = 0`. A read is inline
  and takes no lock: `s = field; p = s ? s.target : 0; if p { retain p }`. A write gets the new
  target's slot through the `weakSlot(obj)` std hook and gives up the old one with
  `weakSlotDrop(s)` (`std/lang/hooks/weak_slots.velt`, rt_abi.md "Weak references"). The target
  is weakly held, but a release of it that leaves its count above 0 stays inline: a slot alone
  gives its record no release gate (`RC_GATED`, rt_abi.md), so a walk up `weak` parents costs a
  slot load per step more than one up strong parents (`bench/weak_parent_walk.velt`: 1.16 times
  the instructions of `bench/weak_parent_walk_strong.velt`).
- **The rest of the language.** A `weak` field is not an edge of the ownership graph and is
  skipped by trace glue, so a cycle that only a back reference closes (a connection holding its
  streams, each referring back to it) is gone once that reference is `weak`. A type that holds
  values of its own type stays cycle-capable: a weak target is counted (its count word carries
  the weak flag), and a counted `TreeNode` can be put among its own `children`, which `weak`
  parents do not change. A closure captures a `weak`
  variable as its slot. A transfer to another task, and `clone()`, map a weak field to the copy
  of its target when the target is part of the copied graph, and to `null` when it is not: the
  copy never refers to an object of another task. Until that is built, a value holding a class
  with a weak field stays on its task as a weak collection does: sema refuses the crossings it
  sees (`velt_sema` `weak_threads`, through interface and base-class values, `unknown` and a
  promise spawned from a variable too), and the transfer glue panics on the rest (a function
  value that captured one). Nor is it copied: sema refuses a `clone()` that reaches one (through
  those types as well), and the clone glue panics on what sema cannot see. A store into a weak field of a value locked by `Mutex.with` of a
  target from outside the lock is an error, as weak collections are there.
- **TypeScript.** `velt check --ts-compat` reports `weak`; `velt doc`'s TypeScript output writes
  the read type, `T | null`.

`WeakRef<T>` keeps its own representation ([weak-refs.md](weak-refs.md)).

### The lint

A `velt_lint` rule, `perf/cycle-capable`, at the `hint` level (implemented), reports each cyclic
component of the ownership graph once, naming the program's classes in it (never std's), at the
field or capture of the package that closes a cycle, with an edit to `weak` on a back reference
that a person applies (no `--fix` mode does).
A finding marks a type the collector will trace at its collections; until the collector is built
it is a leak, since counting alone frees no cycle. It is a lint rather than a sema warning so that
`// velt-allow(perf/cycle-capable): reason` acknowledges an intended cycle.

- **Evidence.** It needs the lowered program (the counted types, the closures built at each
  function type, the implementation tables), so it is an evidence rule, run by `velt check
  --perf` in the build that `perf/number-double` makes: the driver lowers with
  `velt_vir::lower_with_cycle_sites`, which keeps the final pass's context and reads, for each
  cycle-capable entry (`boxing/cycles_lint.rs`), its component, a shortest cycle through it, and
  every edge out of it that stays in the component as the source writes it: a class's strong field
  (at the class that declares it) or a closure's strong capture of a variable the source writes
  (not a compiler-made `#…` local). Other edges (array elements, a subclass, an interface value's
  implementations) are not written as such. veltc turns them into `velt_lint::cycle_capable`
  records by path and byte offset; a class is found by its declaration's place, and named as
  declared (the analysis qualifies the names of other modules' classes).
- **Whose it is.** A component with a class declared in the package is reported in the package
  (and in its dependencies with `--deps`). One without (a dependency's signals and their
  reactions, a std server and the closure that closes it, a std map holding a closure that reads
  it) is not the package's to fix, even where a closure of the package captures one of its
  values: only with `--deps`, in the dependency, as a note; never in std. A component of closures
  alone, with no class on its cycles, is the package's when one of its captures written there
  closes a cycle where its variable is declared (`CycleEdge::Capture::closes`, from
  `velt_sema::closure_sites`), and it is placed at such a capture. A capture closes when its
  variable is a local `const` or `let`, not a parameter, and either it holds a function value and
  a closure put in it captures, itself or through other locals holding closures, a local that
  holds the capturing closure; or it holds another value (an array, an object) that the capturing
  closure, or a local holding it, is put into (its initializer, `x.f = c`, `x[i] = c`,
  `x.push(c)`). So two arrows that call each other (also when one captures a parameter as well),
  `hs.push(h)` with `h` reading `hs`, and `o.f = () => o.n` are reported. A capture of a parameter
  (a middleware's `next`, `compose(fs)`'s array), a test's `afterAll(async () => { await stop();
  })` of the `let stop` a `beforeAll` sets, or an emitter's `emit` reading the listeners `on` adds
  to only shares a type with the closure. Its finding notes that nested `function` declarations
  call each other without holding one another when each closing capture holds a function value;
  otherwise it keeps the `weak` advice.
- **Placement.** Of the reported edges of a component, the first back link (below, with or
  without its fix), else the first capture, else the first other field, else the declaration of a
  class in the component; for the package's own component, a place in the package before one in
  a dependency, with `--deps` too.
- **The edit.** `weak` is offered on a field `D.f` only when it is a *back link*, shown by the program
  (`velt_sema::back_links`, read only when the lint asks):
  - its type is `C | null` for a class `C` that holds `D` through another field of the same
    component (an array, a map's values or a set of `D`; std's `Map` and `Set` are classes of
    the graph, by their value and member arguments), and `D` has no other strong field of that
    type (a sibling `next` beside `parent`: which one points back, the types do not tell);
  - every write `x.f = y` of a value other than `null` is paired with `y` putting `x` into
    another field of its, its holding, with std's own add, as the statement right before or after
    it in the same block (`y.children.push(x)`, `y.items.set(k, x)` of a `Map`, `y.members.add(x)`
    of a `Set`, `y.kids[i] = x`, where the index, the key and any other argument is a literal, a
    variable or a field read of one; nothing runs between the two, so neither variable is
    assigned in between, and the add's other operands run nothing that could assign `x` before
    the add reads it); and there is such a write. A write of anything else
    (`n.f = n.f ?? new D()`, `p.sub = new D()`, `x.f ??= y`), one apart from the add (in another
    function, under a condition the add is not under, with a reassignment of either variable
    between), one beside an add with an operand that calls something (`y.kids[swap()] = x`,
    `y.items.set(swap(), x)`: a closure there can reassign `x`), or one beside a method of the
    program's own named `push`, makes the field no back link: it may be the only strong reference to its target (a trie's
    `param`, a nested document, a list's `next`, an owner's `pet`), and a `weak` one would free
    what the program still reads. Such a field gets no edit and no note about one.
  - Even a back link's target may be kept by nothing but its children's links: a function that
    builds a tree and returns a leaf, a closure or an async call that keeps a child, children of
    loop-local parents. Made `weak`, the link reads `null` there where Node reads the parent.
    Whether the holder outlives every child is a fact of the whole program that the compiler
    does not know, so the edit is `Manual` (velt_common `Applicability`): shown with a note
    saying so, and applied by no `velt check --fix` mode.

  A back link still gets no fix, and a note saying why, where `weak` would not check as the
  program stands: a test narrows a read of it (`if (this.parent !== null) this.parent.path()`: a
  `weak` field's reads are not narrowed), it is destructured (not implemented for a `weak` field
  yet), or a value of its class (or of a subclass, also behind an interface or base-class value)
  goes to another task, into a lock or into a copy (`hir::Program::weak_crossed`, which the
  thread and copy checks fill as they check those crossings). These are facts of the checked
  program: no second check runs.

  The fix is offered only where `weak` goes before the type as written: `C | null` with `C` the
  class's name or an alias of it, not an alias of the union (`type Link = C | null`), `(C |
  null)`, `null | C` or `C | undefined`; and the field is neither optional nor out of line. The
  edit inserts `weak ` before the type. Once a tree's `parent` is `weak`, `children` still
  closes a cycle (a node may be among its own children) and is reported without a fix.
- Only counted types are cycle-capable: objects that are never shared form no cycle, and the rule
  says nothing about them. Nor does it report a cycle through dynamic values only
  (`m.set("self", m)` on a `Map<string, any>`, `arr.push(arr)` on an `any[]`): there is no class
  to place it at.

### `clone()` of cyclic graphs

Transfers copy a graph with its sharing and cycles (`crates/velt_vir/src/lower/boxing/transfers.rs`,
an identity map). `clone()` of a type that may hold a cycle through its data uses the same identity
map: lowering copies it as a transfer does (`clone_keeping_identity`), so an object reached twice is
copied once and a cycle stays a cycle. So is a type that holds no cycle but may reach one object twice
(`copies_twice`, crates/velt_vir/src/lower/transfer/twice.rs): a counted one, by two paths or through a list or a map.
Every other type is copied without the map. Whether a type may (`Cx::may_cycle`,
crates/velt_vir/src/lower/transfer.rs) is decided from its type alone, before the cycle-capable set
exists: its fields, elements, map entries and the fields of every subclass of a class it reaches
lead back to it (a generic subclass counts as one that may), an interface value leads to each type
that implements it (a generic implementation counts as one that may), and `any`, `unknown` and
`object` may hold anything. Function values are not followed, so a small value holding a function
is cloned without a map, at no cost; a cycle only through a closure's captures is not kept (#5090).
A copy of a `Map` or `Set` keyed by objects hashes its keys again (glue/clone.rs
`map_copy_rehash`, std/lang/map/table.velt `mapRehash`), since the copies of its keys are other
objects; so does one moved to another thread (glue/transfer.rs `obj_transfer_body`), which keeps
its own slots but may be given copies of its keys. Mapping `weak` fields as transfers do is still to come: a
`clone()` that reaches one is refused or panics.

### Runtime cost

| Object | Cost |
|---|---|
| Uncounted, or counted but not cycle-capable | none: the same code as without the collector |
| Tracked, shared release of an object in a set | a compare of its count word |
| Tracked, a `new` in the program's code | a compare of a thread-local word |
| Tracked, first shared release | a cold call and a slot |
| A captured variable that may hold a tracked object, at the end of its scope | a compare of the cell's count; where a closure keeps it, of the object's count word too, and the first time a cold call and a slot |
| Tracked, freed | a compare and a store into its slot (when it has one) |
| Tracked, in a collection | its share of the traversal: trace, its slot's count, the frees |

A collection's pause is proportional to the graph reachable from its roots, not to the heap, and
only the collecting task waits; it is not bounded by a constant. A large long-lived structure of
a cycle-capable type (a tree with parent pointers) is traversed whenever one of its objects is a
root; a back reference made `weak` takes the type out of the set when no other field closes a
cycle (a stream's connection; a tree's `children` still do), and the lint says where. Every
`bench/` row is held to the 3% rule by instructions with the collector on: benchmarks measure
what users run.

### Compatibility

Node frees cyclic garbage at some later collection and never runs code for it. Velt frees it at
a deterministic collection point and runs its `[Symbol.dispose]()` there, as it does for acyclic
garbage at the last reference. A `[Symbol.dispose]()` that resurrects a member of cyclic garbage
panics. `weak T` is Velt syntax; it parses in `.ts` files, and `--ts-compat` reports it.

### Work items

- the collector in std beside the weak core, with the intrinsic it needs, `cycleDesc<T>()` (the
  address of `T`'s descriptor);
- lowering of the release sequence, descriptors and collection points for cycle-capable types,
  and the leak check on `tests/golden/lang/const_used_by_its_closures.velt`;
- the rest of `weak T`'s lowering (class fields with class targets are done): variables and
  closure captures, object type and interface members, interface, array and map targets,
  destructuring, transfers and `clone()`.
