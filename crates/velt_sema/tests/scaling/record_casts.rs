//! What a cast of a record to an object type misses of the writes to it (`velt_sema`
//! `record_cast_views`, #6114) is asked for each cast and each write. A program of 1,600 functions
//! that each fill a record and cast it took 88 seconds, and a chain of functions that return the
//! next one's record the square of its returns at each step.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work};

const TYPE: &str = "type P = { p: number; s?: string };\n";

/// `n` functions that each fill a record and cast it, and `n` that write to another.
fn filled(n: usize) -> String {
    let mut out = String::from(TYPE);
    for i in 0..n {
        out += &format!(
            "function fill{i}(): number {{\n  const r: Record<string, number> = {{}};\n  \
             r[\"p\"] = {i};\n  r[\"q\"] = 1;\n  const o = r as unknown as P;\n  o.p += 1;\n  \
             return o.p;\n}}\n\
             function other{i}(r: Record<string, number>): number {{\n  \
             const o = r as unknown as P;\n  r[\"b\"] = {i};\n  return o.p;\n}}\n"
        );
    }
    out + "function main() {\n  console.log(fill0(), other0({ p: 1 }));\n}\n"
}

#[test]
fn writes_to_records_are_looked_at_once() {
    let steps = || [check_work().record_order_steps];
    let program = |n| load_src(&filled(n));
    assert_linear_counted(&[25, 50, 100], program, ["record_order_steps"], steps, 1.5);
}

/// Eight functions that each return the next one's record in `n` places.
fn returned(n: usize) -> String {
    let mut out = String::from(TYPE);
    for i in 0..8 {
        let next = match i {
            7 => "{ p: 1 }".to_string(),
            _ => format!("give{}(x)", i + 1),
        };
        out += &format!("function give{i}(x: number): Record<string, number> {{\n");
        for j in 0..n {
            out += &format!("  if (x === {j}) return {next};\n");
        }
        out += &format!("  return {next};\n}}\n");
    }
    out + "function main() {\n  const o = give0(1) as unknown as P;\n  o.p = 3;\n  \
           const r = give0(2);\n  r[\"p\"] = 4;\n  console.log(o.p, r[\"p\"]);\n}\n"
}

#[test]
fn what_functions_return_is_followed_once() {
    let steps = || [check_work().record_order_steps];
    let program = |n| load_src(&returned(n));
    assert_linear_counted(&[5, 10, 20], program, ["record_order_steps"], steps, 1.5);
}
