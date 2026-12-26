# Which writes to records count (Required 10 of #7066): notes. Never merged.

Rule:
1. A write to a record may be one to any object the program could see as a record: its value counts for each field of a dynamic type, if it was made dynamic for that record or is dynamic itself.
2. A value written to a record whose type says what it holds doesn't count (`Record<string, Undo>`).
3. A value read from an `any`, or copied by std into a record of dynamic values, stands for every value made dynamic.
4. The setter of `cause` is given what the calls the graph shows give it, nothing where there is none.
5. A cause whose options come out of an `any` may be any value made dynamic.

Code: velt_sema ownership/local_async/record_views.rs (`count_writes`, `written`), graph/call.rs `fills_record`, graph/fields.rs (`origins`, `cause_set`, `view_write`), names_cause.rs `takes_any_options`, types.rs (an `Error` takes its cause along).

Run: the scripts name /home/user/build of the machine they were written on: a compiler `<c>` is bin/<c>/velt with its std in std-<c>. `python3 net.py` writes the 820 programs (seeded, so always the same: R right, W wrong); `net.sh <main> <c>` runs both compilers (about 20 minutes), `netone.sh <c>` one; `netm.py <c>` joins it with main's column of net-dtrc.txt, `netsum.py <c> 40` counts and lists what differs. `fixed.sh <c>`: the fixed list, a line per program. `langcheck.sh <c>`: every golden of lang/ through check.
Beware: a run cut short leaves an empty list, and netsum then says "0 differences". Look at the counts first.

R231 and R277 (R231.txt, R277.txt), `put<V>(r: Record<string, V>, …)` with V = Undo:
- asking the calls for the type of a value of unknown origin (`origins`) did not help;
- the cause: the object literal passed as `v` has no node, so parameter `v` had no source and was taken itself, and with it every type V has. Now the calls are asked what V is (`params` in `written`). Both run right with it (compiler dn4).

## State on the joined version, 2026-12-26 23:35Z

Branch claude/errors-views-on-main, bb880f3b0b = claude/errors-on-main 45015024e4 + one commit (record_views.rs, golden lang/generic_record_write_stays, which is R231 and R277). Debug compiler, Linux x64:
- fixed list (fixed-dj1.txt): 22 of 22 as expected.
- net (net-dj1.txt: program | main f1f8474af2 | bb880f3b0b): 820 ran; 12 differences, all right programs main refuses. None that main runs is refused, none that main refuses or stops gets through.
- all of lang/ through check: 7566 files, 7550 as expected by exit code. The other 16: 15 (late.txt) are refused only when built, with their right text, and main's check accepts them too; errors/std_package/package.velt is a part of a golden, not one.
- the error texts of the 1442 refused goldens beside their .err: 1438 the same; the other 4 pass in the repository's harness (my script compares the paths another way).
- harness, debug and release, strict, checking allocator (h.sh): those 4, lang/shared, lang/channel, the goldens of causes, views, constant records: exit 0.
Not run on it: the rest of the harness, velt_sema, velt_vir and veltc suites, clippy beyond precheck, macOS and Windows, the rounds of the 882 goldens.

`T=<worktree>` tells fixed.sh, langcheck.sh and errtext.sh whose goldens to take. net-dj1.txt is the list to compare a later compiler with.
Open beside it: #7673 (past 64 instantiations a type parameter may be any closure), and 10 right programs of the net that main and we both refuse.
