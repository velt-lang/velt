//! Which functions of the program keep to what they are given ([`calm`]): a call more of one tells no other code
//! anything ([`super::says`]).

use rustc_hash::{FxHashMap, FxHashSet};

use super::plain::{bare, LENGTHS, QUIET};
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, PatKind, Stmt,
    StmtKind as S, TyId, TyKind,
};

/// The program's own functions that keep to what they are given: no object they get goes anywhere from them. They
/// read and write numbers and texts of it, call what it holds with such values, and call only such functions, what
/// the compiler does itself and std's functions with numbers and texts alone. (A value of a type parameter counts
/// as one: where such a function is called, the types are asked.) A call more of one tells nobody of an object.
pub(super) fn calm(cx: &Ctx) -> FxHashSet<DefId> {
    let mut calls: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for d in cx.unit_fns() {
        let own = cx.try_fn(d).is_some_and(|f| !cx.modules[f.module].is_std);
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        if !own || f.is_async || f.is_generator || !f.captures.is_empty() {
            continue;
        }
        let mut body = Calm {
            cx,
            names: f.params.iter().map(|p| p.local).collect(),
            called: vec![],
        };
        if body.value(f.ret) && body.block(&f.body.block) {
            calls.insert(d, body.called);
        }
    }
    loop {
        let before = calls.len();
        let known: FxHashSet<DefId> = calls.keys().copied().collect();
        calls.retain(|_, called| called.iter().all(|d| known.contains(d)));
        if calls.len() == before {
            return calls.into_keys().collect();
        }
    }
}

/// A body on the way to [`calm`].
struct Calm<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// The variables that hold what it was given, or a part of it.
    names: FxHashSet<LocalId>,
    /// The program's functions it calls.
    called: Vec<DefId>,
}

impl Calm<'_, '_> {
    /// Is a value of type `t` a number, a text, or of a type parameter?
    fn value(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Param(_)) || bare(self.cx, t)
    }

    /// Is `e` what it was given, or a part of it, as it stands?
    fn given(&mut self, e: &Expr) -> bool {
        match &e.kind {
            E::Local(l, _) => self.names.contains(l),
            E::Field { base, .. } => self.given(base),
            E::Index { base, index, .. } => self.given(base) && self.expr(index),
            E::UnwrapSome(x, _) => self.given(x),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => args.iter().all(|a| self.given(a)),
            _ => false,
        }
    }

    fn block(&mut self, b: &Block) -> bool {
        b.stmts.iter().all(|s| self.stmt(s)) && b.value.iter().all(|e| self.expr(e))
    }

    fn stmt(&mut self, s: &Stmt) -> bool {
        match &s.kind {
            S::Let { init: None, .. } => false,
            S::Let {
                local,
                init: Some(e),
            } => match self.value(e.ty) {
                true => self.expr(e),
                false => {
                    let given = self.given(e);
                    self.names.extend(given.then_some(*local));
                    given
                }
            },
            S::Expr(e) => self.expr(e),
            S::Return(e) => e.iter().all(|e| self.expr(e)),
            S::If { cond, then, els } => {
                self.expr(cond) && self.block(then) && els.iter().all(|b| self.block(b))
            }
            S::While {
                cond, body, step, ..
            } => self.expr(cond) && self.block(body) && step.iter().all(|e| self.expr(e)),
            S::ForOf {
                binding,
                iter,
                body,
                consume,
                ..
            } => {
                let PatKind::Binding(l, _) = binding.kind else {
                    return false;
                };
                let given = !*consume && self.given(iter);
                self.names
                    .extend((given && !self.value(binding.ty)).then_some(l));
                given && self.block(body)
            }
            S::Break(_) | S::Continue(_) => true,
            S::Block(b) => self.block(b),
            S::LetPat { .. } | S::Try { .. } => false,
        }
    }

    /// An expression whose value is a number, a text or nothing.
    fn expr(&mut self, e: &Expr) -> bool {
        self.value(e.ty)
            && match &e.kind {
                E::Lit(_) | E::Local(..) => true,
                E::Field { .. } | E::Index { .. } => self.given(e),
                E::Unary { expr: x, .. } | E::Cast(x) | E::WrapSome(x) => self.expr(x),
                E::UnwrapSome(x, _) => self.given(x) || self.expr(x),
                E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => {
                    self.expr(lhs) && self.expr(rhs)
                }
                E::If { cond, then, els } => self.expr(cond) && self.expr(then) && self.expr(els),
                E::Block(b) => self.block(b),
                E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                    let to = matches!(place.kind, E::Local(..)) || self.given(place);
                    to && self.value(place.ty) && self.expr(value)
                }
                E::Call { callee, args } => {
                    let calls = match callee {
                        Callee::Def(d, _) => {
                            let std = self
                                .cx
                                .try_fn(*d)
                                .is_none_or(|f| self.cx.modules[f.module].is_std || f.is_async);
                            self.called.extend((!std).then_some(*d));
                            !std
                        }
                        Callee::Indirect(f) => self.given(f),
                        Callee::Intrinsic(i) => {
                            let name = format!("{i:?}");
                            let length = LENGTHS.contains(&name.as_str());
                            length || QUIET.contains(&name.as_str())
                        }
                        _ => false,
                    };
                    let handed = !matches!(callee, Callee::Indirect(_));
                    calls
                        && args.iter().all(|a| match self.value(a.ty) {
                            true => self.expr(a),
                            false => handed && self.given(a),
                        })
                }
                _ => false,
            }
    }
}
