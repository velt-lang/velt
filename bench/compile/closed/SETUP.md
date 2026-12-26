# The A/B/C table (chat, http_hello after a one-line edit): how it was set up
Scripts beside this: ab.sh (runs, in turn), tab.py (the table), warm.sh (warms one), store.py (a program's own last build as the store). Paths in them are one machine's.
- A = 0.6.0: the released archive unpacked (bin/velt, its own lib, std, share), VELT_HOME a folder of its own, sources of tag v0.6.0 (bench/chat/velt, examples).
- B, C, ... = heads: `cargo build --release -p veltc --bin velt -p velt_support`, put into a package's layout: bin/veltc, lib/velt/lld (the bundled one), lib/libvelt_support.a, share/velt/warm, std. Each with a VELT_HOME of its own, VELT_COMPILER = that veltc, VELT_CLI = one velt-cli for all, VELT_NATIVE_FROM_SOURCE=1; no VELT_STD, no VELT_BUILD_CACHE.
- Warm each: `veltc cache warm`, again until it says it is warm (another warm-up may be running in the background). THE TRAP: a compiler warmed with another std path than it builds with finds no std object, and is a third slower without a word. Second trap: without the bundled lld the link differs.
- Edit one line (chat: line 116 of server.velt; http_hello: counter.add(1) -> (n)), a new number each build; build with --timings; one build before that isn't counted; 11 rounds, the compilers in turn; best and median. Look at `cached` in the first build's log: ~all functions but the edited one.
- Then instructions: valgrind --tool=callgrind on the same edit, twice.
Last table (median/best ms): chat A 853/814, B 6c68a607e1 1,470/1,402, C 74a98c2f24 1,322/1,220; http_hello 531 / 842 / 758 (medians).
