//! The classes of `using` variables whose object something else may hold at the end of the block
//! (#7738): `using x = o` of a value that isn't new, a variable given on in the block
//! (`kept.push(x)`), or one that a closure captures. The block's end disposes of the object all the
//! same, as in JavaScript, and its last drop must not run the hook again: such a class counts as one
//! the program disposes of explicitly (`hir::Program::disposed_explicitly`, velt_vir
//! glue/dispose_keeps.rs).
//!
//! An object made for the variable (`using f = new File()`) and only used in the block has no other
//! holder there. Its class stays as it is, and the block's end costs what it did.

use crate::body::LocalKind;
use crate::ctx::Ctx;
use crate::fresh_returns::{fresh_value, method_keeps_this, slot_methods};
use crate::hir::{
    AdtKind, Callee, Def, Expr, ExprKind as E, FnDef, LocalId, PassMode, Stmt, StmtKind, TyId,
    TyKind,
};
use crate::visit_ref::{self, Visit};

use super::soft::is_moved_place;

/// Notes those of the `using` variables of `f`, whose locals are of `kinds`.
pub(super) fn note(cx: &mut Ctx, f: &FnDef, kinds: &[LocalKind]) {
    if !kinds.contains(&LocalKind::Using) {
        return;
    }
    let mut w = Walk {
        cx,
        f,
        kinds,
        held: vec![],
    };
    visit_ref::block(&f.body.block, &mut w);
    for l in w.held {
        disposed_while_held(cx, f.body.locals[l.0 as usize].ty);
    }
}

struct Walk<'a, 'm> {
    cx: &'a Ctx<'m>,
    f: &'a FnDef,
    kinds: &'a [LocalKind],
    held: Vec<LocalId>,
}

impl Walk<'_, '_> {
    fn using(&self, l: LocalId) -> bool {
        self.kinds.get(l.0 as usize) == Some(&LocalKind::Using)
    }

    /// The `using` variable `e` is (`x`, `x!`, `x` narrowed), but for the block's end, which names it
    /// at its own declaration (`body/using.rs`).
    fn whole(&self, e: &Expr) -> Option<LocalId> {
        let l = super::shares::whole_local(e).filter(|&l| self.using(l))?;
        let mut at = e.span;
        visit_ref::exprs_in(e, &mut |x| at = x.span);
        (self.f.body.locals[l.0 as usize].span != at).then_some(l)
    }

    /// May a call of `callee` keep an argument it only borrows? A function not known here may, and one
    /// whose parameters are borrowed whatever it does with them (an override, an interface's
    /// method). `this`: of its receiver, where every method it may run is looked at.
    fn may_keep(&self, callee: &Callee, args: &[Expr], this: bool) -> bool {
        match callee {
            Callee::Def(..) | Callee::Intrinsic(_) => false,
            Callee::Virtual { slot } if this => {
                let class = args.first().and_then(|r| self.cx.class_of(r.ty));
                class.is_none_or(|(d, _)| {
                    let all = slot_methods(self.cx, d, *slot);
                    !all.into_iter().all(|m| method_keeps_this(self.cx, m))
                })
            }
            _ => true,
        }
    }
}

impl Visit for Walk<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if let StmtKind::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if self.using(*local) && !fresh_value(self.cx, init) {
                self.held.push(*local);
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            _ if is_moved_place(e) => {
                let l = self.whole(e);
                self.held.extend(l);
            }
            E::Closure(c) => {
                if let Some(Def::Fn(cf)) = &self.cx.defs[c.0 as usize] {
                    let owned = (cf.captures.iter()).filter(|c| c.mode == PassMode::Owned);
                    let outer = owned.map(|c| c.outer).filter(|&l| self.using(l));
                    let outer: Vec<LocalId> = outer.collect();
                    self.held.extend(outer);
                }
            }
            E::Call { callee, args } => {
                let all: Vec<LocalId> = (args.iter().enumerate())
                    .filter_map(|(i, a)| {
                        self.whole(a)
                            .filter(|_| self.may_keep(callee, args, i == 0))
                    })
                    .collect();
                self.held.extend(all);
            }
            _ => {}
        }
    }
}

fn disposed_while_held(cx: &mut Ctx, ty: TyId) {
    let ty = cx.ty.core(ty).unwrap_or(ty);
    let TyKind::Adt(d, _) = *cx.ty.kind(ty) else {
        return;
    };
    if cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class) {
        cx.disposed_explicitly.insert(d);
    }
}
