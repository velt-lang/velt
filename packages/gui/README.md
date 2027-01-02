# velt/gui

`import { App, Window, Event, Key } from "velt/gui"`. Desktop windows, their input events, and an
event loop that hosts Velt's executor: while an app runs, GLFW's loop owns the process's first
thread (velt/task's `ForeignLoop`), and the executor's work runs there between its waits, so
timers, sockets and tasks go on while windows are open, and the program's code may await.

```ts ignore
// package.velt
allowNative: ["velt/gui"],
dependencies: { "velt/gui": { path: "../velt/packages/gui" } },
```

```ts ignore
import { App, Key } from "velt/gui";

async function main() {
  const clicks = await App.run(async (app) => {
    const win = app.openWindow({ title: "Count: 0", width: 320, height: 200 });
    let count = 0;
    for (;;) {
      const e = await win.next(); // the window's next event, in order
      if (e === null || e.kind === "close") {
        break;
      }
      if (e.kind === "key" && e.pressed && e.key === Key.Space) {
        count += 1;
        win.setTitle(`Count: ${count}`);
      }
    }
    return count;
  });
  console.log(`${clicks} presses`);
}
```

- **`App.run(body)`**, from any task, runs `body(app)` on the first thread and resolves with its
  result (or rethrows its error) once it returned and the app ended: every window closes, GLFW
  ends. The body is a task of its own: it returns its results rather than changing what it
  captured. `app.quit()` ends the app early; `app.handle()` gives a handle any task may hold to
  end it from another thread. One app runs at a time: `App.run` throws while
  another runs.
- **`app.openWindow({ title, width, height })`** opens a `Window`. Its methods may be called only
  on the first thread (the body, or a task spawned `{ on: firstThread }`); elsewhere they stop the
  program with a message.
- **`await win.next()`** gives the window's next `Event`, in order, waiting for one; null once
  the window closed. `win.poll()` never waits. An `Event` is told apart by `kind`: `key` (`key`,
  `pressed`, `repeat`, `mods`, `scancode`), `text` (one code point), `mouseMove`, `mouseButton`,
  `scroll`, `resize`, `focus`, `close` (the close button: the window stays open until the program
  closes it). Up to 1024 events wait per window; past that they are dropped and counted
  (`app.dropped`), except a close, which is never dropped.
- **Handlers may await**: while one does, the loop goes on, and the window's later events wait
  for it in order. Work for the UI from other tasks goes through
  `spawn(work(), { on: firstThread })`.
- `win.setTitle`, `win.title`, `win.width`, `win.height`, `win.open`, `win.close()`.

## Platforms

Linux on X11 only, for now: the package bundles GLFW 3.4 (`native/glfw`, zlib license) built for
X11, with the Xlib and X extension headers it includes (`native/x11`, MIT/X11 licenses). GLFW
loads libX11 and its extensions when it starts, so nothing is linked at build time, and a machine
without an X server fails `App.run` with GLFW's message. `native/vendor.sh` rebuilds both trees
from the upstream archives, checked against their SHA-256; its one change is to make the
`#include <X11/...>` lines relative, since a package's C sources are compiled with only the
package root as an include directory. macOS, Windows and Wayland come later behind the same API
(docs/internals/design/gui-package.md).

## Tests

`velt test` needs an X server: run it under Xvfb (`xvfb-run velt test`), as
`cargo test -p veltc --test packages` does. The tests send real X events to the windows
(`win.sendKeyForTest`, `win.sendCloseForTest`).
