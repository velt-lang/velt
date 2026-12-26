//! A generic async function awaits a promise held in a value of its type parameter, which may reject.
//! Only where an instance can hold one (`throws/held_params.rs`): elsewhere the function has no test for
//! a promise, and throws what it says. The program isn't checked again to find out. The process-wide
//! round counter (`velt_sema::check_rounds`) counts, so this file has one test.

mod common;

use common::programs::ok_src;
use velt_sema::hir::Def;

const PROGRAM: &str = r#"
async function there<T>(work: () => T): Promise<T> { return work(); }
async function id<T>(v: T): Promise<T> { return v; }
async function through<T>(v: T): Promise<T> { return await id(v); }
class Box<T> {
  constructor(public v: T) {}
  async get(): Promise<T> { return this.v; }
}
async function fails(): Promise<number> { throw new RangeError("no"); }
const o: any = {
  text: (n: i64): string => { if (n > 1) { throw new RangeError("big"); } return "t"; },
};
async function main() {
  console.log(o.text(1));
  USE
}
"#;

#[test]
fn only_an_instance_that_can_hold_a_promise_counts() {
    // The rounds, and which of the program's functions test a value for a promise.
    let check = |uses: &str| {
        let before = velt_sema::check_rounds();
        let p = ok_src(&PROGRAM.replace("USE", uses));
        let mut test: Vec<String> = (p.defs.iter())
            .filter_map(|d| match d {
                Def::Fn(f) if !f.name.contains("std/") => Some(f),
                _ => None,
            })
            .filter(|f| format!("{:?}", f.body).contains("AnyIsPromise"))
            .map(|f| f.name.clone())
            .collect();
        test.sort();
        (velt_sema::check_rounds() - before, test)
    };
    for typed in [
        "console.log(await spawn(there<i64>(() => 8), { worker: 1 }));",
        "console.log(await through(1), await through(\"s\"));",
        "console.log(await new Box(1).get());",
    ] {
        assert_eq!(check(typed), (1, vec![]), "{typed}");
    }
    for (held, test) in [
        (
            "const p: any = fails(); console.log(await through(p));",
            vec!["id"],
        ),
        (
            "const p: any = fails(); console.log(await new Box<any>(p).get());",
            vec!["Box.get"],
        ),
        (
            "const p: unknown = fails(); console.log(await id<unknown>(p));",
            vec!["id"],
        ),
    ] {
        let test: Vec<String> = test.into_iter().map(String::from).collect();
        assert_eq!(check(held), (1, test), "{held}");
    }
}
