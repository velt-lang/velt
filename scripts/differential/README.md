# Differential test generator (#6244)

Kept here, not on `main`: programs in strict TypeScript (classes, generics, interfaces, iterators,
destructuring) run with Node 22 and with velt, and the outputs compared.

- `node tscheck.mjs <dir> <from> <to>`: writes a program per seed that strict `tsc` accepts
  (`gen.mjs` makes them). Copy each `<seed>.mts` to `<seed>.velt` where only one is written.
- `node corpus.mjs`, then `node mut.mjs <corpus> <dir> <from> <count>`: changed goldens instead.
- `SECS=3000 node run.mjs <dir> <modes> <jobs>`: runs them; `results.txt` has a line per program and
  mode, and a second run goes on where the first stopped.
- `shrink.mjs` cuts a difference down; `hand.mjs` writes sets made by hand.

The paths at the top of `lib.mjs` are those of the machine it was written on.

Run so far: debug with the checking allocator, more than 2,000 programs; `--release`, about 870.
