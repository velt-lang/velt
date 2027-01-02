//! A view of a union that is converted to another union is a view of that one too, and so on: all are
//! known after one round. Before, each union on the way took a round of its own.
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use common::programs::ok_src;

#[test]
fn a_union_view_converted_twice_takes_one_round_more() {
    let src = include_str!("../../../tests/golden/lang/union_view_converted_twice.velt");
    let before = velt_sema::check_rounds();
    ok_src(src);
    assert_eq!(velt_sema::check_rounds() - before, 2);
}
