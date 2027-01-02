# The regular expression engine

Status: implemented. Issue: [#3317](https://github.com/velt-lang/velt/issues/3317).

## Summary

`RegExp`, regex literals and the string methods that take a regex (`match`, `matchAll`,
`replace`, `replaceAll`, `search`, `split`) are compiled and matched by Velt code in
`std/text/regex/`. A pattern is parsed with JavaScript's grammar into a tree, compiled into a
small program of instructions, and matched against the subject's own WTF-8 bytes. Matching takes
time linear in the subject whatever the pattern; in exchange lookaround and back references are
refused when the pattern is compiled.

What a program sees is JavaScript's: the match, the captures, named groups, `lastIndex`, the
`i m s u y g` flags, UTF-16 offsets, and V8's `SyntaxError` texts for a pattern that does not
parse.

## Motivation

A regex engine behind runtime calls is opaque to the compiler: a pattern is compiled by code
LLVM cannot see, every `test` crosses a call, and the subject's positions are translated at the
boundary. An engine in std is compiled with the program, so a search is inlined into its caller,
and everything the compiler learns to do well speeds up matching too.

An engine written for another language's regex flavour also matches another flavour. JavaScript
matches UTF-16 code units without the `u` flag, clears a group's captures on every iteration of
the quantifier around it, and ends an iteration that matched nothing. A translation of the
pattern into another flavour approximates these; an engine built for JavaScript has them.

## Design

### Rule: the engine is written in Velt

The parser, the compiler, the matchers, the Unicode tables and `replace` and `split` are Velt
code in `std/text/regex/`, on what every program has (strings, arrays, `velt/simd`). The runtime
contributes what every string operation uses: a string of a byte range and the string builder.

### The engine behind numbers and strings

`RegExp` reaches the engine through the functions of `std/text/regex/engine.velt` alone, whose
parameters and results are numbers and strings, so that one of std's prebuilt objects can hold it
([std objects](std-object.md)), in debug and in release builds. Every text `RegExp` makes comes from
there too: `source`, `flags`, a match's text and its groups, the pieces of a subject, and the parts
of a replacement, as places in it (`replacement.velt`). So the class imports none of the engine's
modules, and a program with a regular expression loads and compiles neither the pattern's compiler
nor the matchers. What a program can change stays with it: a replacement function is called, and
the `exec` and the `[Symbol.replace]` of a class that extends `RegExp` are, by code compiled with the
program. An open regex is the address of a block (`engine_block.velt`): a
lock, the number of calls, the compiled program, the tables of its automatons, and the number of its
groups. A copy shares the program, starts with the tables, and has a block of its own, a cache line
long: one block for all copies was slower with eight tasks (185 against 143 ms). The block is freed with the
regex (`cursor.velt`).

### A pattern that the program has as text is compiled once

A literal in a function makes a new `RegExp` each time it runs, as JavaScript asks: with a `lastIndex` of its own, and
never the same object. What is compiled is the same, so the engine keeps it (`kept.velt`): a table of the process, by
where the pattern and the flags are in the program's own text, gives the block. That holds for `/x/g`, for
`new RegExp("x", "g")`, and for a text handed on to `RegExp`; a pattern put together at run time is compiled by its
regex and freed with it.

- An entry is only added, by one compare-and-swap, and never changes or goes: a look reads it without a lock and
  counts nothing. Of two threads that compile a pattern at the same time one's block stays.
- The block says itself that it is kept: its regexes and their copies use it itself, and closing one leaves it. It
  has the `source`, the `flags` and their bits with it, so that making an object writes no text.
- The tables of its automatons are learned for all its regexes together, under the block's lock as for any block.
- The table has room for 4,096 patterns, far more than a program writes; beyond that a pattern is its regex's own. With
  the leak counters on nothing is kept.
- Each copy of the engine (std's prebuilt object, a program that compiles it in) has a table of its own.

### The text model

A string is WTF-8 (see [JavaScript string semantics](strings.md)), and the matchers read its
bytes where they are: no copy of the subject is made. A position is a byte offset.

- With the `u` (or `v`) flag a character is a code point: one sequence of 1 to 4 bytes. A lone
  surrogate is its 3-byte sequence, so `/\uD83D/u` matches a lone high surrogate and never half
  of a pair.
- Without it a character is a UTF-16 code unit. A pair, which a string stores as one 4-byte
  sequence, is two characters: the high surrogate at the sequence's first byte, one byte long,
  and the low surrogate at its second byte, three bytes long. So the position between the
  halves of a pair is the offset of the sequence's second byte. `/./`, `/[^a]/` and
  `/[\uDC00-\uDFFF]/` match half a pair there, and an empty match can fall between the halves,
  as in JavaScript.

The parser reads the pattern the same way: a supplementary character of a pattern without the
flag is its two surrogates, so `/😀+/` repeats the low one.

With the `u` flag the position between the halves exists for the search only: no character is
read there, but an assertion or an empty pattern can match (`/\B/u` matches inside `"😀"`),
because V8's search tries every code unit.

Offsets a program gives (`exec(s, from)`, `lastIndex`) and gets (`index`, `end`) are code
units. They are translated with the position cache every string method uses
(`std/lang/string/positions.velt`), so a loop of `exec` calls over one string stays linear. An
ASCII subject needs no translation.

### Parsing

`parse_pattern.velt` and `parse_escape.velt` are a recursive-descent parser of ECMAScript's
pattern grammar, with Annex B's leniency without the `u` flag (`\q` is `q`, `x{` is text, `\101`
is octal, `[\d-z]` holds a `-`) and its errors with it. The error texts are V8's (`Unterminated
group`, `Nothing to repeat`, `Invalid capture group name`, …), in a `RegExpError`, which is a
`SyntaxError`.

Three things JavaScript has are refused with an error that names them: lookaround (`(?=…)`,
`(?<!…)`) and back references (`\1`, `\k<name>`), which a matcher whose time is linear cannot
run, and the set syntax of classes under the `v` flag (a nested class, `--`, `&&`, `\q{…}`, a
property of strings such as `\p{RGI_Emoji}`). A pattern that JavaScript does not accept either
gets JavaScript's error, not the refusal: the pattern is read to its end first, so `(?=a` is
`Unterminated group` and `(?=a)\k<n>` is `Invalid named reference`. The `v` flag is otherwise
the `u` flag with its own rules for a class's characters: `( ) { } / | -` are escaped there, the
doubled punctuators (`!!`, `##`, `&&`, …) are errors, and `\&`, `\-`, `\!` and the like stand
for themselves. A `v` class is read by `parse_class_set.velt`, which checks its set syntax as V8
does before refusing it: one kind of operator per class, no range that ends in a class escape
or a nested class, no negated class that may match a string. A `\q{…}` of single characters is
matched (its characters are members); V8 leaves those characters as they are under `i`, where
the engine closes them over case like any other member. A group's name is a JavaScript identifier (`ID_Start`, `ID_Continue`). Groups
nest at most 250 deep.

A class is a `CharSet`: sorted ranges of characters. `\d \w \s` are JavaScript's. `\p{…}` reads
the generated tables of `unicode_tables.velt` (General_Category, Script, Script_Extensions and
the binary properties ECMAScript lists). With the `i` flag a set is closed over case when it is
parsed: every character that canonicalizes like one of its members is added (simple case folding
with `u`, `toUpperCase` of one code unit without). Matching then never folds case: a literal
`k` under `/iu` is the set of `k`, `K` and the Kelvin sign. `\P{…}` under `i` is the complement first and the
closing second with `u`, the other way round with `v`, as ECMAScript says.

They are 80 KB, and a program has them only when a pattern of its may ask for one: a pattern that names
a property, or one with the `i` flag and characters past ASCII. The check looks at the text of each
literal (velt_sema `regex_tables.rs`), takes any pattern it doesn't know for one that may, and notes the
fact that the readers wait for (`stdUsed("regexTables")`). White space has one case, so `\s` under `i`
asks for none.

A program that gives `RegExp` on as a class (`mk(RegExp)`) has them too, and one without them stops with a
message at a pattern that needs one.

The tables are generated by `scripts/gen-regex-tables.js` from Node's own regular expressions,
asked one code point at a time, so they are Node's by construction: the Node that generated
them (22.23, Unicode 17). An older Node knows fewer characters and scripts.

### A release module for WebAssembly has its patterns compiled

What compiles patterns is 48 KB of a module, compressed, as much as all the rest of a small one with a
regular expression. A release build for WebAssembly runs it itself: std's own compiler, as a program
(std/generate/patterns.velt) that is built once into the build cache by the machinery of the source generators
([source-generators.md](source-generators.md), veltc `generate/regex.rs`), so there is one parser and one
compiler of patterns, and what they give can't differ from what the module would have made.

- The check notes each pattern it knows with its text (velt_sema `regex_tables.rs`), and any other as one that
  needs the compiler (`stdUsed("regexText")`). With one of those the module compiles all of them, as elsewhere.
- The patterns of live code go to the program in one call, a few milliseconds a build. It gives the `Program` of
  each as text (`image_write.velt`), or what is wrong with it, all of them one string of the module
  (`regexImages()`, a constant of the lowering).
- Where they are together more than 256,000 characters, as large counts make them (`[a-z]{0,10000}`), the module
  compiles its patterns itself: it would be larger to send with them (veltc `driver/regex_images.rs`).
- `regexOpen` reads the program of its pattern from there (`image_read.velt`) in place of compiling it. What
  runs after that is the same.
- The first such build on a machine builds the program, in about a second, unless `velt cache warm --all` has: the
  module follows from its sources and the toolchain, not from what a cache holds. Where it can't be linked or
  started, the JIT runs it.

A debug build, and every native one, compiles its patterns when it runs.

### The program

`compiler.velt` turns the tree into instructions (`program.velt`), Thompson's construction: an
alternation is a split, a quantifier a loop of splits, a counted quantifier copies of its body.
Every instruction that reads text reads one character.

| Instruction | Meaning |
|---|---|
| `CHAR c`, `CLASS set` | one character |
| `SPAN set` | as many characters of `set` as there are: a greedy `[…]*` |
| `SPLIT a b` | go on at `a`; if that leads to no match, at `b` |
| `JUMP a` | go on at `a` |
| `SAVE n` | capture slot `n` is here |
| `CLEAR a b` | slots `a..b` are unset |
| `ASSERT kind` | `^ $ \b \B` hold here |
| `ENTER mark`, `NONEMPTY mark` | an optional iteration starts; it did not end where one could start |
| `MATCH` | the pattern matched |

Three of JavaScript's rules shape the program:

- **Captures do not outlive an iteration.** Each iteration of a quantifier past the first
  starts with a `CLEAR` of the groups in its body, so `/(?:(a)|b)*/` on `"ab"` leaves group 1
  unset.
- **An iteration past the least number matches something.** Where an iteration's body can
  match nothing (`(a*)*`, `(?:a?b??)*`, `(a?){1,2}`), `ENTER` marks where the iteration starts
  and `NONEMPTY` fails at its end when it is where it started. Every such quantifier has a mark
  of its own, so one inside another keeps its own start. A loop whose body always reads a
  character has neither instruction.
- **A choice is made again in every iteration.** A lazy body may match nothing now and
  something in the next iteration (`/(a*?)*/` on `"aa"` matches all of it), so a matcher may
  not conclude from having been at an instruction and a position that being there again leads
  nowhere while it is still inside that first visit. In a program with marks a state counts as
  tried only when everything after it has been (see the matchers).
- **`\b` under `/iu`** takes `ſ` and the Kelvin sign for word characters, which fold to `s` and
  `k`.

A character or a capture also says where the program goes on, so a matcher need not stop at
the jump that closes a loop.

A program has at most 400,000 instructions (`a{50000}` compiles); a pattern that needs more is
`Regular expression too large`.

A program that has no assertion gets two more things when it is compiled (`assemble.velt`):
the classes of characters it cannot tell apart, for the automaton, and the same pattern
compiled back to front, which reads a match from its end to its start. Every split whose two
ways can be told apart by the next ASCII character gets a hint (`hints.velt`): a table of which
way each character can start.

### Matching

Four matchers run the program, and a search gives the match JavaScript's backtracking would:
the leftmost one, and of those that start there the one the pattern prefers.

**The backtracker** (`backtrack.velt`) tries alternatives in order, depth first, with a stack of
pending alternatives and of capture slots to restore. At a split with a hint it looks at the
next character first: a way that cannot start with it is not remembered, so `(a|b)*c` is
matched without going back.

- *With a memory*, for a short subject: a bit per state (join instruction, position). It tries
  no state twice, so its time is bounded by the program's size times the subject's length. Only
  instructions a jump or a split leads to are states; the instructions between two are a
  straight line. In a program without marks a state is remembered when it is entered. In one
  with marks it is remembered when everything after it has been tried, by a frame on the stack
  that says so: a loop whose body matched nothing comes back to a state it is still in, and
  what that state can still do is JavaScript's next choice.
- *Without one*, for a program without marks: the same search, with nothing remembered. It is
  the fast path of every search. It counts its steps against a fuel of 32 per byte of the
  subject left; a search that needs more is one the pattern makes costly, and starts again with
  a matcher whose time is bounded.

**The Pike machine** (`pike.velt`): it reads the subject once, keeping every way the program
could be matching so far as a thread, in the pattern's order of preference. A list holds at
most one thread per instruction, so a step costs at most the program's size. Its closure
follows the same rule for marks as the backtracker's memory.

**The automaton** (`dfa.velt`), for a program without assertions other than `$` (without the
`m` flag): a deterministic automaton built while it runs. A state is the Pike machine's list of threads; the
state a class of characters leads to is worked out the first time it is needed, and after that
a character costs one table lookup, whatever the pattern. It says where the match ends, or that
there is none. The automaton of the reversed program, run backwards from there for the longest
match, says where it starts. An automaton holds at most 512 states; a search that needs more
gives up and goes to the matchers above, and is not kept. The automaton knows nothing of
groups. `$` is a thread that waits: a character ends it, and a state where one leads to a match
holds a match where the subject ends. The reversed program starts past its `$` only when the
match ends with the subject, and the groups of a program with `$` are read with the whole
subject after the match, so that `$` does not hold where the match ends before the subject
does.

**The search memory** (`search.velt`) holds what the matchers work in for one call: the
backtracker's arrays, the Pike machine's (`lists.velt`, made when it first runs) and the
automatons. A `RegExp` keeps what its automatons worked out from call to call, so they are
worked out once, not once per `test` or `exec`: as `DfaTables` (`dfa_tables.velt`), a value that
never changes, in the regex's block (above). A call's automaton reads those tables in place and
copies them only when it works out a new state or transition; a call that worked out more (it
counts the start states and transitions it has, so a transition to a state it had counts too)
puts its tables there. The block's lock is held only while a pointer and a count are read or
written, not during a search: calls on several threads read what is there, and the last to
finish keeps its tables. The block also counts the calls.

**Off the kept tables** (`quick.velt`): once a regex's earlier calls have worked out the states
a subject needs, a call needs neither a search memory nor an automaton. `test` and `exec` of a
program whose matches the backward automaton alone finds (those that end with the subject, and
those that end after a byte they have nowhere else, below) run it over the kept tables in
place, and the reader of groups reads the groups; a `test` of any other program with an
automaton runs the forward one so, from where the scan finds a match may start. A `test` stops
at the first match it sees. Where the tables lack a transition the run needs, the run reads a
byte past ASCII, or the reader stops, the call takes the whole way. The tables are loaded in
functions of their own: a function that loads a `shared` value from an `Atomic` is a section of
the epoch from its start to its end, which a call that the byte scan answers should not pay.
`test` and `exec` are called, not inlined: the search inlined into a caller's loop made the
caller's other code slower.

**The reader of groups** (`straight.velt`): when the automaton has found a match and the search
wants its groups, the program is run over the match with the hints alone, no stack and no
fuel. Where a split has no hint, or both ways can start with the next character, it stops, and
the backtracker reads the groups between the two ends the automaton found. It clears every slot
first: an attempt that stopped leaves none behind.

For a nonempty pattern with a first-byte scan, the same reader can also try the first
candidate before allocating search memory. This applies to programs the automaton can run
without marks, anchors, a required byte or a search on kept tables. Each split follows the
preferred path unless its first instruction requires an ASCII literal that is absent. Each
greedy span takes as much as it can. Success gives the first match and writes its captures
directly into the result block. A global search continues from each match's end. At the first
failure the reader discards the block and leaves the search to the usual matchers. It never
retries a failed path at successive candidates, so its extra work is bounded by one pass
for a fixed pattern.

The built-in `search` reads only the first offset and converts it to a UTF-16 index.
Non-sticky, non-global `match` reads the texts from the block. Neither needs an intermediate
`RegExpMatch`. Subclasses still go through their own `exec`.

**The one-pass reader** (`one_pass.velt`): a program whose every split has a hint, whose spans
never give back, whose characters are ASCII and which has no assertion but `$` and no marks
(`readsInOnePass`, decided at compile time) has one way to go from each position while the next
character is ASCII and decides each split. From a place where a match may start, the backtracker
without a memory first lets this reader try: it follows that one way with no stack, and a
character that does not fit means no match starts there, as every other way could not have
started with it. Where both ways of a split may start with the next character, or that
character is past ASCII, it says so and the backtracker takes the place. Its steps come out of
the same fuel, one per character read: such a program has no marks, so every loop reads one,
and that bounds its instructions too. `<[^>]*>`, `>.*\n|\n` and `(\w+)=(\d+);` are such
programs. `findAll` of such a program with a scan is the scan and this reader for each match;
only a place the reader cannot answer, or a search that spends its fuel, takes the whole way
(`find`).

`find.velt` chooses:

1. A pattern that is a few literal strings is found by the scan (below); no matcher runs.
2. A subject without the byte every match has (below) has no match.
3. The automaton first, when the program has one and the search memory has served a call before
   or holds an automaton already, from a subject of 32 bytes on; on a regex's first call, from
   256 bytes on.
4. Otherwise the backtracker without a memory, when the program has no marks, after the
   one-pass reader where the program has one. Over a subject of 256 bytes or more that has an
   automaton it gets 256 steps only, enough for a match that is near and short; then the
   automaton.
5. The automaton: one pass for `test`, a pass each way for a match's ends, then the reader of
   groups or the backtracker between the ends. When every match ends where the subject does
   (`$` without `m` on every way through the pattern), the forward pass is left out: the
   backward automaton, from the subject's end, finds the leftmost start, reading back only as
   far as a match can reach. When every match ends with a byte it has nowhere else (`;` of
   `(\w+)=(\d+);`) and the SIMD scan does not find where matches start, the forward pass is
   left out too: the backward automaton, from after each such byte in turn, says where the
   match that ends there starts. The first that has one is the leftmost match, as a match that
   starts further left would go over that byte, and it ends there. Each run back stops at the
   byte before, so the subject is read about twice at most.
6. Otherwise, or when the automaton gave up: the backtracker with a memory when its table is at
   most 4 KiB, else the Pike machine.

So every search is linear in the subject, and no pattern makes it exponential.

### Where a match may start

`literals.velt` reads from the tree what every match starts with, and `prefilter.velt` searches
for that before any matcher runs.

- **Literals.** When the pattern matches only a few strings and captures nothing (`cat|dog`,
  `gr[ae]y`, at most eight strings), no matcher runs at all: the search finds the strings.
  Otherwise the strings every match starts with are where the matchers are started.
- **Grams.** The strings are found by the bytes they have at up to four fixed offsets: sixteen
  positions a step, compared with SIMD against at most four byte tuples. The offsets are the
  ones whose tuples are fewest and rarest. A hit of a literal pattern is checked by comparing
  eight bytes of the subject, as one word, with each string's. On a CPU with AVX2
  (`Avx2.isSupported()`, checked once per scan), the scan takes thirty-two positions a step
  (`wide_avx2.velt`, a function gated on `avx2-x86`): each offset's 32 bytes compared with each
  tuple's and the lanes combined as one word of bits, and a last step over the last 32 places a
  match may start at (fewer than `minBytes` before the end), so nothing is left for a byte loop.
  A subject too short for one such step takes the sixteen-byte steps.
- **Case-folded letters.** A class that is an ASCII letter in both cases (`[vV]`, or `v`
  under `i`) is one letter of the strings, folded: `/value\d+/i` starts with `value`. At an
  offset whose letters are folded the scan ORs 0x20 into the subject's bytes before it compares
  them, which makes either case of a letter equal its lower case and nothing else equal a
  letter. A matcher checks what such a scan finds.
- A place where the tuples fit fewer bytes before the subject's end than the shortest string
  is no place a match starts (`valu` at the end of a line, for `value\d+`).
- **First byte.** Without such strings, the set of bytes a match can start with.
  When the set is one interval (as for `\d+`), the scan subtracts its lower bound from
  sixteen bytes at a time and compares the unsigned differences with the interval's size.
  A short tail can overlap bytes already ruled out.
- A pattern that starts with `^` (without `m`) is tried at the start only.
- `test` and `exec` look for the byte every match has (below) and scan for a start before they
  make a search memory: a subject the scan answers costs no more than the scan.
- **A byte every match has** (`required.velt`): of the ASCII bytes every match contains, the one
  least likely in text (`;` in `(\w+)=(\d+);`). A subject without it from the search's start
  on has no match; one byte scan per subject says so, and where it was found is kept for the
  next search of the same call.
- The automaton's scan from its start state is given up, for that automaton, when it skips
  fewer than 8 bytes a scan: reading those bytes costs less.

`matchAll`, `match` with `g` and `replace` with `g` find every match in one call (`findAll`), so
a literal pattern scans the subject once, and `replace` appends the text between two matches to
one buffer from the subject's own bytes, by their address (`pushText`, as is a
plain replacement's text), not through an array made per piece. The byte every match has is
looked for once per call there, not once per match: each search's own scan finds its place.
A function that takes the search memory and the subject together has the subject copied for
the call (the memory reaches a program's literals, which could be it), so the scans pass a hit
the memory's `found` and `floor`, not the memory. The replacement is read once per call into its parts
(text, a group, the text before or after the match), which are appended for each match.

On WebAssembly the scan by grams is `wide_few.velt` in place of `wide.velt` (`#regex`): three loops,
which compare each tuple's first and last byte, for eighteen, which were 34 KB of a module. Built without
SIMD, a compare of sixteen bytes is two of a word there.

### `lastIndex`

`lastIndex` is an `Atomic<f64>` in an object of the regex's own, so `exec` and `test` take a
receiver they may not change, like every other method. A regex copied to another task has its
own.

### A class that extends `RegExp`

JavaScript's `test`, `s.match`, `s.matchAll`, `s.replace`, `s.replaceAll`, `s.search` and
`s.split` find every match by calling the regex's `exec` (the specification's RegExpExec), which
a class that extends `RegExp` may declare. The searches above call no `exec`: they are for a
`RegExp` itself. Each of those methods (`regexp.velt`) and each hook of a string method
(`string_methods.velt`) asks `isExactClass`, a constant `true` in a program where no class
extends `RegExp`, which then compiles only the searches above. An object of a subclass takes the
specification's steps (`exec_calls.velt`): `exec` is called once per match and once more for the
end, with the `lastIndex` the steps leave, read and set in the regex's cursor, and what it
answers is what the method uses.

`s.split` and `s.matchAll` run on a copy of the regex in JavaScript (`new C(re, flags)`, with `C`
the regex's class and `y` added for `split`). Velt cannot construct the class of an object it
is given, so the regex plays the copy and gets its `lastIndex` back: `exec` sees the subject
and the `lastIndex` it would see on the copy, and during a `split` the built-in `exec` of that
regex matches exactly at `lastIndex` (a thread-local names the regex being split). The class's
constructor does not run again, and `exec` sees the regex's own fields.

A class's `exec` may throw, and what it throws reaches the caller of the string method as in
JavaScript: the functions on that path declare no `throws` clause of their own (`replaceWith`
and the replace hooks included, which also pass on what a replacer throws), so each throws what
the program's `exec` and replacer do. The regex that played a copy gets its `lastIndex` back on
that path too (`finally`), and stops being the regex a `split` runs on.

The methods JavaScript's string methods call on a regex (`[Symbol.match]`, `[Symbol.matchAll]`,
`[Symbol.replace]`, `[Symbol.search]`, `[Symbol.split]`) are not `RegExp`'s here: the string
methods go to std's hooks. A class that extends `RegExp` and declares one is refused where it
declares it (`collect/regexp_symbols.rs`), since no string method would call it.

Velt's own methods of a regex (`matches`, `matchAll`, `split`, `replaceAll` called by name)
search by themselves, for every class.

## Runtime cost

Instructions retired (cachegrind, x86-64) of the programs that guard the engine, against the
same programs matched by Rust's `regex` crate, which the engine replaced:

| Program | `regex` crate | std engine |
|---|---|---|
| `bench/benchmarks-game/regex-redux` on `fasta 100000` | 194.0 M | 116.8 M |
| `bench/regex/literal.velt` (compiles three patterns per iteration) | 88.6 G | 17.4 G |
| `bench/regex/units.velt` (code-unit patterns over pairs) | 13.7 G | 0.61 G |
| `long.velt` 0: `/(a+)+b/` fails | 3.67 M | 3.49 M |
| `long.velt` 1: `/(a+)+b/` matches | 18.12 M | 6.51 M |
| `long.velt` 2: `/.*.*.*=.*/` fails | 4.03 M | 2.83 M |
| `long.velt` 3: `/.*.*.*=.*/` matches | 13.92 M | 7.96 M |
| `long.velt` 4: `/([^,]*,)*x/` fails | 3.88 M | 3.54 M |
| `long.velt` 5: `/([^,]*,)*x/` matches | 26.29 M | 21.39 M |
| `long.velt` 6: `/(a\|b)*c/` fails | 3.67 M | 3.49 M |
| `long.velt` 7: `/(a\|b)*c/` matches | 12.79 M | 11.89 M |
| `lines.velt` 0: `/(\w+)=(\d+);/.test`, 320 B | 19.63 M | 19.98 M |
| `lines.velt` 1: `/(\w+), $/.exec`, 320 B | 25.32 M | 23.86 M |
| `lines.velt` 2: `/([^,]*,)*#/.test`, 320 B | 24.82 M | 19.74 M |
| `lines.velt` 3: `/value\d+/i.test`, near misses, 320 B | 20.77 M | 20.42 M |
| `lines.velt` 4: as 0, 250 B | 16.30 M | 16.54 M |
| `lines.velt` 5: as 1, 250 B | 21.91 M | 20.53 M |
| `lines.velt` 6: as 2, 250 B | 20.48 M | 16.30 M |
| `lines.velt` 7: as 3, 250 B | 17.30 M | 16.92 M |
| `lines.velt` 8: `replace(/(key)(\d)/g, "$2$1")`, one text | 90.49 M | 63.61 M |
| `lines.velt` 9: `/value\d+/i.test`, 50 lines of 12,800 B | 17.15 M | 16.78 M |

Compiling a pattern is the larger difference in the first three: it allocates a few small
arrays, where an automaton library builds tables. A pattern that is no literal is also compiled
back to front and gets its hints and classes then, about half of its compile time.
`bench/regex/long.velt` has patterns that are no literal over a subject of 100,000 characters,
each failing (`test`) and succeeding (`exec`); `bench/regex/lines.velt` the same kind of
patterns searched line by line, 2,000 lines of 320 or 250 bytes. Each row's number includes
starting the program and building its subject: about 2.7 M for `long`, 26.6 M and 21.4 M for
`lines`, so a `lines` row's matching is its number less that.

A `lines` row's number includes building its lines (18.5 M for the 320-byte rows, 15.2 M for
the 250-byte ones), from words made once, so that it costs the same on both sides: a number
formatted per word was inlined differently once the engine was linked in.

Rows 1 and 5 (`exec` of a pattern that ends in `$`, every line a match) read only the line's
last word, backwards, over the regex's kept tables, with no search memory made; rows 0 and 4
are a byte scan per line that finds no `;`.

The Pike machine is the slow matcher, tens of instructions per byte and thread. It runs when
the subject is too long for the backtracker's memory and the program has no automaton (it has
an assertion) or the automaton gave up, after the backtracker without a memory spent its fuel
or for a program it cannot run.

## Alternatives considered

**Backtracking alone, as V8 does.** It supports lookaround and back references, and it is the
simplest engine that is JavaScript's to the letter. Its time is exponential in the subject for
patterns such as `(a*)*b`, which a server that matches text it was sent cannot afford.

**No automaton.** The first version had the backtrackers and the Pike machine only. Patterns
with nested or adjacent loops over a long subject (`(a+)+b`, `.*.*=.*`) spent their fuel and
ran in the Pike machine, several times slower than the engine this one replaced. The automaton
costs a second compilation of such a pattern and two more files, and is why those rows are
below the old engine's.

**Translating the pattern for another engine.** The translation is where the differences from
JavaScript are: code units, captures in loops, empty iterations, the error texts.
