//! A call that passes a function value along with an object isn't one that may change the object
//! where the function takes only strings and numbers (`ownership::patch`, the callback rule): the
//! `for...of` over the object's array is accepted, and in one round. With a closure beside the call
//! that borrows the object, a refusal had the whole program checked again with it sharing.
//! The process-wide round counter (`velt_sema::check_rounds`) counts the program's rounds: this file has one
//! test.

mod common;

use common::programs::ok_src;

fn rounds(beside: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(&format!(
        "class Tree {{ names: string[] = [\"a\", \"b\"]; at(n: number): string {{ return this.names[n]; }} }}
class Check {{ readonly found: number[] = [0, 1]; readonly tree: Tree = new Tree(); }}
function scalar(tree: Tree, n: number, words: (t: string) => string): string {{ return words(tree.at(n)); }}
function printed(tree: Tree, n: number, words: (t: string) => string): string {{ {beside} return scalar(tree, n, words); }}
function one(n: number, check: Check): string {{ return printed(check.tree, n, (t) => t + t); }}
const check = new Check();
for (const f of check.found) {{ console.log(one(f, check)); }}
"
    ));
    velt_sema::check_rounds() - before
}

#[test]
fn a_callback_of_strings_costs_no_round() {
    assert_eq!(rounds(""), 1);
    assert_eq!(rounds("const first = () => tree.at(0);"), 1);
}
