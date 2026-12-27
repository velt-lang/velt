# Generators

Not for merging. Each `<script>.py <seed> <n>` writes programs to `g/`; the compare scripts run them on several compilers and in Node 22 (their paths at the top are of one machine).

- `params.py`: an object taken apart in the parameter list, with a function beside a string
- `rows.py`: rows of a module constant taken apart in loops, then read again
- `captured_then_changed.py`: an object that a stored closure captured, changed afterwards
- `one_value.py`: one value with a function in it taken apart per program, in a program that hands a closure to an async function
