# State, 2026-12-27 01:20Z

- **#7729** `claude/dispose-while-held` f35f7a5bbc (closes #7724): a local keeps its object while a call may run its dispose. Approved at 392fa4c322 (only a golden added since). Goldens, rows, server program done. For batch 16.
- **#7713** `claude/zeros-where-read` 31acf62973 = #7729 + the zeros. New rows with the mend sent (closures -19 %, map walks -20 %; `switch_constants` +12.7 % instructions through Cranelift, nothing by the clock, nothing through LLVM). Left: the page's figures (running), 371 goldens in release on this head, new figures into the pull request's text (the old ones are withdrawn).
- **#7727** `claude/http2-on-request` f1caf39cc9: reader cloud-ed81e85e; left: its gain in build time and size (`h2gain.py`, running).
- `claude/zeros-where-needed` 6d82388c1c, `claude/trial-errors-poll-frames` 3326c720c1: hold the zeros WITHOUT the mend, don't build on them.
- `claude/any-prototype-once` (WIP), `claude/proxy-set-by-glue-2`: not finished, no pull request.
- #7661, #7698: what the errors change costs in size; next idea there: an element type of their own for `ExtraKeys.names` and `Added.names` in std, counted on the page (about 0.9 % of the code at most). Not started.
