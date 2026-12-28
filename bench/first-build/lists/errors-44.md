# Errors that end a check: settled today, can be, can't be

From the `.err` files of the goldens on main e9372763c: 1,702 files, 4,937 errors, 1,265 different texts (names and numbers
taken out). Below the 50 most frequent, by how often they come and in how many files. Read in the code, nothing tried yet.
What takes an error away in a later round, by `rounds.rs`: calls through `any` that no longer throw, strict `catch`es, views of
unions and objects turned on or off, literals that keep a lost field or their literal types, held closures that share, error
sets that grow, generated code. "Settled" has to hold against each of these.

| n / files | Error | Today | Can it be settled |
|---|---|---|---|
| 353 / 171 | mismatched types | where a string, number or boolean meets another sort | also two classes neither of which extends the other, unguarded. Not: any, unions, functions, promises, records, error classes, literal types, two numbers |
| 117 / 40, 109 / 64 | this (async) closure modifies captured `_` | no | no while a held closure borrowed: the check is made again with it sharing (`analysis.rs`). Where none borrowed: to be looked at |
| 110 / 13 | the right-hand side may replace `_` | no | the same question |
| 98 / 49, 23 / 17 | stores / returns a part of a locked value | no | the same question |
| 82 / 20, 33 / 13, 31 / 19 | changes after the install on the workers; each worker its own copy | no | the same question |
| 58 / 17 | converts by passing only the first arguments | no | no: which functions are widened depends on what is held as `any` |
| 55 / 50, 41 / 16, 14 / 8, 13 / 3 | converts by copying its fields, and this program … | no | no: object views, turned on in a later round, take it away |
| 52 / 36 | no field `_` on type `_` | string, number, boolean; a class where no guard may narrow | an object type under the brief's a) to d) |
| 49 / 34 | cannot cast `_` as `_` | no | between a string, number or boolean and another sort, yes |
| 47 / 15, 30 / 15 | can be called on another thread and changes `_` | no | the same question as captured |
| 41 / 5, 19 / 7 | a function not written in the literal, a method may use `_` | no | no: found by what any code calls as a method, std's too |
| 37 / 12 | value of type `_` may be null | no | yes where no guard may narrow and the type is written; not of a record read or a call through `any` |
| 36 / 11 | the type `_` does not implement `_` | no | yes for a class (declarations). Not for an object type (a) to d)), nor where only `throws` differs |
| 32 / 16, 12 / 10 | cannot find `_` / type `_` in this scope | yes, but for a type behind a namespace (`ns.Name`) | that one too: declarations tell |
| 32 / 8 | starts a promise with the locked value | no | to be looked at |
| 30 / 4 | gpu: writes at another place | no | yes, its code has types of its own |
| 30 / 1, 11 / 11 | generic method overridden, needs dynamic dispatch | no | only where the class is converted to `any` in every round |
| 27 / 10, 25 / 11 | method has another signature than required / than the base's | no | yes where a parameter, the result or their number differs; not where only `throws` does |
| 27 / 10 | instantiating grows without end | no | yes |
| 25 / 7 | run-time decorators are not supported | no | yes, told by the source |
| 25 / 12, 20 / 19, 18 / 1 | closure changes `_` of captured `_` | no | the same question as captured |
| 23 / 17 | throws `_`, which its clause does not allow | no | no: error sets grow and shrink by round |
| 23 / 10 | does not satisfy the constraint | no | as "does not implement" |
| 23 / 4 | type `_` is not assignable to type `_` (literal types) | no | no: literals keep their types in a later round |
| 21 / 17 | overload signature not compatible with its implementation | no | yes |
| 21 / 11, 15 / 5 | circular import alias; type alias refers to itself | no | yes, told by the declarations |
| 20 / 6 | must return a value on every path | no | yes, unless a call that never returns is told by inference |
| 19 / 8, 15 / 4, 12 / 8 | is private / not accessible / protected | no | yes for a class where no guard may narrow |
| 18 / 7 | property 'add' does not exist (TypeScript's text) | no | as "no field" |
| 17 / 15 | async closure cannot capture the generator | no | the same question as captured |
| 16 / 13 | no method named `_` for type `_` | as "no field" | as "no field" |
| 16 / 6, 13 / 3 | cannot convert to or from JSON | no | yes for written types; not where an object's fields are found later |
| 16 / 1 | this function value can't be compared yet | no | to be looked at |
| 15 / 8 | cannot assign: readonly field | no | yes for a class or written type, unguarded |
| 15 / 6, 14 / 8, 15 / 4 | cannot use `_` here: this call may modify it | no | the same question as captured |
| 15 / 2 | a C pointer can't point at `_` | no | yes |
| 13 / 4 | the decorator's argument doesn't fit | no | as mismatched types |
| 13 / 4 | cannot be a `Map` key | no | yes |
| 13 / 4 | cannot move `_` out of its `using` declaration | no | yes |

What stands out: mistypings (wrong name, field, method, type, missing `return`, private) are reported while bodies are checked.
Nearly all the rest of the frequent texts come from the passes after the bodies (what a closure or a lock may do), and
hang on one question: did a held closure borrow in this round? If none did, no other round looks at them otherwise, as
far as I've read. By their wording (closures, locks, workers, `may modify`, `may replace`) these are 63 texts with
about 1,000 of the 4,937 errors; how many that answer would settle has to be tried. It isn't in the brief.
The goldens have the mistakes somebody wrote a test for, not those people make: for those the first group counts.

Not done: the count for part 2 (whose printed errors would change if the check ended after the first round). It needs a trial
in the compiler that goes on as today and compares; the brief wants the list first.
