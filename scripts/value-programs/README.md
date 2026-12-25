# Random programs, compared with Node

Each `gen*.mjs` writes valid TypeScript programs from a seed. `run4.mjs` runs them with Node 22 and
with `velt`, compares every line, and writes the differences to `<outdir>/diffs.jsonl`.

    GEN=./gen4.mjs VELT=<path of velt> node run4.mjs <from> <to> <outdir> debug,release <jobs>
    python3 df.py <outdir>/diffs.jsonl <how many to show>

| | area |
|---|---|
| `gen.mjs` | values of the standard library |
| `gen2.mjs` | JSON, URLs, iterators |
| `gen3.mjs` | classes |
| `gen4.mjs` | async, closures, destructuring, switch, using, records |
| `gen5.mjs` | object types that overlap |
| `gen6.mjs` | groups of regular expressions |

`bis.mjs` cuts a program that differs down to the statements that matter. Set
`VELT_DEBUG_ALLOC=1` for the checking allocator.
