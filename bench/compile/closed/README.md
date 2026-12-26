# Closed functions of std (WIP, not for a merge)

`functions.tsv`: std's functions that are neither generic nor async, as 67 programs recorded them (`VELT_ASKED`): in how
many programs, how many different codes among programs that agree on `unwind_pads`, how many signatures, and whether one
marked it as the program's own. `programs.txt`: the goldens; besides them `bench/chat/velt/server.velt`,
`examples/http_hello.velt`, `examples/todo_api.velt`.

Made with a compiler with debug assertions, `VELT_UNITS=off VELT_ASKED=<dir> VELT_ASKED_TEXTS=1 VELT_ASKED_NAME=<name>
velt build <program>`, then per symbol: the third column of `<dir>/<name>.asked` is its code, the fourth what it asked,
both texts under `<dir>/texts`. The first line of a code's text up to ` poll=` is its signature.
`scripts/asked.py <dir>` checks that the same answers gave the same code.
