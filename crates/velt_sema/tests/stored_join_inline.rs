//! A stored array of async calls joined right away (`const ps = [g(a), g(b)];` then
//! `await Promise.all(ps)`) is the join of the literal itself where that is Node's order
//! (body/stored_all.rs, #4098), and stays a join of the array everywhere else.

mod common;

use common::hir_walk::{calls, func};
use common::programs::ok_src;
use velt_sema::hir::{Callee, ExprKind, Intrinsic};

/// For each `Promise.all` in function `name`, in order: whether it joins an array literal.
fn literal_joins(src: &str, name: &str) -> Vec<bool> {
    let p = ok_src(src);
    calls(func(&p, name))
        .into_iter()
        .filter(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::PromiseAll)))
        .map(|(_, args)| matches!(args[0].kind, ExprKind::ArrayLit(_)))
        .collect()
}

const HEAD: &str = "
class Failed extends Error {}
function log(s: string): i64 { console.log(s); return 1; }
async function g(x: i64): Promise<i64> throws Failed {
  if (x < 0) { throw new Failed(\"no\"); }
  return x;
}
async function f(x: i64): Promise<i64> throws Failed {
  await Promise.resolve(0);
  return x;
}
class Conn {
  async [Symbol.asyncDispose](): Promise<void> {}
}
async function u(x: i64): Promise<i64> {
  await using c = new Conn();
  return x;
}
";

#[test]
fn a_stored_array_used_only_by_the_next_join_is_joined_as_the_literal() {
    let src = format!(
        "{HEAD}
async function main() {{
  const n = 2;
  const ps = [g(1), g(n)];
  const rs = await Promise.all(ps);
  console.log(rs.length);
  for (let i = 0; i < 2; i++) {{
    const ts = [g(i), g(i)];
    await Promise.all(ts);
  }}
  const neg = [g(-1), g(2)];
  await Promise.all(neg);
}}"
    );
    assert_eq!(literal_joins(&src, "main"), vec![true, true, true]);
}

#[test]
fn other_stored_arrays_stay_joins_of_the_array() {
    let src = format!(
        "{HEAD}
async function main() {{
  const a = [f(1), f(2)];
  await Promise.all(a);
  const b = [g(log(\"x\")), g(2)];
  await Promise.all(b);
  const c = [g(1), g(2)];
  await Promise.all(c);
  console.log(c.length);
  const d = [g(1), g(2)];
  console.log(\"between\");
  await Promise.all(d);
  const e = [u(1), u(2)];
  await Promise.all(e);
}}"
    );
    assert_eq!(
        literal_joins(&src, "main"),
        vec![false, false, false, false, false]
    );
}

#[test]
fn a_function_with_a_closure_keeps_its_stored_arrays() {
    let src = format!(
        "{HEAD}
async function main() {{
  let n = 1;
  const bump = () => {{ n += 1; }};
  bump();
  const ps = [g(n), g(n)];
  await Promise.all(ps);
}}"
    );
    assert_eq!(literal_joins(&src, "main"), vec![false]);
}
