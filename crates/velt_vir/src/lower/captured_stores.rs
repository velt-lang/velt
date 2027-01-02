//! Which variables a closure captured it changes: gives one, or a part of one, another value
//! (`last = item`, `o.item = item`, `xs.push(item)`), itself, in a closure it makes, through a
//! variable bound to such a part (`const q = o; q.item = item`), or by a call of a function that
//! changes the argument (`o.note(item)`).
//!
//! In a `read` callback the caller's variables are counted by the counts outside read mode, the
//! old value and the new one, where a reader holds a lock-set object uncounted. So a closure that
//! changes one is `Work::ReadOwn` code there, which tells the caller's variables from the
//! reader's (frozen.rs `captured_root`): one the callback makes (closure.rs `inner`), and one
//! code outside read mode made that a callback calls (`by_caller`, `Work::ByMode`). Any other
//! code in read mode counts what it captured as a reader does (`readers_variable`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{
    self, Callee, DefId, Expr, ExprKind as E, LocalId, StmtKind as S, TyId, UseMode,
};

use super::frozen::place_root;
use super::takes_out::strip;
use super::whole::Whole;

impl super::FnLower<'_, '_> {
    /// Does closure `def` change a variable it captured, where the value may reach a lock-set
    /// object?
    pub(super) fn changes_captured(&mut self, def: DefId) -> bool {
        !self.variables_changed(def).is_empty()
    }

    /// Does closure `def`, made in `Work::ReadOwn` code, change a variable of the code outside
    /// every read so?
    pub(super) fn changes_callers(&mut self, def: DefId) -> bool {
        let found = self.variables_changed(def);
        found.into_iter().any(|l| self.caller_capture(l))
    }

    /// The variables of this function that closure `def` changes so.
    fn variables_changed(&mut self, def: DefId) -> Vec<LocalId> {
        let hir = self.cx.hir;
        let hir::Def::Fn(f) = hir.def(def) else {
            return vec![];
        };
        let roots = f.captures.iter().map(|c| (c.inner, c.outer)).collect();
        let found = scan(hir, &f.body.block, roots);
        let mut out = vec![];
        for (l, t, by) in found {
            let t = self.sub(t);
            if !out.contains(&l)
                && self.cx.reaches_lock_set(t)
                && by.is_none_or(|(d, i)| changes_param(hir, d, i, &mut FxHashSet::default()))
            {
                out.push(l);
            }
        }
        out
    }
}

/// One change of a variable, whole or a part: the variable, the type of what is changed, and the
/// function with the parameter it is given to, when whether that one changes it decides.
type Change = (LocalId, TyId, Option<(DefId, usize)>);

/// What `body` changes of the variables `roots` names (a local of `body` → the variable).
fn scan(hir: Whole<'_>, body: &hir::Block, roots: FxHashMap<LocalId, LocalId>) -> Vec<Change> {
    let mut s = Scan {
        hir,
        bound: FxHashSet::default(),
        roots,
        found: vec![],
    };
    s.block(body);
    s.found
}

/// The variables pattern `p` binds.
fn bindings(p: &hir::Pat, out: &mut Vec<LocalId>) {
    use hir::PatKind as P;
    match &p.kind {
        P::Binding(l, _) => out.push(*l),
        P::Some(p) => bindings(p, out),
        P::Variant { args: ps, .. } | P::Tuple(ps) | P::Or(ps) => {
            ps.iter().for_each(|p| bindings(p, out));
        }
        P::Adt { fields } => fields.iter().for_each(|(_, p)| bindings(p, out)),
        P::Array { elems, rest } => {
            elems.iter().for_each(|p| bindings(p, out));
            out.extend(*rest);
        }
        _ => {}
    }
}

/// Does function `def` change what its parameter `i` names, a part of it?
fn changes_param(
    hir: Whole<'_>,
    def: DefId,
    i: usize,
    seen: &mut FxHashSet<(DefId, usize)>,
) -> bool {
    if !seen.insert((def, i)) {
        return false;
    }
    let hir::Def::Fn(f) = hir.def(def) else {
        return false;
    };
    let Some(p) = f.params.get(i) else {
        return false;
    };
    let found = scan(
        hir,
        &f.body.block,
        FxHashMap::from_iter([(p.local, p.local)]),
    );
    (found.into_iter()).any(|(_, _, by)| by.is_none_or(|(d, i)| changes_param(hir, d, i, seen)))
}

struct Scan<'h> {
    hir: Whole<'h>,
    roots: FxHashMap<LocalId, LocalId>,
    /// The locals of `roots` the body bound to a part of one: giving such a local itself another
    /// value changes nothing of the variable's.
    bound: FxHashSet<LocalId>,
    found: Vec<Change>,
}

impl Scan<'_> {
    fn block(&mut self, b: &hir::Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
        b.value.iter().for_each(|e| self.expr(e));
    }

    fn stmt(&mut self, s: &hir::Stmt) {
        match &s.kind {
            S::Let { local, init } => {
                if let Some(e) = init {
                    self.expr(e);
                    self.bind_to(*local, e);
                }
            }
            S::LetPat { pat, init, .. } => {
                self.expr(init);
                self.bind(pat, init);
            }
            S::Expr(e) | S::Return(Some(e)) => self.expr(e),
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
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                self.expr(iter);
                self.bind(binding, iter);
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

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Block(b) => return self.block(b),
            E::Closure(d) => {
                let hir::Def::Fn(f) = self.hir.def(*d) else {
                    return;
                };
                let inner = (f.captures.iter())
                    .filter_map(|c| Some((c.inner, *self.roots.get(&c.outer)?)))
                    .collect();
                self.found.extend(scan(self.hir, &f.body.block, inner));
                return;
            }
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                self.changed(place);
                self.expr(value);
                // A variable itself is no use of one.
                if !matches!(place.kind, E::Local(..)) {
                    super::frame_envs::children(place, &mut |x| self.expr(x));
                }
                return;
            }
            E::Local(_, UseMode::BorrowMut)
            | E::Field {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::Index {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::UnwrapSome(_, UseMode::BorrowMut) => {
                if let Some(&root) = self.root(e) {
                    self.found.push((root, e.ty, None));
                }
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => {
                // An object is passed as it is, whoever changes it.
                for (i, a) in args.iter().enumerate() {
                    if let Some(&root) = self.root(strip(a)) {
                        self.found.push((root, a.ty, Some((*d, i))));
                    }
                }
            }
            _ => {}
        }
        super::frame_envs::children(e, &mut |x| self.expr(x));
    }

    /// Note that the variables of `p` are bound to parts of `e`.
    fn bind(&mut self, p: &hir::Pat, e: &Expr) {
        let mut locals = vec![];
        bindings(p, &mut locals);
        locals.into_iter().for_each(|l| self.bind_to(l, e));
    }

    fn bind_to(&mut self, l: LocalId, e: &Expr) {
        if let Some(&root) = self.root(strip(e)) {
            self.roots.insert(l, root);
            self.bound.insert(l);
        }
    }

    /// The variable the place `e` is, or is a part of.
    fn root(&self, e: &Expr) -> Option<&LocalId> {
        self.roots.get(&place_root(e)?)
    }

    /// Note that the place `place` is given another value.
    fn changed(&mut self, place: &Expr) {
        if let E::Local(l, _) = &place.kind {
            if self.bound.contains(l) {
                return;
            }
        }
        if let Some(&root) = self.root(place) {
            self.found.push((root, place.ty, None));
        }
    }
}
