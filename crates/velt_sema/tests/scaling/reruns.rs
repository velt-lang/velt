//! Whether a closure may be called again while it runs is told from the bodies it reaches
//! (`ownership::exclusive::reentrant`). Many closures reach the same functions: each body is read
//! once, not once for every closure (#7066).

use super::common::programs::load_src;
use super::{check_work, counted_work, serial};

/// How many functions the closures have in common.
const SHARED: usize = 30;

/// `n` closures that each change an array of their own and call the first of a chain of `SHARED`
/// functions, whose last runs a function value.
fn program(n: usize) -> String {
    let link = |i: usize| match i + 1 {
        SHARED => format!("function link{i}(s: string): number {{ return heard(s); }}\n"),
        next => format!("function link{i}(s: string): number {{ return link{next}(s) + 1; }}\n"),
    };
    let one = |i: usize| {
        format!(
            "function make{i}(): () => void {{\n  let own = [{i}];\n  \
             return () => {{ own = [own.length + link0(\"x\")]; }};\n}}\n\
             hooks.push(make{i}());\n"
        )
    };
    let links: String = (0..SHARED).map(link).collect();
    let all: String = (0..n).map(one).collect();
    format!(
        "let total = 0;\n\
         let heard: (s: string) => number = (s) => {{ total += s.length; return total; }};\n\
         const hooks: (() => void)[] = [];\n{links}{all}\
         for (const h of hooks) {{ h(); }}\n\
         heard = (s) => s.length;\nconsole.log(total);\n"
    )
}

#[test]
fn a_body_many_closures_reach_is_read_once() {
    let bodies = || [check_work().rerun_bodies];
    let _serial = serial();
    let work = |n| counted_work(&load_src(&program(n)), &bodies)[0];
    let (few, many) = (work(10), work(40));
    eprintln!("{few} bodies read for 10 closures, {many} for 40");
    assert!(few > SHARED as u64, "the closures' calls are not followed");
    // A closure more is its own body more (a round more may read it again).
    assert!(
        many - few <= 3 * 30,
        "the functions the closures share are read for every closure: {few} bodies, then {many}"
    );
}
