//! A type that can't be reduced: an error where code has it, none where a whole table asks.

use velt_sema::hir::{AdtKind, Def, DefId, TyId, TyKind};

use crate::lower::whole::Whole;
use crate::lower::Cx;
use crate::tests::std_src::check_src;

const SRC: &str = "type Item<T> = T extends (infer U)[] ? U : T;
type Held<T> = { it: Item<T> };
type Plain<T> = { it: T };
function first<T>(x: T, y: Item<T>, z: Held<T>, w: Plain<T>): Item<T> { return y; }
function main() { console.log(first([1], 2, { it: 2 }, { it: [1] })); }
";

/// The context of `hir`, and the deferred type `Item<symbol>` there, at a type argument that sema never met.
fn cx_of(hir: &velt_sema::hir::Program) -> (Cx<'_>, TyId, TyId) {
    let types = hir.types.len() as u32;
    let mut cx = Cx::new(Whole::new(hir), hir.types.clone(), Default::default());
    let op = (0..types).find_map(|t| match cx.raw_kind(TyId(t)) {
        TyKind::Op(op, args) if args.len() == 1 => Some(*op),
        _ => None,
    });
    let symbol = cx.intern(TyKind::Symbol);
    let bad = cx.intern(TyKind::Op(op.expect("a deferred type"), vec![symbol]));
    (cx, symbol, bad)
}

/// The generic object type of `hir` with the fields `names`, at `of`.
fn object_with(cx: &mut Cx<'_>, names: &[&str], of: TyId) -> TyId {
    let hir = cx.hir;
    let fits = |d: DefId| match hir.def(d) {
        Def::Adt(a) if a.kind == AdtKind::Anon => a
            .fields
            .iter()
            .map(|f| f.name.as_str())
            .eq(names.iter().copied()),
        _ => false,
    };
    let generic = (0..cx.types.len() as u32).find_map(|t| match cx.raw_kind(TyId(t)) {
        TyKind::Adt(d, args) if args.len() == 1 && fits(*d) => Some(*d),
        _ => None,
    });
    cx.intern(TyKind::Adt(generic.expect("an object type"), vec![of]))
}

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

/// Of types that lead to each other, one holds the type that can't be reduced: none of them is kept.
#[test]
fn a_ring_of_types_is_not_kept_by_what_only_asks() {
    for (ring, names) in [
        ("{ bad: Item<T>; next: Back<T> | null }", ["bad", "next"]),
        ("{ next: Back<T> | null; bad: Item<T> }", ["next", "bad"]),
    ] {
        let hir = check_src(&format!(
            "type Item<T> = T extends (infer U)[] ? U : T;
type Ring<T> = {ring};
type Back<T> = {{ back: Ring<T> }};
function first<T>(x: Ring<T>, y: Back<T>): Item<T> {{ return y.back.bad; }}
function main() {{ const r: Ring<number[]> = {{ bad: 1, next: null }}; console.log(first(r, {{ back: r }})); }}
"
        ));
        let (mut cx, symbol, bad) = cx_of(&hir);
        let ring = object_with(&mut cx, &names, symbol);
        let back = object_with(&mut cx, &["back"], symbol);
        for asked in [ring, back] {
            for used in [ring, back] {
                cx.asking(|cx| cx.canon(asked));
                assert!(cx.unreduced.is_empty(), "asking is no error");
                // (Code that has one: what it then keeps is taken back for the next.)
                let errors = cx.asking(|cx| {
                    cx.canon(used);
                    cx.unreduced.clone()
                });
                assert!(errors.contains(&bad), "{names:?}: {errors:?}");
            }
        }
    }
}

/// Each of these has two fields of the next: a walk that forgot each on its way would take it twice as often.
#[test]
fn a_type_that_cannot_be_reduced_is_walked_once_by_what_asks() {
    const DEEP: usize = 40;
    let mut src = "type Item<T> = T extends (infer U)[] ? U : T;\ntype D0<T> = { a0: Item<T>; b0: Item<T> };\n".to_string();
    for i in 1..=DEEP {
        let of = i - 1;
        src += &format!("type D{i}<T> = {{ a{i}: D{of}<T>; b{i}: D{of}<T> }};\n");
    }
    src += &format!("function f<T>(x: D{DEEP}<T> | null): number {{ return x === null ? 0 : 1; }}\nconsole.log(f<number>(null));\n");
    let hir = check_src(&src);
    let (mut cx, symbol, bad) = cx_of(&hir);
    let names = [format!("a{DEEP}"), format!("b{DEEP}")];
    let t = object_with(&mut cx, &names.each_ref().map(|n| n.as_str()), symbol);
    let errors = cx.asking(|cx| {
        cx.canon(t);
        cx.unreduced.clone()
    });
    assert!(
        errors.contains(&bad) && errors.len() < 10,
        "{}",
        errors.len()
    );
}
