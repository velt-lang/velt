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

**Blocks (B1).** Each JSX place is one template, made once and cloned, and an array of the values of its holes. A render that runs again gives a new array; hole by hole, a value that is the same is passed over. No nodes are made or compared. A component is entered only when one of its props is another value. A list matches rows by key and moves as few as it can.

**Props** are one object whose fields the parent's render changes. What setup takes out of it keeps its first value.

**Server.** Setup, then the render function once, straight into the output. `cx.load` holds back the component's place until the data is there; with `cx.loadLate` it is rendered now with `undefined` and again when the data has come.

**No constant is read.** `const Row = component(…)` is a computed module constant, which would put every request under one lock. The compiler (study, `collect/jsx_written.rs`) makes a function of it beside the constant, so JSX never reads the constant.

## Server: A and B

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

## Browser: A, B and sigx 1.1.4

`bench/browser/run.mjs 7 1000 10000`: Chromium, script time until the page has changed (painting not counted), median of 7, the three in turn; KB are what the action allocates.

| 1,000 rows | A ms | KB | B ms | KB | sigx ms | KB |
|---|---:|---:|---:|---:|---:|---:|
| first show | 9.7 | 3,307 | 9.9 | 2,063 | 20.3 | 6,975 |
| hydrate | 6.5 | 3,166 | 7.0 | 2,768 | | |
| like in one row (again) | 0.5 (0.2) | 17 (1) | 0.4 (0.2) | 19 (1) | 1.4 (0.4) | 39 (2) |
| a signal every row reads | 1.4 | 226 | 2.1 | 570 | 9.2 | 1,270 |
| filter, first and second key | 3.5, 1.9 | 441, 299 | 4.0, 1.9 | 320, 573 | 10.1, 5.9 | 1,514, 721 |
| every 10th row changed | 0.4 | 40 | 0.8 | 360 | 6.1 | 1,688 |
| swap two rows | 0.9 | 176 | 1.3 | 329 | 4.6 | 1,485 |
| add 1,000 | 10.9 | 3,588 | 7.0 | 2,199 | 21.0 | 8,370 |
| clear | 8.4 | 1,357 | 7.3 | 577 | 19.8 | 2,173 |
| deep tree, 2,047 components | 3.3 | 975 | 8.7 | 3,018 | 15.6 | 8,021 |
| one leaf of it | 0.2 | 1 | 0.1 | 1 | 0.2 | 1 |
| a key in a form of 10 inputs | 0.2 | 2 | 0.4 | 3 | 0.4 | 9 |

| 10,000 rows | A ms | KB | B ms | KB | sigx ms | KB |
|---|---:|---:|---:|---:|---:|---:|
| first show | 81 | 30,169 | 55 | 16,951 | 177 | 68,343 |
| hydrate | 69 | 30,614 | 57 | 21,259 | | |
| like in one row (again) | 0.6 (0.2) | 17 (1) | 0.6 (0.3) | 19 (1) | 1.6 (0.4) | 49 (2) |
| a signal every row reads | 15 | 2,306 | 21 | 5,412 | 84 | 12,096 |
| filter, first and second key | 34, 18 | 4,558, 2,382 | 34, 19 | 3,070, 1,625 | 104, 65 | 11,049, 6,617 |
| every 10th row changed | 4.0 | 326 | 8.2 | 893 | 62 | 16,554 |
| swap two rows | 5.4 | 2,160 | 9.1 | 2,117 | 51 | 14,906 |
| add 1,000 | 15 | 6,154 | 8.8 | 2,439 | 63 | 22,977 |
| clear | 63 | 5,631 | 54 | 2,283 | 138 | 6,348 |

A like takes the same time at 1,000 and 10,000 rows. sigx's hydration was not measured.

Scripts, gzip: the book shop A 4.6 KB, B 6.1 KB. This table's page A 3.5, B 5.1, sigx 14.7 KB.

**Where B loses to A, and why**

- *A signal every row reads* (1.4 times): every row's render function runs, A sets one text in each. Of the model; live holes (B2) take it away.
- *Every 10th row, swap* (1.7 to 2 times at 10,000): the list's render function goes over all rows, compares each row's props and matches keys. A changes only the signals. But A's app had to make the title a signal for that: A keeps a row by its key and never looks at a new object. With the data B is given, A's rows would show the old title. A list as a hole of its own kind lowers it.
- *Deep tree, first show* (2.6 times): each component has an object, an owner and an effect also when it reads no signal. Of this first version, in part.
- *The script* is 1.5 KB larger.

## Ordinary mistakes

| | A | B |
|---|---|---|
| a value read outside | `{count.value}` in the body never changes; reported in development | `const c = count.value` in setup never changes; reported in development. In the JSX itself it is right, where A's is the mistake |
| a new object for the same row | the row shows the old one, not reported | the row shows the new one |
| a missing key | not possible: `For` asks for `by` (type error) | rows by position; one that moves is made anew and loses its state; reported in development |
| a signal written while rendering | the body runs once: harmless | may run in circles; reported in development |
| a prop taken out in setup | the same: the body runs once | keeps its first value, not reported yet |

Lines of the app's .tsx without blank lines and comments: A 237, B 225.

## Missing

Live holes (B2) and the list as a hole of its own; a `computed` or effect made in setup does not follow a change of `props`; spreads on elements in the browser's transform; `velt dev`'s save and the program of 200 components for B are not measured yet.
