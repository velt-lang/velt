# sigx SSR fast path: prototype (#379, option B)

The question: can sigx's unchanged components render on Velt through a Velt-only path that writes
HTML directly, and fall back per component to sigx's real renderer, with output byte-identical
to Node? The prototype says yes, and the fast path is 14-38x fewer instructions than sigx's walk on
the component-heavy scenarios.

It runs on a copy of the sigx kit (signalxjs/core with #763 and #764, `experiments/velt-real` as
in `bench/sigx_precompile/per_render.sh`), built with the #379 preview compiler.

| file | what |
|---|---|
| `hook.py` | sigx's server renderer: right after a component's id is allocated, a component whose factory has an `__ssr` writer renders through it, unless a plugin of the request hooks into components. The writer may decline (`false`), and the component then takes sigx's path with the id it has. `renderFallback` renders a vnode through sigx's walk, synchronously, into the writer's buffer. The patch also exports the four benchmark components from `build-jsx.tsx` (the components are unchanged). |
| `hook2.py` | declares `__ssr` on `ComponentFactory` (like `__defer`): Velt gives the factory a fixed shape, so the slot must be a declared field (#924). |
| `hook3.py` | the gate is "no plugin with `transformComponentContext`, `resolveBoundary` or `afterRenderComponent`": `renderToString` always installs plugins (state serialization). The slot is read through `any`; a read through the factory's type trips #1411. |
| `fast.ts` | the writers of Card, Row, Table and Level, written the way a compiler would write them from each component's source: typed props, static markup, `velt/text`'s `escapeHtml`, direct calls to child writers with ids in sigx's pre-order. `installFast(true)` (mixed) leaves Row without a writer and hands every other Level to sigx's own component path. |
| `main3.ts`, `main3n.ts`, `buildn.mjs` | the driver (Velt), its Node twin on unchanged sigx (bundled with esbuild, Node 22) |
| `proto.sh` | build and byte checks of every scenario x {base, fast, mixed} against Node's HTML |
| `measure.sh` | warm ms per render (Node, Velt base, Velt fast, interleaved, 3 rounds) and cachegrind instructions per render |
| `results-2026-12-20.txt` | the raw output behind the numbers on #379 |
