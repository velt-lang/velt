//! The public slice and a lookup inside velt_common must use the same storage.

use velt_common::std_hooks::{find, HOOKS};

#[test]
fn the_hook_table_is_shared_across_crates() {
    let row = &HOOKS[0];
    let found = find(row.qualified()).unwrap();
    assert!(std::ptr::eq(row, found));
}
