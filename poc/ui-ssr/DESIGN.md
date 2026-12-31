# The design, short

1. A component is a plain function. Its body runs once, on the server and in the browser; it gives JSX.
2. What changes in the page is a signal, given as it is: `{count}`, `class={active}`, `each={shown}`. No render function, no virtual DOM, no comparing: a write changes the one text or attribute that shows it.
3. `signal(x)` has `.value`; `computed(() => …)` too. On the server a signal is a plain field and nothing listens.
4. `For`, `Show` and `Await` are the only places where the page's shape changes.
5. A component that needs its request writes `return component((cx) => { … })`. `cx` is that request's (in the browser: the page's) object; there is no "current component" anywhere.
6. `cx.use(likes)`: shared things by function. `likes()` makes the default, one per request; `cx.provide(likes, mine)` gives another to the components below.
7. `cx.load("books", () => server.books())` loads once: the page carries the value and the browser doesn't ask again. `<Await of={books}>` makes the page wait; with `pending={…}` the page is sent at once and the content follows.
8. Server: host elements become strings when the program is compiled (Velt's general JSX templates); components write in page order into the request's one output buffer.
9. No module variables on the server's path, also none in disguise: in Velt a `const` made by a call, even an arrow function, puts every request that reads it under one process-wide lock. So components are `function`s.
10. The HTML has no marks for hydration. The browser runs the same components and walks the server's nodes in the same order; it splits text the parser joined, and puts empty text nodes around For/Show/Await. Only late content sits between two comments.
11. What was typed before the script came is kept.
12. The browser's half is TypeScript with the same exports; esbuild compiles the same .tsx. `tsc --strict` passes on it.
13. Values with a lifetime (`cx.effect`, `cx.mounted`, `cx.ended`) run only in the browser.

## The same component in two forms

Chosen: a function whose body runs once.

```tsx
function Row({ book }: { book: Book }) {
  return component((cx) => {
    const server = cx.use(api);
    const count = signal(book.likes);
    const like = async () => {
      count.value = await server.like(book.id);
    };
    return <button class="like" onClick={like}>♥ {count}</button>;
  });
}
```

The other: setup, and a render function that runs again on each change (sigx, Vue).

```tsx
const Row = component<{ book: Book }>(({ book }, cx) => {
  const server = cx.use(api);
  const count = signal(book.likes);
  const like = async () => {
    count.value = await server.like(book.id);
  };
  return () => <button class="like" onClick={like}>♥ {count.value}</button>;
});
```

| | body runs once | setup + render function |
|---|---|---|
| what one writes | `{count}`, and `computed(() => …)`, `For`, `Show` for what depends on it | plain JavaScript in the render function: `count.value > 0 ? … : …`, `list.map(…)` |
| the trap | `{count.value}` compiles and never changes | `const { book } = props` in setup never changes |
| a change in the browser | sets one text | makes the component's tree again and compares it |
| the browser's library | needs no tree and no comparing | needs both |
| the server | nothing extra | one more closure for each component |
| several cores | nothing extra | `const Row = component(…)` is a computed module constant: today all requests wait for one lock on it |

## The trap: `{count.value}` in a body

- In development the browser says so. A signal read while a body runs, outside a `computed`, an effect or a handler, gives an error in the console with the place (`checks/trap.mjs`). It catches every form, `{count.value > 0 ? a : b}` too. The production script has no trace of it. `count.peek()` is for the value of this moment.
- Types can refuse exactly `{count.value}` (a marked type for what `.value` gives, tried with tsc). They can't see `{count.value + 1}`, because arithmetic gives a plain number, and the mark spreads into `signal(count.value)`. So types alone can't do it, and the marked type is not used.
- `velt check` says nothing about it: on the server the read is right.

## `cx` as a second parameter

Wanted:

```tsx
function Row({ book }: { book: Book }, cx: Cx) {
  const server = cx.use(api);
  const count = signal(book.likes);
  const like = async () => {
    count.value = await server.like(book.id);
  };
  return <button class="like" onClick={like}>♥ {count}</button>;
}
```

`tsc` takes this today, with `jsxImportSource`. Velt refuses it: "a component takes one parameter, its props". What the contract (docs/internals/contracts/jsx.md, for any provider) would need:

> The `component` parameter of `jsxComponent` may have parameters after the props: `component: (props: P, cx: Cx) => Element`.
> A component may declare any number of them, from the first on, and each must take what the provider's type gives; fewer is fine, as for any function value.
> The provider passes them when it calls the component; the adapter hands them on. For a provider without such parameters nothing changes.

Other ways to give `cx` without module state, and why not: a free `use(likes)` needs a "current request" for each thread, and `ThreadLocal` holds only numbers and booleans; `AsyncLocalStorage` would do it, but one `run` around every component is a cost (not measured) and a handler that calls `use` later fails; `cx` in the props has to be written at every place a component is used.

## What an element costs, and what Velt could add

Blocks made by one component of deep-tree (one `<div>` with a computed class and a list): 7.7 allocations. The class text; the attribute's text; the opening tag; the array of strings; the array of parts; the array of children; the array's node; the element's own node. By hand: none. The library can't avoid them: the provider contract hands over finished strings and arrays. What the library could do itself gave 3 % on deep-tree (children moved, not shared) and 9 % on the list page (a computed value is made once).

| instructions a render | by hand | JSX as one writing closure for each component | today |
|---|---:|---:|---:|
| large-table-1k | 2.08 M | 3.49 M | 4.46 M |
| deep-tree | 49 M | 264 M | 608 M |

The middle column is written by hand in `bench/velt/src/writer.velt`. In time it gives 4 times on deep-tree (19 ms for 79 ms) and nothing on the table (0.32 for 0.28 ms), so the closure isn't the step to take. The step is the first column: the JSX a component returns is written straight to the output it was given, in source order, no closure and no node. As a contract for any provider: "a provider may export an output type with `text`, `attr` and `child`; JSX in return position of a component that takes that output is lowered to calls on it".

Handlers cost 7 % of the list page: their closures are made on the server and dropped. A provider that could say "attributes `on…` are not evaluated" would save it.

## JSX written straight to the output: built as a study

On this branch the compiler can do it for any runtime that offers it ([jsx.md](../../docs/internals/contracts/jsx.md) "Writing to the output"); `ui/src/jsx-runtime.velt` does. The app's files did not change.

| instructions a render | by hand | before | written |
|---|---:|---:|---:|
| list page, 100 books | 0.330 M | 1.146 M | 0.812 M |
| small-page | 9.0 k | 24.4 k | 15.5 k |
| large-table-1k | 2.10 M | 4.46 M | 2.83 M |
| deep-tree | 52.9 M | 604 M | 56.3 M |

- The list stays at 2.5 times. About 0.095 M of it is the filter, which the page by hand doesn't do. By hand, exactly as the lowering would leave it (`bench/velt/src/lowered.velt`), the list is 0.61 M. The 0.2 M between are the bodies in `component((cx) => …)`: each is still a closure in an object, and its props go through a value. With `cx` as a second parameter they would be plain calls.
- Shared data at 4 threads: list 21,165 before and 28,955 pages a second, table 6,628 and 8,989 (run once).
- 200 components used only in written JSX: the program 0.61 MB, before 1.70 MB. Each also used as a value: 2.10 MB, before 1.98 MB. The check is about 0.1 s longer (0.28 and 0.37 s, the same compiler with the library before and after).
- The same markup, byte for byte, on the four pages, and on seven cases made to be difficult (`bench/velt/src/same.tsx`). Order: written JSX runs in source order, as TypeScript does. Today's templates run the texts of an element before the components in it.
- JSX runtimes that don't offer it: the same code before and after, all 104 JSX goldens and the JSX benchmark (`bench/same_code.sh`).
- A component that throws halfway: the page is a 500 with nothing of it; content that was waited for or late is cut back whole and shows the error form (`checks/halfway.mjs`).
- Missing: a note that says which JSX is not written and why; an element with a spread or a `key` in it is a value; the compiler's own tests.

Texts of data that all cores share: each text shown is counted, and the count is one all cores write. The table page at 4 threads makes 2.5 times the pages of 1 thread with shared data, 2.8 times with data of its own. Written, a text is appended where it is, without a count.

## Beside .NET

| | their way | ours | why |
|---|---|---|---|
| Razor Pages | compiled to code that writes literals and values to the response | literals are ready, values are joined into strings first, then written in page order | the JSX contract hands over strings; see above |
| Blazor's sequence numbers | each piece has a number from the source line, so comparing two trees is linear | nothing is compared; a signal knows its text | a fixed number would not shorten our hydration: it is already one walk in order, without marks |
| Render modes for each component | static, server, WebAssembly | the whole page is alive; not built: a file whose components stay on the server | possible at build time without two kinds of components: the browser's build puts "keep the server's nodes" in place of the file. It needs two comments around that part, and data that crosses must be JSON |
| `[StreamRendering]` | page first, late parts patched in | the same, `<Await pending={…}>`; without `pending` the page waits | said where it is shown, not on the component |
| Persisted component state | what was loaded isn't loaded again | `cx.load` does it with nothing to write | |
| A scope for each request, a dispatcher for each renderer | services and state by request, one render at a time | `cx` is the request's; one render never runs on two threads | the same idea |
| Enhanced navigation and forms | links and forms work without script | links do (real addresses); the form doesn't yet | it needs `method`/`action` and a page made after the post |
| Interactive Server | a connection and memory for each user | none | |
| WebAssembly runtime | a large download | 3.9 KB of JavaScript | the app's page as WebAssembly from Velt: 2.1 MB, 658 KB gzip, with no DOM access yet. Not worth it |

## What it doesn't have

SVG elements in the browser, error pages for a load that fails (an error ends the answer today), `ref`, transitions, select/checkbox models, a check that keys are unique, hot reload in the browser that keeps state. None needs a change of the design. A load that fails should be next: `<Await error={…}>`.

## What surprised me as an app author in Velt

1. A module `const` made by an expression (`const f = (x) => …`, `const names = ["a"]`, `component(…)`) silently takes every request to one lock. I met it three times, the last time in the benchmark's own server: a constant list of response headers.
2. What a request handler captures is copied for each request unless it is `shared(…)`.
3. `const [, , , id, what] = path.split("/")` ends the request when the path is shorter; Node gives `undefined`.
4. `cx.load("books", () => cx.use(api).books())` is refused, because `cx` is used by the call and by the closure. A local first, then it is fine.
5. An async handler where a function giving `void` is expected is refused; TypeScript takes it.
6. No lookahead in regular expressions.
7. A field `T | undefined` read back with `as T` in a generic class made an unrelated `RwLock.read(…)` an error, about module state.
8. Good: the same .tsx passed `tsc --strict` and `velt check` with no difference to work around in the app's files; a save shows after 41 ms.
