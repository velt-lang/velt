# Hot code and size of sigx's page (#7066)

Not for merging. `build.sh <velt> <std> <dir>` for each side, then `count.sh <dir a> <dir b>`: instructions per round of five
scenarios of `hot.tsx`. `sizes.py <dir a>/hot <dir b>/hot`: text by kind of function and the largest changes. `virstat.py <vir>`:
functions with a `Result` and checked calls in the output of `velt build --release --emit=vir`.

Node 22 prints: `page 50 924146650`, `table 2 978379596`, `small 50 343778339`, `deep 5 799672760`, `signals 10 1000000`.

`hot.tsx` hashes the last page only: a `%` for every byte of every page was a quarter of `table`, and LLVM compiles std's `frem` one
way or the other from build to build.
