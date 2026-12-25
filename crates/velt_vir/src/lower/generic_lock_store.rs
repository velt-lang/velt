//! A `with` (or `write`) callback in a generic function that stores a borrowed parameter of a
//! type-parameter type into the locked value (#5110). Sema checks the generic body once, where
//! `T` is not known to be a resource without `clone()`, so it transfers the value as a copy
//! (velt_sema ownership/locked/stores.rs). In an instance whose `T` is such a resource the copy
//! cannot be made: the caller still holds the parameter, so the store would share it with the
//! locked value. The non-generic shape is sema's error ("a parameter its caller still holds",
//! ownership/locked/resources.rs); here it is reported at the call that made the instance, as
//! the other errors only instances show (any_cast_lacks.rs `instance_errors`). `velt check`
//! stops before lowering, so `velt build` and `velt run` report it.

use velt_common::{Diagnostic, Span};
use velt_sema::hir::{self, Callee, DefId, ExprKind as E, Intrinsic, LocalId, PassMode};

use super::whole::Whole;
use super::FnLower;

impl FnLower<'_, '_> {
    /// Callback literal `cb`, written at a lock call in the function being lowered: report each
    /// borrowed parameter of that function it stores into the value as a copy that this
    /// instance's type cannot make (module docs).
    pub(super) fn generic_lock_stores(&mut self, cb: DefId) {
        let Some(parent) = self.cx.cur_def else {
            return;
        };
        let (hir::Def::Fn(pf), hir::Def::Fn(cf)) = (self.cx.hir.def(parent), self.cx.hir.def(cb))
        else {
            return;
        };
        let borrowed: Vec<(LocalId, LocalId)> = (cf.captures.iter())
            .filter(|c| {
                pf.params.iter().any(|p| {
                    p.local == c.outer && matches!(p.mode, PassMode::Borrow | PassMode::BorrowMut)
                })
            })
            .map(|c| (c.inner, c.outer))
            .collect();
        if borrowed.is_empty() {
            return;
        }
        let mut stores: Vec<(LocalId, hir::TyId, Span)> = vec![];
        scan(self.cx.hir, &cf.body.block, &borrowed, &mut stores);
        for (outer, ty, at) in stores {
            if !self.cx.mentions_params(ty) {
                continue;
            }
            let t = self.sub(ty);
            let Some(part) = self.cx.uncopyable_part(t) else {
                continue;
            };
            let name = match self.cx.hir.def(parent) {
                hir::Def::Fn(pf) => pf.body.locals[outer.0 as usize].name.clone(),
                _ => continue,
            };
            let pn = self.cx.type_name(part);
            let site = match self.cx.inst.site {
                Span::DUMMY => at,
                s => s,
            };
            let d = Diagnostic::error(
                format!("this call stores `{name}` in a locked value, but `{name}` is a parameter its caller still holds"),
                site,
            )
            .with_label(at, format!("the generic code stores `{name}` here, a `{pn}` in this call"))
            .with_note(format!("`{pn}` owns a resource and has no `clone()`, so the locked value would share it with the caller, and other threads would change its count while the caller holds it"))
            .with_note(format!("store it where it is owned (pass the locked value to the code that made `{name}`), or give `{pn}` a `clone()` method"));
            if !super::any_cast_lacks::same_error(&self.cx.instance_errors, &d) {
                self.cx.instance_errors.push(d);
            }
        }
    }
}

/// The stores into the value in `b` (a callback's body, or a closure's made in it) of a part that
/// is one of the borrowed parameters `map` names (the body's local, the parameter): what sema
/// transfers (`Intrinsic::Transfer`), its parts as the value holds them as themselves (a
/// constructor's arguments, a literal's elements, either branch), and the same in the closures
/// the body makes, whose captures of those locals stand for the parameters too.
fn scan(
    hir: Whole<'_>,
    b: &hir::Block,
    map: &[(LocalId, LocalId)],
    stores: &mut Vec<(LocalId, hir::TyId, Span)>,
) {
    let mut closures = vec![];
    super::module_state::walk_block_all(b, &mut |e| match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Transfer),
            args,
        } => {
            for a in args {
                let mut parts = vec![];
                value_parts(a, &mut parts);
                for p in parts {
                    let found = root_local(p).and_then(|l| map.iter().find(|(i, _)| *i == l));
                    if let Some(&(_, outer)) = found {
                        stores.push((outer, p.ty, p.span));
                    }
                }
            }
        }
        E::Closure(d) => closures.push(*d),
        _ => {}
    });
    for d in closures {
        let hir::Def::Fn(f) = hir.def(d) else {
            continue;
        };
        let inner: Vec<(LocalId, LocalId)> = (f.captures.iter())
            .filter_map(|c| {
                map.iter()
                    .find(|(i, _)| *i == c.outer)
                    .map(|m| (c.inner, m.1))
            })
            .collect();
        if !inner.is_empty() {
            scan(hir, &f.body.block, &inner, stores);
        }
    }
}

/// The parts of `e` a store holds as themselves (velt_sema ownership/locked/stored_parts.rs).
fn value_parts<'e>(e: &'e hir::Expr, out: &mut Vec<&'e hir::Expr>) {
    match &e.kind {
        E::Upcast(x) | E::WrapSome(x) | E::ToDyn { expr: x, .. } => value_parts(x, out),
        E::ArrayLit(xs) | E::Tuple(xs) | E::Variant { args: xs, .. } | E::New { args: xs, .. } => {
            xs.iter().for_each(|x| value_parts(x, out))
        }
        E::AdtLit { fields, .. } => fields.iter().for_each(|x| value_parts(x, out)),
        E::If { then, els, .. } => {
            value_parts(then, out);
            value_parts(els, out);
        }
        E::Match { arms, .. } => arms.iter().for_each(|a| value_parts(&a.body, out)),
        E::Block(b) => b.value.iter().for_each(|v| value_parts(v, out)),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => args.iter().for_each(|x| value_parts(x, out)),
        _ => out.push(e),
    }
}

/// The local a stored value is, through the shares, options and casts around it.
fn root_local(mut e: &hir::Expr) -> Option<LocalId> {
    loop {
        match &e.kind {
            E::Local(l, _) => return Some(*l),
            E::UnwrapSome(x, _) | E::WrapSome(x) | E::Upcast(x) | E::Downcast(x) => e = x,
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => e = &args[0],
            _ => return None,
        }
    }
}
