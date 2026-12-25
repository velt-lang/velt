Programs whose check or run by units (`VELT_UNITS=2`, those in `packages/` with `VELT_UNITS_PACKAGES=1`) was compared with the whole-program one at 9b3c816ae7. `*.whole.txt` is right.

| program | command | |
|---|---|---|
| packages/r8 | check | DIFFERENT |
| packages/r8 | run | DIFFERENT |
| packages/r9 | check | DIFFERENT |
| packages/r9 | run | DIFFERENT |
| packages/r10 | check | DIFFERENT |
| packages/r10 | run | DIFFERENT |
| packages/r11 | run | same |
| packages/r12 | check | DIFFERENT |
| packages/r12 | run | DIFFERENT |
| packages/r13 | check | DIFFERENT |
| packages/r13 | run | DIFFERENT |
| packages/e3 | run | same |
| packages/s2 | run | DIFFERENT |
| packages/s4 | run | DIFFERENT |
| packages/t1 | run | DIFFERENT |
| packages/t2 | run | DIFFERENT |
| packages/t3 | run | DIFFERENT |
| packages/t4 | run | DIFFERENT |
| packages/t5 | run | DIFFERENT |
| packages/t6 | run | same |
| packages/t7 | run | same |
| packages/t8 | run | DIFFERENT |
| packages/t9 | run | DIFFERENT |
| packages/t10 | run | DIFFERENT |
| packages/t11 | run | same |
| packages/t12 | run | same |
| std/n1 | check | DIFFERENT |
| std/n4 | check | DIFFERENT |
| std/diag_std | check | DIFFERENT |
| std/a1 | check | DIFFERENT |

`r11`, `e3` are the same as they fall back to a whole-program build. The build keeps no unit of a program of `run` with another one.
