# Fields of the lowering's state that a kept function went by unasked

`cx_fields_tests.rs` wants a line for every field of `Cx`. Two fields it asked about were given a question or a mark. For
neither is there a program that gets a wrong function without that: what was looked for, and how far.

## `impl_indexes` (`Cx::impl_index`, impl_index.rs)

No program can show it today. The index is read in one place, `Cx::iface_sources` (any_iface.rs), which has called
`types_held_as_any` before, and that marks the function as lowered in every build. The mark in `impl_index` itself is for a
later reader that doesn't.

## `asks_mode` (`Cx::fn_asks_mode`, boxing/reads_built.rs)

By reading, it could: a function that a `read` callback runs tells `read_asks` when it calls code that asks the lock's mode
and may run the program's (the drop of a type that got a `[Symbol.dispose]`). Why the callee does so was in the record of
the first function that asked for it alone. One taken from an earlier build would not tell it, and `RwLock.read` would be
lowered without std's `cycleLocked` (`Boxing::lock_builds`).

Not shown: the program below, built as it is and then with the other `Sub`, with the question taken out. `VELT_PIECE_CHECK=1`
found no difference (599 functions compared), and comparing what the functions asked and told in both versions
(`VELT_ASKED`) found none that told something else and had asked the same. Here the drop goes through the object's
table, so nobody tells `read_asks`. A program would need a function that drops such a type directly inside a `read`, asks
nothing else about it, and isn't the first to ask for that drop. Whether there is one is open: before the store is used,
someone should look for it, or keep the question as it is, which costs nothing.

```ts
class Item { n: number; constructor(n: number) { this.n = n; } }
class Ring { next: Ring | null = null; item: Item; constructor(item: Item) { this.item = item; } }
function hold(item: Item): number { const r = new Ring(item); r.next = r; return r.item.n; }
class Base { item: Item; constructor(item: Item) { this.item = item; } }
class Sub extends Base { other(): number { return hold(this.item); } }
function pick(item: Item): Base { return item.n > 0 ? new Sub(item) : new Base(item); }
function first(item: Item): number { const b = pick(item); const c = b; return c.item.n + b.item.n; }
function second(item: Item): number { const b = pick(item); const c = b; return c.item.n - b.item.n; }
function main() {
  const it = new Item(1);
  const same = it;
  console.log(same.n);
  const lk = new RwLock<Item[]>([new Item(1), new Item(2)]);
  for (let i = 0; i < 3; i++) { console.log(lk.read((d) => { const x = d[0]!; const y = x; return first(y) + second(y); })); }
  console.log(first(it), second(it));
}
```

The other `Sub`:

```ts
class Sub extends Base { [Symbol.dispose](): void { hold(this.item); } }
```
