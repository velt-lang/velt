//! A generic async function awaits a promise held in a value of its type parameter, which rejects
//! with an `any` in a program whose calls through `any` throw. Only at an instance that can hold one
//! (`throws/held_params.rs`): elsewhere the function throws what it says, nothing more crosses to
//! another thread for it, and the program isn't checked again. The process-wide round counter
//! (`velt_sema::check_rounds`) counts, so this file has one test.

mod common;

use common::programs::ok_src;

const PROGRAM: &str = r#"
async function there<T>(work: () => T throws Error): Promise<T, Error> { return work(); }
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
main();
"#;

#[test]
fn only_an_instance_that_can_hold_a_promise_counts() {
    let rounds = |uses: &str| {
        let before = velt_sema::check_rounds();
        ok_src(&PROGRAM.replace("USE", uses));
        velt_sema::check_rounds() - before
    };
    for typed in [
        "console.log(await spawn(there<i64>(() => 8), { worker: 1 }));",
        "console.log(await through(1), await through(\"s\"));",
        "console.log(await new Box(1).get());",
    ] {
        assert_eq!(rounds(typed), 1, "{typed}");
    }
    for held in [
        "const p: any = fails(); console.log(await through(p));",
        "const p: any = fails(); console.log(await new Box<any>(p).get());",
        "const p: unknown = fails(); console.log(await id<unknown>(p));",
    ] {
        assert_eq!(rounds(held), 2, "{held}");
    }
}
