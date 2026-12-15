# The `perf/…` lint rules' measurements

Each rule of `velt check --perf` (docs/internals/design/lint-profiles.md, "Rules") comes with a
pair of programs here: the TypeScript form the rule finds (`*_ts.velt`) and the Velt form its fix
writes (`*_velt.velt`), same output. Instructions retired, release builds with the release
runtime, Linux x86-64, 2026-11-03, commit e6cbade0e:

| Rule | TypeScript form | Velt form |
|---|---:|---:|
| `perf/dynamic-record` | 1,894,239,917 | 7,244,250 |
| `perf/class-as-data` | 258,905,293 | 78,707,235 |
| `perf/foreach-capture` | 111,321,936 | 33,186,825 |
| `perf/number-double` | 1,101,048,035 | 621,048,026 |

`perf/cycle-capable` is about memory, not speed: `cycle_capable_ts.velt` builds 10,000 trees of 11
nodes whose children refer to their parent and lets each go; in this build (no cycle collector
yet, #3119) none is freed. Counted by the debug runtime (`VELT_DEBUG_ALLOC=1 VELT_RC_STATS=1 velt run …`, its `blocks=allocated/freed`,
2026-11-30): 120,000 blocks allocated, 0 freed; with the parent `weak` (`cycle_capable_velt.velt`),
120,000 freed. The Velt form is still reported, at `children`: a node may be put among its own
children, which no static type rules out (docs/internals/design/cycles.md "`weak T`").

To measure one (a release `velt`, or `VELT_SUPPORT_LIB` pointing at a release `libvelt_support.a`):

```sh
velt build --release bench/perf_lint/foreach_capture_ts.velt -o /tmp/ts
valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null /tmp/ts
```

Measured and left without a rule, because the TypeScript form is as fast: `JSON.parse(s) as T`
against `JSON.parse<T>(s)`, string appends in a loop (`s += x`, templates, a field), `forEach`
whose callback assigns nothing outside it, and `reduce`.
