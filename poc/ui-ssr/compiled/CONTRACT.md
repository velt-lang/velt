# TSX that knows what it depends on: a contract for any library

Three parts, each a package that can be replaced: **the framework** (what can change, what a component is, when effects run), **the renderer** (what an element is: a page, a server's text, a terminal, a GPU) and **the types** of tags and attributes. None of it is in Velt. Velt gets a few general abilities, described here first, that know neither. A program that uses none of them compiles as today, and no pass runs for it.

What stands on what: everything marked *by hand* was written as the compiler would write it; no compiler does yet. `contract/run.mjs` runs one program written for our library, Solid and sigx against one hand-written output, updating at once or later: the same page in 11 steps. `contract/two.mjs` runs one compiled component under two renderers, a page and a terminal's lines, in one program. The part of a native UI library is on paper.

## 1. What Velt gets

| Ability | What it is | Without any framework it serves | A promise needed? |
|---|---|---|---|
| **Shapes** | the constant part of a TSX expression as one constant, `li.name(b(_) _ 0)`; beside it the values that fill it | a template language, a query builder in TSX | no |
| **Readings** | each value as a small function, with *which places it reads*, through helpers too | a build tool that runs again only what a file touched; a table with formulas | yes, 1 and 2 |
| **Slices** | the statements before the result, cut by what they depend on | the same | yes, 1 |
| **Later** | a call whose effect nobody can see before its first use is made at the first use | lazy configuration, services | yes, 3 |
| **Still** | no code in the program writes into objects of this type once they are made | caches, sharing between threads, comparing | no, analysis alone |
| **Constants lifted** | `{ padding: 8 }` that never changes is made once; in a development build it is read by its place in the source, so an editor can change it | options, styles, tables | no |
| **Script** | the same file as JavaScript: types off, TSX as above | anything shared with a browser or Node | no |

The promises are about functions and values. They stand as doc comments on the library's own declarations, which `tsc` ignores (a working form: the spelling is to be decided, and a misspelt one must be an error):

```ts
/** 1 @repeats run: may run again, whole or in parts; only its latest result counts. */
export function component<P>(run: (props: P) => () => Element): …
/** 2 @place value: reading it gives what was last written through it and does nothing else;
 *  after a write, `mark` is called. */
export function signal<T>(value: T): Signal<T>;
/** 3 @later run: may run later than the call, if nobody can tell. */
```

**A place is known by the path to it** (section 8), and by its type or, where the type says nothing, by the function that made it: Solid's `count` is just `() => number`. Forms of 2: a field (`value`), all fields at any depth (`signal({ count: 0 })`), a pair of functions (`[count, setCount]`).

**From which part comes the gain?** (list of 1,000, *by hand*, against our library's blocks) Direct updates and memory (943 → 184 to 329 KB): readings, so promises 1 and 2. Taking a page over (5.9 → 1.8 ms; 0.1 with *later*): 2 and 3. Keyed lists: 1; "this row is the same" is *still*. Texts and server markup: shapes, no promise. **A library's own source generator can't do these:** it sees types, not the bodies of functions. It fits calls to the server, routes and data formats.

## 2. The way back

For a function under promise 1 the compiler proves, for each reading and statement, which places it reads and that it has no effect.

1. All known: each reading has its bits.
2. One reading unknown (a place taken from a list, an `any`): the library runs that one with its own tracking. The others keep their bits.
3. An effect, or something read that changes and is no place: the function runs again as a whole. All or nothing, for this must stay right:

```tsx
let clicks = 0; const count = signal(0);
return () => <p>{count.value} {clicks}</p>;      // press: clicks++; count.value++
```
Running again shows 1 and 1. If only `{count.value}` were live, `{clicks}` would stay 0.

**When:** after the running code has ended, once, parents before children; the renderer's clock says when that is (a page: a microtask; a native UI library: before the next frame). A derived value is up to date whenever it is read. This is our libraries' rule, not Velt's: the output only calls `mark`. Solid (at once) and sigx (before `count++` returns) work with the same output.

## 3. Framework and renderer

The compiler writes a **table**, and the framework's one loop reads it. It is *not* code laid out for each component:

```js
const Row = part("li(_ 0)", (i, todo) => { i.a = false; i.b = todo; },     // bits: a 1, todo 2
  [ATTR, "", 1, (i) => (i.a ? "on" : ""), "class"], [TEXT, "0", 2, (i) => i.b.title], [ONE, "1", 2, (i) => (i.b.done ? done : null)]);
```

| 400 components, native, *all but the first by hand* | program, text | release build, CPU | instructions, 21 rounds |
|---|---:|---:|---:|
| descriptions made again and compared (what TSX is today) | 2.02 MB | 19.8 s | 82.5 M |
| code laid out | 2.74 | 29.7 | 22.4 |
| table of object literals | 2.71 | 27.0 | 27.8 |
| **shape and table as constant data, one method that reads** | **1.80** | **15.8** | 31.0 |

(With 8 components: 0.25 to 0.29 MB, 1.7 to 2.3 s. Same output in all four. `native/gen.py`.)

| Script, gzip KB | B's blocks | Solid | laid out, *by hand* | table with neutral shapes, *by hand* |
|---|---:|---:|---:|---:|
| 200 components | 13.5 | 14.7 | 14.8 | **8.3** |
| 1,000 | 43.8 | 44.0 | 64.0 | **31.1** |

(The hand-written ones lack parts of a library: errors, taking a list over.) Laid-out code is up to 1.8 times faster on single steps (`README.md`); it isn't worth its weight.

**A renderer is eight functions**: make a shape, first child, next, set a text, set an attribute, hear an event, put before, remove. It may keep a shape made once and copy it. Each running component holds its renderer.

- *Does one compiled component serve two renderers?* **Yes, compiled once.** Tags are names in the shape; only the renderer that makes it gives them a meaning. A component without tags, or one that only places what it was given, runs under any (`Cart` in `contract/two.mjs`).
- *What does the call through the renderer cost?* In Chromium nothing that can be measured: 4,000 changes take 1.34 ms called directly, 1.29 through the renderer, 1.24 with two renderers in the program. Native: 15.5 instructions a call through an interface, 8 directly.
- Two in one program: a part belongs to the renderer of the component that wrote it. A `<Canvas>` in a page is a component that starts another renderer for what it is given.
- The server's text is written straight out, as today; that output isn't made from the table.

## 4. Types

Three small programs, `velt check` and `tsc`, wrong ones refused by both:

| | Velt today |
|---|---|
| A renderer adds its tags | works through an interface (`interface Tags` which `IntrinsicElements` extends) or `declare global { namespace JSX … }`. **Missing:** a `namespace JSX` inside `declare module "…"`, which `tsc` takes |
| A package adds an attribute to every component (`client:load`) | works, with "did you mean" |
| What an element is (`PlatformTypes`, for `ref`) | works |

With two renderers in a program, additions made like this hold for all files: `<box>` in a page passes the check. A file that names its renderer (`@jsxImportSource`) has that one's tags only; I advise that. What an element is can't be one type for the whole program either; it should follow the same way.

## 5. Five libraries

| | places | repeats | props | objects changed in place | when |
|---|---|---|---|---|---|
| ours | field `value` | what setup returns | one object | not followed | after the code |
| Solid | pair of functions | each expression; the body runs once | getters | not followed | at once |
| sigx, Vue | `value`, or all fields | what setup returns | one object | followed in places | before `++` returns |
| a native UI library | as sigx | what setup returns | one object, kept | **seen, anywhere** | before the frame |
| terminal | its framework's | its framework's | | | its clock, about 16 ms |

- **Terminal** `<box border><text>{count.value}</text></box>` is `part("box(text(_))", …, [ATTR, "", 1, …, "border"], [TEXT, "00", 1, …])`: nothing of a page is left.
- **A native UI library**: the same table, in the data form. `style={{ background: over.value ? a : b, padding: 8 }}` is one object for each instance, of which one field is written; an unchanging one is lifted. A library that sees objects changed in place needn't look at those of a type that is *still*. An object that goes to `any` and is written by a computed name is not.

## 6. Keeping the promises

A development build checks them, always, with the same output: after each round every reading is read once more and compared with what it last gave. One that differs, though no change was marked for it, is an error with its line and the places it was thought to read. Objects of a type called *still* are looked at all the same. It finds a wrong promise, a fault of the analysis, and a clock or a random number in a repeated function; not a promise broken without a visible difference, nor code that never runs.

## 7. What it can't express

Syntax TypeScript doesn't have (runes, `use:x={…}` worked out when compiling); handlers loaded one by one with what they captured (Qwik); styles taken out into files; React's rules, whose libraries stay with `jsx()` calls.

## 8. The first piece: the analysis, as a study

`crates/velt_sema/src/repeats` says, for each function under promise 1, which places each value in its TSX reads, or why that isn't known. Nothing in a build calls it, and without a promise it looks at nothing. Its test: `crates/velt_sema/tests/repeats`.

| | functions | must run again as a whole | values | known |
|---|---:|---:|---:|---:|
| the book shop (`../b/app`) | 8 | 0 | 37 | 35 (95 %) |
| the measured pages and the contract's program | 7 | 0 | 35 | 34 |

Both sets are small and written by us. The three others read a `string[]`, which some code changes in place: arrays are told apart by type only.

- **A place is known by its path**, not by the function that made it, as section 1 first said: `here.place.value` comes out of a store. What counts is that the way to it stays the same: a constant, then fields nobody writes. The type says which member is a place. Solid's pairs of functions would still need the maker; not tried.
- **At random**: programs run in Node with every read noted. 12,000 functions, 79,000 values, 116,000 changes: nothing wrong was said of any. The generator then lacked a second way of writing TSX, and a fault was hiding there (`{open.value ? "Close" : "Open"}` came out as reading nothing); found by the second set, mended, and the random programs now run through both ways (600 functions).
- **Broken on purpose** (helpers not followed, conditions forgotten, an early return forgotten, a plain variable taken for a constant, a field's writes forgotten, a list's changes forgotten): each turns the random test red.
- By hand: 14 ways to write into an object, 8 to change a list, 10 ways to a place, 6 other names for the props.

**Open:** intrinsics count as harmless unless listed (it should be the other way round); promises are given as names, no spelling is read; virtual and interface calls are never followed; arrays by where they come from; cost of the pass; nothing uses the result.
