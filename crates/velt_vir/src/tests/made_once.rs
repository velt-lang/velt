//! A program with many function literals: what each may throw is noted once for each function made a
//! value (lower/can_throw/ `find_made`), without a look through those noted before it.

use crate::lower::MADE_COMPARED;

use super::lower_src;

/// `n` functions that each give `map` a literal of their own.
fn literals(n: usize) -> String {
    let mut s = String::from("type T = { a: number };\n");
    for i in 0..n {
        s += &format!(
            "function f{i}(t: T): number {{ return [t.a, {i}].map((x) => x * t.a).length; }}\n"
        );
    }
    let calls: Vec<String> = (0..n).map(|i| format!("f{i}(t)")).collect();
    s + &format!(
        "const t: T = {{ a: 1 }};\nconsole.log([{}].length);\n",
        calls.join(", ")
    )
}

#[test]
fn functions_made_values_are_not_compared_with_each_other() {
    let compared = |n: usize| {
        let program = literals(n);
        let before = MADE_COMPARED.get();
        lower_src(&program);
        MADE_COMPARED.get() - before
    };
    let (few, many) = (compared(50), compared(400));
    eprintln!("compared: {few} for 50 literals, {many} for 400");
    // A look through the others is 80,000 for 400 of them in each pass.
    assert!(many < few + 4_000, "{few} for 50 literals, {many} for 400");
}
