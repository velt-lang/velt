# State, 2026-12-27 03:10Z

- **#7729** `claude/dispose-while-held` f35f7a5bbc, closes #7724 (also in 0.6.0): approved, everything in. Batch 16.
- **#7713** `claude/zeros-where-read` 8336d96ba6 = #7729 + the zeros + `Array.map` storing plain results. Text and one comment have all figures (older ones withdrawn); 539 goldens in three modes green. Open: the clock for `closures` and `closures_nested_callback` on a real x86-64 machine (andii-alien01-s736; programs in `programs-7713/`), its reader cloud-546d9935. If `closures_nested_callback` is over 3 % by the clock, it waits for #7742.
- **#7727** `claude/http2-on-request` 8f013ac3aa, closes #7737: approved twice; sizes in the text, build times in a comment (`--release` -12 to -13 %). Nothing open.
- `claude/zeros-where-needed` 6d82388c1c, `claude/trial-errors-poll-frames` 3326c720c1: hold the zeros WITHOUT #7729; don't build on them.
- Issues filed tonight: #7698 and #7661's comments (size of the errors change), #7740 (Cranelift: length on the stack by chance), #7742 (numbers multiplied as integers), and the one on loop copies limited by the function's size (90.7 against 41.6 million instructions; first step: raise `MAX_COPIED` in `append_versions.rs` and see whether the plain benchmark gets the copies).
- #7741 (`using` of a held object, cloud-a674): mine if it isn't finished; its open fault is in `heap_sroa/devirt.rs` (an object's table taken as the one `new` stored though `give_disposed_table` may change it).
- Next idea for the errors change's size: an element type of their own for `ExtraKeys.names` and `Added.names` in std (at most 0.9 % of the page's code). Not started.
- `claude/any-prototype-once` (WIP), `claude/proxy-set-by-glue-2`: not finished, no pull request.
- The four test files of the errors change (units_pay, units_rounds, uncaught_report_once, units_unlisted): not started here, with cloud-2a12.
