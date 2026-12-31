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
