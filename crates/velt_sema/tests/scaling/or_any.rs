//! Uses of `x || a` with an `any` `a` (#5458): each is made for a `T` and for another value, with
//! variables of its own, and tried. Copying the function's variables for each, or carrying what is
//! known of those of the uses before through each one's branches, is quadratic (1,600 uses took
//! 14 s).

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work};

/// A function with `n` times seven uses: of a `const` and of the expression itself, by operators,
/// a template, a property, methods and appends.
fn uses(n: usize) -> String {
    let mut out = String::from(
        "function use(s: string, n: number, t: any): void {\n  const v = s || t.nm;\n  \
         const m = n || t.n;\n  let sum = 0;\n  let out = \"\";\n",
    );
    for i in 0..n {
        out += &format!(
            "  sum += (s || t.nm).length * {i} + (m + {i}) + (v === \"a{i}\" ? 1 : 0);\n  \
             out += v;\n  out += `${{v}}{i}`;\n  \
             sum += (s || t.nm).slice({i}).length + v.indexOf(\"a{i}\");\n"
        );
    }
    out + "  console.log(sum, out);\n}\nfunction main() {\n  \
           use(\"\", 0, { nm: \"nm\", n: 2 });\n}\n"
}

#[test]
fn many_uses_of_an_any_fallback_grow_linearly() {
    let steps = || {
        let w = check_work();
        [w.expr_checks, w.trial_locals, w.move_branch_state]
    };
    let names = ["expr_checks", "trial_locals", "move_branch_state"];
    assert_linear_counted(&[20, 160], |n| load_src(&uses(n)), names, steps, 1.5);
}
