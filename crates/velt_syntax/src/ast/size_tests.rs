//! The sizes of the nodes a tree is made of. A program holds hundreds of thousands of them, and an
//! enum is as large as its largest variant: one rare kind with its parts laid flat makes every
//! expression that large (an arrow function's types once made each number literal 272 bytes).

use std::mem::size_of;

use super::*;

/// What each may take on a 64-bit machine. A part that makes one larger goes behind a `Box` (or a
/// [`Few`], for a list), where the node kind that has it is rare; raising a number here costs every
/// program memory in `velt check`, in builds and all along `velt dev`.
#[test]
#[cfg(target_pointer_width = "64")]
fn nodes_are_no_larger_than_their_common_kinds_need() {
    let sizes = [
        ("Expr", size_of::<Expr>(), 80),
        ("Stmt", size_of::<Stmt>(), 104),
        ("TypeExpr", size_of::<TypeExpr>(), 80),
        ("Pattern", size_of::<Pattern>(), 88),
        ("VarDecl", size_of::<VarDecl>(), 208),
        ("Param", size_of::<Param>(), 184),
        ("ArrowParam", size_of::<ArrowParam>(), 72),
        ("ObjectProp", size_of::<ObjectProp>(), 120),
        ("JsxAttr", size_of::<JsxAttr>(), 208),
        ("JsxChild", size_of::<JsxChild>(), 112),
        ("FnSig", size_of::<FnSig>(), 248),
    ];
    assert_eq!(
        std::mem::align_of::<Expr>(),
        8,
        "a literal's words are aligned to 8 bytes"
    );
    let larger: Vec<_> = sizes.iter().filter(|(_, is, most)| is > most).collect();
    assert!(larger.is_empty(), "(node, bytes, at most): {larger:?}");
}
