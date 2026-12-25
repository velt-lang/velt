# sigx-fullstack: a sigx app with a Velt server

A small but complete [sigx](https://github.com/signalxjs/core) app laid out the way a project
would be: pages rendered on the server and hydrated in the browser, sigx server functions, a JSON
API with validation, an in-memory store, and the client build served by the same server. The
server code is written once (`src/`) and runs on Velt (`server/main.velt`) or on Node
(`node/server.mjs`), so the two can be compared byte for byte.

sigx comes from npm (`sigx`, `@sigx/server-renderer`, `@sigx/server` 1.1.4). Velt reads the
TypeScript sources the packages ship in `node_modules`, as Node resolves them; no sigx code is
copied or patched here.

**Status.** The browser side and the Node server pass every check below. The Velt server of the
whole app does not build on Velt yet: the gaps are listed under [What Velt still
needs](#what-velt-still-needs), each with an issue. The part without sigx (the JSON API and the
static files, `server/api-only.velt`) builds and passes its checks, also under `velt dev`.

```
package.json          sigx 1.1.4 from npm; Vite, @sigx/vite and Playwright for the build and the test
package.velt          the Velt package: entry server/main.velt, jsx importSource "sigx", sigx's defines
index.html            the template (<!--ssr-outlet-->)
vite.config.ts        sigx() + sigxServer(): the client build (dist/client), server-function stubs
src/
  data.ts             Book, the validation, BookStore (in memory)
  store.ts            the process's store
  api.server.ts       server functions: listBooks, getBook, addBook (validated), likeBook
  router.ts           a small router: /books, /books/<id>, /books/new, client navigation
  App.tsx, pages/     the layout and the three pages (list with a filter and likes, detail, form)
  entry-client.tsx    hydrate('#app')
  entry-server.tsx    createApp(url): a fresh app per request
  server/app.ts       createHandler(template): JSON API, then server functions, then documents
  server/api.ts       the JSON API (no sigx)
server/main.velt      the Velt server: static files, then createHandler
server/api-only.velt  the Velt server without sigx: static files and the JSON API
node/server.mjs       the Node server: the same handler built by Vite, behind node:http
e2e/                  the end-to-end test (run.mjs) and a load generator (bench.mjs)
```

## Run it

```sh
pnpm install
pnpm exec vite build                      # dist/client: the browser bundle and index.html
velt dev server/main.velt                 # the Velt server with hot reload (http://127.0.0.1:3000)
velt build --release -o target/bin/server server/main.velt && ./target/bin/server
# The Node server, for comparison:
pnpm build:node && node node/server.mjs 3001
```

Environment: `PORT` (default 3000), `HOST` (default 127.0.0.1), `CLIENT_DIR` (default
`dist/client`).

## How the pieces fit

- **Pages.** `createFetchHandler` from `@sigx/server-renderer/server` renders `createApp(url)`
  into the template. A browser gets the shell at once with the list's pending state, then a
  `$SIGX_REPLACE` script with the data (`__SIGX_ASYNC__`) when `listBooks` resolves. Crawlers
  (by user agent) get the whole page in one piece.
- **Hydration.** `entry-client.tsx` hydrates the server's DOM in place. The streamed data is
  restored, so the list doesn't call `listBooks` again.
- **Server functions.** `src/api.server.ts` declares them with `serverFn`. The client build turns
  the module into fetch stubs that `POST /_sigx/fn/books/<name>`. `id: 'books'` fixes their keys,
  so a server compiled without the Vite transform answers the same keys; `src/server/app.ts`
  stamps `__sigxKey` on each function, as the transform does, and passes the functions to
  `handleServerFnRequest` through `resolve`.
- **JSON API.** `GET /api/books`, `GET /api/books/<id>` (404 with a message), `POST /api/books`
  (415 for another content type, 400 for invalid JSON or invalid fields, 201 with the book).
- **Static files.** The servers serve `dist/client/assets/` (hashed, cached for good) themselves,
  before the handler, as sigx's deployment guides do.

## The end-to-end test

```sh
node e2e/run.mjs                  # Velt: build the client and the server, run every check
node e2e/run.mjs --node           # the same checks against the Node server
node e2e/run.mjs --compare        # both, and their HTML diffed (saved to target/compare/)
node e2e/run.mjs --dev            # under velt dev: the checks, then three edits
node e2e/run.mjs --api-only       # the sigx-free Velt server (also with --dev)
```

It needs Node 22+, `pnpm install` (which brings Playwright, a dev dependency), Chromium for it
(`pnpm exec playwright install chromium` once), and `velt` on PATH or in `VELT`. It exits 1 when a check fails. It is
not in the gate: it needs npm packages and a browser, which the gate's runs don't have.

The checks (`e2e/checks.mjs`):
1. **SSR without JavaScript**: each page's markup (list, detail, form, not found) and its title.
2. **Streaming**: the shell with the pending state, then the data and the replacement script.
3. **JSON API**: the list, one book, 404, validation errors (400), invalid JSON, 415, a book added.
4. **Server functions over the wire**, in sigx's format: a call, a validation error, an unknown key.
5. **Chromium**: the page hydrates without removing any element (a `MutationObserver` from the
   end of parsing) and without calling a server function; a like calls `likeBook` and refreshes
   the list; the filter is client state; a link navigates without a page load and `getBook` loads
   the detail; the form shows the server's validation errors, then adds a book and navigates to
   it; a page loaded directly hydrates too; the console has no warnings or errors.
6. **Under `velt dev`** (`e2e/hot-reload.mjs`): while a page stays open, edits to a server
   component (`src/App.tsx`), a server function (`src/api.server.ts`) and an API handler
   (`src/server/api.ts`). Each is timed from the save to the first response that shows it, and
   the in-memory catalog and the open page are checked after it.

`node e2e/bench.mjs <url> [seconds] [connections]` is a rough load generator (keep-alive
connections, requests per second, p50/p99).

## Results (Linux x86_64, 4 vCPUs, Node 22.23, Velt main 4133b0e4)

| | Node | Velt |
|---|---|---|
| browser build, hydration, clicks, navigation, form | all checks pass | the same bundle |
| SSR + streaming, server functions, JSON API | all checks pass | the app doesn't build (below) |
| JSON API and static files (`--api-only`) | all checks pass | all checks pass |
| HTML diff Velt vs Node | | not possible until the app builds |

Rough throughput (`e2e/bench.mjs`, 32 connections, 5 s, best of 3; the generator is a Node
process on the same 4 cores, so the API rows are bound by the generator):

| request | Node 22 | Velt (`--release`) |
|---|---:|---:|
| `GET /api/books` | 16,403 req/s, p50 1.75 ms | 20,521 req/s, p50 1.5 ms |
| `GET /books` (streamed page) | 2,261 req/s, p50 13.2 ms | not built yet |
| `POST /_sigx/fn/books/listBooks` | 7,046 req/s, p50 4.3 ms | not built yet |

`velt dev` with `server/api-only.velt`: start 3.7 s; an API handler edit hot-swapped in 2.7-3.4 s
with the store kept; a validation rule edit in `src/data.ts` swapped in 3.9 s; adding a field to
`Book` restarted the program (7 s, the store is reset, as designed for a layout change). One edit
crashed the swapped program and forced a restart (#5220).

## What Velt still needs

The whole app on the Velt server waits on these (written down with sigx 1.0.2, Velt main 4133b0e4):

- [ ] #5212: `velt check` never finishes on `@sigx/runtime-core`'s `useData` overloads (a
  recursive union walked without a visited set). Every program that imports `sigx` hits it.
- [ ] #5221: with #5212 worked around, the view pass runs for more than 15 minutes on this app.
- [ ] #5224 (design): about 300 of the app's 367 errors are one class: sigx's render state is
  reached from `serve`'s handler, which runs on worker threads.
- [ ] #5215: `createFetchHandler({ template, app })`: a type parameter with a default isn't
  inferred from its default.
- [ ] #5216: `serverFn({ handler: async (…) => … })`: the handler isn't typed from the call's
  type parameters.
- [ ] #5217: calling a server function with its input (`ServerFnCallable<[S] extends [void] ? []
  : [S], R>`) passes no argument: a panic at run time.
- [ ] #5218: ICE `Mutex<T> must be a struct` for a sigx signal written by a closure made in a
  `serve` handler: every stateful component rendered by the server.
- [ ] #5219: `typeof` in a conditional doesn't narrow a `??` operand in the other branch.
- [ ] #5220: `velt dev` hot swap of a changed JSON result panicked on the next request.
- [ ] The sources of `@sigx/server` 1.0.2 (server functions) and the parts of runtime-core that
  `@sigx/server-renderer` didn't reach before: listed with locations in #379's gap comment.
