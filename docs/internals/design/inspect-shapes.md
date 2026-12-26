# Printing typed values

Status: partly implemented. Issue: [#1967](https://github.com/velt-lang/velt/issues/1967).
Related: [lazy std](lazy-std.md), [string building](string-building.md).

## Summary

`console.log`, `util.inspect`, `String(x)` of an object, template literals and `assertEq`'s
message print values the way Node does. What every type prints the same way (the depth limit,
arrays, `... n more items`, `<ref *N>` and `[Circular *N]`) is std code, written and checked
once. What differs per type (which fields show and in what order, each key's text, the type's
name, which member a union holds) is written by lowering from the type, as it computes the
type's layout. Printing involves no source generator, no generated module and no demand per type,
so a build on an empty cache costs what a warm one does.

## Design

`inspectNested<T>(buf, v, depth)` is an intrinsic (`Intrinsic::InspectNested`, declared in
`crates/velt_sema/src/intrinsic_decls.rs`) that lowering binds per instance: a leaf value is
appended in place, and anything else calls the type's format function (`Glue::Format`, one per
type, with the format slot's signature). Lowering's format glue (`crates/velt_vir/src/lower/glue/
format*.rs`) writes the per-type parts around calls to std hooks, all appending to the line's own
string builder, so a printed value has no builder of its own. Static key texts are appended as
static bytes (`push_text`).

### What std holds

The hooks are declared in `crates/velt_common/src/std_hooks.rs`.

`std/lang/hooks/inspect.velt`:

| Hook | Writes |
|---|---|
| `openPlain(buf, cut, depth)` | the depth limit of an object that cannot hold itself (`[Name]` past it) |
| `inspectArray<E>(buf, a, depth)` | `[ a, b ]`, the first 100 elements, `... n more items`, `[Array]` |
| `inspectMore(buf, remaining)` | `, ... n more items` after the first 100 entries of an array, `Map` or `Set` |

`std/lang/hooks/inspect_cycles.velt` holds what printing an object that can hold itself needs:

| Hook | Does |
|---|---|
| `openObject(buf, cut, id, depth)` | the depth limit and the cycle check, before the object's fields |
| `inspectEnter`, `inspectLeave` | mark an object as being printed; insert its `<ref *N> ` prefix |
| `inspectCircular` | past the depth limit, `[Circular *N]` when the object is being printed |
| `inspectBegin`, `inspectEnd` | start and end a top-level value: the numbering starts over |
| `inspectSave`, `inspectRestore` | give a custom inspect a state of its own, then restore the outer one |

The state is per thread: a value is printed on one thread with no await in between. Node's depth
limit enters at most three objects at once, kept in thread-locals; the `<ref *N>` numbers live in
a block of words allocated at the first cycle and freed at the end of the top-level value, so the
leak counters stay even. A `<ref *N>` prefix is inserted by taking the builder's text out
(`strbufFinish`) and appending it again around the prefix, which is as rare as a cycle.

A custom inspect method is user code that can print, and panic, during a print. Lowering brackets
its call with `inspectSave` and `inspectRestore`, so a value it prints is numbered from 1 (Node
starts a fresh context per `console.log`) and the outer value's state comes back after it. A panic
caught by `catchPanic` leaves the thread at that empty state, and `inspectBegin` forgets any
object a panic left marked, so the next value is numbered from 1.

### Errors

An error prints as Node prints it, without the call places Velt doesn't keep: the first line of its
stack, then its own fields, `[cause]` and an `AggregateError`'s `[errors]` in braces (`Coded
[Error]: boom { code: 7 }`). `std/lang/hooks/inspect_error.velt` writes what every error has;
lowering's `glue/format_error.rs` writes the class's fields.

| Hook | Writes |
|---|---|
| `inspectErrorHead(e, cls)` | the first line, with the class where the name doesn't say it (Node's `improveStack`) |
| `inspectErrorHasCause(e)`, `inspectErrorCause(buf, e, depth)` | `[cause]: …`, in a program that names a `cause` |
| `inspectErrorHidden(buf, e)` | `[stack]` and `[message]` at `%o`'s depth |
| `inspectErrorExtras(buf, x, depth, written)` | the keys of an error that keeps keys its class lacks |

The first line is one piece for the line breaking, as a custom inspect's text is, with an empty
piece after it (`inspectErrorAtom`): Node writes a stack without call places in brackets, and the
two columns they take count where it decides to break a line, though Velt leaves them off.

Nearly every program has the class `Error` and its format function, as std throws. So sema checks
these hooks only once a value live code prints may hold an error (`live_errors.rs`): a walk from the
types printed over what printing shows of each. Elsewhere that function is any other object's.

### What stays in lowering

`Map`, `Set` and their subclasses, `Record`, tuples, options and unions (which are dispatch, not
shape), promises, functions, `JsonValue`, the custom inspect hook's result and `any` dispatch
through the format slot are written by lowering's glue (`format_map.rs`, `format_promise.rs`,
`format.rs`). `Map` and `Set` stay there because a hook taking a `Map` would make the `Map` class
live in every program that prints anything, and with it what an `any` may hold.

### Line breaking

A top-level value is written on one line, then broken across lines the way Node's `util.inspect`
breaks it (`breakLength` 80, 2-space indentation, arrays of more than six short entries in
columns, long strings split at their line breaks). Lowering's `format_top_inspect` notes where the
value starts in the line's builder (its byte length, read inline), writes it, and calls std's
`inspectLayout` (`std/lang/hooks/inspect_layout.velt`). That calls `inspectLayoutText`
(`inspect_layout_text.velt`) by role. It returns at once for a value of at most 71 bytes with
fewer than six commas and no line break, which Node never breaks (it reads 8 bytes at a time).
Otherwise it reads the text once (`inspect_layout_parse.velt`) and decides each container where
its closing brace is read (`inspect_layout_container.velt`): its layout depends only on its
entries as laid out and on its indentation, both known there. It keeps a record per container,
in preorder, and per entry, in two flat arrays; a plain entry (a number, `true`) is taken without
the general reader. Lengths are byte counts, which they are in printable ASCII, and text with any
other byte is read again, measured exactly. When nothing breaks or splits the text stays as it
is; otherwise the writer (`inspect_layout_render.velt`) copies it, a container that stays on one
line in one piece, and lays out the rest. A changed text replaces the builder's tail.

The scanner's records are arrays of the call (`Layout`), not thread-local: a value that breaks
allocates them (about a dozen blocks), a short value nothing. Each reserves by the text's bytes up
to 2 KB and grows by doubling past that, so a large value's arrays are sized by what it needs and
given back once it is written. Thread-local arrays would save those blocks per broken value, but
`ThreadLocal` holds only numbers: they would be raw blocks kept between prints (a large value's for
the rest of the thread) and private state of the prebuilt object. The allocations cost less than
the margin of the rows below.

`Layout` is a class of a module read on demand, so a program with std read up front has the
class whether it prints a container or not, and nothing in the program may depend on that. A
`Layout` never reaches a dynamic value, so sema leaves it out of the dispatches over the classes
an `any` may hold (`dynamic_class_match_where`, as a record view's source), and lowering numbers
it after every other class, last of all where nothing builds one (`class_test.rs`
`on_demand_rank`), so no other class's id moves. `eager_std_identity` compares the two builds.

Re-reading the printed text keeps the writers simple. Node decides to break only after it has
formatted every entry, so laying out while writing would make every writer (lowering's glue,
`inspectArray`, `JsonValue`'s, `Map` and `Set`) record each entry's place on every print, short
or not; and `inspectLeave` inserts a `<ref *N> ` prefix after an object is written, which moves
the text after it.

What runs is std code, compiled once into a prebuilt object (below). A prebuilt entry point may
not take its caller's location, so nothing in the layout calls a function that panics with one:
it pops its stack with `arrayTruncate` and copies with `arrayMove` (from an `addressArray` view
of the text), never `truncate()` or `Ptr.at`. Nor does it call a C function: every program that
prints reaches the layout, and the JavaScript host's WebAssembly target has no C library.

Widths are Node's: the 80-column limit counts UTF-16 units, an array's columns count display
columns (`inspect_layout_width.velt`), with each code point's width from Node 22's own
`getStringWidth` (ICU), generated by `scripts/gen-inspect-width.js` into
`inspect_layout_width_table.velt`. The table is per code point while Node normalizes the text to
NFC first, so the two differ where NFC joins code points into one of another width.

The text a custom inspect returned is kept as one piece, as Node inserts it. Lowering reports each
such piece (`inspectAtom`), and the pieces are a stack with a floor
(`inspect_layout_atoms.velt`): lowering raises the floor around each custom inspect call
(`inspectAtomsSave`, `inspectAtomsRestore`), so a value the custom inspect prints sees only its
own pieces and the outer value keeps its own. Each value's layout takes the pieces above the floor
(a value that needs no layout drops them), so nothing is left between values. A panic in a custom
inspect abandons the print and leaves the floor raised, which keeps the block of the outer value's
pieces for the rest of the thread (#3558); later values still lay out right.
`inspect_layout_text.velt` is a prebuilt module
(std-object.md "Prebuilt hook modules") with the stack as its private state.

The layout's hooks are checked only once live code prints, at the top level, a value that may hold
containers (velt_sema `live_constructs.rs`, `LAYOUT_HOOKS`); `Format` alone is present for any
class or array in live code. Where they are unchecked, which happens only in programs built without
std, a value stays on one line.

std's own printers break their values with the same layout: an object formatted with `%s`
(`consoleString`, std/prelude/console_format.velt) and a `JsonValue` array or object printed at
the top level (`inspectJsonValue`, std/encoding/json/value_inspect.velt) call the `inspect_layout`
hook by its role (`hookCall`), so its module is loaded only where their live code needs it. The
runtime has no layout of its own.

A string inside a container and an object key are std's too: lowering calls `inspectStr` and
`inspectKey` (std/lang/hooks/inspect.velt) where it writes a string value nested or a record's
key. Printable ASCII with no quote or backslash, most of what programs print, is written in place
between single quotes; anything else goes by role to `quotedText` (inspect_quote.velt), Node's
choice of quote and escapes in a prebuilt module, so a program links its object rather than
compiling the quoting.

## Runtime cost

Each hook is checked only where a program may need it; the list is `INSPECT_SHAPES` in
`crates/velt_common/src/std_hooks/on_demand.rs`. The hooks are demanded by the `Format` and
`Dynamic` constructs, but `Format` is present for any array, struct or class in live code, printed
or not, so sema narrows three groups further (`crates/velt_sema/src/body/lazy_std/
live_constructs.rs`):

- `inspectArray` is checked only once an array type is live: its `E[]` parameter would otherwise
  make the `Array` class live in a program without arrays.
- An error's hooks are checked only once a printed value may hold an error ("Errors" above).
- The cycle hooks are checked only once a live type can hold itself. A walk over the live types
  looks for a path from a class or struct instance, a `Map` or a `Set` back to itself, through
  fields, elements, entries, union members and each live subclass of a class (a generic class as
  each of its live instantiations, or anything once generic code has an instance at its own type
  parameters). For an `any` or an interface value it follows the types live code puts into one,
  and anything once the program's own generic code puts a type parameter's value into one.

Every hook in these groups has a fallback: where it is unchecked, lowering writes an array with its
own glue, opens an object with `openPlain` (the depth limit only) and tracks no cycle. A program
that prints `{ a: 1 }` or a class of scalars checks `openPlain` and nothing of
`inspect_cycles.velt`, and does not load that module. Both modules are in `ON_DEMAND_MODULES`: a
program that demands none of their hooks neither loads nor checks them.

`bench/inspect/` holds the printing benchmarks: `rows.sh` counts instructions (Linux), `wall.sh`
compares two compilers by wall clock where no instruction counter exists.

Line breaking in std against the runtime's Rust it replaced (x86-64 Linux, clang 18, cachegrind,
`velt build --release` with the build cache off, `bench/inspect/`): `run_layout_short` 75.0M
instructions against 78.6M, `run_layout_nested` 288.1M against 309.3M (−6.9%), `run_array`
183.0M against 183.6M, `run_object` 27.2M against 29.7M. On large values: 100 records of a
10,000-character string 169.2M against 195.3M, and 100 arrays of 100 arrays of 100 numbers
(8.9 MB printed) 857M against 1,205M, with peak RSS 135.7 MB against 130.4 MB. The scanner reads
quoted strings and measures ASCII 8 bytes at a time. Compiling a program that prints an object
(`velt check`, a warm cache with the prebuilt object) costs +1.1%, and `hello` the same as before;
with the build cache off the layout is compiled into each program that prints a container (+24%
for `log_object`), as any std module is without its object.

## Alternatives considered

**A source generator writing `inspectNested<T>` per type.** It printed Node's output at the target
run time, but its compile time was far over budget: a check of a program with one printed object
type cost +655% on an empty cache and about 80 printed types +18% warm. None of that was the
printing code. A generator host on an empty cache cost about 2.6G instructions, seven times a warm
check; each generated body cost 0.3-0.6M instructions to check whatever its content; and every
program loaded the writers and walked every expression. Lowering already computes each type's
layout, so writing the field sequence there adds nothing to what an object costs.

**Std writers per field count (`objectN`).** One writer per number of fields would let types with
the same field types share an instance, but the 16 writers were most of the module and checking
them cost about 24M instructions in every program that prints.

## Not yet implemented

- **The remaining kinds in std:** `Map`, `Set`, `Record`, tuples, options, unions and the rest of
  the list above move to std hooks, each with an end-to-end test where none prints it.
- **No glue fallback:** once every kind is in std, the `fallback` flag goes from the inspect
  hooks, and with it `format_array.rs` and the entry loops of `format_map.rs`. velt_vir's tests
  that print objects without std move to end-to-end tests.
- **`deepEqual`** moves to the same scheme: std code for what is the same for every type, and
  lowering for the per-type field walk.
