Programs for errors that are thrown and caught, or end the program, with what Node 22 prints (`x.node`).

- `cases/`: one `t("name", …)` a line, each with a catch of its own.
- `endings/`: programs that end with an error nobody takes. Node's exit code is 1 in all but `latecatch`, `handler`, `unhandled`.
- `no-catch/`: refused calls through an `any` in programs without a `try … catch`.

`using` isn't parsed by Node 22, so `u1`, `u2` and `using` have no output of its.

Differ from Node for other reasons: `a6` (the text of `new URL`'s error), `a10` (an error kept in a list or an object read through `any`), `a12` (what a conversion of an `any` to a number or a string says).

Wrong at f01d6dd0bb, right with an unused `try … catch` in the program: `gen`, `gen2`, `q5`, `thencb`, `settle2`, `q8brk`, `finmod`, `asyncun`, `q12e`, `q10.test`.

- `matrix/`: 31 operations that throw or refuse, by 7 places that take the error (`gen.py` writes them), none with a `try … catch`; `x.node` ends with Node's exit code.
