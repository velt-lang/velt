# `Record<K, V>`

Status: implemented. Issue: [#17](https://github.com/velt-lang/velt/issues/17).

## Summary

`Record<K, V>` is TypeScript's dictionary type with TypeScript's object syntax: `r[k]`,
`r.name`, `r[k] = v`, `delete r[k]`, `k in r`, object literals and `Object.keys`. It is a prelude
class over the same insertion-ordered hash table as `Map`, so a read or write is one hash probe,
and it reads and writes JSON objects with arbitrary keys.

## Motivation

TypeScript code uses `Record<string, T>` for dictionaries, mostly for JSON-shaped data: headers,
per-locale strings, counts by name. Porting to `Map<K, V>` would mean rewriting every `r[k]`,
`r[k] = v`, `Object.keys(r)` and `{ a: 1 }` literal into method calls and `new Map()`:

```ts
type Config = { env: Record<string, string>; limits: Record<"cpu" | "mem", i64> };
const c = JSON.parse<Config>(`{"env":{"HOME":"/root"},"limits":{"cpu":2,"mem":512}}`);
const home = c.env["HOME"] ?? "/";
c.env["PATH"] = "/bin";
for (const k of Object.keys(c.env)) {
  console.log(k, c.env[k]);
}
const l: Record<"cpu" | "mem", i64> = { cpu: 2, mem: 512 };
console.log(home, l.cpu + c.limits.mem);
```

## Design

**Key types.** `K` is `string` (an *open* record), a union of string literal types or a string
enum (a *closed* record, which always has every key). A written `number` or `string | number`
key becomes `string`, as JavaScript makes a number key a string. Any other `K` is an error that
suggests `Map<K, V>`. A written key type is checked where the type is resolved; a type parameter
used as a key is checked at each instantiation, where it meets a concrete type
(`crates/velt_sema/src/record_keys.rs`).

**A reference type.** Like JavaScript objects and `Map`, assigning a record shares it (both
names see the same entries, and `==` compares identity), and `clone()` copies it. `deepEqual`
compares two records by their entries in any key order.

**Indexing.**

| Expression | Open record (`K = string`) | Closed record |
|---|---|---|
| `r[k]` | `V`, as in TypeScript; a missing key gives `undefined` (a `V \| undefined` underneath), tested by `=== undefined`, `??` and `?.`; a use as a `V` (a member read, a call, an index) throws Node's `TypeError` | `V`: every key is present |
| `r.name` (an identifier key) | same as `r["name"]` | same, and only for members of `K` (a typo is an error); for a string enum, the member whose value is `"name"` |
| `r[k] = v` | insert or replace | replace |
| `r[k] += 1`, `r[k]++` | as in JavaScript for a `number` (a missing key gives `NaN`) or a `string` (`"undefined"`); an error for any other `V` or a `V` that may be `null`, with a fix that says what a missing key starts from (`r[k] = (r[k] ?? 0) + 1` for an integer); `r[k] ??= v`, `\|\|=` and `&&=` are allowed | replace |
| `k in r` | presence test at run time | true for every key of `K` |
| `delete r[k]` | removes the key | an error: a closed record always has every key |

**Construction.** An object literal can be used wherever a `Record` is expected:

- `const r: Record<string, i64> = {}` is empty;
- `{ a: 1, ...other }` is allowed;
- for a closed record the literal lists every key, so `r[k]` is total.

A struct or object type does not convert to a record implicitly, except to a record of `any` or
`unknown` values: an object of an object literal type, or a record of other values, converts to
one as a view of the one object (`crates/velt_vir/src/lower/record_view.rs`), as
`x as Record<string, any>` of an `any` holding an object does. Reads see the object's current
entries and writes reach it; a write the object can't take (a key its type has no field for, a
value the field's type doesn't hold) throws a `TypeError` where Node makes it.

An object of an object literal type (not an interface or a class) also converts to a
`Record<string, V>` of another value type, the same way, when each of its properties is a `V` as it
stands: `const h: Record<string, string> = NO_STORE` with `NO_STORE = { "cache-control":
"no-store" } as const`. A property that would have to be converted itself (an object of a wider
type) is an error. Spread into a record literal (`{ ...NO_STORE, vary: "x" }`), such an object's
properties are set one by one, without a view.

**Key order.** Entries follow JavaScript's order: keys that are array indices (canonical `"0"`
to `"4294967294"`) first, ascending, then the others in insertion order. This applies to
iteration, printing and JSON.

**Iteration and helpers.** These follow TypeScript:

- `Object.keys(r)`, `Object.values(r)` and `Object.entries(r)` return arrays, and
  `for (const [k, v] of Object.entries(r))` iterates. A record itself is not iterable.
- `Object.values` and `Object.entries` need one value type, so they take a `Record`; given an
  object literal, they read it as a `Record<string, V>` whose values must share one type.
- `Object.keys(x)` returns a `string[]` and accepts any object, as in TypeScript: a record, an
  object literal or object type, a struct, or a class instance (its fields in declaration
  order, base class first; for a class with subclasses, the fields of the instance's dynamic
  class). An optional field of an object type is listed while it is present.

A record has no methods of its own, because in TypeScript `r.size` reads the key `"size"`.
`delete` applies only to records.

**Generic keys.** Where `K` is a type parameter, the record may be closed, so generic code reads
`r[k]` as an open record does and has no empty construction (`{}`; a literal with a spread is
fine) and no `delete`.

**JSON.** A record reads from and writes to a JSON object, in JavaScript's key order. For a
closed record, a missing key is a decoding error and an unknown key follows the decoder's
unknown-key option. Values use the usual rules.

## Compilation

`Record<K, V>` is a prelude class (`std/prelude/record.velt`) over `Map`'s table; the
`Object` helpers are in `std/prelude/object.velt`. Sema turns `r[k]`, `r.name`, `r[k] = v`,
`delete r[k]`, `k in r` and object literals typed as a record into calls of keyed methods
(`crates/velt_sema/src/body/expr/record.rs`, `record_literal.rs`, `record_compound.rs`,
`in_keys.rs`): one for open reads, which may find nothing, and one for closed reads, which
cannot. Those methods are keyed by internal symbols, so programs cannot call them. A key that is
an array index marks the record unordered; the readers then sort the entries they read without
changing the record, and a record without such keys pays one byte test per new key.

The map (field 0, `Map<K, V> | null`) is made at the first write to the record: a shaped
record, an empty record and a spread copy of a shaped one have none. An empty map is three heap
blocks in a program that shares arrays of its key and value types (the map and its two entry
arrays, boxed), about 650 instructions to make and drop, which every JSX element's props paid
twice. The glue that reads field 0 directly takes a null one as no entries
(`crates/velt_vir/src/lower/glue/format_map.rs` `record_map`); it never makes the map, which would
write a record it was lent to read.

**Shaped records** (#379; `crates/velt_sema/src/body/expr/record_shaped.rs`,
`std/lang/hooks/record_shaped.velt`, `crates/velt_vir/src/lower/record_shaped.rs`). A literal of
the program's own code that builds a `Record<string, V>` with every key written as a name or a
string literal is `recordShapedNew(shape, slots)`, not a map filled one key at a time:

- the *shape* is a static the compiler makes for the literal: the number of keys, a tag per key
  (its byte length and its first, last and middle bytes), then the keys as static strings;
- the values are a slot array in the shape's order;
- both sit in a `RecordShaped` object, which the record's field 4 (`view`) holds with bit 0
  set. The record has no map until it turns into a plain one.

The props object of a JSX element with an automatic runtime is such a literal where the names of its
props are known: written on the element, or the fields of a spread object that has them all
(`crates/velt_sema/src/body/expr/jsx/automatic_props.rs`).

A literal keeps its map when a key is computed, a symbol, an array index (Node lists those
first), `__proto__` or written twice, when it has a spread, an accessor or a method, and when it
has no key or more than 8 (`SHAPE_MIN`, `SHAPE_MAX`; `bench/records/shape_scan.velt`). It also keeps its map when it
initializes a variable that the same function gives another key, deletes from, writes by a
computed key or passes to `Object.assign` (`crates/velt_sema/src/body/record_writes.rs`, by name,
closures included): such a record would turn into a map at once, which costs more than the map.

These go through the shape: a read, `in`, a write of a key the shape has, a delete,
`Object.keys`, `for...in` and a spread of the record. A delete takes the key out of the shape
and its value out of the slots. The shape without the key is made once and kept for the program's
life, in a table that has it for the shape it came from and the key's place there
(`std/lang/hooks/record_shape_without.velt`), and is as good as a static one. A rest pattern asks
for the shape without all the keys it names at once (`[RECORD_TAKE_FRESH]`, `recordShapedTake`),
which also says which of them the record has: a component's
`const { children, key, ref, ...rest } = props` makes no shape after the first time, and pays
nothing for a key that is absent. A key that is added leads to a kept shape too when it is static
text, a literal of the program's (`props.children = undefined`). The table takes 512
shapes. When it has no place for one, and for a key made at run time (their number has no bound), the
record gets a shape of its own (bit 0 of the `RecordShaped`'s
`shape` word set; a static or kept shape is aligned), a heap block laid out as a static shape, which a
further write or delete edits in place and which `[Symbol.dispose]()` frees with the record. A spread into
a new record (`{ ...r }`, and the copy a rest pattern makes before deleting the keys it takes)
gives the new record the same shape (a copy of it when it is the record's own) and a copy of the
slot array: no map and no hashing (`bench/records/spread_rest.velt`, the props chain of a JSX
runtime's component). A read masks bit 0 and is otherwise a literal's: any other state in a
`RecordShaped` (a mask of deleted keys was measured in a field, inverted, and in the shape word's
top bits) made reads of shaped literals 5 to 11% slower (`bench/records/shape_by_name.velt`). A
`for...in` whose body runs no code of the program goes over the shape by index. Any other goes over
a list of the keys, each tested for presence when reached, and that list is the shape's own keys
where they lie, which the loop borrows (`recordShapedLoopKeys`): a static or kept shape outlives
the record's turn into a map. Over a record whose shape is its own, both walk a copied list, as the body
may change or free that shape. Anything
else first turns the record into a plain one, once, in place (`recordUnshape`): the entries
it has are set in the shape's order, which is the literal's, and field 4 is cleared. That covers:

- a write of a key outside the shape that the shape can't take: a ninth key, a key held in a heap
  buffer (a shape holds its keys' words uncounted), one starting with a digit (it may be an array
  index, which Node lists first) or `__proto__`. Any other new key, deleted before or not, goes last
  in the record's new shape, as Node puts it last;
- `Object.values` and `Object.entries`, JSON, `console.log`;
- a copy, and a transfer to another thread.

Symbol keys and accessors are in tables of their own (fields 2 and 3), so a shaped record that gets
one stays shaped. Whatever reads a whole record must look at those tables for a shaped one too: a
spread, a rest pattern and `Object.assign` copy its symbol keys (`lang/record_shaped_symbols`).

Lowering calls `recordUnshape` where it brings a record view's mirror up to date.

Only the *shaped types* pay for this, as only view types pay for views: the record types such a
literal builds, found as facts while lowering, which starts from the literals' types where it
doesn't compute the types that form cycles. In any other record type the shape intrinsics are
`false` or no code, so a program without such literals compiles to the same code as before. A
type can be both: field 4 then holds a view's source (an object's address, bit 0 clear), a shape
or 0.

## Runtime cost

A read or write is one hash probe, the cost of `Map.get` / `Map.set`. In a shaped record it is a
scan of at most 8 tags, one word each, and a string comparison where a tag matches, until the
record turns into a map.

## Diagnostics

- `` `f64` cannot be a `Record` key ``, with the note "record keys are `string`, a union of
  string literals or a string enum; use `Map<K, V>` for other keys"; at a generic call, with the
  note ``required because `dec` uses it as a `Record` key``.
- `` `"cpu" | "mem"` has no key "disk" `` on a closed-record access or literal.
- ``missing key "mem" in a `Record<"cpu" | "mem", ...>` literal``.
- ``cannot iterate over a `Record<string, i64>` with `for...of` ``, with the fix
  `Object.keys(r)` / `Object.entries(r)`.
- ``cannot `delete` from a `Record<"a" | "b", ...>`: it always has every key``; ``cannot
  `delete` from a value of type `T` `` for anything that is not a record.
- ``cannot `delete` from a `Record<K, ...>`: the key type `K` is a type parameter``, with a note
  to build or change the record where its key type is known.
- `` `Record` cannot be extended ``, with the note to use composition (a `Record` field): a
  subclass's constructor would leave a closed record without its keys.

## Limitations

- A closed record is a hash table, not a fixed layout.
