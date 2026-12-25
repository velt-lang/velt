//! A type that can't be reduced: an error where code has it, none where a whole table asks.

use velt_sema::hir::{Def, DefId, TyId, TyKind};

use crate::lower::whole::Whole;
use crate::lower::Cx;
use crate::tests::std_src::check_src;

const SRC: &str = "type Item<T> = T extends (infer U)[] ? U : T;
type Held<T> = { it: Item<T> };
type Plain<T> = { it: T };
function first<T>(x: T, y: Item<T>, z: Held<T>, w: Plain<T>): Item<T> { return y; }
function main() { console.log(first([1], 2, { it: 2 }, { it: [1] })); }
";

/// The object type of one type parameter whose field `is` picks by its kind.
fn object_of(cx: &Cx, types: u32, is: impl Fn(&TyKind) -> bool) -> DefId {
    let all = (0..types).filter_map(|t| match cx.raw_kind(TyId(t)) {
        TyKind::Adt(d, args) if args.len() == 1 => Some(*d),
        _ => None,
    });
    let fits = |d: &DefId| match cx.hir.def(*d) {
        Def::Adt(a) => matches!(&a.fields[..], [f] if f.name == "it" && is(cx.raw_kind(f.ty))),
        _ => false,
    };
    all.into_iter().find(fits).expect("an object type")
}

#[test]
fn what_only_asks_makes_no_error_and_hides_none() {
    let hir = check_src(SRC);
    let types = hir.types.len() as u32;
    let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
    let op = (0..types).find_map(|t| match cx.raw_kind(TyId(t)) {
        TyKind::Op(op, args) if args.len() == 1 => Some(*op),
        _ => None,
    });
    let held = object_of(&cx, types, |k| matches!(k, TyKind::Op(..)));
    let plain = object_of(&cx, types, |k| matches!(k, TyKind::Param(_)));
    // At a type argument that sema never met.
    let symbol = cx.intern(TyKind::Symbol);
    let ty = cx.intern(TyKind::Op(op.expect("a deferred type"), vec![symbol]));
    let list = cx.intern(TyKind::Array(ty));
    let held = cx.intern(TyKind::Adt(held, vec![symbol]));
    for t in [ty, list, held] {
        cx.asking(|cx| cx.canon(t));
        assert!(cx.unreduced.is_empty(), "asking is no error");
    }
    // `()` stood for the field of `held`: another type that has it there is not that type.
    let unit = cx.intern(TyKind::Unit);
    let plain = cx.intern(TyKind::Adt(plain, vec![unit]));
    assert_eq!(cx.canon(plain), plain);
    cx.canon(list);
    assert_eq!(cx.unreduced, [ty], "the code that has it gets its error");
}
