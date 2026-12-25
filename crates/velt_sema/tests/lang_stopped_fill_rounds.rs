//! A conversion that stops because a copy would lose a write (`Ctx::fills_stopped`), in a program
//! that also freezes objects: the check goes on from both in one more round, not in one each
//! (#5671). The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one
//! program: this file has one test.

mod common;

use common::programs::ok_src;

#[test]
fn a_stopped_fill_takes_no_round_of_its_own_beside_frozen_types() {
    let src = r#"
interface Row { n: number; tag?: string }
interface Table { rows: Row[]; name: string }
const frozen: any = Object.freeze({ z: 1 });
const o: any = { name: "a", rows: [{ n: 1, e: 0 }] };
function put(x: { z: number }): void { x.z = 2; }
const table = o as Table;
for (const row of table.rows) { row.n = 5; row.tag = "t"; }
put(frozen as { z: number });
console.log(JSON.stringify(o));
"#;
    let before = velt_sema::check_rounds();
    ok_src(src);
    // The first, and the one with the types that may be frozen and without the fill.
    assert_eq!(velt_sema::check_rounds() - before, 2);
}
