# Changes that a worker's copy misses (#5224, #7343, #7376)

- `gen.py <seed>` prints a program that installs a handler and changes an object: `// <way> <install> <scope> <when>` in its first line. `gen.py <seed> <way> <install> <local|module> <before|after|other|otherafter|inside>` prints that one. `before`, `other` and `otherafter` are right programs; `after` and `inside` are to be refused.
- `gen2.py` writes 48 ways a handler gets to an install into `p2/`, each with a change to its capture (`_chg`) and without (`_own`).
- The truth is the program in Node with one copy: replace `"velt/task"` by `"./shim.mjs"`. One that compiles and prints something else is a silent miss.
