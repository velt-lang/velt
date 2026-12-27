# Functions whose mode depends on the order the functions are visited in

Only inside circles of calls. Counted over all goldens from std's unit, 4,850 goldens whole-program,
five large programs, `packages/` and sigx. Another order, callees still first. The counts are
occurrences in programs: it is the same few functions again and again.

| Function | Modes in one order | in the other | Programs |
|---|---|---|---|
| `std/io/streams/reader::ReadableStreamDefaultReader.read` | this BorrowMut | this Borrow | 101 |
| `std/io/streams/controller::…callPullIfNeeded::{closure#0}`, `{closure#1}` | parameter `mutable` | not | 10 |
| `twice::{closure#0}` (a golden's) | writes its parameter (`written`, `known`) | not | 1 |

What follows from `read` in its callers, one use of a place BorrowMut or Borrow: `BodyBytes.next`,
`uploadBody` (packages), `readBody` (vpm), `main::{closure#7}` (a golden).

Callers first (more than today's order can do) also: `AesGcm.sealInPlace` (4th parameter), `Box.map` (a golden's),
the generated `replaceJson`, `JsonValue.get`, `jsonValueEquals`, `jsonRevived`, `memberOf`, `replaceRead`.

## It lets one order of a program through and refuses the other

`order_accepted.velt` and `order_refused.velt` are one program; only the order of three functions differs.
`read` changes its parameter, so it is BorrowMut at first; once `step`, which keeps the value, is known, it is
Owned. `go`, visited in between, has taken BorrowMut from it into its own parameter, and nothing takes
that back; visited later it stays Borrow. `go(h, h, 2)` is then refused or not.
