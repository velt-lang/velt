//! A function cast to a function type written without `throws`, when it throws what a typed
//! proxy's trap throws, gives its errors to the type the cast writes (#5684). Before, the cast
//! was refused and the program checked again from the start, twice (#5671).
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use common::programs::ok_src;

#[test]
fn a_cast_function_that_throws_starts_nothing_over() {
    let src = include_str!("../../../tests/golden/lang/fn_cast_proxy_throws.velt");
    let before = velt_sema::check_rounds();
    ok_src(src);
    assert_eq!(velt_sema::check_rounds() - before, 3);
}
