Programs for #7820: what a `with` callback changes in a value it captured.

e3: `moved` prints 0 in 0.6.0 and batch 17 (debug and --release), Node prints 9; the three controls print 9 in both.
e2: alias, held, arr, any and call print 0 where 9 is right, iface 0 where 1 is right, param `0 0` where `1 1` is right; `inner` is right.
e1: what is stored in the locked value is a copy, as documented.
c1-c6, d1-d8: an `Atomic` or a `Mutex` in a `const`, a closure or an argument: refused, or the numbers Node gives.
