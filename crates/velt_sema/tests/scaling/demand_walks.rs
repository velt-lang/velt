//! What the search for the generated code a program needs reads (`generated::demand`): where a
//! method that a dynamic call may run needs some, every body is read with the types it mentions,
//! once for them and once for its interface calls. It was read without them first as well.

use super::common::programs::load_src;
use super::{check_work, counted_work, serial};

/// The bodies read for a program of `n` functions, with a method called through an interface
/// that parses its class's type, or with a function that does (`through`).
fn read(n: usize, through: bool) -> u64 {
    let fns: String = (0..n)
        .map(|i| format!("function f{i}(x: number): number {{ return x + {i}; }}\n"))
        .collect();
    let sum: String = (0..n).map(|i| format!(" + f{i}(1)")).collect();
    let parse = match through {
        true => {
            "interface Reader { read(s: string): boolean; }
class Of<T> implements Reader {
  read(s: string): boolean { const v = JSON.parse<T>(s); return JSON.stringify(v) == s; }
}
const readers: Reader[] = [new Of<P>(), new Of<{ b: string }>()];
function parsed(s: string): number { return readers.filter((r) => r.read(s)).length; }
"
        }
        false => "function parsed(s: string): number { return JSON.parse<P>(s).a; }\n",
    };
    let src = format!(
        "type P = {{ a: number }};\n{parse}{fns}function main() {{ console.log(parsed(\"{{}}\"){sum}); }}\n"
    );
    let [w] = counted_work(&load_src(&src), &|| [check_work().demand_bodies]);
    w
}

#[test]
fn a_body_is_read_once_for_the_generated_code_a_method_needs() {
    let _serial = serial();
    let (small, large) = (read(50, true), read(250, true));
    assert_eq!(large - small, 2 * 200, "{small} bodies, then {large}");
}

/// Without such a method the calls alone tell, and no other body is read.
#[test]
fn a_program_without_such_a_method_has_only_the_calls_read() {
    let _serial = serial();
    assert_eq!(read(50, false), read(250, false));
}
