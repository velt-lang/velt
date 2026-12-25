#!/usr/bin/env python3
"""Generate a program whose closures call into one graph of functions (#7066).

    closures.py <closures> <functions> <out file> [--crossing]

A program that puts a function in `shared(...)` is asked, for each of its closures, whether anything it
reaches changes what it captured (velt_sema `record_changed_captures`, timed by
`VELT_SEMA_TIMINGS=1 velt check <out file>`). That has to grow with the program, not with the
closures times the functions. With `--crossing` each closure is itself put in `shared(...)`, so it is
checked for changes its thread would lose (`check_crossing_changes`), a pass of the same shape.
"""
import sys

crossing = "--crossing" in sys.argv
c, f, out = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
o=['class Node { kids: Node[] = []; n = 0; meta: Record<string, string> = {}; constructor(public name: string) {} }',
   'interface State { root: Node; names: string[]; seen: Map<string, Node>; }']
for i in range(f):
    nxt=[f'walk{j}(s, d + 1)' for j in (2*i+1,2*i+2) if j<f] or ['d']
    back=f'walk{i//3}(s, d + 3)' if i%5==4 else '0'
    o.append(f'function walk{i}(s: State, d: number): number {{\n  if (d > 9) return 0;\n  const names = s.names.map((x) => x.length + d);\n  const node = s.seen.get(s.names[{i}] ?? "");\n  return names.length + (node ? node.kids.length : 0) + {" + ".join(nxt)} + {back};\n}}')
o.append('function main() {\n  const s: State = { root: new Node("r"), names: ["a"], seen: new Map() };\n  const run = shared((x: number) => x + 1);\n  const list: ((n: number) => number)[] = [];')
if crossing:
    o[-1] = 'function main() {\n  const s: State = { root: new Node("r"), names: ["a"], seen: new Map() };\n  const run = shared((x: number) => x + 1);\n  let sum = run(1);'
for i in range(c):
    if crossing:
        o.append(f'  const s{i} = s.clone();\n  const k{i} = shared((n: number) => walk{i%min(f,7)}(s{i}, n) + {i});\n  sum += k{i}(8);')
        continue
    o.append(f'  const k{i} = (n: number) => walk{i%min(f,7)}(s, n) + {i};\n  list.push(k{i});')
if not crossing:
    o.append('  let sum = run(1);\n  for (const k of list) sum += k(8);')
o.append('  console.log(sum);\n}')
open(out,'w').write('\n'.join(o)+'\n')
