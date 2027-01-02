//! Which functions a function value may be (super module docs): closures and named functions.
//! A closure literal or a named function used as a value, either branch of a conditional, a
//! local bound only to those, a variable a closure captured (resolved where the closure is
//! made), a parameter of a function (what every call passes for it, when every call is a
//! direct one), and a call's result (what the function may return). Anything else — a field,
//! an array element, a parameter of a closure or a method — is not resolved. The result mixes
//! closures (`FnKind::Closure`) and named functions; tell them apart with `cx.fn_info`.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{
    Block, Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S,
};
use crate::visit_ref;

/// Resolves function values to closures, caching what it learns about the program.
#[derive(Default)]
pub(super) struct Resolver {
    /// The body making each closure (filled on first use).
    parents: Option<FxHashMap<DefId, DefId>>,
    /// The closures each `(function, parameter)` may be given (`None`: not resolved).
    params: FxHashMap<(DefId, usize), Option<Vec<DefId>>>,
    /// Parameters being resolved (a recursive function passing its parameter on).
    pending: FxHashSet<(DefId, usize)>,
    /// Locals being resolved (one bound to another).
    binding: FxHashSet<(DefId, LocalId)>,
    /// Functions whose results are being resolved.
    returning: FxHashSet<DefId>,
    /// The functions whose bodies told what a function value may be.
    pub(super) looked: FxHashSet<DefId>,
    /// What callbacks change of their captures, for [`super::moves`].
    pub(super) changes: crate::ownership::local_async::LockChanges,
}

impl Resolver {
    /// The functions `e`, evaluated in body `d`, may be.
    pub(super) fn expr(&mut self, cx: &mut Ctx, d: DefId, e: &Expr) -> Option<Vec<DefId>> {
        self.looked.insert(d);
        match &unwrap(e).kind {
            E::Closure(n) | E::FnRef(n, _) => Some(vec![*n]),
            E::If { then, els, .. } => {
                let mut a = self.expr(cx, d, then)?;
                a.extend(self.expr(cx, d, els)?);
                Some(a)
            }
            E::Local(l, _) => self.local(cx, d, *l),
            // An adapter: the function kept in a hidden variable, and the closure that calls it.
            E::Block(b) => self.expr(cx, d, b.value.as_deref()?),
            E::Call {
                callee: Callee::Def(g, _),
                ..
            } => self.returned(cx, *g),
            _ => None,
        }
    }

    /// The closures function `g` may return (what each `return` may be).
    fn returned(&mut self, cx: &mut Ctx, g: DefId) -> Option<Vec<DefId>> {
        struct Returns(Vec<Expr>, bool);
        impl visit_ref::Visit for Returns {
            fn stmt(&mut self, s: &crate::hir::Stmt) {
                if let crate::hir::StmtKind::Return(e) = &s.kind {
                    match e {
                        Some(e) => self.0.push(e.clone()),
                        None => self.1 = true,
                    }
                }
            }
        }
        self.looked.insert(g);
        if !self.returning.insert(g) {
            return Some(vec![]);
        }
        let f = cx.defs.lend(g)?;
        let mut r = Returns(vec![], false);
        visit_ref::block(&f.body.block, &mut r);
        if let Some(v) = &f.body.block.value {
            r.0.push((**v).clone());
        }
        cx.defs.give(g, f);
        let mut out = (!r.1).then_some(vec![]);
        for e in r.0 {
            match (self.expr(cx, g, &e), &mut out) {
                (Some(cs), Some(acc)) => acc.extend(cs),
                _ => out = None,
            }
        }
        self.returning.remove(&g);
        out
    }

    /// The closures local `l` of body `d` may be.
    pub(super) fn local(&mut self, cx: &mut Ctx, d: DefId, l: LocalId) -> Option<Vec<DefId>> {
        let f = cx.defs.lend(d)?;
        let pos = f.params.iter().position(|p| p.local == l);
        let ncap = f.captures.len();
        let captured = pos.filter(|&i| i < ncap).map(|i| f.captures[i].outer);
        let bound = match pos {
            None => bound_to(&f.body.block, l),
            Some(_) => vec![],
        };
        cx.defs.give(d, f);
        match (pos, captured) {
            (_, Some(outer)) => {
                let parent = self.parent(cx, d)?;
                self.local(cx, parent, outer)
            }
            (Some(i), None) => self.param(cx, d, i),
            (None, _) => {
                if bound.is_empty() {
                    return None;
                }
                if !self.binding.insert((d, l)) {
                    return Some(vec![]);
                }
                let each = bound.iter().map(|e| self.bound(cx, d, e));
                let out = each.collect::<Option<Vec<_>>>().map(|v| v.concat());
                self.binding.remove(&(d, l));
                out.filter(|fs| !fs.is_empty())
            }
        }
    }

    /// The functions `e`, the value of a local of body `d`, may be: one written there, or another local's.
    fn bound(&mut self, cx: &mut Ctx, d: DefId, e: &Expr) -> Option<Vec<DefId>> {
        match unwrap(e).kind {
            E::Closure(_) | E::FnRef(..) | E::Local(..) => self.expr(cx, d, e),
            _ => None,
        }
    }

    /// The closures every direct call of function `d` passes for its parameter `i`.
    fn param(&mut self, cx: &mut Ctx, d: DefId, i: usize) -> Option<Vec<DefId>> {
        if !matches!(cx.fn_info(d).kind, FnKind::Free | FnKind::Static) {
            return None;
        }
        if let Some(r) = self.params.get(&(d, i)) {
            return r.clone();
        }
        if !self.pending.insert((d, i)) {
            // Passed on to itself: what the other calls pass.
            return Some(vec![]);
        }
        let mut out = Some(vec![]);
        for (caller, arg) in call_args(cx, d, i) {
            match (self.expr(cx, caller, &arg), &mut out) {
                (Some(cs), Some(acc)) => acc.extend(cs),
                _ => out = None,
            }
        }
        self.pending.remove(&(d, i));
        self.params.insert((d, i), out.clone());
        out
    }

    pub(super) fn parent(&mut self, cx: &mut Ctx, n: DefId) -> Option<DefId> {
        if self.parents.is_none() {
            self.parents = Some(closure_parents(cx));
        }
        self.parents.as_ref()?.get(&n).copied()
    }
}

/// `e` without the shares and copies around a function value (the same function).
fn unwrap(e: &Expr) -> &Expr {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share | Intrinsic::Clone | Intrinsic::Transfer),
            args,
        } if args.len() == 1 => unwrap(&args[0]),
        E::Upcast(x) => unwrap(x),
        _ => e,
    }
}

/// What local `l` of a body is given: its `let`/`const` initializer and every assignment.
fn bound_to(b: &Block, l: LocalId) -> Vec<Expr> {
    struct Values(LocalId, Vec<Expr>);
    impl visit_ref::Visit for Values {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Let {
                local,
                init: Some(init),
            } = &s.kind
            {
                if *local == self.0 {
                    self.1.push(init.clone());
                }
            }
        }
        fn expr(&mut self, e: &Expr) {
            if let E::Assign { place, value } = &e.kind {
                if matches!(place.kind, E::Local(l, _) if l == self.0) {
                    self.1.push((**value).clone());
                }
            }
        }
    }
    let mut v = Values(l, vec![]);
    visit_ref::block(b, &mut v);
    v.1
}

/// The body making each closure of the program.
fn closure_parents(cx: &mut Ctx) -> FxHashMap<DefId, DefId> {
    let mut out = FxHashMap::default();
    for d in done_fns(cx) {
        if crate::ownership::creates_no_closure(cx, d) {
            continue;
        }
        let Some(f) = cx.defs.lend(d) else {
            continue;
        };
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Closure(n) = e.kind {
                out.insert(n, d);
            }
        });
        cx.defs.give(d, f);
    }
    out
}

/// Argument `i` of every direct call of `d`, with the calling body.
fn call_args(cx: &mut Ctx, d: DefId, i: usize) -> Vec<(DefId, Expr)> {
    let mut out = vec![];
    for caller in done_fns(cx) {
        let Some(f) = cx.defs.lend(caller) else {
            continue;
        };
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Call {
                callee: Callee::Def(g, _),
                args,
            } = &e.kind
            {
                if *g == d {
                    if let Some(a) = args.get(i) {
                        out.push((caller, a.clone()));
                    }
                }
            }
        });
        cx.defs.give(caller, f);
    }
    out
}

fn done_fns(cx: &Ctx) -> Vec<DefId> {
    cx.unit_fns()
}
