# Values held as `any` or `unknown`, seen at a type (#7513)

380 generated programs. `programs/<name>.node` is what Node 22.24 prints for `<name>.velt`
(`node --experimental-transform-types`), with `rc <exit code>` as its last line. `results.tsv` says
what three compilers made of each: `same` as Node, `other` output, `stops` with a message, or
`refused` by the compiler.

`check.sh <velt>` builds and runs them all, four at a time, and prints those that `results.tsv` has as
`same` in the column given (default 3, 89718af033) and that aren't now. Set `VELT_STD` for a compiler
whose std isn't beside it.
