# gui-tsx-poc

A proof of concept for #4903: components written in TSX on packages/gui, with signals, a keyed
list and handlers on the window's thread. The findings and the numbers are in [POC.md](POC.md).

```sh
velt run src/main.velt                     # Linux with an X server: a counter and a list
velt test tests/poc.test.velt              # under Xvfb
bench/rows.sh "$(command -v velt)" /tmp/rows  # the cost rows (valgrind, Xvfb)
```
