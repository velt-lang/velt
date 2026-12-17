//! Views made by generic casts of typed values (`a as A & B`, #4984; `view_generic_casts.rs`):
//! the pairs a program's casts may make views of (`Program::object_views`).

mod common;

use common::programs::ok_src;

/// `both(a, b)` returns `a` cast to `A & B`; the caller gives it a `{ a }` and a `{ tag? }`.
const BOTH: &str =
    "function both<TMain, TSub extends object>(main: TMain, sub: TSub): TMain & TSub {
  return main as TMain & TSub;
}
type Tagged = { tag?: string };
";

fn pairs(src: &str) -> usize {
    ok_src(&format!("{BOTH}{src}")).object_views.pairs.len()
}

#[test]
fn a_program_that_only_reads_keeps_the_copy() {
    // Nothing writes or compares either type: a view's proxy would only cost.
    let n = pairs(
        "const p = both({ a: 1 }, {} as Tagged);
let s = 0;
for (let i = 0; i < 3; i++) {
  s += p.a;
  if (p.tag !== undefined) s += 1;
}
console.log(s, p.tag);
const dyn: any = { k: 3 };
console.log(dyn.k);",
    );
    assert_eq!(n, 0);
}

#[test]
fn a_write_through_the_result_makes_a_view() {
    let n = pairs(
        "const o = { a: 1 };
const p = both(o, {} as Tagged);
p.a = 5;
console.log(o.a, p.a);",
    );
    assert_eq!(n, 1);
}

#[test]
fn an_identity_test_makes_a_view() {
    let n = pairs(
        "const o = { a: 1 };
const p = both(o, {} as Tagged);
const q = o as unknown as { a: number; tag?: string };
console.log(p === q);",
    );
    assert!(n >= 1, "{n}");
}

#[test]
fn a_value_held_as_object_makes_a_view() {
    // `includes` compares the `object` values by identity.
    let n = pairs(
        "const o = { a: 1 };
const p = both(o, {} as Tagged);
const xs: object[] = [o];
console.log(xs.includes(p), p.a);",
    );
    assert_eq!(n, 1);
}

#[test]
fn a_spread_of_the_result_fills_its_own_object() {
    // `{ ...p }` sets the new object's `tag` after it is built: no write to a view.
    let n = pairs(
        "const o = { a: 1 };
const p = both(o, {} as Tagged);
p.a = 2;
console.log(JSON.stringify({ ...p }));
console.log(o.a);",
    );
    assert_eq!(n, 1);
}

#[test]
fn only_the_values_a_cast_is_given_pair_with_its_target() {
    // `{ a, z }` is held as `any` but never given to `both`: it is no source of the cast's view.
    let n = pairs(
        "const o = { a: 1 };
const p = both(o, {} as Tagged);
p.a = 5;
const other: any = { a: 2, z: 3 };
console.log(o.a, p.a, other.z);",
    );
    assert_eq!(n, 1);
}
