//! A type that can't be reduced: an error where code has it, none where a whole table asks.

use velt_sema::hir::{TyId, TyKind};

use crate::lower::whole::Whole;
use crate::lower::Cx;
use crate::tests::std_src::check_src;

#[test]
fn what_only_asks_makes_no_error_and_hides_none() {
    let hir = check_src(
        "type Item<T> = T extends (infer U)[] ? U : T;
function first<T>(x: T[], y: Item<T>): Item<T> { return y; }
function main() { console.log(first([1], 2)); }
",
    );
    let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
    let op = (0..hir.types.len() as u32).find_map(|t| match cx.raw_kind(TyId(t)) {
        TyKind::Op(op, args) if args.len() == 1 => Some(op.clone()),
        _ => None,
    });
    // At a type argument that sema never met.
    let symbol = cx.intern(TyKind::Symbol);
    let ty = cx.intern(TyKind::Op(op.expect("a deferred type"), vec![symbol]));
    let list = cx.intern(TyKind::Array(ty));
    for t in [ty, list] {
        cx.asking(|cx| cx.canon(t));
        assert!(cx.unreduced.is_empty(), "asking is no error");
    }
    cx.canon(list);
    assert_eq!(cx.unreduced, [ty], "the code that has it gets its error");
}
