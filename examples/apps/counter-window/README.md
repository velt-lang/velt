# counter-window

A counter in a desktop window, on [packages/gui](../../../packages/gui): the window's title shows
the count; Up, Space or a click adds one, Down takes one away, Escape or the close button ends it.
Each change is handed to a task on another thread while the window keeps taking input.

```sh
velt run            # Linux, with an X server (DISPLAY set)
velt test           # the tests press keys through the X server: run them under Xvfb
xvfb-run velt test
```

Linux (X11) only for now: the package's macOS and Windows backends come later.
