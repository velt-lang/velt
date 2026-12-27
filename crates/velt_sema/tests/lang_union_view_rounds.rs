//! A check that found views of a union's interface knows by its end which types may be frozen at run
//! time: one round begins with both (#7066). Before, the second was found again a round later.
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use common::programs::ok_src;

#[test]
fn a_union_view_and_a_frozen_type_take_one_round_together() {
    let src = include_str!("../../../tests/golden/lang/union_view_and_frozen.velt");
    let before = velt_sema::check_rounds();
    ok_src(src);
    assert_eq!(velt_sema::check_rounds() - before, 2);
}
