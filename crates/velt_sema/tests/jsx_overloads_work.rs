//! Elements whose components have overloads, or props that are a union, in each other (#6455, #6456): each signature
//! is tried on the whole element, and every try checked the elements inside again, so twelve levels took two
//! minutes. What an element is found to be is remembered, as of a call (overload_any_work.rs).

mod common;

use common::programs::{load_src_at, repo_root};
use velt_sema::check_work;

const DEFAULT: &str = "// @jsxImportSource ./_jsx_test_provider\n";
const AUTOMATIC: &str = "// @jsxImportSource ./_jsx_react\n";

/// `n` of `<Box …>` in each other, with the attributes `of`. Its second signature, or member, takes them.
fn nested(provider: &str, n: usize, of: &str) -> String {
    let (element, plain) = match provider == AUTOMATIC {
        true => ("any", "<box></box>"),
        false => ("JSX.Element", "<p></p>"),
    };
    let nested = format!(
        "{}{plain}{}",
        format!("<Box {of}>").repeat(n),
        "</Box>".repeat(n)
    );
    format!(
        "{provider}type One = {{ a: number; by: (n: number) => number; children?: {element} }};
type Two = {{ b: string; by: (s: string) => string; children?: {element} }};
function Box(p: One): {element};
function Box(p: Two): {element};
function Box(p: any): {element} {{
  return {plain};
}}
function Any(p: One | Two): {element} {{
  return {plain};
}}
function main() {{
  const text = \"b\";
  const first = {nested};
  const second = {};
  console.log(first !== second);
}}
",
        nested.replace("Box", "Any")
    )
}

#[test]
fn elements_in_each_other_do_not_multiply_the_work() {
    let right = "b={text} by={(s) => s + text}";
    // None takes it: why each doesn't is asked once too.
    let wrong = "b={text} c={text} by={(s) => s + text}";
    for (provider, of, fits) in [
        (DEFAULT, right, true),
        (AUTOMATIC, right, true),
        (DEFAULT, wrong, false),
        (AUTOMATIC, wrong, false),
    ] {
        // Beside what the program without them takes.
        let (mut alone, mut before) = (None, None);
        for n in [0, 2, 4, 8, 16] {
            let at = repo_root().join("tests/golden/lang/main.velt");
            let loaded = load_src_at(&at, &nested(provider, n, of));
            let start = check_work().expr_checks;
            let (_, diags) = loaded.check();
            let work = check_work().expr_checks - start;
            let errors = diags.iter().any(|d| d.is_error());
            assert_eq!(errors, !fits && n > 0, "{}", loaded.render(&diags));
            let work = work - *alone.get_or_insert(work);
            // Twice the depth is about four times the work at most; stops at the first depth that isn't.
            if let Some(b) = before.filter(|b| *b > 0) {
                assert!(
                    work <= 5 * b,
                    "{provider}{of}: {n} levels {work} checks, {b} at half"
                );
            }
            before = Some(work);
        }
    }
}
