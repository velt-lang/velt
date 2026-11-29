//! Module state reached through a generator (`module_state.rs`, #4046): a body that resumes a
//! generator may run any generator's body, so a `with` callback or an `@export` function that
//! resumes one is refused when some generator reaches module state, and the error names the path
//! through that generator. These pin the diagnostics, path text included, that the reach graph
//! gives whatever its shape.

mod common;

use common::programs::err_src;

/// The errors of `src` about module state, in order.
fn state_errors(src: &str) -> Vec<String> {
    let r = err_src(src);
    r.lines()
        .filter(|l| l.contains("may use module state"))
        .map(|l| l.trim().to_string())
        .collect()
}

#[test]
fn a_resumed_generator_reaching_module_state_refuses_the_callback() {
    let got = state_errors(
        r#"
let count = 0;
function* ticks(): Generator<number> {
  yield count;
}
function* calm(): Generator<number> {
  yield 1;
}
function* outer(): Generator<number> {
  yield* ticks();
}
function readsCount(): number {
  return count;
}
function* deep(): Generator<number> {
  yield readsCount();
}
function viaGen(): number {
  let t = 0;
  for (const x of outer()) t += x;
  return t;
}
function main() {
  const m = new Mutex<number>(0);
  const g = ticks();
  m.with((v) => {
    v = g.next().value ?? 0;
  });
  const c = calm();
  m.with((v) => {
    v = c.next().value ?? 0;
  });
  m.with((v) => {
    v = viaGen();
  });
  const d = deep();
  m.with((v) => {
    for (const x of d) v += x;
  });
  m.with((v) => {
    v = v + 1;
  });
  count++;
}
main();
"#,
    );
    // Any generator may run when one is resumed, so `calm`'s callback is refused too; the last
    // callback resumes none.
    let through = |via: &str| {
        format!("error: the function passed to `with` may use module state: it uses `count` (through {via})")
    };
    let want = [
        through("`Generator.[Symbol.dispose]` -> `deep` -> `readsCount`"),
        through("`Generator.[Symbol.dispose]` -> `deep` -> `readsCount`"),
        through("`viaGen` -> `deep` -> `readsCount`"),
        through("`Generator.[Symbol.dispose]` -> `deep` -> `readsCount`"),
    ];
    assert_eq!(got.len(), want.len(), "{got:#?}");
    for (g, w) in got.iter().zip(&want) {
        assert!(g.ends_with(w), "{g}\n  wanted: {w}");
    }
}

#[test]
fn a_chain_of_generators_reaching_module_state_refuses_a_callback_and_an_export() {
    let got = state_errors(
        r#"
import * as ffi from "velt/ffi";
let count = 0;
function* bottom(): Generator<number> {
  yield count;
}
function* mid(): Generator<number> {
  yield* bottom();
}
function* top(): Generator<number> {
  yield* mid();
}
@ffi.export("lib_tick")
function tick(): number {
  let t = 0;
  for (const x of top()) t += x;
  return t;
}
function main() {
  const m = new Mutex<number>(0);
  m.with((v) => {
    for (const x of top()) v += x;
  });
  count++;
}
main();
"#,
    );
    let want = [
        "error: the `@export` function `lib_tick` may use module state: it uses `count` (through `bottom`)",
        "error: the function passed to `with` may use module state: it uses `count` (through `bottom`)",
    ];
    assert_eq!(got.len(), want.len(), "{got:#?}");
    for (g, w) in got.iter().zip(want) {
        assert!(g.ends_with(w), "{g}\n  wanted: {w}");
    }
}
