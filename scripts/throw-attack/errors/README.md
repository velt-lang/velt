# Programs about what a catch gets

Each program prints a line per case and must go on to `end`. All but `using/` run in Node 22 as they are
(`node --experimental-transform-types`, copied to a `.mts`), and Velt has to print the same.

- `*.velt`, and the same programs as `ts/*.ts`: getters and setters, generators, `finally`, promises, classes,
  thrown values of every type, `any`, places of an expression, callbacks of std, built-in errors, uncaught ones.
  Some use what Velt doesn't have and are refused.
- `values/`: the small ones. `t1` to `t24` throw one value each; `a*`, `g*` and `h*` are findings reduced.
- `using/`: a resource that throws when it is disposed. Node 22 can't read `using`: `<name>.want` has what they must print.
