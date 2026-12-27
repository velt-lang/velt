//! The closures a function value may hold, in a seed (lower/boxing/seed/traced.rs).

use super::lower;

/// Closures with parameters, a generic one, and one a function returns, in a program with the cycle
/// collector: which of them a function value may hold is in the seed.
const HANDLERS: &str = "class Row {
  next: Row | null = null;
  changed: ((n: number, done: () => void) => string) | null = null;
}
function same<T>(x: T): () => T { return () => x; }
function main() {
  const r = new Row();
  const s = r;
  r.next = r;
  r.changed = (n, done) => { done(); return `${n} ${s.next === s}`; };
  const get = same(r);
  const text = same([\"a\"]);
  console.log(get() === s, text().length, r.changed(1, () => { s.next = null; }));
}
";

#[test]
fn a_seed_names_the_closures_a_function_value_may_hold() {
    let (cold, seed, _) = lower(HANDLERS, None);
    let (warm, again, passes) = lower(HANDLERS, Some(&seed));
    assert_eq!(passes, 1, "the seed says all the program needs");
    assert_eq!(again, seed);
    assert!(warm == cold, "the same program with and without the seed");
}
