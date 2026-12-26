# What keeps a program's functions alive (WIP, not for a merge)

Run in this directory, with `chat-references.txt` (unpacked from `claude/library-piece-wip`, for the cost of a function)
beside the scripts. DIR has a debug build's `x.o`, `x.entry.o` and `x.std/` (`velt build … -o DIR/x`).

- `graph.py DIR` first: the references of the program's object and of std's cached objects (`DIR/graph.pkl`).
- `dead.py DIR`: what `velt_main` reaches with and without std's objects, and what nothing reaches.
- `tables.py DIR`: what is reached only through a table, by kind of slot.
- `families.py DIR`: per table and per family of glue, what it alone keeps.
- `groups.py DIR`: the same for parts of std, with the shortest chain from `velt_main` to each.
