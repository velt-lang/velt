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
  them;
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
(`hir::Program::std_noted`, `CountedSeed::is_start_of`), a `spawn` aside, which both programs have and a program
without one leaves out of its start. What a start has too much or lacks decides how many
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
