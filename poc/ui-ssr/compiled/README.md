# What a compiler that knows types and the whole program can do for model B

Model B: `setup` runs once and returns a render function with plain JavaScript in the markup. The rule every idea keeps: **the page is always what running the render function again would give.** Where that can't be shown, the library's blocks (`../b`) do the work as today.

## Measured first

One page: a filter, a count, a list of 1,000 books; each row has a link, an author, a like button with its own state, and may be the selected one. Source: `browser/b.tsx`. Chromium, script time in ms, median of 11 rounds in turn, painting not counted.

| 1,000 rows | A | B, blocks | Solid | Solid, tuned | **1: direct** | **2: and setup at first use** |
|---|---:|---:|---:|---:|---:|---:|
| made by | library | library | Solid's compiler | Solid's compiler | *by hand* | *by hand* |
| take over the server's page | 10.1 | 6.3 | 10.0 | 9.3 | 1.1 | **0.1** |
| first show | 10.1 | 5.7 | 7.0 | 6.4 | 3.1 | 2.7 |
| first show, layout included | 28.9 | 24.7 | 26.3 | 25.5 | 19.6 | 19.3 |
| like in one row | 0.007 | 0.007 | 0.009 | 0.008 | 0.006 | 0.012 |
| select another row | 0.42 | 0.15 | 0.14 | 0.015 | 0.04 | 0.04 |
| filter to 272 rows, and back | 3.6, 6.2 | 3.1, 3.9 | 3.1, 5.6 | 3.0, 5.3 | 2.2, 2.3 | 2.2, 2.1 |
| swap two rows | 0.9 | 0.7 | 0.7 | 0.5 | 0.5 | 0.5 |
| another title in one row | shows the old | 0.4 | 0.5 | 0.5 | 0.4 | 0.3 |
| JavaScript memory of the page, KB | 700 | 939 | 1,688 | 1,377 | 184 | **66** |
| script, gzip, bytes | 3,090 | 4,695 | 6,671 | 6,762 | 1,755 | 1,823 |

At 10,000 rows (5 rounds, same order): take over 68, 47, 110, 98, 4.1 and under 0.1 ms; first show 76, 50, 62, 62, 28, 26, with layout 326, 242, 253, 253, 224, 230; select 5.3, 1.6, 1.5, 0.25, 0.08, 0.1.

| Server, 1,000 rows | A | *by hand:* values in place of signals | *by hand:* and the empty filter folded | Solid on Node | Solid, tuned |
|---|---:|---:|---:|---:|---:|
| ms, median of 9 (best) | 0.277 (0.266) | 0.121 (0.118) | 0.073 (0.071) | 0.568 (0.441) | 0.588 (0.454) |
| instructions | 4.33 M | 2.24 M | 1.40 M | not counted | not counted |

Read them with care:
- The hand-written columns are a **ceiling**, not a result: no compiler makes them yet, and one page is not an app.
- *Tuned* Solid takes constant fields out of the props and uses `createSelector`; its author must know to do so.
- The hand-written forms leave out what was typed before the script came, which A and B take over; a small cost, but not in the numbers. The clock's step is 0.1 ms.
- A like is as fast as it gets in all of them. The first one after taking over is 0.3 ms in column 2 and 0.1 to 0.2 in A and B.
- An earlier version of this page said that the hand-written forms lose the first show when layout is counted. That was the harness: the time held the taking down of the page before. Laid out alone, in a fresh page, they take 20.0 ms and B's blocks 21.9; the difference is the text nodes, 3,001 against 6,003 (neighbouring texts are one).
- B on the server was not run on this page; on the pages of `../b` it is within 1.1 times of A, 1.7 on the deep tree.

The HTML of all forms is compared after every step (A differs in the one row said above). The two hand-written forms also ran 2,000 random series of likes, filters, selections and list changes each against "render again": the same page every time. One rule broken on purpose was found at once.

## The ideas

**1. A signal whose reads and writes are all known is a variable.**

```tsx
const count = signal(props.book.likes);
return () => <button onClick={() => { count.value += 1; }}>♥ {count.value}</button>;
```
```js
class Row { count; text; patch(c) { if (c & 1) this.text.data = `♥ ${this.count}`; } }   // the hole
row.count += 1; mark(row, 1);                                                            // the handler
```
*Safe when* the signal is only read and written as `.value`, or handed to a function or component for which the same holds; helpers are followed. It is *not known* when it is stored in a list or an object, goes through `any`, or reaches JavaScript that Velt doesn't compile: then it is tracked while running, as today.
*The trap:* `let clicks = 0` beside it, shown as `{clicks}`. Rendering again shows its new value, and so must this. A hole that reads something that can change and is no signal (a `let`, a field some code writes, the clock) therefore belongs to **every** change of its component. Knowing which fields nobody writes takes the whole program: Solid, Svelte and Vapor can't.

**2. The render function in slices.** `shown` depends on the books and the filter, not on the selected row:

```js
patch(c) { if (c & (BOOKS | FILTER)) { /* q, shown, count, list */ }  if (c & SELECTED) { /* two rows */ } }
```
*Safe when* a statement writes nothing seen outside its slice (the compiler must show it, calls included). An early `return` or `if` belongs to every slice behind it. A statement with an effect makes the whole function one slice.

**3. Lists.** `shown.map((b) => <Row key={b.id} book={b} selected={b.id === selected.value} />)` becomes `each(ul, rows, shown, keyOf, make, update)`: no array of elements, no props object. For a new object with the same key, only the holes whose **fields** differ are written. New here: *a signal compared with the row's key* can change two rows only, so only those are looked up. That is Solid's `createSelector`, without having to know it. *Safe when* the body is one element with a `key` and no effect; two equal keys as the library says.

**4. Setup at first use** (the largest gain; needs 1). A row's setup only makes a signal from a field nobody writes. Nobody can tell when it runs, so it runs at the row's first event, and taking over a page touches no row at all. One listener for the page finds the row. *Safe when* setup only makes signals, functions and constants from values that can't change; an effect, a load, `cx.mounted` or a changeable value means setup runs at once. *The trap:* if the parent gave the row a new object before the first click, setup must still see the first one (`first` in `browser/lazy.js`).

**5. The browser's script, written by Velt:** the same TypeScript without its types; only components change. Neighbouring holes known to be text or numbers are one text node. A component without signals, effects or handlers sends no code. esbuild still bundles and minifies. Without this, 1 to 4 have nowhere to go. Loading handlers at first use: not tried; with 1.8 KB for the page there was nothing to win.

**6. The server.** A signal nobody writes while the page is made is its value: no object, no handler closure, the row written in place (2.3 times faster than A). If its first value is a constant, what follows is worked out when compiling: `includes("")` is true, so the filter goes (3.8 times). Data for the browser can leave out the fields its script never reads; not measured.

## What the compiler has to be told

It must know what a signal is and that what setup returns may run again. A library promises both on its own declarations, and the compiler knows no library by name: [CONTRACT.md](CONTRACT.md) has the promises, the way back, and how a development build finds a broken one.

## What it costs

- The JSX part of the compiler gets a second output, a script; with source maps and errors that point into the `.tsx`.
- Facts about the whole program change with a save in another file. `velt dev` should use the tracked way always; the random test above, on every page of the tests, then has to hold the two together.
- Code laid out as in the hand-written forms above grows with the number of components: 14.8 KB gzip for 200, as much as Solid's, and 64 KB for 1,000 (Solid 44). A table of holes read by one loop is 8.3 and 31 KB and keeps most of the speed (`browser/table.js`): that is the form to build, see [CONTRACT.md](CONTRACT.md).

## Which one first

**The script writer with idea 1 inside one component** (5 and 1), then 4, then 3 and 2. Reasons: everything else needs the writer; idea 1 is checked within one file at first, so it can be right before it is clever; and it already takes most of the gap (taking over 6.3 → 1.1 ms, memory 939 → 184 KB). Setup at first use comes next, since it alone makes the cost of a page independent of its number of rows. Idea 6 stands apart, on the output that exists today, and could go to another pair of hands.

The first piece is the analysis alone, with its test: CONTRACT.md, section 8.

```sh
npm ci && bash build.sh && node run.mjs 1000 11 && node fuzz.mjs     # the browser
VELT_TARGET=<target dir> bash server.sh 9                            # the server
```
