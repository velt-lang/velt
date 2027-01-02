//! What the rest of a block writes after a `const` or `let` that reads a field
//! (`const p = s.p; …`), for a read that holds no count while nothing gives the field another
//! value (lent_read.rs). Asked only for a field some code assigns: every such variable of the
//! function is looked at then, in one walk. Where a read may run a proxy's trap, also what the scope
//! of a cursor local runs (cursor_locals.rs), which holds no count where that is no trap.

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_sema::hir::{self, DefId, ExprKind as K, LocalId, StmtKind as S, TyId};

use super::callee_stores::Stores;
use super::frame_envs::children;
use super::record::{self, Said, Say};
use super::{Cx, FnLower};

/// A scope of more expressions than this counts as writing anything, so that a long function of
/// many reads takes no time that grows with its square.
pub(super) const BUDGET: u32 = 400;

/// Per variable that reads a field: what the code its scope still runs writes. One missing may
/// write anything.
pub(super) type ScopeStores = FxHashMap<LocalId, Rc<Stores>>;

impl FnLower<'_, '_> {
    /// May the code after the declaration of `l`, to the end of its block, give field `index` of a
    /// value of type `base` another value?
    pub(super) fn scope_may_write(&mut self, l: LocalId, base: TyId, index: u32) -> bool {
        let scopes = match self.scope_stores.take() {
            Some(s) => s,
            None => self.all_scopes(),
        };
        let stores = scopes.get(&l).map(|s| &**s);
        let written = self.cx.stores_may_write(stores, base, index);
        self.scope_stores = Some(scopes);
        written
    }

    /// May the code after the declaration of `l`, to the end of its block, replace or remove an
    /// element of an array?
    pub(super) fn scope_may_change_arrays(&mut self, l: LocalId) -> bool {
        let scopes = match self.scope_stores.take() {
            Some(s) => s,
            None => self.all_scopes(),
        };
        let changes = scopes.get(&l).is_none_or(|s| s.arrays());
        self.scope_stores = Some(scopes);
        changes
    }

    /// Can no trap run between the declaration of the cursor local `l` (sema `cursor_lets`) and the
    /// end of its block? What the program's reads run is what sema doesn't know of there.
    pub(super) fn scope_runs_no_trap(&mut self, l: LocalId) -> bool {
        if !self.cx.traps_reads() {
            return true;
        }
        let scopes = match self.scope_stores.take() {
            Some(s) => s,
            None => self.all_scopes(),
        };
        let known = scopes.get(&l).is_some_and(|s| !s.unknown() && !s.ends());
        self.scope_stores = Some(scopes);
        known
    }

    /// Can no trap run in `body`?
    pub(super) fn runs_no_trap(&mut self, body: &hir::Block) -> bool {
        if !self.cx.traps_reads() {
            return true;
        }
        let targs = self.targs.clone();
        (self.cx.stores_of_block(body, &targs)).is_some_and(|s| !s.unknown() && !s.ends())
    }

    fn all_scopes(&mut self) -> ScopeStores {
        match self.cx.cur_def {
            Some(d) => self.cx.scopes_of(d, &self.targs),
            None => ScopeStores::default(),
        }
    }
}

impl Cx<'_> {
    /// [`ScopeStores`] of the body of `def` at `targs`: one question, not one per variable.
    pub(super) fn scopes_of(&mut self, def: DefId, targs: &[TyId]) -> ScopeStores {
        let mut find = || self.find_scopes_of(def, targs);
        record::answer_as("scope_stores", (def, targs), |_| find(), say_scopes)
    }

    fn find_scopes_of(&mut self, def: DefId, targs: &[TyId]) -> ScopeStores {
        let hir::Def::Fn(f) = self.hir.def(def) else {
            return ScopeStores::default();
        };
        let cursors = match self.traps_reads() {
            true => (f.body.locals.iter()).map(|l| l.cursor).collect(),
            false => vec![],
        };
        let mut w = Walk {
            cx: self,
            targs: targs.to_vec(),
            cursors,
            out: ScopeStores::default(),
        };
        w.block(&f.body.block);
        w.out
    }
}

/// By variable, in their order.
pub(super) fn say_scopes(scopes: &ScopeStores) -> Said {
    let mut all: Vec<_> = scopes.iter().collect();
    all.sort_by_key(|(l, _)| l.0);
    Said::List(all.into_iter().map(|(l, s)| (l.0, s).say()).collect())
}

struct Walk<'a, 'h> {
    cx: &'a mut Cx<'h>,
    targs: Vec<TyId>,
    /// By variable: is it a cursor local? Asked about too where a read may run a trap; empty in any
    /// other program.
    cursors: Vec<bool>,
    out: ScopeStores,
}

impl Walk<'_, '_> {
    fn is_cursor(&self, l: LocalId) -> bool {
        self.cursors.get(l.0 as usize).is_some_and(|&c| c)
    }

    fn block(&mut self, b: &hir::Block) {
        for (i, s) in b.stmts.iter().enumerate() {
            self.stmt(s);
            let local = match &s.kind {
                S::Let {
                    local,
                    init: Some(e),
                } if reads_field(e) || self.is_cursor(*local) => *local,
                S::LetPat { pat, init } => match pat.kind {
                    hir::PatKind::Binding(l, _) if reads_field(init) || self.is_cursor(l) => l,
                    _ => continue,
                },
                _ => continue,
            };
            let rest = &b.stmts[i + 1..];
            let value = b.value.as_deref();
            if let Some(w) = self
                .cx
                .stores_of_rest(rest, value, &self.targs, Some(BUDGET))
            {
                self.out.insert(local, w);
            }
        }
        if let Some(e) = &b.value {
            self.expr(e);
        }
    }

    fn stmt(&mut self, s: &hir::Stmt) {
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(|e| self.expr(e)),
            S::LetPat { init, .. } => self.expr(init),
            S::Expr(init) | S::Return(Some(init)) => self.expr(init),
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                els.iter().for_each(|b| self.block(b));
            }
            S::While {
                cond, body, step, ..
            } => {
                self.expr(cond);
                self.block(body);
                step.iter().for_each(|e| self.expr(e));
            }
            S::ForOf { iter, body, .. } => {
                self.expr(iter);
                self.block(body);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                catch.iter().for_each(|(_, b)| self.block(b));
                finally.iter().for_each(|b| self.block(b));
            }
            S::Block(b) => self.block(b),
        }
    }

    fn expr(&mut self, e: &hir::Expr) {
        match &e.kind {
            K::Block(b) => self.block(b),
            _ => children(e, &mut |x| self.expr(x)),
        }
    }
}

/// Is `e` a place that ends in a field, or a share of one, or a text read from a place
/// (lent_text.rs)?
fn reads_field(e: &hir::Expr) -> bool {
    if super::lent_text::text_place(e).is_some_and(|p| !matches!(p.kind, K::Local(..))) {
        return true;
    }
    match &super::stabilize::shared_place(e).unwrap_or(e).kind {
        K::Field { .. } => true,
        K::UnwrapSome(base, _) | K::UnwrapVariant { expr: base, .. } | K::Downcast(base) => {
            reads_field(base)
        }
        _ => false,
    }
}
