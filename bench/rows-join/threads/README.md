# Function bodies checked on several threads: a trial

Not code to merge: it shows what threads bring and where the join has to look. `trial.patch` goes on
`base.patch`, which goes on 8e70f2b654.

N threads, one of them the checker's own. The others each get a copy of the checker's state, whose
large tables are shared until written. The checker's thread takes functions from the front in source
order, the others from the back; the copies are then joined by function in source order.

`velt check`, whole, 15 rounds, variants in turn, 4 cores, load 1.1 to 1.3, ms best / median, peak memory:

| program | no threads | 4 threads, all in copies | 4 threads, the first in the state itself |
|---|---|---|---|
| service, 99,053 lines | 2251 / 2348, 439 MB | 1867 / 1950, 644 MB | 1861 / 1910, 599 MB |
| service, 19,727 lines | 471 / 488, 240 MB | 429 / 439, 385 MB | 414 / 425, 359 MB |

Two threads, large service, the first in the state itself: 2016 / 2080, 510 MB. Small programs
(http_hello, hello) gain nothing or lose: they stay on one thread (`clock-copies-only.txt` has the
earlier rows of two programs, where every thread works in a copy).

What the join has to get right, each found by a program whose output differed:

- a method made for an implementation (a setter) is named with its type and its interface: two of
  one kind, name and place are two (`two_setters.velt`);
- a list whose entries change in place notes the entry, as a table notes the key: `aliases`, `fn_defs`;
- a function's record written by a body that isn't its own is joined field by field;
- bodies lie scattered in memory when functions are dealt out one at a time, and the passes after the
  join are slower for it: pieces of a tenth of a thread's share.

The same program comes out: 600 golden programs through 4 threads, dealt out one function at a time and
four at a time, the same VIR and messages in both (std files that bodies ask for were loaded before,
`VELT_TRIAL_DRY=1`; without that 21 of the 600 stop). The large service twice, byte for byte.

Open, before any of it is code:

- what `Arc` for `Rc` and the once-locks cost when no thread is started: not measured;
- the join takes 103 ms at 4 threads on the large service; `fn_sites` (18) and `object_impls` (9) are the
  largest parts, compared whole;
- bodies that ask for a std file not loaded: 23 to 214 files in a server are asked for by std bodies
  checked inside a program's body, so "stop the body and run it again" would happen often;
- definitions other than methods made for an implementation (shapes of closures, views of arrays) of one
  kind, name and place: a count names them (`VELT_TRIAL_WHOLE=1`), it has not run over the 600;
- the comparison of everything as a check of debug builds, so that a write without a note fails.

Switches: `VELT_TRIAL_PUT=<threads>`, `VELT_TRIAL_THREADS=1`, `VELT_TRIAL_MOVE=1`, `VELT_TRIAL_CATCH=1`,
`VELT_TRIAL_OWN=1` (the first in the state itself), `VELT_TRIAL_CHUNK=<functions at a time>`,
`VELT_TRIAL_DRY=1` (std files that bodies ask for are loaded before), `VELT_TRIAL_WHOLE=1` (compares
everything and names what was written without a note), `VELT_TRIAL_COUNT=1` (visits in the passes that go round).
