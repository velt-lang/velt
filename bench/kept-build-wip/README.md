# `velt build` from kept state: a trial (#7066)

Question: a compiler that has the program in memory gets one edited line. How long until the
finished debug executable is on the disk, and is it right? A trial, not a feature: one process,
no protocol. Base 3bdd0410ff. The code is `dev/swap/kept_exe.rs` (the loop) and
`driver/kept_exe.rs` (from the program to the executable).

Run: `VELT_KEPT_EXE="main.velt=edit1.txt;main.velt=edit2.txt" veltc build main.velt -o app`.
`VELT_DEV_VERIFY=1` compares each result with a cold build, `VELT_KEPT_FAULT=1` plants a fault in
what is compared, `VELT_KEPT_DETAILS=1` prints the check's passes. The scripts here take the folder
of the toolchains and programs from `$TRIAL`; `mk.py` makes the programs, `series.py` the times,
`edits12.py` the 14 edits, `plain.py` an ordinary `velt build` of such edits.

## Answer

The way works; the mark (an added line of http_hello under 150 ms) is not reached. The rest of the
time is the check's passes over the whole program, not the end of the build.

Linux, 4 cores, release compiler, std's prebuilt objects, `VELT_UNITS=off`, medians of 9, ms from
the changed file to the executable, link included:

| Edit | Whole | Check | Interfaces | Lower | Compile | Copy | Std objects | Object | Write | Link |
|---|---|---|---|---|---|---|---|---|---|---|
| hello, text | 14 | | | | | | | | | |
| hello, added line | 30 | | | | | | | | | |
| http_hello, text | 85 | 12.6 | | 16.1 | 2.3 | 3.5 | 2.5 | 13.9 | 1.8 | 26.0 |
| http_hello, added line | 361 (best 314) | 276.1 | 6.4 | 22.1 | 2.5 | 3.7 | 2.4 | 15.6 | 1.8 | 24.3 |

An ordinary `velt build`, whole process, same machine, up to an hour later (the machine may have
been faster then), medians of 9 in turns (best):

| Program, compiler | Number | Added line | New function, called |
|---|---|---|---|
| hello, 3bdd0410ff | 102 (96) | 103 (98) | 106 (98) |
| hello, 0.6.0 | 104 (92) | 111 (101) | 106 (97) |
| http_hello, 3bdd0410ff (from std's unit) | 558 (536) | 565 (548) | 679 (574) |
| http_hello, 0.6.0 | 621 (606) | 660 (605) | 672 (629) |
| http_hello, 3bdd0410ff, `VELT_UNITS=off` | 985 (903) | 990 (939) | 1144 (1019) |

A client adds 1.2 ms (a small socket client, there and back); `bin/velt` itself starts in 5 ms.

Of the check of an added line the edited bodies take 1.8 ms. The largest passes over the whole
program: infer_modes 31, check_exclusive 28, infer_local_async 24, check_locked 19,
check_locked_access 12, replaced_holders 11, moves 9.5, weak_threads 7, json 7, record_keys 7;
ownership's together 180.

## 14 ordinary edits of http_hello

Each from the same state, each compared with a cold build. 9 go warm, all 9 right. With a statement
taken out of a changed function the comparison says WRONG, for hello and http_hello.

1. **Warm** (ms): another condition 83, another number 88, another text 96, a log line 288, a
   variable 291, an if with an early return 305, a status code 337, a string method new to the
   program 529, a loop over an array 538. The last two lower the whole program again.
2. **Built anew, looks simple to mend** (not tried): a comment between functions. It is refused
   because something outside the functions changed; no definition did.
3. **Built anew, more work** (not tried):
   - A new function: about a day by estimate. Definitions keep their numbers, so the new one gets
     the last; the comparison must accept that. A name that reaches further than its module (an
     export through `export *`, a namespace import elsewhere, a script's global) is built anew at
     first. A test needed: a program that calls std's `parseInt` and then gets a function of that name.
   - A new import: as a new function when its module is loaded already, else as the next.
   - A header read: it reaches std code the kept check did not load. A reload would have to load and
     check more of std, or take it from std's unit. In hello 6 of 6 lines with std code new to the
     program are refused for this, in http_hello 2 of 6.
   - A field more in the answer: the generated JSON code is other code. The generator would have to
     run in the reload, and its module's definitions change.

## What is not shown

- **From std's unit**, which is what a server's build uses by default: no number. Two faults were
  found. A kept lowering declares std's hooks as functions (`finish_copy` lacks
  `hooks_to_externs`), so the link did not find their objects; worked around in
  `driver/kept_exe.rs`, and the first build then links. After that no check is kept
  ("no check was kept"); why is not looked into.
- That each named pass can follow an edit. They are named by their time only.
- chat-server and the large project, other systems, memory.
- The comparison is with a cold build of the same kind (`VirFor::Kept`), not with the object an
  ordinary build writes. The executables of hello and http_hello were also run and did as the edit says.

## What it would need to be real

1. The check's passes from facts for each function, so that an edit costs its function and the
   callers whose facts really changed. Without that the added line stays near 300 ms.
2. Kept state from std's unit (above).
3. The refusals of group 3, first adding a function.
4. The object in parts for large programs: today it is put together and linked whole.
5. Then a process that stays, its client, when it ends, and what it does when files change under it.
   `live_again.rs` ignores std functions that become live from the unit: a shortcut of the trial,
   which must go.
