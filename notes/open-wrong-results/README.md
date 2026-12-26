# The open wrong results before 0.7.0

The 98 open sub-issues of #7384, #6782 and #6244, each run on `e4f1bb4b00` (batch 9's last commit),
Linux x86-64, debug and `--release`, beside Node 22.24. The compiler itself was a debug build.

- `programs/<issue>_<k>.velt` is the k-th TypeScript block of the issue. Files that begin with a letter are extra programs, for the issue's other rows and in more ordinary code.
- Debug and `--release` printed the same for every program but one: #7276 stops only in debug.
- For syntax Node 22 lacks (`using`, `throws`, interface defaults) the expected output is the issue's.
- "How ordinary" and "size" are judgements from reading, not measurements. S: under a day, M: a few days, L: more.
- "PR" is an open pull request that isn't in this commit. "None" means none was found among the open pull requests and the work under way. "Was mended by" is the pull request in this commit that names the issue.

| | issues |
|---|---:|
| 1. fixed on this commit | 22 |
| 1b. no longer silent: Node's result or a stop with a message | 3 |
| 2a. still wrong without a message, or a `catch` is passed, or a crash | 36 |
| 2b. still wrong with a message (26), or silent but very rare (5) | 31 |
| 2c. others: rare or cosmetic, sizes, not tried | 6 |

## Since then: main at 9c460a573d, 26 December

By the state of the issues and pull requests; the programs were run again only for section 1 (on `ca0874849d`, all right in debug and `--release`).

- **Section 1 is closed**, all 22 issues.
- **Closed too**, with batches 9 and 10: #6381, #6958, #6990, #7091, #7177, #7208, #7252, #7404, #7409, #7418.
- **66 issues of sections 1b, 2a, 2b and 2c are open.** With an open pull request: #5849 (#7235), #5909 (#6863), #6860 (#6907), #6861 (#7012), #6877 (#6988), #6938 (#7489), #6939 (#7086), #6956, #7094 and #7188 (#7502), #7276 (#7317, #7471), #7321 (#7444), #7326, #7360 and #7394 (#7487), #7424 (#7413), #7440 (#7495), #7446 (#7485), #7452 (#7468).
- **Of the list for 0.7.0** #6958, #7091, #7252 and #7418 are done. Open with a pull request: #6860, #6877, #7321, #7452. Open without one: #5794, #6553, #6973, #7055, #7103, #7243, #7310, #7362, #7376.
- #6956 was worse than its row says: a generic function with two kinds of thrown error did not compile at all, also for `e.message`. #7188 too: `class UiEvent extends Event { kind = "ui" }` was refused.
- #7029 and the `break` of #4121 are larger than their "S": the walk of #7029 may not load `Proxy`, and a loop that is left has no way yet to pass on what the generator's end throws. Take both as M.

## 1. Fixed on this commit

| issue | shown by | was mended by |
|---|---|---|
| #4186 | `h4186_own`, `h4186_iso`: as decided, a `catch` in the calling function takes them; the caller's is #7452 | |
| #6606 | `6606_1`, `h6606_simple` | #7298 |
| #6737 | `6737_1`, `6737_2` | |
| #7040, #7070 | `7040_1`, `7070_1`, `k7040_rows` | #7071 |
| #7052 | `7052_1`, `7052_2`, `h7052_*` | #7302, #7153 |
| #7092 | `7092_1`, `k7092_rows` | #7182 |
| #7145 | `7145_1`, `g7145_neighbours` | #7180 |
| #7155 | `7155_1`, `g7155_fields` | #7309 |
| #7157 | `7157_1`, `g7157_prim` | #7164 |
| #7170 | `7170_1` | #7164 |
| #7173 | `7173_1` (`base.go` four times, as decided) | #7225 |
| #7232 | `7232_1`; `7232_2` and `7232_3` are refused with a message that says why | #7248 |
| #7272 | `7272_1` | #7302 |
| #7291 | `7291_1` | #7368 |
| #7313 | `7313_1`: the message names a field or an object that can be written; its box about a parameter wasn't tried | #7339 |
| #7332 | `7332_1`, `h7332_rows`, `k7332_all` | #7334 |
| #7353 | `7353_1` | #7366 |
| #7356 | `7356_1`, `h7356_flat` (`flatMap` and `flat` too) | #7370 |
| #7371 | the issue's two packages: `velt check` passes, `velt run` prints `1` | #7389 |
| #7383 | `7383_1`, `k7383_narrow` | #7393 |
| #7402 | `7402_1`, `g7402_member` | #7403 |

### 1b. No longer silent

| issue | now |
|---|---|
| #6861 | its first two programs and `k6861_rows` are right; writing a value the object's own field can't hold throws a `TypeError` a `catch` takes (`k6861_null`). #7012 is open for the rest |
| #6990, #7177 | the program stops when it runs, with a message that names the variable; the issues ask for a compile error |

## 2a. Still wrong without a message, a passed `catch`, or a crash

In order of how ordinary the code is.

| issue | what a user sees | how ordinary | PR or branch | size |
|---|---|---|---|---|
| #7452 | **a `catch` is passed, the program ends**: any `TypeError` or `RangeError` of the language from a called function (`JSON.parse(text).user.name`, a missing record key, `x!`, an invalid date, an index past the end) | often | #7066's work | L |
| #7103 | the same for a missing record key, also in the `try`'s own function | often | none (#7452's cure may not cover it) | M |
| #6877 | an `any` at a type with an optional function, `Date` or `Map`: **writes are lost** (`{ label; onClick? }`) | often | #6988 | M |
| #7418 | `literal + any`: **the program crashes** (signal 11), or the compiler stops with an ICE (`event + id`, `u.kind + z`) | sometimes | #7427 | S |
| #7055 | options passed through a type that names fewer: **the field reads `undefined`**; no `any` needed | sometimes | `claude/kept-optional-fields`, analysis only | L |
| #7321 | an object stored in a field through `any`: **later writes are lost** | sometimes | #7444 | M |
| #7243 | a cast to a type with fewer fields: **all writes are lost** once one write in the program doesn't fit (`x.tag = null`) | sometimes | being finished, with #7283 | M |
| #6860 | `{ ...instance }` leaves out `private` fields; a rest leaves out a subclass's | sometimes | #6907 | M |
| #7252 | `Object.values` and `Object.entries` give an extra key **another field's value**, or leave it out (`g7252_num`: 1 for 6) | sometimes | #7314 | S |
| #7091 | a write into a record in a record seen through a cast is lost (`cfg[k]["port"] += 100`) | sometimes | #7416 | M |
| #6958 | **`velt fmt` changes the program**: `return (` + comment + JSX returns nothing | sometimes (JSX) | #7467 | S |
| #6973 | `<p {...record}>` loses **every** key, `<p {...at}>` those the type lacks; components are right now | sometimes (JSX) | none for the rest | M |
| #7310 | `{ ...(JSON.parse(s) as D) }` loses the keys `D` lacks; its other two forms are fixed | sometimes | none | S |
| #7376 | a worker's copy keeps the old value after a change through an alias, a callback, a loop or an `any`. New: also `cfg.v = 2` itself where `cfg` has a method (`k7376_method`) | sometimes (servers) | in work with #7343 | M |
| #7362 | `spawn(x.go())` through an interface or an overridden method works on a copy | sometimes | planned, not begun | M |
| #6553 | a value sent on a channel, then changed: the receiver has the old one. **Decided for 0.7.0** as a compile error | sometimes | none | M |
| #5794 | beside a `Proxy`, an object with an `as const` tag becomes the union's **first** member; the title's form is fixed | sometimes (signals make proxies) | none | M |
| #7404 | a spread loses an optional `any` field named earlier | hardly | #7411 | S |
| #7193 | a default runs before the later arguments: wrong order, sometimes a wrong value | hardly | none | M |
| #7189, #7420 | key order: an optional field set after an added key is listed before it | hardly | none | M |
| #7394 | `push` and `Object.defineProperty` change a frozen value held as `any` | hardly | none | M |
| #7085 | one `() => void throws never` in the program and another function's `catch` is passed | hardly | #7066's work | M |
| #7412 | what a proxy trap throws passes the `catch` that reads a member `Error` lacks | hardly | #7066's work may cover it | M |
| #1465 | a `valueOf()` that throws, through `any`, passes the `catch`; its other rows that I ran are right | hardly | none | S |
| #7446 | two tasks' closure: a thrown one is two, without a message (`g7446_plain`); the settled promise is right | hardly | `claude/closure-report-gaps` | M |
| #7219 | an arrow field given to `spawn`: its change is lost (`g7219_silent`); right programs stop (`7219_1`, `g7219_list`) | hardly | `claude/held-from-inside`, a start | L |
| #7326 | a function with a property that leads to itself, given to a task, **crashes** (signal 11) | hardly | none | S |
| #6381, #7414 | a write to a static field through `any` is lost; `hasOwn`, `ownKeys` and `for...in` leave statics out | hardly | #7442 (#6381) | S |
| #7283 | a method replaced through a cast is ignored | hardly | with #7243 | S |
| #7424 | a union's old tag is read after a write at another type, or a `delete` | hardly | none; #7413 doesn't cover these two | M |
| #7367 | `defineProperty` of an absent optional field leaves it writable and listed | hardly | none | S |
| #7320 | `String(z)` passes over a tag written to a record | hardly | none | S |
| #6955 | generated functions: a function argument arrives as **another value**; an ICE; two files with one generator refused | hardly (package authors) | none | M |
| #7275 | one form is left: one closure in two fields that alone holds the changing one (`7275_2`) | hardly | none | M |

## 2b. Still wrong, with a message

| issue | what a user sees | how ordinary | PR or branch | size |
|---|---|---|---|---|
| #6938 | a type guard to a union can't be narrowed again: **refused** (`isMsg(x) && x.kind === "a"`) | often | #7089 | S |
| #6939 | a parsed `unknown` cast to a type and written: right for flat types (`h6939_plain`), a `TypeError` with a nested or left-out member | sometimes | #7086 | M |
| #7360 | a subclass gives a function field again: refused once the program has a `try` | sometimes | none; an alias helps | S |
| #6987 | `extends Array`, class expressions, `bind` of an element, `const [a, b] = [1]` ends the program, `isNaN(object)`; `extends Map`, `<`, `+a` and the narrowed element are fixed | sometimes | part in `claude/same-shape-with-functions` | L |
| #7409 | a function read from a property is refused once any class has a method of its name | sometimes | #7448 | S |
| #7440 | an object method giving a `Promise<never>` is refused | sometimes | in work | S |
| #7300 | `.catch((e) => e.message)` on a callback's promise is refused in a library | sometimes | #7066's work | with #7066 |
| #7199 | a type argument isn't inferred from promises in an array of objects | sometimes | none | M |
| #7303 | `(s?.next ?? s)?.tags` ends the program | hardly | none | S |
| #7234 | cases 1 to 4 fixed; 5 (a `yield` between) ends the program past the `catch`, and so does a direct `return q.cur` after a call that cleared it (`g7234_plain`) | hardly | none | M |
| #7335 | an element the array can't hold ends the program inside a `try` | hardly | none | S |
| #5879 | writes arrive now, records too; an element put in through the cast (`ys.push({ m: 7 })`) ends the program | sometimes | none | M |
| #5849 | stores and `unshift` through a view of an array that holds a number stop | hardly | #7235 (part) | M |
| #4121 | its three programs are right; a `break` out of the loop still passes the `catch` (`n4_break`) | hardly | none | S |
| #7419 | ICE: `throws E \| V` with `V` possibly `undefined` | hardly | in work | M |
| #6956 | ICE: a caught `E extends Error` of two classes assigned to an `Error` | hardly | none | S |
| #7188 | a subclass of `Date` can't have a field `t` | hardly | none | S |
| #7276 | a right program stops, in debug only | hardly | #7317 | S |
| #6952 | `latin1`, `utf-16le` and `{ stream: true }` are refused; the errors are Node's now | hardly | none | M |
| #5909 | 17 of the 39 goldens I ran still differ beside a `Proxy`: 7 stop, 10 are refused, none silent. The arrays written at their length are right now | hardly | none | L |
| #6898, #7022 | proxies of maps: loops and patterns are Node's; some traps stop as unsupported | hardly | none | M |
| #6342 | `interface X extends Error` is refused, and the message says what to write. Decided: after 0.7.0 | sometimes | none | L |
| #4682 | `examples/apps/vindex` doesn't compile | our own example | none | S |
| #7214 | the package manager refuses `nativeThreads` and `threads`: its manifest reader still names neither (read, not run) | hardly | none | S |
| #7445 | a generated function by units with a global namespace is refused | hardly, not the default check | none | S |

Without a message, but so rare that they shouldn't hold anything; they are here and not in 2a:

| issue | what a user sees | PR or branch | size |
|---|---|---|---|
| #2791 | `(a, b?: unknown)` given a rest function counts one argument more. Decided: after 0.7.0 | none | L |
| #6516 | a record keeps a key `__proto__`; reads are right now | `claude/proto-record-write` | M |
| #7029 | `JSON.stringify` with a replacer over a proxy: another order | none | S |
| #7094 | `structuredClone` of a function more than 16 types deep | none | S |
| #7147 | `n1 === n2` of two module variables is false on a worker; the endless ring and the hang are fixed | none | M |

## 2c. Others

| issue | |
|---|---|
| #7197 | a `clone()` that writes a module variable: each worker gets another value (`7197_1`), with no JavaScript to compare with; hardly met |
| #7208 | both programs are fixed; a symbol key added through a cast prints as `Symbol(handlers)`, not `[Symbol(handlers)]` |
| #7329 | a subclass of `Map` whose overridden `set` reads an unset field in `super()` gets an empty text; hardly met |
| #7417 | size only: the one-line program is 493,632 bytes with a warmed cache and 415,232 without; the file program 507,584 and 374,272 (`--release`, stripped) |
| #7271, #7323 | the compiler's own comparison (still in the test's list), and a size on Windows (not tried here) |

## Which must be in 0.7.0

By the rule "a wrong value without a message, or a lost `catch`, in ordinary code":

1. **Have a pull request or are being finished:** #7452, #6877, #7418, #7321, #7243, #6860, #7252, #7091, #7376.
2. **Need somebody:** #7103, #7055, #6958, #6973, #7310, #6553, #7362, #5794.

I would add #6938: it is only refused, but guards over parsed messages are everyday TypeScript and #7089 exists. #7326 and the crash in #7418 are worth taking for being crashes. #6958 is the cheapest of the second list, and the only one where a tool of ours damages a user's source.

The largest risks to the date are #7452 (it hangs on one error type for every function) and #7055 (a layout change, not begun). If #7055 can't be ready, refusing the second conversion with a message, as a program that writes a field already gets, would end the silent part.

The rest can wait for after the release, with a note.

## Not covered

- Only the listed programs were run, not each row of each issue. The issues that are "fixed" had their own programs and the extra ones named in the table.
- macOS and Windows weren't tried.
- `JSON.parse` straight into a type drops the keys the type lacks (`n3_parse_typed`), also in `JSON.stringify` afterwards. It is the root of #7310's last form. Whether the documentation says so wasn't checked.
