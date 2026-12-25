//! The functions that may run code not known where they are called (`Program::runs_code`,
//! ownership/exclusive/runs_code.rs): what they do themselves, and through what they call.

mod common;

use common::programs::ok_src;
use velt_sema::hir::{Def, Program};

/// The names of the program's own functions in `runs_code` (std's left out).
fn runs(p: &Program) -> Vec<String> {
    let mut names: Vec<String> = p
        .runs_code
        .iter()
        .filter_map(|d| match p.def(*d) {
            Def::Fn(f) if !f.name.contains("::") && !f.name.contains('/') => Some(f.name.clone()),
            _ => None,
        })
        .collect();
    names.sort();
    names
}

#[test]
fn what_a_function_does_and_what_it_calls() {
    let p = ok_src(
        "class Box { a = 1; }
         function plain(b: Box): number { return b.a + 1; }
         function callsPlain(b: Box): number { return plain(b) * 2; }
         function shows<T>(q: T): string { return `${q}`; }
         function callsShows(b: Box): string { return shows(b); }
         function callsValue(f: () => void): void { f(); }
         async function waits(): Promise<number> { return await Promise.resolve(1); }
         function makesBox(): Box { return new Box(); }
         async function main() {
           const b = new Box();
           console.log(callsPlain(b), callsShows(b), makesBox().a);
           callsValue(() => {});
           await waits();
         }",
    );
    let r = runs(&p);
    for name in ["shows", "callsShows", "callsValue", "waits"] {
        assert!(r.contains(&name.to_string()), "`{name}` runs code: {r:?}");
    }
    for name in ["plain", "callsPlain", "makesBox"] {
        assert!(!r.contains(&name.to_string()), "`{name}` runs none: {r:?}");
    }
}
