//! The functions that may run code of the program not known where they are called: a
//! conversion or loose comparison of a value that may be an object (its `toString` or
//! `valueOf`), any operation on an `any` or `unknown`, a call whose callee is not known (a
//! function value, a method of a type parameter or an interface), an `await`, or a call of a
//! function that may. A generic function given an object as a type parameter can change it only
//! through such code (`let_borrow.rs`); one that runs none changes what it is given only where
//! it takes it `BorrowMut`.

use rustc_hash::{FxHashMap, FxHashSet};

use super::stores::{primitive, runs_methods, Stores};
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::visit_ref::{self, Visit};

/// May converting a value of type `t` (to text, to a number, to JSON, for `console.log`) run a
/// method of the program on it: a class, one of its base classes or one of its subclasses with
/// such a hook ([`hooked_classes`]), or a type that may hold any value (a type parameter, `any`,
/// an interface, a union)? An array or tuple converts its elements, which are below it.
pub(super) fn converts_with_hooks(cx: &Ctx, t: TyId) -> bool {
    if primitive(cx, t) {
        return false;
    }
    match cx.ty.kind(t) {
        TyKind::Array(_) | TyKind::Tuple(_) => false,
        TyKind::Option(inner, _) => converts_with_hooks(cx, *inner),
        // A class or struct; an enum may be a union of classes.
        TyKind::Adt(d, _) if cx.adt(*d).is_some() => cx.hooked_classes.contains(d),
        _ => true,
    }
}

/// The classes and structs whose conversion to text, a number or JSON may run a hook of the
/// program (`toString`, `valueOf`, `[Symbol.toPrimitive]`, `toJSON`, the inspect hook): one
/// declares it, or a base class or a subclass of it does (the object may be of any subclass).
/// Kept in `Ctx::hooked_classes`, for [`converts_with_hooks`].
pub(super) fn hooked_classes(cx: &Ctx) -> FxHashSet<DefId> {
    classes_with(cx, |_| true)
}

/// The classes and structs of [`hooked_classes`] whose hook may write the object: one whose
/// `this` mutation inference made `BorrowMut` (a `toString` that assigns `this.c`), declared by
/// the class, a base or a subclass. A function that may run such a hook may change a param of
/// such a type that sema infers unchanged, so lowering marks it neither read-only nor frozen
/// (`hir::Program::hook_writers`, velt_vir `param_attrs.rs`; #4475).
pub(crate) fn hook_writers(cx: &Ctx) -> FxHashSet<DefId> {
    classes_with(cx, |m| {
        (cx.fn_info(m).this.as_ref()).is_some_and(|t| t.mode == crate::hir::PassMode::BorrowMut)
    })
}

/// The classes and structs that declare a hook method `m` for which `counts(m)` holds, or have
/// a base class or a subclass that does.
fn classes_with(cx: &Ctx, counts: impl Fn(DefId) -> bool) -> FxHashSet<DefId> {
    let hooks = |d: DefId| {
        cx.adt(d).is_some_and(|a| {
            (crate::hooks::NAMES.iter())
                .chain(&["valueOf", "[Symbol.toPrimitive]"])
                .filter_map(|m| a.methods.get(*m))
                .any(|m| counts(m.def))
        })
    };
    let base_of = |d: DefId| {
        (cx.adt(d).and_then(|a| a.base))
            .and_then(|b| cx.class_of(b))
            .map(|(b, _)| b)
    };
    let mut out = FxHashSet::default();
    for i in 0..cx.info.len() as u32 {
        let d = DefId(i);
        if cx.adt(d).is_none() {
            continue;
        }
        // `d` or a class above it declares a hook (bounded like `Ctx::class_extends`).
        let mut cur = Some(d);
        for _ in 0..64 {
            let Some(c) = cur else { break };
            if hooks(c) {
                out.insert(d);
                break;
            }
            cur = base_of(c);
        }
        // `d` declares one: so may an object typed as any class above it.
        if hooks(d) {
            let mut cur = base_of(d);
            for _ in 0..64 {
                let Some(c) = cur else { break };
                out.insert(c);
                cur = base_of(c);
            }
        }
    }
    out
}

/// Every function that may run code not known where it is called.
pub(super) fn runs_code(cx: &Ctx, stores: &Stores) -> FxHashSet<DefId> {
    struct Scan<'a, 'm> {
        cx: &'a Ctx<'m>,
        stores: &'a Stores,
        runs: bool,
        callees: Vec<DefId>,
    }
    impl Visit for Scan<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            if self.runs {
                return;
            }
            match &e.kind {
                E::Await(_) => self.runs = true,
                // A closure or function made a value here may be called by what it is given to.
                E::Closure(d) | E::FnRef(d, _) => self.callees.push(*d),
                E::New { def, .. } => {
                    self.callees.extend(self.cx.adt(*def).and_then(|a| a.ctor));
                }
                E::Call {
                    callee: Callee::Intrinsic(i),
                    args,
                } => self.runs = args.iter().any(|a| runs_methods(self.cx, *i, a)),
                E::Call { callee, args } => match self.stores.callees(self.cx, callee, args) {
                    Some(cs) => self.callees.extend(cs),
                    None => self.runs = true,
                },
                _ => {}
            }
        }
    }
    let mut runs: FxHashSet<DefId> = FxHashSet::default();
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (i, d) in cx.defs.iter().enumerate() {
        let Some(Def::Fn(f)) = d else {
            continue;
        };
        let d = DefId(i as u32);
        let mut s = Scan {
            cx,
            stores,
            runs: false,
            callees: vec![],
        };
        visit_ref::block(&f.body.block, &mut s);
        match s.runs {
            true => {
                runs.insert(d);
            }
            false => {
                for c in s.callees {
                    callers.entry(c).or_default().push(d);
                }
            }
        }
    }
    // A function calling one that may run such code may too.
    let mut work: Vec<DefId> = runs.iter().copied().collect();
    while let Some(d) = work.pop() {
        for u in callers.get(&d).into_iter().flatten() {
            if runs.insert(*u) {
                work.push(*u);
            }
        }
    }
    runs
}
