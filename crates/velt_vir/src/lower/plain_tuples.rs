//! Tuples known not to be views (tuple_view.rs). Each value of a view type has a word that says
//! whether it is a view, tested before its elements are read. A tuple that was just made is none and
//! never becomes one, so neither is what a function gives that only returns tuples it made:
//! `const [a, c] = pair(i)` reads the elements as they are. Without the tests the object goes
//! altogether where only its parts are read (velt_opt `box_parts.rs`), and no loop around them is
//! compiled twice (view_unswitch/). A literal taken apart where it is written (`let [a, b] = [x, y]`)
//! is not made at all.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, Callee, DefId, ExprKind as E, LocalId, StmtKind as S, TyId};

use super::module_state::walk_block_all;
use super::pattern::RefBinds;
use super::{Cx, FnLower, ScopeKind};
use crate::vir;

/// What a value depends on that is a tuple just made where these are: the functions that give it
/// and the variables that hold it.
#[derive(Default)]
struct Made {
    calls: Vec<DefId>,
    locals: Vec<LocalId>,
}

impl Made {
    /// What `e` depends on; `None` for a value that may be any tuple.
    fn of(e: &hir::Expr) -> Option<Made> {
        let mut out = Made::default();
        out.add(e).then_some(out)
    }

    fn add(&mut self, e: &hir::Expr) -> bool {
        match &e.kind {
            E::Tuple(_) => true,
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } => {
                self.calls.push(*d);
                true
            }
            E::Local(l, _) => {
                self.locals.push(*l);
                true
            }
            E::If { then, els, .. } => self.add(then) && self.add(els),
            E::Block(b) => b.value.as_deref().is_some_and(|v| self.add(v)),
            _ => false,
        }
    }
}

/// What a function's body says of the tuples it returns.
#[derive(Default)]
struct Body {
    /// The variables given one value, by it.
    lets: FxHashMap<LocalId, Made>,
    returns: Vec<Option<Made>>,
}

impl Body {
    fn of(f: &hir::FnDef) -> Body {
        let mut out = Body::default();
        out.block(&f.body.block, &f.body.locals);
        walk_block_all(&f.body.block, &mut |e| {
            if let E::Block(b) = &e.kind {
                out.block(b, &f.body.locals);
            }
        });
        let value = f.body.block.value.as_deref();
        out.returns.extend(value.map(Made::of));
        out
    }

    /// Notes the statements of `b`, and of the blocks they hold.
    fn block(&mut self, b: &hir::Block, locals: &[hir::LocalDef]) {
        for s in &b.stmts {
            match &s.kind {
                S::Let {
                    local,
                    init: Some(e),
                } => {
                    let fixed = |l: &hir::LocalDef| !(l.mutable || l.boxed || l.weak || l.cursor);
                    if locals.get(local.0 as usize).is_some_and(fixed) {
                        self.lets.extend(Made::of(e).map(|m| (*local, m)));
                    }
                }
                S::Return(Some(e)) => self.returns.push(Made::of(e)),
                S::If { then, els, .. } => {
                    self.block(then, locals);
                    els.iter().for_each(|b| self.block(b, locals));
                }
                S::While { body, .. } | S::ForOf { body, .. } | S::Block(body) => {
                    self.block(body, locals)
                }
                S::Try {
                    body,
                    catch,
                    finally,
                } => {
                    self.block(body, locals);
                    catch.iter().for_each(|(_, b)| self.block(b, locals));
                    finally.iter().for_each(|b| self.block(b, locals));
                }
                _ => {}
            }
        }
    }

    /// The functions that must give tuples they made for each value returned to be one; `None`
    /// where one may be any tuple.
    fn calls(self) -> Option<Vec<DefId>> {
        if self.returns.is_empty() {
            return None;
        }
        let mut work: Vec<Made> = self.returns.into_iter().collect::<Option<_>>()?;
        let (mut out, mut lets, mut seen) = (vec![], self.lets, FxHashSet::default());
        while let Some(m) = work.pop() {
            out.extend(m.calls);
            for l in m.locals {
                if seen.insert(l) {
                    work.push(lets.remove(&l)?);
                }
            }
        }
        Some(out)
    }
}

/// Does `is` hold for each value `f` returns, of which there is one at least?
pub(super) fn each_return(f: &hir::FnDef, is: &mut dyn FnMut(&hir::Expr) -> bool) -> bool {
    let (mut some, mut all) = (false, true);
    let mut see = |e: &hir::Expr| {
        some = true;
        all &= is(e);
    };
    returned(&f.body.block, &mut see);
    walk_block_all(&f.body.block, &mut |e| {
        if let E::Block(b) = &e.kind {
            returned(b, &mut see);
        }
    });
    f.body.block.value.iter().for_each(|v| see(v));
    some && all
}

/// Calls `see` with the value of each `return` among the statements of `b` and of the blocks they
/// hold.
fn returned(b: &hir::Block, see: &mut dyn FnMut(&hir::Expr)) {
    for s in &b.stmts {
        match &s.kind {
            S::Return(Some(e)) => see(e),
            S::If { then, els, .. } => {
                returned(then, see);
                els.iter().for_each(|b| returned(b, see));
            }
            S::While { body, .. } | S::ForOf { body, .. } | S::Block(body) => returned(body, see),
            S::Try {
                body,
                catch,
                finally,
            } => {
                returned(body, see);
                catch.iter().for_each(|(_, b)| returned(b, see));
                finally.iter().for_each(|b| returned(b, see));
            }
            _ => {}
        }
    }
}

impl Cx<'_> {
    /// Is each tuple function `d` returns one it has just made? One that returns what a call of
    /// itself gives is taken not to be.
    pub(super) fn returns_plain_tuples(&mut self, d: DefId) -> bool {
        super::record::answer("returns_plain", d, |_| self.find_returns_plain(d))
    }

    fn find_returns_plain(&mut self, d: DefId) -> bool {
        if let Some(&known) = self.plain_returns.get(&d) {
            return known;
        }
        self.plain_returns.insert(d, false);
        let hir = self.hir;
        let calls = match hir.def(d) {
            hir::Def::Fn(f) if !(f.is_async || f.is_generator) => Body::of(f).calls(),
            _ => None,
        };
        let plain = calls.is_some_and(|c| c.into_iter().all(|d| self.returns_plain_tuples(d)));
        self.plain_returns.insert(d, plain);
        plain
    }
}

impl Cx<'_> {
    /// Is each tuple of type `ty` an object: one may be a view, or have a second name somewhere in
    /// the program (`const u = t`)?
    pub(super) fn tuple_object(&mut self, ty: TyId) -> bool {
        self.boxed(ty) || self.tuple_view(ty)
    }
}

impl FnLower<'_, '_> {
    /// `l` holds the value of `e`, of type `ty`, and is given no other: where that is a tuple just
    /// made, its reads test no view word ([`Self::plain_tuple`]).
    pub(super) fn note_plain_tuple(&mut self, l: vir::Local, e: &hir::Expr, ty: TyId) {
        if !self.cx.tuple_view(ty) {
            return;
        }
        let Some(m) = Made::of(e) else { return };
        let held = |l: &LocalId| {
            (self.info[l.0 as usize].vir).is_some_and(|v| self.plain_tuples.contains(&v))
        };
        if m.locals.iter().all(held)
            && (m.calls.into_iter()).all(|d| self.cx.returns_plain_tuples(d))
        {
            self.plain_tuples.insert(l);
        }
    }

    /// `let [a, b] = [x, y]` of a type whose tuples are objects ([`Cx::tuple_object`]): each name takes
    /// its element, once all are evaluated, and
    /// no tuple is made. (A release build takes it apart by itself, a debug build kept the object.)
    /// Whether it was one: any other pattern or value, or an element without a value, is not.
    pub(super) fn literal_apart(&mut self, pat: &hir::Pat, init: &hir::Expr, ty: TyId) -> bool {
        use hir::PatKind as P;
        let (P::Tuple(names), E::Tuple(elems)) = (&pat.kind, &init.kind) else {
            return false;
        };
        let name = |p: &hir::Pat| matches!(p.kind, P::Binding(..) | P::Wildcard);
        if !self.cx.tuple_object(ty) || names.len() > elems.len() || !names.iter().all(name) {
            return false;
        }
        let tys: Vec<TyId> = elems.iter().map(|e| self.sub(e.ty)).collect();
        if tys.iter().any(|t| self.cx.ty(*t) == vir::Ty::Unit) {
            return false;
        }
        // Owned while the later ones are evaluated, which may leave by an error.
        self.push_scope(ScopeKind::Temps);
        let mut held = vec![];
        for (e, ty) in elems.iter().zip(&tys) {
            let v = self.consume(e);
            if self.dead() {
                break;
            }
            let vt = self.cx.ty(*ty);
            let l = self.copy_to_temp(v, vt);
            self.note_plain_tuple(l, e, *ty);
            self.own_place(vir::Place::local(l), *ty);
            held.push(vir::Place::local(l));
        }
        for p in &held {
            self.take_temp(p);
        }
        self.pop_scope();
        if self.dead() {
            return true;
        }
        for (i, (p, ty)) in held.into_iter().zip(tys).enumerate() {
            match names.get(i).filter(|n| !matches!(n.kind, P::Wildcard)) {
                Some(name) => self.bind_made(name, p, ty),
                // No name takes it: it goes when the names do, as a part of the tuple would.
                None => {
                    let none = hir::Pat {
                        kind: P::Wildcard,
                        ty,
                        span: pat.span,
                    };
                    self.own_rest(p, ty, Rc::new(none));
                }
            }
        }
        true
    }

    /// Binds the name `pat` to the value just made at `at`, which nothing else refers to.
    fn bind_made(&mut self, pat: &hir::Pat, at: vir::Place, ty: TyId) {
        let outer_copy = std::mem::replace(&mut self.binds_copy, true);
        self.part_private = 2;
        self.bind_declared((pat, RefBinds::Proven, false), None, &at, ty, true);
        self.part_private = 0;
        self.binds_copy = outer_copy;
        self.own_rest(at, ty, Rc::new(pat.clone()));
    }

    /// Is the tuple at `p` known not to be a view (module docs)?
    pub(super) fn plain_tuple(&self, p: &vir::Place) -> bool {
        p.proj.is_empty() && self.plain_tuples.contains(&p.local)
    }
}
