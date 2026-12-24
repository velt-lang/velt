//! What a type can hold, asked for each pair of an object type converted to `any` and a type an
//! `any` is cast to (`velt_sema` `view_refusal.rs`, #5221): in a program that freezes an object,
//! neither may hold a frozen one. Walking each type once per pair it is in took a program of
//! thousands of types more than 15 minutes.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work};

/// `n` object types, each holding the one before, all of them converted to `any`, and `n` casts of
/// an `any` to types of their own that hold each other the same way.
fn casts(n: usize) -> String {
    let mut out = String::from("const frozen = Object.freeze({ z: 1 });\n");
    for i in 0..n {
        let (source, view) = match i {
            0 => ("string".to_string(), "string".to_string()),
            _ => (format!("S{}", i - 1), format!("V{}", i - 1)),
        };
        out += &format!(
            "interface S{i} {{ s{i}: number; in{i}: {source} | null; }}\n\
             interface V{i} {{ v{i}?: number; of{i}?: {view}; }}\n\
             function cast{i}(x: any): number {{\n  const v = x as V{i};\n  v.v{i} = {i};\n  \
             return v.v{i} ?? 0;\n}}\n"
        );
    }
    out += "function main() {\n  let sum = frozen.z;\n";
    for i in 0..n {
        out += &format!(
            "  const s{i}: S{i} = {{ s{i}: {i}, in{i}: null }};\n  sum += cast{i}(s{i});\n"
        );
    }
    out + "  console.log(sum);\n}\n"
}

#[test]
fn what_types_of_views_hold_is_looked_at_once() {
    let steps = || [check_work().held_types];
    let program = |n| load_src(&casts(n));
    assert_linear_counted(&[25, 50, 100], program, ["held_types"], steps, 1.5);
}

/// [`casts`] with each object given to a function's parameter without a cast, and an array of them
/// in a field (`velt_sema` `Ctx::given_pairs`, #5908).
fn given(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        let within = match i {
            0 => "string".to_string(),
            _ => format!("G{}", i - 1),
        };
        out += &format!(
            "interface G{i} {{ g{i}: number; in{i}?: {within}; rows{i}?: {within}[]; }}\n\
             function take{i}(x: G{i}): void {{ x.g{i} = {i}; }}\n"
        );
    }
    out += "function main() {\n";
    for i in 0..n {
        out += &format!(
            "  const o{i}: any = {{ g{i}: 0, more{i}: 1 }};\n  take{i}(o{i});\n  console.log(o{i}.g{i});\n"
        );
    }
    out + "}\n"
}

#[test]
fn what_types_given_without_a_cast_hold_is_looked_at_once() {
    let steps = || [check_work().held_types];
    let program = |n| load_src(&given(n));
    assert_linear_counted(&[25, 50, 100], program, ["held_types"], steps, 1.5);
}
