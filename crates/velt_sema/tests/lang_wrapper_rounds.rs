//! A set that the call storing it makes (`m.set(k, (set = new Set()))`), in a program with a
//! wrapper cast to the type of the function it wraps (`throws::wrappers`, #6528) and an error
//! through `any`, takes no further check of the program: std's constructors give back no wrapper, so
//! the set's type is the one it is stored as. Each program is checked on its own, so the
//! process-wide round counter (`velt_sema::check_rounds`) counts its rounds: this file has one test.

mod common;

use common::programs::ok_src;

/// A limiter whose own error a `catch` takes, and a throwing function called through `any`.
const WRAPPER: &str = r#"
function limited<T extends (...a: any[]) => any>(f: T): T {
  let n = 0;
  return ((...a: any[]) => {
    if (++n > 1) {
      throw new RangeError("limit");
    }
    return f(...a);
  }) as T;
}
const g = limited((n: number) => n);
try {
  console.log(g(1), g(2));
} catch (e) {
  console.log(String(e));
}
"#;

/// The listeners of sigx's async cells.
const LISTENERS: &str = r#"
const listeners = new Map<string, Set<(on: boolean) => void>>();
function listen(key: string, run: (on: boolean) => void): void {
  let set = listeners.get(key);
  if (!set) listeners.set(key, (set = new Set()));
  set.add(run);
}
listen("a", (on) => console.log("first", on));
for (const set of listeners.values()) {
  for (const run of set) {
    run(true);
  }
}
"#;

fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    velt_sema::check_rounds() - before
}

#[test]
fn a_set_made_where_it_is_stored_takes_no_further_check() {
    let alone = rounds(WRAPPER);
    // Fewer are none: the wrapper alone is checked again for code it is found to use at the end, which
    // the listeners use too, at a place where it is known at once.
    for both in [
        format!("{LISTENERS}{WRAPPER}"),
        format!("{WRAPPER}{LISTENERS}"),
    ] {
        let took = rounds(&both);
        assert!(took <= alone, "{took} checks, {alone} alone:\n{both}");
    }
}
