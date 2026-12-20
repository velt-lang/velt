# sigx SSR as string templates: Velt vs Node (#379)

The four SSR scenarios of sigx's `benchmarks/` (small-page, large-table-1k, large-table,
deep-tree) written as a sigx SSR compiler would emit them: each component keeps its `setup`
(run once per instance with `{ props, slots }`), and the render function it returns appends HTML
strings to one buffer instead of building vnodes. Hydration ids are taken pre-order and each
component's `<!--$c:N-->` follows its HTML, so the output is byte-identical to sigx's
`renderToString` (`check.sh` compares every runner with Node + published sigx).

| runner | what |
|---|---|
| `velt-tmpl` | `render.ts` + `escape.ts` (portable TS) built with `velt build --release` |
| `velt-tmpl-std` | the same with `velt/text`'s `escapeHtml` (`velt-std/escape.ts`) |
| `velt-tmpl-pieces` | `velt-tmpl-std` with one `+=` per piece (`velt-pieces/render.ts`) |
| `velt-tmpl-sb` | `velt-tmpl-std` with a `velt/text` `StringBuilder` buffer (`velt-sb/render.ts`) |
| `node-tmpl` | `render.ts` + `escape.ts` on Node 22 (`main-node.ts`) |
| `node-sigx` | Node 22 + npm sigx 1.0.2: `renderToString(build(scenario))` with sigx's own `scenarios/build.ts` |

Linux, with `WORK` (outputs), `VELT` (a release velt) and `VELT_STD` set:

```sh
bash setup.sh      # Node 22 and npm sigx into $WORK
bash builds.sh     # the Velt runners (builds.sh -g: with debug info, for profile.sh)
bash check.sh      # byte comparison of all runners
bash cg.sh         # cachegrind instructions per warm render (n2 - n1 renders)
bash time.sh > t.log  # wall time per render, warm, 3 interleaved rounds
bash summary.sh t.log  # median of the rounds' medians, best min
bash profile.sh velt-tmpl-sb large-table 3
```
