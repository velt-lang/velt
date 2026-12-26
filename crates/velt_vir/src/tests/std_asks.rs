//! Whether code of std that notes its use is reached (`Cx::std_used`) is asked at every return and
//! every `async` entry of a program: a string is made only to keep the first "no" a function gets
//! (lower/late_answers.rs), not for each question.

use crate::lower::late_answers::STD_ASKS;

use super::std_src::check_src;

/// The questions and the strings made for them, of `n` functions that return calls of an `async`
/// function in `returns` places each.
fn asks(n: usize, returns: usize) -> [usize; 2] {
    let mut s = String::from("async function one(x: number): Promise<number> { return x; }\n");
    for i in 0..n {
        s += &format!("function f{i}(x: number): Promise<number> {{\n");
        for r in 0..returns {
            s += &format!("  if (x === {r}) return one(x + {r});\n");
        }
        s += "  return one(x);\n}\n";
        s += &format!("console.log(await f{i}(1));\n");
    }
    let hir = check_src(&s);
    STD_ASKS.set([0; 2]);
    let program = crate::lower(&hir);
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    STD_ASKS.get()
}

#[test]
fn a_question_makes_a_string_once_a_function() {
    let ([few, kept], [many, still]) = (asks(10, 1), asks(10, 9));
    // Eight more returns in ten functions ask that much more often.
    assert!(
        many >= few + 80,
        "{few} questions, {many} with more returns"
    );
    assert_eq!(kept, still, "strings made with 1 and with 9 returns");
}
