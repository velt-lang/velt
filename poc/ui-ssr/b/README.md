# Model B: setup and a render function

The same book shop as `../app`, the same server, the same HTML and the same browser checks. `app/src` is the app, `ui/src` the server half (Velt), `ui/browser` the browser half, `transform.mjs` the small JSX transform for the browser.

```tsx
const Row = component<{ book: Book }>((props, cx) => {
  const count = signal(props.book.likes);          // once for each row
  return () => (                                    // again when something it read changes
    <li>
      {props.book.title} <button onClick={() => { count.value += 1; }}>♥ {count.value}</button>
      {count.value > 10 && <b>Many</b>}
    </li>
  );
});
```

**The parts** (`../PARITY.md`, "Renderers"):

| | what it is | knows |
|---|---|---|
| `core/src` | Velt: signals, components, what JSX gives; `live.velt`, a page that stays | no tag, no screen |
| `ui/src` | Velt: HTML text for a server | tags, `cx.out` |
| `terminal/src` | Velt: a terminal, 120 lines | its own four tags |
| `ui/browser/core` | the browser's core: blocks, lists, props, error scopes, on the eleven functions of `renderer.ts` | no DOM |
| `ui/browser/page.ts` | those eleven for a page | the DOM |
| `shared/src` | a component package without a tag | `core` alone |

`second/` is the second app: slots, an object changed in place, every kind of input, a dialog, error scopes, and `shared`'s component, which `terminal/` shows too.

**Blocks (B1).** Each JSX place is one template, made once and cloned, and an array of the values of its holes. A render that runs again gives a new array; hole by hole, a value that is the same is passed over. No nodes are made or compared. A component is entered only when one of its props is another value. A list matches rows by key and moves as few as it can.

**Props** are one object for the component's whole life; its fields are what the parent's last render gave. The render function runs when one changes, and a `computed` or an effect made in setup that reads `props.x` is told too. What setup takes out (`const { size } = props`) keeps its first value. When such a prop then changes, the development build says which prop of which component it is. Where the first value is meant, `untrack(() => props.size)` says so.

**Server.** Setup, then the render function once, straight into the output. `cx.load` holds back the component's place until the data is there; with `cx.loadLate` it is rendered now with `undefined` and again when the data has come.

**Errors.** What fails in an `ErrorScope` is left out whole and its fallback stands there. A component that needs its data may fail when it has come: the scope then waits as a whole, in the page. One that comes later may fail when the page is sent already: the fallback is sent for all of the scope, and the browser puts it in and takes it over. "Again" makes the scope's content anew and asks for the data again.

**No constant is read.** `const Row = component(…)` is a computed module constant, which would put every request under one lock. The compiler (study, `collect/jsx_written.rs`) makes a function of it beside the constant, so JSX never reads the constant.

## Server: A and B

[TABLE.md](TABLE.md) has all of A and B measured once more, after the split. What follows is from before it, and has sigx beside it.

Release compiler of this branch, 4 virtual cores. Instructions a render:

| | by hand | A | B | B / A |
|---|---:|---:|---:|---:|
| list page, 100 books | 0.333 M | 0.812 M | 0.761 M | 0.94 |
| small-page | 9.2 k | 15.5 k | 16.8 k | 1.09 |
| large-table-1k | 2.16 M | 2.83 M | 2.97 M | 1.05 |
| deep-tree | 52.9 M | 56.3 M | 96.9 M | **1.72** |

ms a render, median (best), in turn, 15 rounds for the list, 7 for the rest; the machine is not quiet, so differences under about 20 % say nothing:

| | by hand | A | B | sigx on Node |
|---|---:|---:|---:|---:|
| list | 0.031 (0.017) | 0.093 (0.048) | 0.084 (0.044) | 0.888 (0.534) |
| small-page | 0.0009 (0.0006) | 0.0017 (0.0010) | 0.0018 (0.0010) | 0.0143 (0.0079) |
| large-table-1k | 0.157 (0.133) | 0.261 (0.207) | 0.314 (0.278) | 5.48 (3.25) |
| deep-tree | 7.9 (4.4) | 6.1 (4.2) | 8.6 (6.6) | 686 (603) |

HTTP, list page, two runs: 1 thread A 6,710 and 6,785/s, B 9,867 and 10,114/s; 4 threads A 25,070 and 28,755/s, B 26,209 and 31,013/s. Memory after the load 14 to 17 MB for A, 12 to 17 MB for B.

deep-tree is 265,720 components that do nothing but nest; each costs B one closure, its render function (about 150 instructions). That is of the model. A component without setup may be a plain function in B too, and then costs what it costs in A.

Deep tree with plain functions in B (no setup): 56.3 M instructions, A's figure, and the same HTML.

## Browser: A, B and sigx 1.1.4

`bench/browser/run.mjs 9`: Chromium, script time until the page has changed (painting not counted), median of 9, each action once in a new page, so with cold code; the models in turn; KB are what the action allocates. sigx at 10,000 rows is from an earlier run (7 rounds, sigx first, then B, then A).

| 1,000 rows | A ms | KB | B ms | KB | sigx ms | KB |
|---|---:|---:|---:|---:|---:|---:|
| first show | 8.6 | 3,063 | 8.4 | 2,209 | 18.1 | 6,975 |
| hydrate | 5.4 | 3,040 | 6.5 | 2,729 | | |
| like in one row (again) | 0.3 (0.1) | 18 (1) | 0.4 (0.1) | 19 (1) | 1.0 (0.3) | 39 (2) |
| a signal every row reads | 1.5 | 261 | 2.3 | 605 | 8.6 | 1,285 |
| filter, first and second key | 3.5, 1.8 | 373, 261 | 3.7, 1.9 | 275, 151 | 9.1, 5.5 | 1,237, 724 |
| every 10th row changed | 0.4 | 46 | 0.9 | 441 | 5.3 | 1,688 |
| swap two rows | 0.6 | 176 | 0.9 | 128 | 4.4 | 1,488 |
| add 1,000 | 8.6 | 3,332 | 6.0 | 2,314 | 19.9 | 8,370 |
| clear | 7.1 | 1,030 | 6.2 | 400 | 17.0 | 2,173 |
| deep tree, 2,047 components | 3.1 | 976 | 6.8 | 3,200 | 14.4 | 8,021 |
| the same as plain functions | 3.1 | 976 | 5.1 | 2,684 | | |
| one leaf of it | 0.1 | 1 | 0.2 | 1 | 0.1 | 1 |
| a key in a form of 10 inputs | 0.2 | 2 | 0.3 | 3 | 0.3 | 9 |

| 10,000 rows | A ms | KB | B ms | KB | sigx ms | KB |
|---|---:|---:|---:|---:|---:|---:|
| first show | 73 | 28,112 | 53 | 18,023 | 172 | 68,368 |
| hydrate | 63 | 29,376 | 53 | 20,868 | | |
| like in one row (again) | 0.5 (0.3) | 18 (1) | 0.6 (0.2) | 19 (1) | 1.8 (0.4) | 128 (2) |
| a signal every row reads | 13.2 | 2,636 | 18.8 | 5,682 | 81 | 12,097 |
| filter, first and second key | 28, 15 | 3,885, 2,139 | 26, 14 | 2,696, 1,337 | 100, 64 | 11,036, 6,612 |
| every 10th row changed | 3.4 | 358 | 6.4 | 933 | 57 | 16,554 |
| swap two rows | 4.4 | 2,173 | 6.1 | 1,226 | 48 | 14,906 |
| add 1,000 | 13.0 | 6,045 | 8.4 | 2,442 | 66 | 22,975 |
| clear | 42 | 3,775 | 38 | 1,038 | 133 | 6,352 |

How sigx's page is written (`bench/browser/sigx.tsx`): its own JSX and `component`, its production build, a component for each row with a signal of its own, keys on the rows, and the rows replaced as a new array in one `signal`, as its README shows lists. No other way was tried, so a faster one may exist. Its hydration was not measured.

Scripts, gzip: the book shop A 4.6 KB, B 6.9 KB. This table's page A 3.6, B 5.9, sigx 14.7 KB.

**Where B loses to A, and why**

- *A signal every row reads* (1.4 times): every row's render function runs, A sets one text in each. Most of both is the page's own work, setting 10,000 texts.
- *Every 10th row* (1.9 times). Of 7 ms once warm, about 2 go over the list (making 10,000 small objects, comparing their props), about 2 are the texts, and the rest is 1,000 render functions. A's app had to make the title a signal for its figure: A keeps a row by its key and never looks at a new object. With the data B is given, A's rows would show the old title.
- *Swap* (1.4 times) is cold code: from the second swap on B takes 1.5 ms and A 2.4 (mean of the last ten of 20).
- *Deep tree, first show* (2.2 times, 1.6 as plain functions). An object and an effect for each component. Warm it is 3.9 against 3 ms.
- *The script* is 2.3 KB larger.

## What a renderer behind a table costs

**Server**, instructions a render, the same machine and compiler; the same HTML in all three:

| | before the split | split as it is | every write through a table |
|---|---:|---:|---:|
| list | 0.761 M | 0.759 M | 0.771 M (+1.6 %) |
| small-page | 16.8 k | 16.8 k | 17.3 k (+3.2 %) |
| large-table-1k | 2.97 M | 2.86 M | 3.01 M (+5.0 %) |
| deep-tree | 96.9 M | 91.8 M | 107.8 M (+17 %) |
| deep-tree, plain functions | 56.3 M | 56.3 M | 71.6 M (+27 %) |

(Percent against the split as it is, which the third was made from; it has a second renderer in the program, so that no call can be made direct: `bench/table.patch`.) So the server doesn't use one. The choice is made when compiling, per file: a file whose JSX comes from `ui` writes to `ui`'s output directly. Only a component package that knows no renderer goes through `Cx.text`, one call for each text.

**A page that stays, native** (`core/src/live.velt`): `Live<N, R extends Renderer<N>>` is a generic class, compiled for each renderer.

**Browser**, 10,000 rows, ms, median of 7, one run; `b_two` has another renderer at work in the same program:

| | direct calls | eleven functions | with two renderers |
|---|---:|---:|---:|
| first show | 54.9 | 56.7 | 55.0 |
| hydrate | 53.1 | 53.5 | 52.4 |
| a signal every row reads | 17.5 | 17.4 | 16.5 |
| every 10th row | 6.6 | 6.5 | 6.4 |
| swap | 6.2 | 6.1 | 5.3 |
| clear | 48.5 | 46.9 | 48.4 |

No difference that can be told from noise; the script is 0.5 KB larger, gzip (6.9 and 7.4).

## Setup with one object, `({ props, signal, slots }) => …`

Instructions on the server, against `(props, cx) => …`:

| | list | small page | table | deep tree |
|---|---:|---:|---:|---:|
| `(props, cx)` | 0.760 M | 16.8 k | 2.86 M | 91.8 M |
| an object of 3 names | 0.791 | 17.5 | 3.06 | 125.8 |
| of 6 names, two of them made for it | 0.829 | 18.2 | 3.24 | 182.2 |
| a struct with 6 fields | 0.809 | 17.8 | 3.14 | 155.9 |
| a struct whose names are getters | 0.793 | 17.1 | 3.00 | 105.4 |
| the same as a class | 0.793 | 17.5 | 3.06 | 121.3 |

The compiler takes none of them apart. In the browser, 10,000 rows, the object of 6: first show 58.2 and 61.1 ms, hydrate 56.4 and 58.3, 13 and 10 % more memory.

## Tried and taken out: live holes and a list form (B2)

Commit cb6eae2448 has both. A *live hole* is an expression such as `{count.value}` that the library runs by itself, without the render function. The list form makes nothing for a row whose item is the same object.

| 10,000 rows, one run in turn | A | B1 | B2 |
|---|---:|---:|---:|
| first show, ms (KB) | 93 (28,193) | 61 (18,137) | 72 (23,144) |
| a signal every row reads | 25.4 | 24.5 | 24.2 |
| every 10th row changed | 5.0 | 10.0 | 9.5 |
| swap two rows | 5.1 | 8.9 | 10.3 |

That run was on a noisy machine. Repeated in one page, a live hole took 24 ms for B1's 30 and A's 20 on the second row. So there is something to gain, but every live hole is an effect of its own, which costs at the first show and in memory. And without types it can be wrong:

```tsx
let clicks = 0;
const count = signal(0);
return () => <p onClick={() => { clicks++; count.value++; }}>{count.value} {clicks}</p>;
```

With `{count.value}` live nothing makes the render function run, and `{clicks}` stays 0. A hole may be live only when all the rest of its render function reads nothing but signals, props and values that never change, which a compiler with types can know. Compiled updates without an effect for each hole would be the way, not this.

## Ordinary mistakes

| | A | B |
|---|---|---|
| a value read outside | `{count.value}` in the body never changes; reported in development | `const c = count.value` in setup never changes; reported in development. In the JSX itself it is right, where A's is the mistake |
| a new object for the same row | the row shows the old one, not reported | the row shows the new one |
| a missing key | not possible: `For` asks for `by` (type error) | rows by position; one that moves is made anew and loses its state; reported in development |
| a signal written while rendering | the body runs once: harmless | may run in circles; reported in development |
| a prop taken out in setup | the same: the body runs once | keeps its first value; reported in development when that prop changes |

Lines of the app's .tsx without blank lines and comments: A 237, B 225.

## Building and saving

| | A | B |
|---|---:|---:|
| 200 components: `velt check`, ms, 3 runs | 508, 385, 350 | 388, 498, 351 |
| `velt build --release`, ms | 2,606, 2,166, 2,398 | 5,406, 2,140, 2,169 |
| the program, MB | 0.61 | 1.11 |
| a text changed in `velt dev`, ms, median of 9 | 43 | 44 |
| an element put in, ms | 553 | 597 |

A changed text takes a quick path in `velt dev`. Written JSX had lost it (617 and 487 ms), because the path takes texts only in calls of the program's own functions, and these texts go to std's `StringBuilder.append`. It takes that one too now (`kept_shape.rs`). An edit of the structure is checked with passes over the whole program: with `main`'s compiler and A's first library it takes 458 ms, a changed text 38. (That compiler is built with LTO, this branch's is not.)

## Missing

Spreads on elements in the browser's transform. `untrack(…)` is needed for `signal(props.book.likes)` too, else the development build names it when the book is replaced; that may be one word too many.
