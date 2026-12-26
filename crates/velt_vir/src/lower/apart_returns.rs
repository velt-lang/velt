//! A pair a function makes for its caller to take apart (`const [a, b] = at(i)`, `at` returning
//! `[x, y]`). Where a tuple of its type may be a view (tuple_view.rs) or have a second name
//! (boxing/tuples.rs), each one is an object: one is
//! made and freed at each such call, unless the optimizer sees both ends of it.
//!
//! Where a function only returns tuple literals, such a call runs an instance of its own
//! (`Work::Apart`), which returns the elements in a tuple that is never an object: its type is the
//! function's result with one empty element more, which no program names. Every other call, and a
//! function value, runs the function as it is.
//!
//! Under `velt dev` each function of the program that returns a tuple has one, whatever it returns:
//! one that returns something else takes its own tuple apart. So an edit of its body changes nothing
//! in its callers, of which `main` can't be swapped once it ran.

use velt_sema::hir::{self, Callee, DefId, ExprKind as E, PatKind as P, TyId, TyKind};

use super::{Cx, FnLower, Work};
use crate::vir::Operand;

/// Is `e` a tuple literal, or one of several chosen at run time?
fn literals(e: &hir::Expr) -> bool {
    match &e.kind {
        E::Tuple(_) => true,
        E::If { then, els, .. } => literals(then) && literals(els),
        E::Block(b) => b.value.as_deref().is_some_and(literals),
        _ => false,
    }
}

/// `e`, one of the literals [`literals`] finds, as a tuple of type `ty`, which has an empty element
/// (`unit`) more.
fn with_empty(e: &hir::Expr, ty: TyId, unit: TyId) -> hir::Expr {
    let boxed = |e: &hir::Expr| Box::new(with_empty(e, ty, unit));
    let kind = match &e.kind {
        E::Tuple(es) => {
            let empty = hir::Expr {
                kind: E::Lit(hir::Lit::Unit),
                ty: unit,
                span: e.span,
            };
            E::Tuple(es.iter().cloned().chain([empty]).collect())
        }
        E::If { cond, then, els } => E::If {
            cond: cond.clone(),
            then: boxed(then),
            els: boxed(els),
        },
        E::Block(b) => E::Block(hir::Block {
            value: b.value.as_deref().map(boxed),
            ..b.clone()
        }),
        kind => kind.clone(),
    };
    hir::Expr {
        kind,
        ty,
        span: e.span,
    }
}

/// Is `f` a function or method of the program that runs at its call and captures nothing?
fn of_program(f: &hir::FnDef) -> bool {
    !(f.is_async || f.is_generator)
        && f.captures.is_empty()
        && !(f.name).starts_with(velt_common::std_modules::CANONICAL_PREFIX)
}

impl Cx<'_> {
    /// Do calls of function `d` whose result is taken apart run an `Apart` instance?
    fn has_apart(&mut self, d: DefId) -> bool {
        if !self.glue_slots.keep_all {
            return self.returns_literals(d);
        }
        let hir = self.hir;
        match hir.def(d) {
            hir::Def::Fn(f) => of_program(f) && matches!(self.raw_kind(f.ret), TyKind::Tuple(_)),
            _ => false,
        }
    }

    /// Does function `d` of the program return nothing but tuple literals?
    pub(super) fn returns_literals(&mut self, d: DefId) -> bool {
        super::record::answer("returns_literals", d, |_| self.find_returns_literals(d))
    }

    fn find_returns_literals(&mut self, d: DefId) -> bool {
        if let Some(&known) = self.literal_returns.get(&d) {
            return known;
        }
        let hir = self.hir;
        let is = match hir.def(d) {
            hir::Def::Fn(f) => {
                of_program(f) && super::plain_tuples::each_return(f, &mut |e| literals(e))
            }
            _ => false,
        };
        self.literal_returns.insert(d, is);
        is
    }

    /// The result of an `Apart` instance of a function whose own is the tuple type `ret`.
    pub(super) fn apart_ty(&mut self, ret: TyId) -> Option<TyId> {
        let TyKind::Tuple(mut es) = self.kind(ret) else {
            return None;
        };
        es.push(self.intern(TyKind::Unit));
        let ty = self.intern(TyKind::Tuple(es));
        (!self.counted(ty)).then_some(ty)
    }
}

impl FnLower<'_, '_> {
    /// `const [a, b] = f(…)` of a function that only returns literals of a type whose tuples are
    /// objects, as the pattern
    /// and the call of its `Apart` instance (module docs).
    pub(super) fn apart_call(
        &mut self,
        pat: &hir::Pat,
        init: &hir::Expr,
        ty: TyId,
    ) -> Option<(hir::Pat, hir::Expr)> {
        let (
            P::Tuple(names),
            E::Call {
                callee: Callee::Def(d, _),
                ..
            },
        ) = (&pat.kind, &init.kind)
        else {
            return None;
        };
        let simple = |p: &hir::Pat| matches!(p.kind, P::Binding(..) | P::Wildcard);
        if !self.cx.tuple_object(ty) || !names.iter().all(simple) || !self.cx.has_apart(*d) {
            return None;
        }
        let apart = self.cx.apart_ty(ty)?;
        let unit = self.cx.intern(TyKind::Unit);
        let empty = hir::Pat {
            kind: P::Wildcard,
            ty: unit,
            span: pat.span,
        };
        let pat = hir::Pat {
            kind: P::Tuple(names.iter().cloned().chain([empty]).collect()),
            ty: apart,
            span: pat.span,
        };
        let call = hir::Expr {
            ty: apart,
            ..init.clone()
        };
        self.apart_callee = Some(*d);
        Some((pat, call))
    }

    /// The value of `return e`, owned; in an `Apart` instance, what that returns.
    pub(super) fn returned_value(&mut self, e: &hir::Expr) -> Operand {
        let Some(ty) = self.apart_ret else {
            return self.consume(e);
        };
        if literals(e) {
            let unit = self.cx.intern(TyKind::Unit);
            return self.consume(&with_empty(e, ty, unit));
        }
        let v = self.consume(e);
        if self.dead() {
            return v;
        }
        let from = self.sub(e.ty);
        let at = self.place_of(v, from);
        self.own_place(at.clone(), from);
        let made = self.apart_made(Operand::Copy(at), from, ty);
        if let Operand::Copy(p) = &made {
            self.take_temp(p);
        }
        made
    }

    /// The tuple `v` of type `from`, which the function as it is made (a call that needs another
    /// instance of it), as what its `Apart` instance returns.
    pub(super) fn apart_made(&mut self, v: Operand, from: TyId, to: TyId) -> Operand {
        use crate::lower::operand::proj;
        use crate::vir::{Place, Proj, Rvalue, Ty};
        if self.dead() {
            return v;
        }
        let at = self.place_of(v, from);
        let vt = self.cx.ty(to);
        let out = Place::local(self.temp(vt));
        let TyKind::Tuple(es) = self.cx.kind(from) else {
            super::ice("a tuple's elements")
        };
        for (i, e) in es.into_iter().enumerate() {
            if self.cx.ty(e) == Ty::Unit {
                continue;
            }
            let part = self.field_place(&at, from, i as u32);
            let part = self.share_value(Operand::Copy(part), e);
            let slot = proj(&out, Proj::Field(i as u32));
            self.assign(slot, Rvalue::Use(part));
        }
        self.own_place(out.clone(), to);
        Operand::Copy(out)
    }
}

impl Work {
    /// The work of a direct call of `def`, `apart` when the caller takes the result apart.
    pub(super) fn direct(def: DefId, targs: Vec<TyId>, apart: bool) -> Work {
        match apart {
            true => Work::Apart(def, targs),
            false => Work::Fn(def, targs),
        }
    }
}
