# Sorting old issues of the Velt compiler (TypeScript syntax, native code)
Folder: /home/user/iss. Your issue numbers are in the part file you were given. For each: does its program still go wrong on main (879e1d9e8b, built already)? You do NOT mend, need not read compiler code, and write NOTHING to GitHub or git. Touch only progs/<your numbers>/, and your result file res<part>.tsv. Never kill processes by name; delete nothing outside your own files.

## Tools (run from /home/user/iss)
- `./body.sh 1234 1235 ...`: issue texts (cut at 2600 characters; `B=9000 ./body.sh 1234` for more). If the header says c1 or more, comments may say it is part done: `gh api repos/velt-lang/velt/issues/1234/comments --jq '.[].body'`.
- progs/<n>/b1.velt ...: the text's code blocks, already run. `./show.sh 1234 1235` prints for each what main, v0.6.0 and Node 22 gave (`L=40 C=300 ./show.sh 1234` for more lines). The files themselves are in the text, don't print them again.
- Programs of your own: write progs/<n>/p1.velt (p2, ...; `.veltx` if it has JSX), then `./run1.sh progs/<n>/p1.velt` runs main (debug build, checking allocator on), v0.6.0 and Node (same file as .mts, types stripped) and `./show.sh <n>` shows it. Several at once: `ls progs/{1,2,3}/p*.velt | xargs -P2 -n1 ./run1.sh`. Time limit 60 s (T=20 to change). REL=1 for --release, NOOLD=1/NOMAIN=1 leave one out. Multi-file programs: make a folder progs/<n>/m1/ and run by hand with the command from run1.sh (main only), output to a file there.
- Programs: top-level statements run as in Node. `number` is a double; i64, i32, f32 ... exist only in Velt. For Node remove what only Velt has, or reason out the expected output from the issue. Node refuses a few TS forms only because of type stripping: then reason.

Most issues are checklists or prose with small inline snippets: turn EACH unticked item into a small program (many items in one file when none of them is a compile error; separate files when they may be refused). Work in batches: read 15-20 texts, write all their programs in one command, run them at once, look at outputs at once. Keep outputs short.

## Classes
- DONE: every item was run (or is ticked and quickly confirmed) and main now gives Node's/the expected result. Only on evidence from a run you saw. If one item is left or couldn't be tried, it is NOT done. Beware: "debug-alloc:" lines, or a wrong line in the middle of right ones, mean not done.
- MUST: still wrong AND one of: (a) a program ORDINARY users would write crashes or stops, or (b) gives a wrong result with no message, or (c) is refused/worse on main though v0.6.0 took it. Be strict about ordinary: shapes one would meet writing everyday TypeScript (servers, CLIs, classes, arrays, JSON, promises), not proxies with odd traps, symbol games or views of views.
- NICE: still wrong, small, plausibly mended in under two hours.
- LATER: everything else: wishes, speed, size, rare shapes, refusals with a clear message that v0.6.0 had too, internals and tests, things that need macOS/Windows/a network/benchmarks to see (say so).
- SIGX: only about sigx (its render, packages, tests) with no fault of an ordinary program in it.
- OWNER: needs a decision (e.g. main refuses on purpose what v0.6.0 took).
Add the number of an older issue when one is plainly a duplicate: class DUP, line starts with "of #<older>".

## Result
Append to res<part>.tsv as you go, one line per issue, tab separated: number, class, one plain line (what is left, or for DONE what was run and what it printed; neutral words for memory matters: "a value is released early", never "use-after-free"), program file(s) relative to progs/. Every number of your part gets exactly one line. For DONE the program files must show main = expected in their .out folder, as they are checked again and quoted in the closing comment; the line must say which items were run.
Your final message: counts per class, the MUST list with one line each, and anything odd. Nothing else.

## Added for parts 6 and 7 (the oldest issues, mostly "follow-ups" lists and language wishes: many are done by now)
- Many of these carry long lists. Test every unticked item, shortly. If nearly all work, still not DONE; write what is left.
- `grep -w "#1234" named.txt`: an issue that a compiler message names stays open: class LATER (or MUST), not DONE.
- A design or decision issue ("Language decision: ...", "TS compat: ...") is DONE when what it asks for works now.
- Put kind "ordinary code that stops with a TypeError in Node-valid programs, or a wrong result without a message" in MUST even if it is old.
- Stop any `velt dev` or server you started (by its recorded pid) before you end.
