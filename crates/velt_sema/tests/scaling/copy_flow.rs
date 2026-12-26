//! The flow of object values (`copy_flow`) is worked out for the bodies a converted copy gets to
//! (#7066): it was for every body of the program, in programs without a copy too.

use super::common::programs::load_src;
use super::{check_work, counted_work, serial};

/// A program that shows values as `any`, with `n` functions that hand an object on, and with
/// `copy` a conversion by copy that two functions see.
fn program(n: usize, copy: bool) -> String {
    let one = |i: usize| {
        format!(
            "function pass{i}(p: {{ a: number; b: string }}) {{ const q = p; return q; }}\n\
             seen += typeof (pass{i}({{ a: {i}, b: \"x\" }}) as any) === \"object\" ? 1 : 0;\n"
        )
    };
    let all: String = (0..n).map(one).collect();
    let converted = "function narrow(w: { a: number; b: string; c: number }) {\n\
                       const n: { a: number; b: string } = w;\n  return look(n);\n}\n\
                     function look(n: { a: number; b: string }) { const d: any = n; return d.a; }\n\
                     seen += narrow({ a: 1, b: \"y\", c: 2 });\n";
    let converted = if copy { converted } else { "" };
    format!("let seen = 0;\n{all}{converted}console.log(seen);\n")
}

#[test]
fn only_bodies_a_copy_gets_to_are_followed() {
    let bodies = || [check_work().flow_bodies];
    let _serial = serial();
    let work = |n, copy| counted_work(&load_src(&program(n, copy)), &bodies)[0];
    assert_eq!(work(20, false), 0, "no copy, nothing to follow");
    let (few, many) = (work(20, true), work(80, true));
    eprintln!("{few} bodies of 20 functions followed, {many} of 80");
    assert!(few > 0, "the copy is not followed");
    assert_eq!(few, many, "functions the copy never gets to are followed");
}
