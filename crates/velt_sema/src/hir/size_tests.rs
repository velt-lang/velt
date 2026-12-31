//! The sizes of the nodes a checked program is made of, as velt_syntax's `ast/size_tests.rs` holds
//! those of its tree: an enum is as large as its largest variant, and a program holds hundreds of
//! thousands of them through lowering, `velt dev` between saves too.

use std::mem::{align_of, size_of};

use super::*;

#[test]
#[cfg(target_pointer_width = "64")]
fn nodes_are_no_larger_than_their_common_kinds_need() {
    let sizes = [
        ("Expr", size_of::<Expr>(), 72),
        ("Stmt", size_of::<Stmt>(), 96),
        ("Pat", size_of::<Pat>(), 56),
        ("Arm", size_of::<Arm>(), 136),
        ("LocalDef", size_of::<LocalDef>(), 48),
    ];
    let larger: Vec<_> = sizes.iter().filter(|(_, is, most)| is > most).collect();
    assert!(larger.is_empty(), "(node, bytes, at most): {larger:?}");
    assert_eq!(
        align_of::<Expr>(),
        8,
        "a literal's words are aligned to 8 bytes"
    );
}
