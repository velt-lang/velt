# A failed interface assertion on Linux x86-64

This is a measurement branch only. The last pass requires a single shape, ignores
debug information and assumes the generated failure path of this experiment.
Never turn it on for general builds. No ABI change.

Run `bash cast-rows.sh DIR` with ICOUNT and VELT_ZIG set to absolute paths.
Under DIR put in/w_casthot.velt, w_castslot.velt and w_anyslot.velt in the same
directory, and bench/any_subclass_calls.velt beside them. Each side has its own
compiler and matching release runtime and std. Compilers at opt-level 1, no LTO,
16 codegen units. Only cast3 enables VELT_TRIAL_CAST_TAIL. The checks use a
successful cast, a caught one, and an uncaught one at the end. Two variants of
the loop force the failed assertion of each method. Compare output, exact error
locations and exit status.

| Side | Commit | casthot CL, M instructions | LLVM, M |
|---|---|---:|---:|
| old | 9317237c2a | 1060.82 | 720.60 |
| new | 292177822f | 1440.82 | 940.60 |
| cast1, shared constructor that throws | 3dc64bd062 | 1400.82 | 940.60 |
| cast2, main reporter out of line too | 37a8e53af6 | 1400.82 | 940.60 |
| cast3, whole failure path shared | 878e0959fe | 1280.77 | 840.56 |

The last helper takes the result address, owned data and its table, message,
packed length and source location. It constructs the error, fills the location,
writes the tag and payload, then calls the drop as the original did. Both callers
return immediately. The frame on Cranelift goes from 112 bytes to 16. The vtable
and the result address both survive a call that shares the value, so the callee
still saves two registers. LLVM uses two saved registers and one alignment push.
All 20 million calls succeed. About 11 and 6 extra instructions per call remain.
A 3% instruction budget allows 1.59 and 1.08 respectively. Even a compare and
conditional jump for each error tag would exceed that. The old code stopped on
a failed cast and returned a word directly on success. A further improvement
would need to avoid checking a throwing result on each iteration. No timing
claim for these changes.
