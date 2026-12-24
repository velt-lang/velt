//! The type guards that the errors of a check ask for (`asked_guards`, #5621) are found by where
//! each value comes from, by name. A lookup that went through every function with a variable of
//! that name, for each name of each error, took 16 s for 1,600 functions with an error each.

use super::common::programs::load_src;
use super::{check_work, serial};

const TYPES: &str =
    "type F = { k: \"file\"; size: number };\ntype D = { k: \"dir\"; n: number };\n\
                     type E = F | D;\n";

/// `n` functions with the same variable names, in each of the shapes: with an error that no guard
/// solves beside one guard, with a guard each that an error asks for, the same as arrows inside
/// one call, and arrows inside one call with a condition each by a guard that a constant holds.
fn shapes(n: usize) -> [(&'static str, String); 4] {
    let each = |f: &dyn Fn(usize) -> String| (0..n).map(f).collect::<String>();
    let error = |i: usize| {
        format!("function f{i}(es: E[]): number {{ let t = 0; for (const e of es) {{ const n = e.title; t += n.length; }} return t; }}\n")
    };
    let body = "{ const fs = es.filter((e) => e.k === \"file\"); let t = 0; for (const f of fs) t += f.size; return t; }";
    [
        (
            "errors",
            format!(
                "{TYPES}function one(es: E[]): number {{ return es.filter((e) => e.k === \"file\").length; }}\n{}function main() {{ console.log(one([])); }}\n",
                each(&error)
            ),
        ),
        (
            "guards",
            format!(
                "{TYPES}{}function main() {{ console.log(1); }}\n",
                each(&|i| format!("function f{i}(es: E[]): number {body}\n"))
            ),
        ),
        (
            "one call",
            format!(
                "{TYPES}function all(fs: ((es: E[]) => number)[]): number {{ return fs.length; }}\nfunction main() {{ console.log(all([\n{}])); }}\n",
                each(&|_| format!("  (es: E[]): number => {body},\n"))
            ),
        ),
        (
            "conditions",
            format!(
                "{TYPES}const isF = (e: E): e is F => e.k === \"file\";\nfunction all(fs: ((e: E) => number)[]): number {{ return fs.length; }}\nfunction main() {{ console.log(all([\n{}])); }}\n",
                each(&|_| "  (e: E): number => (isF(e) ? e.size + 1 : 0),\n".to_string())
            ),
        ),
    ]
}

#[test]
fn guards_that_errors_ask_for_are_found_in_linear_work() {
    let _serial = serial();
    for shape in 0..shapes(1).len() {
        let work = |n: usize| {
            let (name, src) = &shapes(n)[shape];
            let loaded = load_src(src);
            let start = check_work().guard_flow_steps;
            let (program, diags) = loaded.check();
            assert_eq!(
                program.is_some(),
                *name != "errors",
                "{name}: {}",
                loaded.render(&diags)
            );
            (*name, check_work().guard_flow_steps - start)
        };
        let ((name, small), (_, large)) = (work(50), work(400));
        eprintln!("{name}: {small} steps at 50 functions, {large} at 400");
        assert!(small > 0, "{name}");
        assert!(
            large < small * 12,
            "{name}: {small} steps at 50, {large} at 400"
        );
    }
}
