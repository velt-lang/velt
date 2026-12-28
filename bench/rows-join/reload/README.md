# What a body edit changes of the whole-program rules: counts

`count.patch` (on 7e64613ec7) lets a reload compare, after each rule, every function's record and body
with those of the same function checked again unedited. `genedits.py` makes the edits, the test
`step0` (in the patch) runs them. `table.txt` has the counts, `edits/refused.tsv` the edits that were
refused before any rule ran, each with its function, kind and new lines: `std` "the edit reaches std
code the kept check did not check or load", `signature` "the edit changes what other code sees".

Read the shares with care: every kind of edit has the same weight, and one cause can be a whole kind.
Of the 154 `std` refusals 96 are the service's, all from an added `console.log` of a number or a boolean
(it printed only strings before); 80 of the 98 `signature` ones are a function's first `throw`.
