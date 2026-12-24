# Generated programs of promises and async code, compared with Node

Kept from the search of #6244. The paths at the top of `run.mjs` and `reduce.mjs` are one machine's: set
`VELT`, `VELT_STD` and `VELT_HOME`, and the places they write to.

    node gen.mjs out 1 200          # programs 1..200; ANY=1 for values held as any
    node check.mjs out              # strict tsc, drops what it refuses, writes .mjs and .velt
    node run.mjs out --jobs 4       # Node 22 against velt (debug, checking allocator); --release
    node diff.mjs out/res.json      # the differences
    node reduce.mjs out/p7.ts value # cuts one down (value, order, crash, hang, alloc, ice)
    node probes.mjs probes22.txt    # a file of small programs

`life.mjs` makes programs whose functions wait in chains and joins for promises that settle late, from
outside, or never, for `velt/task`'s `spawn` and `catchPanic`.
