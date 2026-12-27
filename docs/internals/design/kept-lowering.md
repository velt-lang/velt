# Functions kept from the last build

Status: not implemented; the questions a function asks are recorded and can be asked again
(`velt_vir` `lower/record.rs`, `lower/keep/`). Issue:
[#5249](https://github.com/velt-lang/velt/issues/5249), part of
[#7066](https://github.com/velt-lang/velt/issues/7066).

## Summary

After an edit a debug build lowers every function of the program again, and finds that nearly all
of them come out as they did in the last build. The compiled code is then taken from the build
cache by the lowered code's hash. Here a build finds that out before it lowers a function: it asks
the questions the function asked the last time, and where all answers are the same it takes the
compiled code. Such a function runs no lowering, no pass, no verifier, and no key is made of it.

## What there is

- `record.rs` notes what a function **asks** of the program while it is lowered (the question,
  about what, the answer, in order) and what it **tells** the counted types (`tell.rs`). A function
  that gets the same answers has the same code; `veltc/tests/asked.rs` and `scripts/asked.py` check
  that across programs. An answer read without a note doesn't compile (`Overview`).
- `keep/unsay.rs` reads a noted question back in another program, and `keep/again.rs` asks it
  there. No build uses them yet.
- The build cache holds compiled functions by the hash of their lowered code, naming nothing of
  their program: the *n*-th thing the code names (#7670).
- A debug build starts from the counted types of the last one (#7681).

What is missing is the store and the walk.

## Measured

`examples/http_hello.velt` with a debug compiler and without std's prebuilt objects: 6,198
functions. `VELT_ASKED=<dir>` writes what each function asked; two builds are compared by it.

- 9 functions are the program's own and never kept: those that read module state, the static
  atomics or the shapes of all functions.
- 330,403 questions, 40,082 of them distinct (2.6 MB as text). The median function asks 43, 95 % ask
  under 129, the largest 3,272.

| edit of `main` | functions with another answer | new functions | same answers, other code |
| --- | --- | --- | --- |
| none | 0 | 0 | 0 |
| a text | 2 | 0 | 0 |
| a class with a field of its own type | 4 | 8 | 0 |
| `map` and `filter` with two closures | 4 | 10 | 0 |
| an `any` with a new shape, written and printed | 229 | 442 | 0 |

An ordinary edit leaves 99.9 % of the functions as they were, one that gives an `any` a new shape
96 %. Of those 229 functions 226 come out the same all the same: 109 because the content of a
definition is asked, 103 because one function may throw now.

An installed toolchain links std's prebuilt objects, whose modules aren't lowered at all: it lowers
3,231 functions of this program.

## The store

One file per program and options, the build cache's kind `asked`, found as the counted types are (by
compiler, target, std, entry file and options), written after a build that lowered something, and
read whole. Not a file per function: thousands of opens cost more than they save.

- The table of distinct questions with their answers, spelled as `record.rs` spells them: names,
  never ids.
- Per function, by symbol: its questions, as indices in order; what it told; what it names, in
  order, as the work that makes it (an instance, the glue of a type, a static, an extern, a layout);
  the key of its compiled code; its lines, relative to its start.

A store that is damaged, or that a crash or two builds at once left half written, reads as no store:
it is written beside and renamed, and ends in a checksum.

## The walk

The queue of functions stays. For each one taken from it:

1. Its questions are asked in the order noted, up to the first other answer. Each distinct question
   is asked once per pass and its verdict kept. The order matters: a question may make sense only
   where the one before it got the answer noted.
2. All the same: its facts are told, each thing it names is asked for, which queues what it calls,
   and the backend gets its compiled code.
3. Otherwise it is lowered, recorded and stored.

At the end the counted types are closed over the facts. If they grew, the next pass asks again:
questions about them have other answers then, and the rest is kept. The questions of `CHANGING` are
asked for each function, those of `CIRCLES` with none answered before them, as `again.rs` does.

## Proof

- `tests/asked.rs`: `some_goldens` in CI, `every_golden` by hand before each part lands.
- `VELT_KEPT_COMPARE` (#7670) lowers every function all the same, compares it with what the store
  would have given, and names the first question that should have differed: the server examples under
  random edits, and a store of another version of the program, against a build from nothing.
- A debug compiler lowers one in fifty of the kept functions and compares.
- `--release`, `--emit` and source generator hosts keep nothing, nor does `-g` until lines are
  proved.

## What stays

The walk, field writes and what can throw (whole-program walks of their own), closing the counted
types, and the backend's declarations and object. Bodies and glue are 79 % of the instructions of
lowering `http_hello`.

## What recording and asking cost

Measured on `examples/http_hello.velt` in a checkout (5,467 functions), release compiler, 4 cores,
medians of 9; the build is a first one with the source generators' host there. The limits were 3 % of a
first build for recording and 30 ms for asking.

| | lowering | whole build | instructions |
| --- | --- | --- | --- |
| no recorder in the compiler | 544 ms | 2,393 ms | 11,697 M |
| the recorder in it, off | 548 ms | 2,388 ms | +0.6 % |
| on, as `record.rs` is | twice as long | +21.6 % | +28.8 % |
| on, lean: an answer noted once per pass, a function has numbers alone | 920 ms | +15.2 % | +13.3 % |

**Recording costs too much for a first build**, so nothing is recorded there. A pass makes 2.52 million
calls to note 330,000 questions: `def` (798,000) and `canon` (703,000) are 60 % of them, and each
`answer` opens and closes a scope of its own, a million times a pass. What would bring it down:

- `def` and `canon` aren't noted while a function is lowered. Which definitions it names follows from
  its body, so their list is worked out once per definition, by sema's digest.
- An answer known in this pass already opens no scope.
- What every function asks and the program has one answer to (`debug_info`, `unwind_pads`,
  `std_module`) is noted once per program.

By count that leaves about 0.8 million calls and a tenth of the scopes. Who pays for the first recording
is open too: a process in the background after a first build could, so that no build someone waits for
does.

**Asking is cheap** but for one question. 17,155 distinct questions of 148,861 noted took 118 ms, of
which 101 ms and more were 151 `frame` questions, which lower the `async` functions they are about.
The others take 15 to 20 ms. A frame has to be noted as what it is made of.

**Within one build it wins nothing.** The first of two passes builds the calls of a body alone, so the
second has nothing to take from it. A first pass that builds whole functions costs what the second saves.

## Std

Std's prebuilt objects need none of this. What is left of std are functions an object can't hold
(they take arrays, are generic or `async`): 760 of `http_hello`'s 2,649 compiled ones. Their questions
name nothing of a user's file, so a toolchain can bring a store of them, with several answers per
symbol, looked up after the program's own. That helps a first build too.

## Side by side

Lowering gives numbers in the order things are asked for: functions, layouts, types, externs,
statics, texts. A function's code holds these numbers, so functions can't be lowered on several
threads as they are. The store needs the same two things that would change this: code that names its
own *n*-th thing, numbered when the function is put into the program, and facts told into a list of the
function's own. After these: the answers about functions that call each other (`CIRCLES`) worked out
before a pass, the other kept answers in tables that many may read, and the frames of `async`
functions and closures, which a caller needs before it is lowered. It gives a first build speed; after
an edit too few functions are lowered for it to matter.

## Parts

Each lands by itself.

1. Recording made cheap (above), then measured again on an installed toolchain; frames noted as what
   they are made of. No change of behaviour. Begin in `record.rs` (`answer`, `Questions`) and `veltc` `std_cache/asked.rs`, which
   writes what was asked today.
2. The store, written and compared, nothing taken from it: over programs with an `any`, with
   overrides and with threads. Begin in `keep/unsay.rs` (what a question must be able to say) and
   `keep/again.rs` (`check_again`, which already asks every question of a pass once more).
3. Functions taken: glue and std first, which have no lines of the user's, then all. Begin at
   `Cx::build_now` and the queue in `module_state.rs` `drain`.
4. Lines relative to the function's start: `def` answers with a place today, so a line added above
   changes the answer of every function below it in the file.
5. The toolchain's store for std.
