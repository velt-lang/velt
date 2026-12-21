# sigx SSR precompile: instructions per render

`per_render.sh` measures one steady render of sigx's `large-table-1k` and `deep-tree` scenarios
(cachegrind, 2 renders − 1 render), built from `jsx()` calls (`build.ts`, `calls`) and from JSX
(`build-jsx.tsx`, `jsx`). With a sigx whose JSX runtime exports `jsxTemplate`, `jsxEscape`,
`jsxAttr` and `jsxSoleChild` (signalxjs/core#764), the JSX is compiled into templates
(docs/internals/contracts/jsx.md, "SSR precompile of an automatic runtime"); without them, it is
`jsx()` calls.

The kit is a sigx checkout with:

- `package.velt.kit` copied to its root as `package.velt`;
- `main2.ts` at `experiments/velt-real/main2.ts`;
- Node's HTML of each scenario at `experiments/velt/out/node/<scenario>.html`, which every run
  compares with its own.

`compile_rows.sh` measures what the lowering costs `velt check` and a debug build (base against
head).

`twin.mjs` is the Node twin of the golden `lang/jsx_sigx_precompile_equals_generic`.

Results are on velt-lang/velt#379.
