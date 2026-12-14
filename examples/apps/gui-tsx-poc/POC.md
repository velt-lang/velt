# TSX on packages/gui: proof of concept (#4903)

**Answer: yes, the GUI library can use TSX.** On top of #4904 (GLFW on X11, its event loop hosting
the executor) a JSX runtime of about 600 lines of Velt (with comments) gives components written in TSX, signals
that update only the widgets that read them, a keyed list, and handlers (async ones too) that run
on the window's thread. Three tests drive it under Xvfb. Four compiler gaps make the natural TSX
spelling fail today; each has an issue with a minimal repro, and the code works around each one
visibly.

What is here:

- `ui/`: the runtime. `jsx-runtime.velt` is the provider (docs/internals/contracts/jsx.md: `jsx`,
  `Fragment`, `jsxComponent`); `signal.velt` signals and effects; `widget.velt` the tree;
  `for.velt` the keyed list; `layout.velt` columns, rows and a hit test; `run.velt` the event loop.
- `src/counter.velt`, `src/todo.velt`: the two examples; `src/main.velt` opens both.
- `tests/poc.test.velt`: under Xvfb (the harness, or `xvfb-run -a -s "-screen 0 1024x768x24
  -noreset" velt test tests/poc.test.velt`).
- `bench/`: the cost rows (`bench/rows.sh VELT OUT`).

**Drawing**: none. Windows of #4904 have no GL context and `Window` keeps its GLFW handle private,
so the tree is a software model (sizes and positions from a fixed-size text layout, a hit test on
it) and the visible state is the window title. #4968 asks packages/gui for a GL option.

## 1. Handlers that change state

The pattern that compiles is **signals**: a component makes them (or takes them as props) and its
handlers call `set`. A handler mutates the object a closure captured; it never assigns a captured
variable, so the capture rules of spawned closures never apply: everything runs in the `App.run`
body's task, on the first thread.

```tsx
export function Counter(props: { count: Signal<i64> }): Widget {
  const count = props.count;
  return (
    <column>
      <text>Count: {() => `${count.get()}`}</text>
      <button onClick={() => { count.set(count.get() + 1); }}>+</button>
    </column>
  );
}
```

Refusals met, ranked by how often UI code meets them:

| # | Refusal | How often | Issue | Workaround here |
|---|---|---|---|---|
| 7 | Two closures given to one call that capture the same signal, when reading the signal changes it (a tracking `get()` records its reader): `mount(() => <Counter count={count} />, () => `Count: ${count.get()}`)` → "cannot move `count` here: it is already borrowed by this call" | every mount of a component next to a title, a callback or a second view on the same state | #4967 | bind each closure to a `const` first |
| 1 | An expression-bodied handler, `onClick={() => count.set(…)}`, against an optional `() => void \| Promise<void>` → "expected Promise<void> \| undefined, found void" | nearly every handler | #4964 | block bodies `() => { count.set(…); }` |
| 2 | A handler held in a variable, `onClick={add}` (`() => void`) → "expected () => Promise<void> \| undefined, found () => void" | every handler shared between a button and a key or another widget | #4965 | `onClick={() => { add(); }}` |
| 3 | `let w = map.get(k); if (w === undefined) { w = make(() => …); }` keeps `w` maybe-undefined: the generic's `T` is inferred from `w`, not from the argument | keyed lists, caches: in the runtime, not in components | #4966 | `make<Widget>(…)` |
| 4 | `w.effects.push(effect(() => { w.text = … }))`: the closure reaches `w` while `push` changes `w.effects` | runtime code | the static exclusivity rule (docs/internals/design/semantics.md) | make the effect first, then push it |
| 5 | `for (const s of this.#sources) { s.forget(this); }` (`forget` through an interface could reach `s` through `this`); also `click(root, root.children[0]…)` | runtime code | the static exclusivity rule | take the array out of the field first; bind parts to locals |
| 6 | A handler that calls something throwing (`readFile`) is refused: the handler type doesn't allow `IoError` | handlers doing I/O | none: Velt's checked errors | catch in the handler, or declare `Handler` with `throws` |

1, 2, 3 and 7 are compiler gaps against `tsc` (each issue has `tsc --strict` accepting the repro
and Node's output). 4 and 5 are Velt's deliberate exclusivity deviation; they stayed inside the
runtime, never in a component. 6 is a design choice.

Nothing needed `shared`, `Atomic` or a channel: UI state lives in the task the window's events are
handled in.

## 2. Update model

**Signals (Solid/sigx-style), implemented.** A component runs once. A child written as a function,
`{() => `${count.get()}`}`, becomes a text widget with an effect; the signals the effect reads
record it, and `set` schedules it. After each event the loop runs the scheduled effects (each
once), then lays out the tree if anything changed. A click on "+" runs one effect, which sets one
widget's text: no component re-runs and no tree is diffed.

**Lists need a diff, of keys only.** `<For each={todos} by={(t) => t.id}>{(t) => <row>…</row>}</For>`:
when the array signal changes, the list's one effect walks the new items, keeps the widget of each
key it had (its effects too), makes a widget for a new key, and disposes the widgets of keys that
went away. The test removes the second of four rows: two effects run (the list and the "N items"
text), one row is disposed, the others are the same objects as before. That is the only place the
runtime compares anything. (`by` and not `key`: JSX takes `key` out of the props.)

Layout is redone for the whole tree after a change (34k instructions for 305 widgets, below): cheap
at this size; a real library would lay out only the dirty subtree.

## 3. The first thread

`App.run`'s body runs on the first thread, and the loop (`await win.next()`) runs in it, so every
handler does too. An async handler is awaited by the loop, in place:

```tsx
<button onClick={async () => {
  await sleep(5);
  const bytes = await readFile("package.velt");   // (caught: #6 above)
  count.set(count.get() + 10);
  where.set(`after awaits, first thread: ${isFirstThread()}`);
}}>+10 later</button>
```

The test presses Tab and Space through the X server to reach it, and the text reads `after
awaits, first thread: true, read true`, with the count at 11. Events that arrive while it awaits
wait in order; timers and other tasks go on (#4904's loop hosts the executor). A library that
wants other clicks handled meanwhile would keep the handler's promise and race it with `win.next()`
in the same task, not `spawn` it: a spawned handler could not change the signals it captured
(they would be copies).

## 4. Cost

A list of 100 rows (305 widgets: a row, its text and its button each, plus the header). Release
builds with a release `velt`, Linux x86-64, `VELT_THREADS=1`, cachegrind instructions of the whole
program, two runs (identical); `bench/rows.sh`:

| Program | Instructions | Δ from base |
|---|---:|---:|
| base: the runtime loaded, nothing built | 981,161 | |
| build: the 305 widgets made and laid out | 2,087,887 | 1,106,726 (3.6k a widget) |
| update: build + 200 clicks (100 adds, 100 removes) | 28,647,385 | 26,559,498 after the build: 133k a click |
| layout: build + 200 layouts with nothing changed | 8,932,708 | 6,844,821 after the build: 34k a layout |

A click costs about 133k instructions: 34k of them the layout of the whole tree, the rest the
handler (a new array of 100 items), the list's effect (a map of 100 keys rebuilt) and the count's
text. Both grow with the list, not the tree; a click on the counter's "+" runs one effect.

Frame time in a window under Xvfb (`bench/frames.velt`: the event given to the loop, the handler,
its effects and the layout, by `performance.now()`), three runs of 200 clicks:

| Run | Build | Median | p95 | Max |
|---|---:|---:|---:|---:|
| 1 | 0.25 ms | 13.7 µs | 18.4 µs | 135.8 µs |
| 2 | 0.28 ms | 12.8 µs | 16.6 µs | 31.7 µs |
| 3 | 0.41 ms | 12.8 µs | 17.8 µs | 73.6 µs |

A 60 Hz frame is 16,700 µs: the tree's work is about a thousandth of it. Drawing is not included
(there is none).

## Limits of the proof of concept

- No drawing (#4968), a fixed-size text layout, no focus ring, no text input widget.
- A signal and an effect that reads it hold each other: a tree is disposed when its loop ends
  (`Ui.dispose`), and `For` disposes the rows it drops; a tree nobody disposes leaks.
- Handlers are awaited one at a time (3 above).
