# Packages compiled ahead

The first debug build of a program that uses a package has the package to check, to lower and to compile, and
std as the package uses it. `velt install`, `add` and `update` start `velt cache warm-packages
--background`, which does most of that before, in the user's build cache. It is the same for every package,
whoever wrote it: nothing in the compiler names one, and none ships with the toolchain.

## What is made

For each package the project depends on directly, whose contents are fixed (fetched, as all it depends on, or
one that may be in std's unit, vpm `PackageGraph::stored`), the compiler makes up a program from the package's
main module (`veltc` `driver/package_program.rs`): it calls each function the module exports, and each function
that one's calls take instead (`@variant`). Its build leaves

- the unit of std with the package ([build architecture](build-architecture.md)): a program that loads the
  same modules of its packages begins its check from it, and one that loads more takes it for a part of
  them (below);
- the code of each function, under the key of its lowered code (`driver/one_go.rs`);
- the counted types a first build starts lowering from (`driver/last_counted.rs`).

It calls the functions rather than naming them, as a function used as a value has its parameters passed another
way. An argument is a value of the type wanted, from a function that never returns; a callback is a closure, and
may fail where its type lets it, as most programs' do. A call with an error is left out of the program and
the rest made. The program is never run, and nothing of the package is: no generator, no native build. A
package with native code is left out.

There are two such programs: one of all functions, and one of the plainest variant of each. The first counts what
only TLS needs, say; lowering would ask for code of std that a plain server's check left out. So the start of a
package is there twice, and a program takes the first that names no part of std it doesn't use itself
(`hir::Program::std_noted`, `CountedSeed::is_start_of`). What a start has too much or lacks decides how many
passes there are and what is counted without need, never what a program does (`velt_vir`
`lower/boxing/seed/starter.rs`).

At most 64 functions of a package are called, variants among them.

## When

Detached, at the lowest priority, on half of the cores, one at a time for a build cache. It ends the piece it is at
as soon as a build or a check begins that somebody waits for, and begins it again after
(`velt_build_cache::at_work`). Not in CI (`$CI`), nor with `VELT_CACHE_WARM=off`, nor without the memory
or on a battery, as units (`driver/units_background.rs`). A marker says that a package was made, by its
contents, those of what it depends on, the project's `define`s and the compiler: another version is made anew, a failure isn't tried again.
A build that found no unit for its packages has them made after its unit.

`VELT_UNITS_SAY=1` tells what is done and why not. What is left in the cache goes as all in it does, by its size
limit; of units the last used stay (`driver/units_dir.rs`).

## A unit with a part of the packages

A program may load more than the unit on disk has: two entries of a package, or two packages. It takes the
unit with the most of its modules, and checks the others with its own (`velt_sema` `units/disk.rs`
`part`). The names at a unit's head only say where to look. The unit is the program's when its file has the
name that the key of *those modules as this program loaded them* gives: their code after the rewrites and
`define`s, what their imports lead to, and std. So it is what a check of them would make, as with a unit of all
of them. Then:

- no module in the unit imports one outside it (`at::first_unit`): there is no cycle through both;
- the modules left outside count as the program's wherever a program may change what the unit's code was checked
  with: what is asked before a unit is loaded (`disk::shaped_by_program`: interfaces added to, class names
  std looks up, symbol brands, global namespaces, keys written directly) and after the check
  (`units/fit.rs`). Then the packages are checked with the program, and the next check doesn't try;
- the top levels run in the order of the imports, which doesn't depend on the unit.

The unit with all of them is made in the background, and serves from then on.
