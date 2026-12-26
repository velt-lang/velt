# Stage 1 of the library piece: where it stands (26 Dec, 06:35Z)
1. Code: claude/piece-store-wip, on claude/closed-std 802f74c840 (base c9c7e32aa4). driver/piece.rs says what it is.
2. `velt cache warm` makes the table (VELT_PIECE_MAKE=1); a debug build takes with VELT_PIECE=1; VELT_PIECE_CHECK=1 compares. Off by default.
3. Proven in a dev compiler: 3,180 functions of http_hello and 1,576 of a small program compared, 0 differ. Another session runs all goldens.
4. Recorder in a release compiler: +0.55 % after claude/asked-cheap (contained here). Feature `asked` goes on in release compilers.
5. First release figures were without a gain: the gate asked `proxy_loaded`, which std's unit sets; mended. New figures are being made.
6. Decided: what the piece calls outside itself is the program's; members have no inlining; plain symbols; an archive with a member per function (right on ELF, COFF, Mach-O; one object isn't on COFF).
7. RECOUNT (05-06:50Z): stage 1 gives an estimated 40-60 ms on chat, not 120-200; 1b should hold the std cache's KEY per function, not code (warm-up compiles larger functions with LLVM, they never reach 1a's table). s734 decides. Was: 1b, declared functions (`declare_linked`, KeptVersion::linked) before the optimizer, so the grouped compile stage applies; look-up before the link that each callee is defined or taken.
8. Next: two checks (table without std's unit, builds with it, and the other way round), a line that says how many were taken or which question shut the gate.
9. Tests to write: g from std's cache and f from the piece: one g; an interface with one more implementor that holds a promise (5d0f69c026f).
10. Wanted for the decision: http_hello and chat after an edit, best, median, instructions, with and without; all goldens' differences counted.
11. END OF 26 DEC, 07:25Z. Decided: 1b not built, 1a can't ship; the TLS object went to cloud-f270cfa2, the A/B/C table to cloud-e75865a1. Kept build (a program's own store): chat -202 to -245 ms, http_hello -96 to -129, 0 differ in six checks (recount.md); next is start-counted, then both together, measured with store.py.
12. claude/asked-cheap and claude/verify-found are ready and not merged.
