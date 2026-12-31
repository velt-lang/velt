# What sigx can do, and model B

Every ability in the public API of signalxjs/core's fourteen packages (6cd03ff). **Works**: shown by the test named. **By design**: nothing is missing, but no test shows it. **To build**: with a guess of the size in lines of library code, the browser's and the server's together; no guess is measured. **Otherwise**: another way is better here, and why.

Short answer to "can we make full reactive apps with slots and everything": the way components, lists, forms, shared stores, data and streaming work is there. Reactive objects, dialogs, error boundaries, lazy pages and the other kinds of input are not built yet. None of them needs a change of the model. Of the compiler, one thing is missing: `import()`.

Names: where sigx and [Velvet](https://github.com/velt-lang/velvet) (docs/epics/E6-components.md, the same model on a GPU, already working) have a name for the same thing, it is to be taken: see "Names" at the end.

Tests are in `checks/`, run with `MODEL=b checks/run.sh`.

## reactivity

| sigx | here | |
|---|---|---|
| `signal(0)`, `.value` | works | `hydrate`, `form` |
| `signal({ count: 0 })`, `state.count++`, nested objects, arrays changed in place | to build, 90 | an object whose fields are followed; the server gives the object itself |
| `Map` and `Set` followed | to build, 80 | |
| `computed` | works | `trap_b` |
| writable `computed({ get, set })` | to build, 10 | |
| `effect` | by design | `cx.effect`, browser only |
| `watch(source, callback, { immediate, once, deep })` | to build, 30 | `deep` needs the followed objects |
| `batch` | otherwise | writes are always gathered until the end of the running code, so nothing has to be asked for |
| `untrack` | works | `first(() => …)`, `.peek()`; `trap_b` |
| `effectScope`, `onScopeDispose` | otherwise | a component is the scope: `cx.ended` |
| `toSignal(state, "count")` | to build, 10 | a signal of one field, for `model` |
| `toRaw`, `isReactive`, `isSignal` | to build, 10 | |
| `detectAccess` | otherwise | sigx needs it for `model={() => state.x}`; a signal is passed here |

## runtime-core: components

| sigx | here | |
|---|---|---|
| `component(setup)` with a render function | works | all tests |
| plain functions as components | works | `bench/browser`, `same.tsx` |
| typed props, defaults | works; defaults by design | `props.size ?? 1`; types by `velt check` and `tsc` |
| default slot | works | `Card`, `Link` in the app |
| named slots | works for one, `foot` of `Card` | a prop that holds JSX |
| scoped slots | by design | a prop that is a function giving JSX: `row={(b) => <b>{b.title}</b>}` |
| slot with fallback | by design | `{props.foot ?? <i>nothing</i>}` |
| `slots.x()` asked for whether it is there | by design | `props.foot !== undefined` |
| typed events, `emit("save", x)` | otherwise | a function prop, `onSave={(x) => …}`: the same types, one idea less |
| `model` on a component | by design | the signal itself is the prop: `<Field model={title} />` |
| `ref` to an element | to build, 15 | |
| `expose`, `ref` to a component | to build, 5 | with `ref`; a prop that takes the object |
| `defineProvide`, `defineInjectable` | works | `cx.use(likes)`, `cx.provide`; `hydrate`, `many`; a default for each request, never for the process |
| `onMounted`, `onUnmounted` | by design | `cx.mounted`, `cx.ended` |
| `onCreated`, `onUpdated` | otherwise | setup is the first; an effect is the second |
| `compound(Tabs, { Tab })` | by design in the browser | `<Tabs.Tab />`; on the server not tried |
| `lazy(() => import(…))` | to build, 60 | Velt refuses `import()`. The server needs the page in the program anyway; the browser's build can split it |
| `Defer` | to build, 20 | with `lazy`: what is shown until the part is there |
| error boundary (`errorComponent`, `ErrorScope`) | to build, 60 | a load that fails is handled already: `failed` |
| `defineApp`, plugins, app hooks | otherwise | `hydrate(App, root, (cx) => …)` provides what a plugin would |
| `getCurrentInstance` | otherwise | `cx` is given; there is no "current" |
| custom directives `use:x` | to build, 15 | on `ref` |
| hot reload in the browser that keeps state | to build | not guessed; the server's half is `velt dev` |

## runtime-core: data

| sigx | here | |
|---|---|---|
| `useData(key, load)`, not fetched again | works | `cx.load`, `cx.loadLate`; `late` |
| `.match({ pending, error, ready })` | otherwise | `if (reviews.failed) …; if (reviews.value === undefined) …` in the render function, narrowed by the types |
| `refresh()` | works | `reload()`; `failed` |
| a key that changes with a signal | to build, 25 | today: `key` on the component |
| fetch cancelled when nobody waits | to build, 15 | an `AbortSignal` for the loader |
| `useAction`: running, error, last one wins | to build, 40 | by hand in `NewBook` |
| `useStream`: text that comes in pieces | to build, 50 | |
| `all(a, b)` | by design | two `cx.load` are waited for together |

## runtime-dom

| sigx | here | |
|---|---|---|
| `model` on a text input | works | `hydrate`, `form` |
| `model` on textarea, select, checkbox, radio, number, several choices | to build, 70 | |
| modifiers `lazy`, `trim`, `number`, `debounce`, `uppercase`, own ones | to build, 40 | as functions on the signal, `model={trimmed(title)}`: typed, and one's own is a function |
| `Portal` | to build, 40 | the server writes nothing for it |
| moving a node without losing its state (`moveBefore`) | to build, 5 | in `order.ts` |
| `show` | by design | `hidden={!open.value}` |
| SVG | to build, 15 | the browser half makes HTML elements only; the server writes it already |
| `style` as an object, `class` | works on the server; browser by design | `same.tsx` |
| `useHead`: title | works | `cx.title`; `late` |
| `useHead`: meta, link, script, base, `titleTemplate` | to build, 60 | |
| spreads on elements | works on the server; browser to build, 20 | |
| transitions | sigx has none in these packages | |

## server-renderer, serialize

| sigx | here | |
|---|---|---|
| `renderToString`, `renderToStream` | works | `pageText`, `pageResponse`; `late`, `many` |
| hydration that keeps the server's nodes | works | `hydrate` |
| late data in the same answer | works | `late` |
| a load that fails | works | `failed` |
| state sent to the browser | works for loads | signals are made again by the same setup |
| `Date`, `Map`, `Set`, `BigInt`, own types in the data | to build, 80 | JSON today, so a `Date` arrives as a text |
| status and headers from a component (`useResponse`) | to build, 15 | before the page is sent |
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
| keyed cache, `staleTime`, `gcTime`, refetch on focus or by time | to build, 150 | a store on `cx.load` |
| `invalidate`, `mutate` (optimistic change) | to build, 40 | |

## ssr-islands, resume

| sigx | here | |
|---|---|---|
| `client:load`, `idle`, `visible`, `media`, `interaction`, `only` | to build, 120 | needs the browser's build to split scripts, and marks around a part |
| resume without running setup | not planned | hydration of 1,000 rows takes about 7 ms here; the reason for it is small |

## vite, cloudflare, netlify, vercel

| sigx | here | |
|---|---|---|
| build and dev server | partly | `velt dev` for the server; esbuild and a transform of 170 lines for the browser. the compiler study's output would replace both |
| Cloudflare | not tried | Velt has a host package for it |
| Netlify, Vercel | otherwise | one program of about 5 MB runs in any container; their function formats are not looked at |

## Renderers

A renderer is a package: how to make, insert, move and remove an element or a text, set an attribute, and make markup that never changes once. The components know none.

| case | here | |
|---|---|---|
| HTML text on a server | works | `ui/src`: no nodes, writes. Not the table of functions sigx's `createRenderer` takes, and it would lose its speed as one |
| a page | works | `ui/browser/block.ts`, tied to the DOM: about 30 lines that call it in `block.ts`, `place.ts` and `order.ts` |
| the split itself, sigx's `RendererOptions` | to build | the core (components, props, lists, effects) apart from those calls; how much is not guessed |
| terminal | to build | about 100 lines on the split, as the test of it |
| Velvet on the GPU | not tried | it has its own core and nodes in tables; it says no text templates |
| Lynx, three.js | not tried | |
| two in one program | half | the server's and the page's share the source, not a program |

Open: what a call through a table costs against a direct one, and whether one compiled component can serve two renderers. The writing form can't: a component is compiled for the `Out` of its JSX import source. A component without tags, or with the framework's only, has no such tie in its source.

## Types

Shown with main's compiler (437bbfc29c) by `types/`, each a program of about 20 lines that `declare module`s the runtime:

| use in sigx | works in Velt today | |
|---|---|---|
| a renderer's tags, `JSX.IntrinsicElements` | yes | `types/tags.velt` |
| an attribute on every component, `ComponentAttributeExtensions` (`client:load`) | yes | `types/attributes.velt`, by `IntrinsicAttributes` |
| what an element is, `PlatformTypes` | yes | `types/platform.velt` |

`IntrinsicElements` has to be an `interface` for it; this library's is a type made with `Omit` and must change.

## Not in these packages

Store, router and static pages live in other repositories of sigx. Here the shared store is a class with signals (`likes.ts`) and the router is the app's own (`router.ts`, 31 lines); both work (`hydrate`, `late`). Static pages: by design, `pageText` for each address. Other renderers than the DOM (Lynx, terminal): the components know no DOM, `block.ts` does; not tried.

## Names

| sigx and Velvet | here now | |
|---|---|---|
| `component(({ props, signal, onMounted }) => …)` | `component((props, cx) => …)` | to decide. One parameter costs an object or closures for each component on the server; not measured |
| `slots.default?.()`, `slots.row?.(x)`, `Define.Slot` | `props.children`, a function prop | to decide. Theirs says in the type that it is a slot, and an absent one is `undefined` |
| `onMounted`, `onUnmounted` | `cx.mounted`, `cx.ended` | take theirs |
| `defineProvide`, `defineInjectable` | `cx.provide`, `cx.use` | theirs need a "current component"; on many cores that has to be in `cx`. The words can be theirs |
| `useData(key, load)`, `.match` | `cx.load`, `cx.loadLate` | the same; "wait" or "later" is said in the name here |
| `errorScope`, `useAction`, `ref`, `expose` | not built | take theirs |
| `untrack` | `first` | take theirs, `first` goes |

## One rule for when effects run

Here: a write marks who read it; effects and renders run once after the running code has ended (a microtask), parents before children; a `computed` is right whenever it is read, in the handler too. Velvet: once after the handler, before the next event or frame, parents first, a `computed` always right. That is the same rule but for where "after" is: a microtask here, the frame there. A page could take theirs if the scheduler is a function the renderer gives: a microtask for a page, the frame for Velvet, nothing for a server. One difference to keep in mind: after an `await` in a handler, a page has shown what was written before it; with frames it may not have.

## A core shared by the web library and Velvet

What it would hold: signals, `computed`, effects with a scheduler that is given; the component's life (setup once, render function, props as one object, `onMounted`, `onUnmounted`); provide and inject; `errorScope`; `useData`, `useAction`; slots and their types.

What stands against it:
- Velvet's own answer is one contract, not one core: it runs in its order, once a frame, with the layout before `onMounted`, and keeps nodes in tables that are used again.
- Objects changed in place: Velvet compares what props hold twice a picture and sees every change; here an object is looked at only when it is another one.
- The server wants no core at all: it runs setup and the render function once and keeps nothing. Every idea in the core has to be free there.

What could be shared soon: signals and `computed`, with the scheduler given. No decision here.
