//! A `read` callback's variables naming the caller's objects (caller_stores.rs module docs):
//! bound to a part of what the callback captured from code outside read mode, or to what a
//! method or function takes out of or reads from such a part (`const g = first(mine)`). Code
//! changing what they name changes the caller's containers.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, ExprKind as K, Intrinsic, LocalId};

use super::frozen::place_root;
use super::rw_calls::Whose;
use super::whole::Whole;
use super::FnLower;

/// What a `read` callback's body says, each part once asked.
#[derive(Default)]
pub(super) struct ReadInfo<'h> {
    /// Its variables naming the caller's objects (`caller_alias`).
    pub(super) aliases: Option<Aliases<'h>>,
    /// The frames its stores put what they transfer in, by the address of each transfer's
    /// arguments (leave_levels.rs).
    pub(super) leave_levels: Option<FxHashMap<usize, u64>>,
    /// Whether each transfer's store goes into a container of the code outside every read
    /// (leave_levels.rs `share_dest`).
    pub(super) share_dests: Option<FxHashMap<usize, bool>>,
    /// Its variables holding only what it made of literals (`plain_made`).
    pub(super) plain: Option<FxHashSet<LocalId>>,
    /// The array literal lowered next gives each element to the caller's container on its own
    /// (caller_stores.rs `Held::Elems`).
    pub(super) elems_to_caller: bool,
    /// The next call through a pointer runs for the caller (rw_calls/as_caller.rs).
    pub(super) as_caller: bool,
    /// The arguments being lowered are such a call's.
    pub(super) args_for_caller: bool,
    /// The member of an `any` being lowered is the caller's.
    pub(super) any_for_caller: bool,
    /// The arguments being lowered are of a call that may give a closure among them what the code
    /// outside every read holds (rw_calls/whose.rs `gives`).
    pub(super) gives: Option<Whose>,
    /// The same of the next call through a pointer, whose code isn't known.
    pub(super) gives_next: Option<Whose>,
}

/// What `caller_alias` and `call_alias` found in a `read` callback's body, once asked.
#[derive(Default)]
pub(super) struct Aliases<'h> {
    /// Bound to a place rooted in a captured variable of the caller's, or in another of these.
    places: FxHashSet<LocalId>,
    /// Bound to a call's result that `caller_object` finds the caller's (`first(mine)`).
    calls: Option<FxHashSet<LocalId>>,
    /// Those calls' variables, never given another value, with the call.
    candidates: Vec<(LocalId, hir::Expr)>,
    /// The other variables bound to a place and never given another value, with its root: one
    /// rooted in a call's variable is one too (`const k = g`).
    rest: Vec<(LocalId, LocalId)>,
    /// Every value a variable is given, and whether it gets a part of it (`const [a] = xs`).
    given: Given<'h>,
    /// The closures it makes.
    closures: Vec<hir::DefId>,
}

type Given<'h> = Vec<(LocalId, &'h hir::Expr, bool)>;

impl<'h> FnLower<'_, 'h> {
    /// Is `l` a variable of this `read` callback naming one of the caller's objects: bound to
    /// a part of what the callback captured (`captured_root`, or of another such variable),
    /// directly as a `for…of` element or in a `match` (`o.a?.set(v)`), and never given another value? Code changing what it
    /// names changes the caller's containers.
    pub(super) fn caller_alias(&mut self, l: LocalId) -> bool {
        if self.read_info.aliases.is_none() {
            let found = match self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                Some(hir::Def::Fn(f)) => {
                    let caps: Vec<LocalId> = f.captures.iter().map(|c| c.inner).collect();
                    let captures = caps.into_iter().filter(|&c| self.caller_capture(c));
                    let captures = captures.collect::<FxHashSet<_>>();
                    let params = self.callers_params(f);
                    let mut b = Bindings {
                        captures,
                        params: params.into_iter().collect(),
                        ..Bindings::default()
                    };
                    b.block(&f.body.block);
                    for d in b.closures.clone() {
                        let changed = self.cx.fn_def(d).captures.iter();
                        let changed = changed.filter(|c| c.mode == hir::PassMode::BorrowMut);
                        b.assigned.extend(changed.map(|c| c.outer));
                    }
                    b.aliases()
                }
                _ => Aliases::default(),
            };
            self.read_info.aliases = Some(found);
        }
        self.read_info
            .aliases
            .as_ref()
            .is_some_and(|a| a.places.contains(&l))
    }

    /// The variables this `read` callback gives what `l` holds, or a part of it.
    pub(super) fn aliases_of(&mut self, l: LocalId) -> Vec<LocalId> {
        self.caller_alias(l);
        let given = self.read_info.aliases.as_ref().map(|a| &a.given);
        let names = given.into_iter().flatten().filter(|&&(v, e, _)| {
            v != l && place_root(super::takes_out::strip(unshared(e))) == Some(l)
        });
        names.map(|&(v, ..)| v).collect()
    }

    /// What a variable of this `read` callback is given: each value, and whether the variable gets a
    /// part of it. Also, does a closure give it one?
    pub(super) fn values_given(&mut self, l: LocalId) -> (Vec<(&'h hir::Expr, bool)>, bool) {
        self.caller_alias(l);
        let Some(a) = self.read_info.aliases.as_ref() else {
            return (vec![], true);
        };
        let given = a.given.iter().filter(|(v, ..)| *v == l);
        let given = given.map(|&(_, e, part)| (e, part)).collect();
        let hir = self.cx.hir;
        (given, a.closures.iter().any(|&d| gives_one(hir, d, l)))
    }

    /// Is `l` a variable of this `read` callback bound to what a method or function takes out
    /// of or reads from the caller's container (`caller_object`: `const g = first(mine)`), and
    /// never given another value? It may also be an object the call made (`LOCAL`), so what
    /// changes it asks which at run time (array/ops.rs `caller_or_own_op`).
    pub(super) fn call_alias(&mut self, l: LocalId) -> bool {
        self.caller_alias(l);
        let Some(a) = self.read_info.aliases.as_mut() else {
            return false;
        };
        if a.calls.is_none() {
            let candidates = std::mem::take(&mut a.candidates);
            let rest = std::mem::take(&mut a.rest);
            a.calls = Some(FxHashSet::default());
            // Each call's first argument may be another of these variables.
            loop {
                let mut grew = false;
                for (v, init) in &candidates {
                    // Only a lock-set object tells at run time whether the call made it.
                    let t = self.sub(self.info[v.0 as usize].ty);
                    if self.call_alias_known(*v)
                        || self.lock_ref(t).is_none()
                        || !self.caller_object(init)
                    {
                        continue;
                    }
                    grew |= self.add_call_alias(*v);
                }
                for &(v, root) in &rest {
                    let t = self.sub(self.info[v.0 as usize].ty);
                    if self.call_alias_known(root) && self.lock_ref(t).is_some() {
                        grew |= self.add_call_alias(v);
                    }
                }
                if !grew {
                    break;
                }
            }
        }
        self.call_alias_known(l)
    }

    fn add_call_alias(&mut self, l: LocalId) -> bool {
        let calls = self
            .read_info
            .aliases
            .as_mut()
            .and_then(|a| a.calls.as_mut());
        calls.is_some_and(|c| c.insert(l))
    }

    fn call_alias_known(&self, l: LocalId) -> bool {
        self.read_info
            .aliases
            .as_ref()
            .and_then(|a| a.calls.as_ref())
            .is_some_and(|c| c.contains(&l))
    }
}

/// Does closure `def`, or one in it, give the variable `l` it captured another value?
fn gives_one(hir: Whole<'_>, def: hir::DefId, l: LocalId) -> bool {
    let hir::Def::Fn(f) = hir.def(def) else {
        return true;
    };
    let Some(c) = f.captures.iter().find(|c| c.outer == l) else {
        return false;
    };
    let mut b = Bindings::default();
    b.block(&f.body.block);
    b.assigned.contains(&c.inner) || b.closures.iter().any(|&d| gives_one(hir, d, c.inner))
}

/// What `caller_alias` looks at in a body.
#[derive(Default)]
pub(super) struct Bindings<'h> {
    captures: FxHashSet<LocalId>,
    /// Its parameters that are the caller's (`callers_params`).
    params: FxHashSet<LocalId>,
    /// Each variable bound to a place, with the place's root.
    bound: Vec<(LocalId, LocalId)>,
    /// Each variable bound to a method's or function's result given a place first.
    called: Vec<(LocalId, hir::Expr)>,
    /// Variables given a value more than once (assigned, or bound twice), or bound to no place.
    changed: FxHashSet<LocalId>,
    /// Variables assigned.
    pub(super) assigned: FxHashSet<LocalId>,
    /// The closures it makes, which may assign what they capture.
    pub(super) closures: Vec<hir::DefId>,
    pub(super) given: Given<'h>,
    /// What it returns.
    pub(super) returns: Vec<&'h hir::Expr>,
}

impl<'h> Bindings<'h> {
    /// The variables of `p` get `e`, or parts of it.
    fn give(&mut self, p: &hir::Pat, e: &'h hir::Expr, part: bool) {
        match &p.kind {
            hir::PatKind::Binding(l, _) => self.given.push((*l, e, part)),
            hir::PatKind::Some(p) => self.give(p, e, part),
            hir::PatKind::Or(ps) => ps.iter().for_each(|p| self.give(p, e, part)),
            hir::PatKind::Variant { args: ps, .. } | hir::PatKind::Tuple(ps) => {
                ps.iter().for_each(|p| self.give(p, e, true));
            }
            hir::PatKind::Adt { fields } => fields.iter().for_each(|(_, p)| self.give(p, e, true)),
            hir::PatKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.give(p, e, true));
                rest.iter().for_each(|l| self.given.push((*l, e, true)));
            }
            _ => {}
        }
    }

    /// `l` bound to `init` (`call`: a variable's own value, not an element of `init`).
    fn bind(&mut self, l: LocalId, init: &hir::Expr, call: bool) {
        if self.bound.iter().any(|(b, _)| *b == l) || self.called.iter().any(|(b, _)| *b == l) {
            self.changed.insert(l);
        }
        let init = unshared(init);
        if let Some(root) = place_root(init) {
            return self.bound.push((l, root));
        }
        self.changed.insert(l);
        // `mine.at(0)!`: the payload of such a call (`caller_object` checks the arms).
        let called = match &init.kind {
            K::Match { scrutinee, .. } => scrutinee,
            _ => init,
        };
        if let (
            true,
            K::Call {
                callee: hir::Callee::Def(..) | hir::Callee::Intrinsic(_),
                args,
            },
        ) = (call, &called.kind)
        {
            if args.first().is_some_and(|a| place_root(a).is_some()) {
                self.called.push((l, init.clone()));
            }
        }
    }

    fn aliases(self) -> Aliases<'h> {
        let given = self.params.iter().filter(|l| !self.assigned.contains(l));
        let mut out: FxHashSet<LocalId> = given.copied().collect();
        loop {
            let before = out.len();
            for &(l, root) in &self.bound {
                if !self.changed.contains(&l)
                    && (self.captures.contains(&root) || out.contains(&root))
                {
                    out.insert(l);
                }
            }
            if out.len() == before {
                break;
            }
        }
        // Bound once: `bind` marked each of them changed for `places`.
        let once = |l: &LocalId| {
            self.bound.iter().all(|(b, _)| b != l)
                && self.called.iter().filter(|(b, _)| b == l).count() == 1
                && !self.assigned.contains(l)
        };
        let candidates = self.called.iter().filter(|(l, _)| once(l)).cloned();
        let rest = self
            .bound
            .iter()
            .filter(|(l, _)| !self.changed.contains(l) && !out.contains(l));
        Aliases {
            candidates: candidates.collect(),
            rest: rest.copied().collect(),
            places: out,
            calls: None,
            given: self.given,
            closures: self.closures,
        }
    }
}

impl<'h> Bindings<'h> {
    /// `block` of a function's body, whose value it returns.
    pub(super) fn body(&mut self, b: &'h hir::Block) {
        self.block(b);
        self.returns.extend(b.value.as_deref());
    }

    fn block(&mut self, b: &'h hir::Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
        if let Some(e) = &b.value {
            self.expr(e);
        }
    }

    fn stmt(&mut self, s: &'h hir::Stmt) {
        use hir::StmtKind as S;
        match &s.kind {
            S::Let { local, init } => {
                if let Some(init) = init {
                    self.bind(*local, init, true);
                    self.given.push((*local, init, false));
                    self.expr(init);
                }
            }
            S::LetPat { pat, init } => {
                self.give(pat, init, false);
                if let hir::PatKind::Binding(l, _) = pat.kind {
                    self.bind(l, init, true);
                }
                self.expr(init);
            }
            S::Expr(init) => self.expr(init),
            S::Return(Some(init)) => {
                self.returns.push(init);
                self.expr(init);
            }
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
                self.give(binding, iter, true);
                if let hir::PatKind::Binding(l, _) = binding.kind {
                    self.bind(l, iter, false);
                }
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

    fn expr(&mut self, e: &'h hir::Expr) {
        if let K::Assign { place, value } | K::CompoundAssign { place, value, .. } = &e.kind {
            if let K::Local(l, _) = place.kind {
                self.given.push((l, value, false));
                self.changed.insert(l);
                self.assigned.insert(l);
            }
        }
        if let K::Closure(d) = &e.kind {
            self.closures.push(*d);
        }
        // `o.a?.set(v)`: the arm's variable is the object `o.a` holds.
        if let K::Match { scrutinee, arms } = &e.kind {
            for a in arms {
                self.give(&a.pat, scrutinee, false);
                let mut p = &a.pat;
                while let hir::PatKind::Some(inner) = &p.kind {
                    p = inner;
                }
                if let hir::PatKind::Binding(l, _) = p.kind {
                    self.bind(l, scrutinee, false);
                }
            }
        }
        match &e.kind {
            K::Block(b) => self.block(b),
            _ => super::frame_envs::children(e, &mut |x| self.expr(x)),
        }
    }
}

impl FnLower<'_, '_> {
    /// Is `l` a variable of this `read` callback that holds only what the callback made of
    /// literals (`const c = [[i, n]]`) and explicit copies (`const c = structuredClone(x.items)`),
    /// and that nothing changes or captures? Stored into the
    /// caller's containers it holds nothing of the caller's or the store's, so it needs no
    /// transfer: it stays the reader's own (`LOCAL`), which code outside read mode ignores and
    /// a later transfer clears (caller_stores.rs `keep_for_caller`).
    pub(super) fn plain_made(&mut self, l: LocalId) -> bool {
        if self.read_info.plain.is_none() {
            let mut p = Plain::default();
            if let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                p.block(&f.body.block);
            }
            let Plain {
                lets,
                mut changed,
                closures,
                uses,
                reads,
                ..
            } = p;
            // A closure may change what it captures.
            for n in closures {
                changed.extend(self.cx.fn_def(n).captures.iter().map(|c| c.outer));
            }
            // A read that yields what can reach a lock-set object (`c[0]`) hands out a part.
            for (v, t) in reads {
                let t = self.sub(t);
                if self.cx.reaches_lock_set(t) {
                    changed.insert(v);
                }
            }
            let mut found = FxHashSet::default();
            for (v, init) in lets {
                // Used once as a whole: the store itself. Any other whole use (bound to another
                // variable, put in a literal, iterated, passed on) could change it or keep it.
                let once = uses.get(&v).copied().unwrap_or(0) <= 1;
                if once && !changed.contains(&v) && self.plain_literal(&init) {
                    found.insert(v);
                }
            }
            self.read_info.plain = Some(found);
        }
        self.read_info
            .plain
            .as_ref()
            .is_some_and(|p| p.contains(&l))
    }

    /// Is `e` an array or object literal of such literals, of explicit copies and of values that
    /// reach no lock-set object (numbers, strings), or an explicit copy itself?
    fn plain_literal(&mut self, e: &hir::Expr) -> bool {
        match &e.kind {
            K::ArrayLit(xs) | K::Tuple(xs) | K::AdtLit { fields: xs, .. } => xs.iter().all(|x| {
                let t = self.sub(x.ty);
                !self.cx.reaches_lock_set(t) || self.plain_literal(x)
            }),
            K::ConstArray(c) => c.elem_exprs(e.span.file).all(|x| {
                let t = self.sub(x.ty);
                !self.cx.reaches_lock_set(t) || self.plain_literal(&x)
            }),
            _ => self.explicit_copy(e),
        }
    }
}

/// `plain_made`'s walk: each variable's initializer; the variables changed, given to a call
/// that may change them, captured, or bound twice; how often each is used as a whole; and what
/// is read out of each (`c.length`, `c[0][1]`), by type.
#[derive(Default)]
struct Plain {
    lets: Vec<(LocalId, hir::Expr)>,
    changed: FxHashSet<LocalId>,
    closures: Vec<hir::DefId>,
    uses: rustc_hash::FxHashMap<LocalId, u32>,
    reads: Vec<(LocalId, hir::TyId)>,
}

impl Plain {
    fn block(&mut self, b: &hir::Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
        if let Some(e) = &b.value {
            self.expr(e);
        }
    }

    fn stmt(&mut self, s: &hir::Stmt) {
        use hir::StmtKind as S;
        match &s.kind {
            S::Let { local, init } => {
                if self.lets.iter().any(|(v, _)| v == local) {
                    self.changed.insert(*local);
                }
                match init {
                    Some(init) => {
                        self.lets.push((*local, init.clone()));
                        self.expr(init);
                    }
                    None => {
                        self.changed.insert(*local);
                    }
                }
            }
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
            K::Local(l, hir::UseMode::BorrowMut) => {
                self.changed.insert(*l);
            }
            K::Local(l, _) => {
                *self.uses.entry(*l).or_insert(0) += 1;
            }
            K::Assign { place, .. } | K::CompoundAssign { place, .. } => {
                if let Some(l) = place_root(place) {
                    self.changed.insert(l);
                }
            }
            K::Closure(n) => self.closures.push(*n),
            K::Field { .. } | K::Index { .. } => {
                // A read out of a variable (`c[0][1]`): what it yields, not the variable.
                let mut x = e;
                let mut indices = vec![];
                while let K::Field { base, .. } | K::Index { base, .. } = &x.kind {
                    if let K::Index { index, .. } = &x.kind {
                        indices.push(&**index);
                    }
                    x = base;
                }
                if let K::Local(l, m) = &x.kind {
                    if *m == hir::UseMode::BorrowMut {
                        self.changed.insert(*l);
                    }
                    self.reads.push((*l, e.ty));
                    indices.into_iter().for_each(|i| self.expr(i));
                    return;
                }
            }
            _ => {}
        }
        match &e.kind {
            K::Block(b) => self.block(b),
            _ => super::frame_envs::children(e, &mut |x| self.expr(x)),
        }
    }
}

/// Does `p` bind `l`?
pub(super) fn binds(p: &hir::Pat, l: LocalId) -> bool {
    use hir::PatKind as P;
    match &p.kind {
        P::Binding(b, _) => *b == l,
        P::Some(p) => binds(p, l),
        P::Variant { args: ps, .. } | P::Tuple(ps) | P::Or(ps) => ps.iter().any(|p| binds(p, l)),
        P::Adt { fields } => fields.iter().any(|(_, p)| binds(p, l)),
        P::Array { elems, rest } => *rest == Some(l) || elems.iter().any(|p| binds(p, l)),
        _ => false,
    }
}

/// `e` without a `Share` around it.
fn unshared(e: &hir::Expr) -> &hir::Expr {
    match &e.kind {
        K::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => &args[0],
        _ => e,
    }
}
