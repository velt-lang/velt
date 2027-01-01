# Callback and cast measurements

This directory preserves the Linux inputs and measurements for #7832 and #8167.
It is an archive. Some inputs are negative examples, and some programs
deliberately reproduce incorrect output from earlier compilers.

From matched, run `python3 ../e30-summary.py core real sub abi` to
reproduce the comparison from the saved TSV files without building Velt.
Each row has 32 layouts and three timed turns per layout. A and C are
copies of the older program. B is the comparison build. D is the checked
read trial, or R the separate experimental LLVM return convention in the
abi files. The latter was never shipped.

The i7-visit programs compare discarded and observed results. The i7-k
timing scripts take local binaries and expected output files from the
directories they name below D. Use a disposable working directory on
Linux. These scripts assume particular CPU numbers, toolchains and build
layouts. They are historical probes and are outside the test suite.

The independent file read probe takes only a standard library directory.
Run `python3 -B std-key-reads.py /path/to/std` with identical LF sources
on each machine. It measures file access without a compiler or cache flush.
