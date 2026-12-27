# Programs for std's unit

Generated programs, each built twice: checked whole, and by std's unit loaded from disk. The two must
print the same and refuse the same.

- `run.py <velt> <std> <seed> <n> <workers> [--release]`: programs over std's own classes (`gen.py`): a
  callback, an override, a getter or a `toJSON` changes what a body of std is reading.
- `runstd.py <velt> <std> <seed> <n> <workers> [--release]`: `genstd.py` writes a module of std (into a copy)
  whose classes read something, let an object go or call a method a program may override, and read on;
  the programs extend them. The classes the checker refuses in std are left out first.

`UNIT_PROGRAMS_DIR` is where they work (`target/unit-programs`); `VELT_ZIG` is passed on. `velt` needs
`libvelt_support.a` beside it. A debug `velt` runs them with the checking allocator. `UMODE=always` makes `run.py`
use the net as well. Both end with a line `ALL seed ...`; a program that differs has a line of its own.

What they are known to find: `runstd.py` with seed 2 and 195 classes differs in 15 programs by the unit of
dd7e513766 (ten hand a closure on through a private method, five drop an object that disposes) and in
none with #7685. One, `loop dropField`, stops both ways without #7701. `run.py` finds errors only the unit
reports (seed 200); it does not show these.

- `inherited.py <dir>`, `inherited_more.py <dir>` write 726 and 1,950 programs in which a method a class inherits lends
  a part of its object while the program changes it; `run_node.py <velt> <std> <dir> <workers> [--release]` runs them
  beside Node. dd7e513766 is wrong in 335 of the first 645 it accepts, #7717 in none.
- `cases.txt`: hand-written programs and the module of std they use, to cut out into files.
