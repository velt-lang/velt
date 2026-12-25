//! Tuples known not to be views (tuple_view.rs). Each value of a view type has a word that says
//! whether it is a view, tested before its elements are read. A tuple that was just made is none and
//! never becomes one, so neither is what a function gives that only returns tuples it made:
//! `const [a, c] = pair(i)` reads the elements as they are. Without the tests the object goes
//! altogether where only its parts are read (velt_opt `box_parts.rs`), and no loop around them is
//! compiled twice (view_unswitch/).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, Callee, DefId, ExprKind as E, LocalId, StmtKind as S, TyId};

use super::module_state::walk_block_all;
use super::{Cx, FnLower};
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

impl Cx<'_> {
    /// Is each tuple function `d` returns one it has just made? One that returns what a call of
    /// itself gives is taken not to be.
    pub(super) fn returns_plain_tuples(&mut self, d: DefId) -> bool {
        super::record::answer("returns_plain", d, || self.find_returns_plain(d))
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

    /// Is the tuple at `p` known not to be a view (module docs)?
    pub(super) fn plain_tuple(&self, p: &vir::Place) -> bool {
        p.proj.is_empty() && self.plain_tuples.contains(&p.local)
    }
}
