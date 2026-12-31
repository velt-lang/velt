# The frame: types and stubs of the shared core and its targets

What the lanes compile against. A function whose body says `stub: lane …` is that lane's to write; all other code is meant to stay. `check.sh` holds the promises: a component made for a server can't stand in a page, a wrong prop or slot is refused, and one file reads the same for `velt` and `tsc`.

| Folder | Package | Code already in it |
|---|---|---|
| `reactive` | velvet/reactive | `cells.velt`: Signal, Computed, what `signal()` gives; `graph.velt`, `objects.velt`: stubs |
| `core` | velvet/core | component, Context, slots, inject, watch, views of a model; `useData`'s steps are stubs |
| `html` | velvet/web/html | types only: all elements of the HTML standard but the obsolete ones; `for_tsc.py` writes the same for the page |
| `server` | velvet/web/server | ServerOut without the writing |
| `web` | velvet/web | the types in Velt, and `browser/*.d.ts`, the same for the page's TypeScript |
| `native`, `phone` | | stand-ins for the examples: a window's context, and a phone's that adds to it |

**Waits for the compiler that writes JSX to an `Out`:** `core/src/jsx-runtime.velt` and `server/src/jsx-runtime.velt` are the types and the core's functions; the examples in Velt call components as functions for that reason. `examples/both/*.tsx` are checked by `tsc` alone today.

**`signal(…)`** takes literals, lists and plain values. An object of a class goes in as a field, `signal({ cart })` and `s.cart`; `examples/both/list.tsx` shows it. Neither checker refuses `signal(new Cart())`: tsc gives it the class's type, Velt a `Signal`.

**Tests that the graph's lane has to have:** the same value after an error is told to those who saw the error; an effect that writes through `trimmed()` doesn't run again by it.

**Known costs**, for the lanes, none of them in a type: `signal` taken from the context costs 200 instructions more a call than `new Signal` (a closure, and a way through `any` in `cells.velt`). `propsOf`, which turns `model={() => form.name}` into a `Model`, costs components without a model 156 (a cast that is checked at run time; the way without it is not found yet). A program that uses the merged `slots` pays about 140 more for each component. A struct can't extend another, so each target lists the 17 names of the context: one line each.

**A whole target by somebody else** is `examples/right/target.velt`: 45 lines for one that shows once. One that stays, takes input and has tags needs besides: a tree and its comparing (`../b/core/src/live.velt`, 250 lines, is one to begin with), a clock (one call), `follows` (one line), its tags' types and JSX runtime (about 60), its context (75, of which 60 are the core's names) and its input.
