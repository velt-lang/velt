# What sigx can do, and model B

Every ability in the public API of signalxjs/core's fourteen packages (6cd03ff). **Works**: shown by the test named. **By design**: nothing is missing, but no test shows it. **To build**: where a size is given, in lines of library code for browser and server together, it is a guess, and says so. **Otherwise**: another way is better here, and why.

Short answer to "can we make full reactive apps with slots and everything": the way components, lists, forms, shared stores, data and streaming work is there. So do objects and arrays changed in place, slots of all three kinds, dialogs through a portal, error scopes and every kind of input: `b/second` is a small app of them. Lazy pages are not built; for them the compiler lacks `import()`. Nothing so far needed a change of the model.

Names: where sigx and a native UI library (written in Velt, the same model on a GPU, already working) have a name for the same thing, it is to be taken: see "Names" at the end.

Tests are in `checks/`, run with `MODEL=b checks/run.sh`; `second` is `checks/second.sh` (by page: `slots`, `nested`, `inputs`, `dialogs`, `shared`), `terminal` is `checks/terminal.sh`.

## reactivity

| sigx | here | |
|---|---|---|
| `signal(0)`, `.value` | works | `hydrate`, `form` |
| `signal({ count: 0 })`, `state.count++`, nested objects, arrays changed in place | works, `state({ … })` | `nested`: a tag pushed in one row renders that row alone; a field nobody shows renders nothing. 80 lines; the server gives the object itself |
| `Map` and `Set` followed | to build (guess: 80 lines) | |
| `computed` | works | `trap_b` |
| writable `computed({ get, set })` | to build (guess: 10 lines) | |
| `effect` | by design | `cx.effect`, browser only |
| `watch(source, callback, { immediate, once, deep })` | to build (guess: 30 lines) | `deep` needs the followed objects |
| `batch` | otherwise | writes are always gathered until the end of the running code, so nothing has to be asked for |
| `untrack` | works | `untrack(() => …)`, `.peek()`; `trap_b` |
| `effectScope`, `onScopeDispose` | otherwise | a component is the scope: `cx.ended` |
| `toSignal(state, "count")` | to build (guess: 10 lines) | a signal of one field, for `model` |
| `toRaw`, `isReactive`, `isSignal` | the first by design, `raw`; the others to build (guess: 5 lines) | |
| `detectAccess` | otherwise | sigx needs it for `model={() => state.x}`; a signal is passed here |

## runtime-core: components

| sigx | here | |
|---|---|---|
| `component(setup)` with a render function | works | all tests |
| plain functions as components | works | `bench/browser`, `same.tsx` |
| typed props, defaults | works; defaults by design | `props.size ?? 1`; types by `velt check` and `tsc` |
| default slot | works | `Card`, `Link` in the app |
| named slots | works for one, `foot` of `Card` | a prop that holds JSX |
| scoped slots | works | a prop that is a function giving JSX: `row={(b) => <b>{b.title}</b>}`; `slots` |
| slot with fallback | works | `{props.foot ?? <i>nothing</i>}`; `slots` |
| `slots.x()` asked for whether it is there | by design | `props.foot !== undefined` |
| typed events, `emit("save", x)` | otherwise | a function prop, `onSave={(x) => …}`: the same types, one idea less |
| `model` on a component | works | the signal itself is the prop: `<Field model={title} />`; `inputs` |
| `ref` to an element | to build (guess: 15 lines) | |
| `expose`, `ref` to a component | to build (guess: 5 lines) | with `ref`; a prop that takes the object |
| `defineProvide`, `defineInjectable` | works | `cx.use(likes)`, `cx.provide`; `hydrate`, `many`; a default for each request, never for the process |
| `onMounted`, `onUnmounted` | by design | `cx.onMounted`, `cx.onUnmounted` |
| `onCreated`, `onUpdated` | otherwise | setup is the first; an effect is the second |
| `compound(Tabs, { Tab })` | by design in the browser | `<Tabs.Tab />`; on the server not tried |
| `lazy(() => import(…))` | to build (guess: 60 lines) | see "Lazy pages" |
| `Defer` | to build (guess: 20 lines) | with `lazy`: what is shown until the part is there |
| error boundary (`errorComponent`, `ErrorScope`) | works, `ErrorScope` | in setup and render, on the server and later, with a way to try again: `dialogs`. Also what a component throws after its data has come, in the page or later in the same answer: `loads`. An error in a handler does not reach it. A load that fails: `failed` |
| `defineApp`, plugins, app hooks | otherwise | `hydrate(App, root, (cx) => …)` provides what a plugin would |
| `getCurrentInstance` | otherwise | `cx` is given; there is no "current" |
| custom directives `use:x` | to build (guess: 15 lines) | on `ref` |
| hot reload in the browser that keeps state | to build | not guessed; the server's half is `velt dev` |

## runtime-core: data

| sigx | here | |
|---|---|---|
| `useData(key, load)`, not fetched again | works | `cx.load`, `cx.loadLate`; `late` |
| `.match({ pending, error, ready })` | otherwise | `if (reviews.failed) …; if (reviews.value === undefined) …` in the render function, narrowed by the types |
| `refresh()` | works | `reload()`; `failed` |
| a key that changes with a signal | to build (guess: 25 lines) | today: `key` on the component |
| fetch cancelled when nobody waits | to build (guess: 15 lines) | an `AbortSignal` for the loader |
| `useAction`: running, error, last one wins | to build (guess: 40 lines) | by hand in `NewBook` |
| `useStream`: text that comes in pieces | to build (guess: 50 lines) | |
| `all(a, b)` | by design | two `cx.load` are waited for together |

## runtime-dom

| sigx | here | |
|---|---|---|
| `model` on a text input | works | `hydrate`, `form` |
| `model` on textarea, select, checkbox, radio, number, several ticks for a list | works | `<TextArea>`, `<Select>`, `<Radio>`, `<Tick>`, `<input type="checkbox" model>`; what is typed or chosen before the script is there is kept: `inputs`. `<select multiple>` is not built |
| modifiers `trim`, `number`, `uppercase`, own ones | works for the first two | functions on the signal, `model={trimmed(title)}`: typed, and one's own is `view(signal, get, set)`; `inputs` |
| modifiers `lazy`, `debounce` | to build (guess: 20 lines) | |
| `Portal` | works | the server writes nothing for it; `dialogs` |
| moving a node without losing its state (`moveBefore`) | works | a row that moves keeps the focus: `shared` |
| `show` | by design | `hidden={!open.value}` |
| SVG | works | also a component whose tags are inside another's `<svg>`: `shared` |
| `style` as an object, `class` | works on the server; browser by design | `same.tsx` |
| `useHead`: title | works | `cx.title`; `late` |
| `useHead`: meta, link, script, base, `titleTemplate` | to build (guess: 60 lines) | |
| spreads on elements | works on the server; browser to build (guess: 20 lines) | |
| transitions | sigx has none in these packages | |

## server-renderer, serialize

| sigx | here | |
|---|---|---|
| `renderToString`, `renderToStream` | works | `pageText`, `pageResponse`; `late`, `many` |
| hydration that keeps the server's nodes | works | `hydrate` |
| late data in the same answer | works | `late` |
| a load that fails | works | `failed` |
| state sent to the browser | works for loads | signals are made again by the same setup |
| `Date`, `Map`, `Set`, `BigInt`, own types in the data | to build (guess: 80 lines) | JSON today, so a `Date` arrives as a text |
| status and headers from a component (`useResponse`) | to build (guess: 15 lines) | before the page is sent |
| whole pages for search engines (`isBot`) | by design | `cx.stream = false` waits for all |
| server plugins (`SSRPlugin`) | otherwise | they serve islands and resume in sigx |

## server

| sigx | here | |
|---|---|---|
| `serverFn`: call a server function from the browser | to build | by hand here: an interface, given by the server and by `HttpApi`. The compiler could write both halves; not guessed |
| input checked by a schema, `authorize`, anonymous access | to build, with `serverFn` | |
| streamed server functions | to build | |
| forms that work without script | to build | not guessed |
| values for one request (`perRequest`, `principal`) | works | `cx.provide`; `many` |

## cache

| sigx | here | |
|---|---|---|
| keyed cache, `staleTime`, `gcTime`, refetch on focus or by time | to build (guess: 150 lines) | a store on `cx.load` |
| `invalidate`, `mutate` (optimistic change) | to build (guess: 40 lines) | |

## ssr-islands, resume

| sigx | here | |
|---|---|---|
| `client:load`, `idle`, `visible`, `media`, `interaction`, `only` | to build (guess: 120 lines) | needs the browser's build to split scripts, and marks around a part |
| resume without running setup | not planned | hydration of 1,000 rows takes about 7 ms here; the reason for it is small |

## vite, cloudflare, netlify, vercel

| sigx | here | |
|---|---|---|
| build and dev server | partly | `velt dev` for the server; esbuild and a transform of 170 lines for the browser. the compiler study's output would replace both |
| Cloudflare | not tried | Velt has a host package for it |
| Netlify, Vercel | otherwise | one program of about 5 MB runs in any container; their function formats are not looked at |

## Lazy pages: what `import()` would have to do

Not built, nor asked of the compiler here. For `const Admin = lazy(() => import("./pages/Admin"))`:

1. *On the server* `import()` with a constant path gives the module that is in the program already: no file is read. It is a promise in the language, but a render can't wait for each; `lazy` needs to learn that it is there, or the page would be held back once for nothing.
2. *In the browser's build* the module, with what only it needs, becomes a file of its own; what two files need becomes a third. The name carries a hash of what is in it. (esbuild does this for the browser today, with `splitting`; not tried here.)
3. *Between the two*: the server knows, when it has rendered `Admin`, which files the browser needs for it, and says so in the head (`modulepreload`). So the build has to give a table from module to files.
4. *Hydration*: the server's markup stays as it is until the file is there, and is taken over then. Late data does that today, with marks around the part.
5. *Types*: `import()` has the module's type, as in `tsc`. A path that is no constant is refused.
6. *When a file is gone* after a new release, the promise fails, and the error scope around it shows its fallback with a way to try again.

## Renderers

A renderer is a package; the components know none. `b/README.md` has the parts and what they cost.

| case | here | |
|---|---|---|
| HTML text on a server | works | `b/ui/src`: no nodes, it writes. Not a table of functions: that costs 2 to 27 % there |
| a page | works | `b/ui/browser/page.ts`, 50 lines, on `core/` which has no DOM; the table costs nothing that can be measured |
| terminal | works | `b/terminal`, native, 120 lines with the tags' layout, the focus and the keys, on `b/core`; `terminal` |
| one component package under all three | works | `b/shared`, no tag in it: `shared`, `terminal` |
| two in one program | works in the browser (`bench/browser/b_two.tsx`) | natively by design: `Live<N, R>` is compiled for each |
| a native UI library on the GPU | not tried | it has its own core and nodes in tables; it says no text templates |
| Lynx, three.js | not tried | |

**One compiled component, two renderers?** In the browser's script, yes: a component is a template of names and an array of values, and only the renderer gives a tag a meaning. Natively, a component without tags is compiled once and runs under each renderer. One with tags is compiled for the JSX import source of its file: for `ui` it writes text and holds no template, which is where the server's speed comes from. A component that has tags and is to be both written by a server and kept alive natively is made twice.

**Are eight functions enough?** (make a shape, first child, next, set a text, set an attribute, hear an event, put before, remove.) For showing and changing, nearly. What had to be added:

| | why |
|---|---|
| `parent(node)` | a list or a condition that changes has to know where it stands; else each keeps its parent |
| `make(shape, parent)` | SVG: whether `<circle>` in a component of its own is SVG depends on where it goes |
| `put` of a node that is there already | the page has to move it with `moveBefore`, else focus, scrolling and frames are lost |
| `model(node, signal, found)` | what an input's value is, and when it changes, only the renderer knows; a component with the renderer's tags could do it instead |
| `empty(parent)` | speed only: clearing 10,000 rows |
| taking a page over: the tag, the text and the mark of a node, splitting a text, saying what differs | five more, `found`, which a renderer without hydration leaves out |
| the clock: when effects run | `later(flush)` in `b/core`; the browser half still has a microtask built in |

A portal needs none: it is a component of the page's package that gives the core another place, `document.body`. Focus in the terminal is the terminal's own.

**With today's generics** the renderer can be chosen when compiling: `Live<Node, Screen>` makes direct calls. What generics can't do is give a component's file another output; that is the JSX import source, per file.

Found on the way, natively:
- A program with `new Proxy` in it treats every typed object as one that may be a proxy. The core's live half has one, for props; when it was exported beside the rest, the shop's `RwLock` callbacks were refused, though the server never made a proxy. It is `core/live` now, imported by itself.
- `Object.assign` to a value of a type parameter is refused, so props can't be one object whose fields are replaced; hence the proxy.
- `process` can't read single keys of a terminal. The example takes them as words.
- A runtime for JSX without tags must export `jsx` and `AttrValue` all the same.

## Types

Shown with main's compiler (437bbfc29c) by `types/`, each a program of about 20 lines that `declare module`s the runtime:

| use in sigx | works in Velt today | |
|---|---|---|
| a renderer's tags, `JSX.IntrinsicElements` | yes | `types/tags.velt` |
| an attribute on every component, `ComponentAttributeExtensions` (`client:load`) | yes | `types/attributes.velt`, by `IntrinsicAttributes` |
| what an element is, `PlatformTypes` | yes | `types/platform.velt` |

`IntrinsicElements` has to be an `interface` for it; this library's is a type made with `Omit` and must change.

## Not in these packages

Store, router and static pages live in other repositories of sigx. Here the shared store is a class with signals (`likes.ts`) and the router is the app's own (`router.ts`, 31 lines); both work (`hydrate`, `late`). Static pages: by design, `pageText` for each address.

## Names

| sigx and the native library | here now | |
|---|---|---|
| `component(({ props, signal, onMounted }) => …)` | `component((props, cx) => …)` | to decide. A package for every renderer has to take `signal` from what it is given (`cx.signal`): natively the renderer decides whether anyone follows it, and an imported one could only learn that from a variable of the module, under a lock. One parameter costs an object or closures for each component on the server; not measured |
| `slots.default?.()`, `slots.row?.(x)`, `Define.Slot` | `props.children`, a function prop | to decide. Theirs says in the type that it is a slot, and an absent one is `undefined` |
| `onMounted`, `onUnmounted` | `cx.onMounted`, `cx.onUnmounted` | taken |
| `defineProvide`, `defineInjectable` | `cx.provide`, `cx.use` | theirs need a "current component"; on many cores that has to be in `cx`. The words can be theirs |
| `useData(key, load)`, `.match` | `cx.load`, `cx.loadLate` | the same; "wait" or "later" is said in the name here |
| `errorScope`, `useAction`, `ref`, `expose` | `ErrorScope`; the others not built | take theirs |
| `untrack` | `untrack` | taken |

## One rule for when effects run

**After the running code has ended, once, parents first. When that is, the renderer's clock says**: a microtask for a page, the next frame for a native UI library, the end of a key's handler in the terminal; a server has none. A `computed` is right whenever it is read, in the handler too. The contract for any library has the same words (its section 2).

One difference to keep in mind: after an `await` in a handler, a page has shown what was written before it; with frames it may not have.

## A core shared with a native UI library

What it would hold: signals, `computed`, effects with a scheduler that is given; the component's life (setup once, render function, props as one object, `onMounted`, `onUnmounted`); provide and inject; `errorScope`; `useData`, `useAction`; slots and their types.

What stands against it:
- The native library's own answer is one contract, not one core: it runs in its order, once a frame, with the layout before `onMounted`, and keeps nodes in tables that are used again.
- Objects changed in place: that library compares what props hold twice a picture and sees every change; here an object is looked at only when it is another one.
- The server wants no core at all: it runs setup and the render function once and keeps nothing. Every idea in the core has to be free there.

What could be shared soon: signals and `computed`, with the scheduler given. No decision here.
