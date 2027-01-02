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
    self, Callee, DefId, Expr, ExprKind as E, Intrinsic as I, LocalId, StmtKind as S, TyId, UseMode,
};

use super::gives::{gives_parameter, GIVES};
use super::strip;
use crate::lower::whole::Whole;
use crate::lower::{cfunc, record, Cx, FnLower, LkMode, Work};
use crate::vir::{FuncId, Operand};

impl FnLower<'_, '_> {
    /// Does closure `def` change a variable it captured, where the value may reach a lock-set
    /// object?
    pub(in crate::lower) fn changes_captured(&mut self, def: DefId) -> bool {
        !self.variables_changed(def).is_empty()
    }

    /// Does closure `def`, made in `Work::ReadOwn` code, change a variable of the code outside
    /// every read so?
    pub(in crate::lower) fn changes_callers(&mut self, def: DefId) -> bool {
        let found = self.variables_changed(def);
        found.into_iter().any(|l| self.caller_capture(l))
    }

    /// Does closure `def`, given only what the code outside every read holds (`callers_params`),
    /// change one of its parameters so?
    pub(in crate::lower) fn changes_params(&mut self, def: DefId) -> bool {
        let f = self.cx.fn_def(def);
        let roots = (self.outside_params(f).into_iter())
            .map(|l| (l, l))
            .collect();
        !self.variables_changed_in(f, roots).is_empty()
    }

    /// The code of `def`, a closure of this one's recursive group (itself, often) called here:
    /// in `Work::ReadOwn` code it is the callback's own code as this one is, which tells the
    /// caller's variables it changes.
    pub(in crate::lower) fn sibling_code(&mut self, def: DefId) -> FuncId {
        let work = Work::Fn(def, self.targs.clone());
        let own = self.own_captures
            && self.mode == LkMode::Read
            && self.cx.closure_parent(def).is_some()
            && self.runs_as_callers(def);
        match own {
            true => self.cx.func_read_own(work, self.own_deep),
            false => self.cx.func(work),
        }
    }

    /// The same for its value, which may be called anywhere, as `closure_value` picks it.
    pub(in crate::lower) fn sibling_value_code(&mut self, def: DefId) -> Operand {
        let work = Work::Fn(def, self.targs.clone());
        let f = self.cx.fn_def(def);
        let asks = self.mode == LkMode::Checked || self.own_captures;
        if !asks || f.is_async || f.is_generator || !self.cx.has_lock_set() {
            return cfunc(self.cx.func(work));
        }
        if !self.runs_as_callers(def) {
            return cfunc(self.cx.func(work));
        }
        let caller = cfunc(self.cx.func(Work::ByMode(Box::new(work.clone()))));
        if self.own_captures {
            return caller;
        }
        let reader = cfunc(self.cx.func(work));
        self.code_by_mode(reader, caller)
    }

    /// The variables of this function that closure `def` changes so.
    pub(in crate::lower) fn variables_changed(&mut self, def: DefId) -> Vec<LocalId> {
        let hir = self.cx.hir;
        let hir::Def::Fn(f) = hir.def(def) else {
            return vec![];
        };
        let roots = f.captures.iter().map(|c| (c.inner, c.outer)).collect();
        self.variables_changed_in(f, roots)
    }

    pub(in crate::lower) fn variables_changed_in(
        &mut self,
        f: &hir::FnDef,
        roots: FxHashMap<LocalId, LocalId>,
    ) -> Vec<LocalId> {
        let hir = self.cx.hir;
        let found = scan(hir, &f.body.block, roots);
        let mut out = vec![];
        for (l, t, how) in found {
            if out.contains(&l) {
                continue;
            }
            let t = self.sub(t);
            let counts = match how {
                How::Assigned => self.cx.reaches_lock_set(t) || self.cx.is_dynamic(t),
                How::Passed(d, i) => {
                    self.cx.reaches_lock_set(t) && self.cx.changes_arg(d, i as u32)
                }
                How::Made(class, i) => {
                    self.cx.reaches_lock_set(t) && self.cx.ctor_changes(class, i)
                }
                How::Given(ts) => self.array_counts(t, &ts),
                How::Slot(r, slot, i) => {
                    let r = self.sub(r);
                    self.cx.reaches_lock_set(t) && self.slot_changes(r, slot, i)
                }
            };
            if counts {
                out.push(l);
            }
        }
        out
    }

    /// Does an array of type `ty` given values of types `ts` (`xs.push(v)`) need the counts of
    /// the code holding it: read mode changes no array of the lock set it did not make, and holds
    /// a lock-set object uncounted, also in a new object (`xs.push(new Box(item))`)? A closure
    /// kept is left to takes_out.rs `runs_own`.
    fn array_counts(&mut self, ty: TyId, ts: &[TyId]) -> bool {
        self.cx.lock_counted(ty)
            || ts.iter().any(|&t| {
                let t = self.sub(t);
                self.cx.reaches_lock_set(t) && !self.fn_value_type(t)
            })
    }
}

/// One change of a variable, whole or a part: the variable and the type of what is changed.
type Change = (LocalId, TyId, How);

#[derive(Clone)]
enum How {
    /// Given another value.
    Assigned,
    /// Passed as a parameter of a function, which may change it.
    Passed(DefId, usize),
    /// Given to `new` of a class, whose constructor may change it.
    Made(DefId, usize),
    /// An array changed by a call given values of these types, without what was taken out of
    /// one before.
    Given(Vec<TyId>),
    /// Passed as an argument of a method slot of a receiver of this type, whose code may change
    /// it.
    Slot(TyId, u32, usize),
}

/// What `body` changes of the variables `roots` names (a local of `body` → the variable).
fn scan(hir: Whole<'_>, body: &hir::Block, roots: FxHashMap<LocalId, LocalId>) -> Vec<Change> {
    scan_made(hir, body, roots, FxHashSet::default())
}

/// [`scan`], where the variables `made` are containers made for what they hold.
fn scan_made(
    hir: Whole<'_>,
    body: &hir::Block,
    roots: FxHashMap<LocalId, LocalId>,
    made: FxHashSet<LocalId>,
) -> Vec<Change> {
    let roots = roots.into_iter().map(|(l, v)| (l, vec![v])).collect();
    let mut s = Scan {
        hir,
        made,
        bound: FxHashSet::default(),
        taken: FxHashSet::default(),
        roots,
        found: vec![],
    };
    s.block(body);
    s.found
}

/// Is the place `e` used to change it (`xs` in `xs.push(v)`)?
fn changed_in_place(e: &Expr) -> bool {
    let mode = match &e.kind {
        E::Local(_, m)
        | E::Field { mode: m, .. }
        | E::Index { mode: m, .. }
        | E::UnwrapSome(_, m)
        | E::UnwrapVariant { mode: m, .. } => m,
        _ => return false,
    };
    *mode == UseMode::BorrowMut
}

/// May `callee` change the array `a`, a part of whichever member of a union has it (`u.all.push(x)`)? Each
/// arm names it once more, as what is only read.
fn member_changed(callee: &Callee, a: &Expr) -> bool {
    let reads = matches!(
        callee,
        Callee::Intrinsic(
            I::ArrayLen | I::ArrayByteLength | I::ArrayReadAddress | I::ArrayBytesWritten
        )
    );
    !reads && matches!(crate::lower::unset_reads::unshared(a).kind, E::Match { .. })
}

/// Does `e` make a container of what it is given?
fn makes(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::AdtLit { .. } | E::New { .. } | E::ArrayLit(_) | E::Tuple(_)
    )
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

/// Asked for in place of a parameter's number ([`Cx::changes_arg`]): does constructor `def` change what the
/// object it makes holds, more than the object's own fields?
const HELD: u32 = GIVES - 1;

impl Cx<'_> {
    /// Does `new` of `class` change its argument `i`, or a part of it, in the constructor: as
    /// the parameter, or as what the new object holds (`this.k = k; this.k.all.push(m)`)?
    pub(in crate::lower) fn ctor_changes(&mut self, class: DefId, i: usize) -> bool {
        let Some(c) = ctor_of(self.hir, class) else {
            return false;
        };
        self.changes_arg(c, 1 + i as u32)
            || self.changes_arg(c, HELD)
            || inits_change_held(self.hir, class, &mut FxHashSet::default())
    }

    /// Does function `def` change what its parameter `i` names, a part of it? By its body and those
    /// it gives the parameter to. `i` may be [`GIVES`] or [`HELD`].
    pub(in crate::lower) fn changes_arg(&mut self, def: DefId, i: u32) -> bool {
        record::answer("changes_arg", (def, i), |_| {
            if let Some(&known) = self.changed_args.get(&(def, i)) {
                return known;
            }
            let changes = match i {
                GIVES => gives_parameter(self.hir, def, &mut FxHashSet::default()),
                HELD => changes_held(self.hir, def, &mut FxHashSet::default()),
                _ => changes_param(self.hir, def, i as usize, &mut FxHashSet::default()),
            };
            self.changed_args.insert((def, i), changes);
            changes
        })
    }
}

/// [`Cx::changes_arg`], with what was asked on the way.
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
    (found.into_iter()).any(|(_, _, how)| match how {
        How::Passed(d, i) => changes_param(hir, d, i, seen),
        How::Made(class, i) => made_changes(hir, class, i, seen),
        How::Assigned | How::Given(_) | How::Slot(..) => true,
    })
}

fn made_changes(
    hir: Whole<'_>,
    class: DefId,
    i: usize,
    seen: &mut FxHashSet<(DefId, usize)>,
) -> bool {
    ctor_of(hir, class).is_some_and(|c| {
        changes_param(hir, c, i + 1, seen)
            || changes_held(hir, c, seen)
            || inits_change_held(hir, class, seen)
    })
}

/// The same of an initializer of a field (`n = this.k.all.push(m)`), which runs after a base class's
/// constructor.
fn inits_change_held(hir: Whole<'_>, class: DefId, seen: &mut FxHashSet<(DefId, usize)>) -> bool {
    if !seen.insert((class, HELD as usize)) {
        return false;
    }
    let hir::Def::Adt(a) = hir.def(class) else {
        return false;
    };
    let name = |d| match hir.def(d) {
        hir::Def::Fn(f) => f.name.clone(),
        _ => String::new(),
    };
    let own = a.fields.iter().filter_map(|f| f.default.as_ref());
    let inits: Vec<&Expr> = (own.chain(a.inherited_inits.iter().map(|i| &i.init)))
        .filter(|e| !matches!(e.kind, E::Lit(_)))
        .collect();
    inits.into_iter().any(|e| {
        let Some((this, _)) = velt_sema::init_this_of(e, &name) else {
            return false;
        };
        let body = hir::Block {
            stmts: vec![],
            value: Some(Box::new(e.clone())),
            span: e.span,
        };
        block_changes_held(hir, &body, this, seen)
    })
}

/// The constructor `new` of `class` runs: its own or the nearest base class's.
fn ctor_of(hir: Whole<'_>, class: DefId) -> Option<DefId> {
    match hir.def(class) {
        hir::Def::Adt(a) => a.ctor,
        _ => None,
    }
}

/// Does constructor `def` change what the object it makes holds ([`HELD`])? A method it calls on the
/// object that changes the object at all may.
fn changes_held(hir: Whole<'_>, def: DefId, seen: &mut FxHashSet<(DefId, usize)>) -> bool {
    if !seen.insert((def, HELD as usize)) {
        return false;
    }
    let hir::Def::Fn(f) = hir.def(def) else {
        return false;
    };
    let Some(this) = f.params.first().map(|p| p.local) else {
        return false;
    };
    block_changes_held(hir, &f.body.block, this, seen)
}

fn block_changes_held(
    hir: Whole<'_>,
    body: &hir::Block,
    this: LocalId,
    seen: &mut FxHashSet<(DefId, usize)>,
) -> bool {
    let (roots, made) = ([(this, this)], [this]);
    let found = scan_made(
        hir,
        body,
        FxHashMap::from_iter(roots),
        FxHashSet::from_iter(made),
    );
    (found.into_iter()).any(|(_, _, how)| match how {
        // `super(k)`
        How::Passed(d, 0) if is_ctor(hir, d) => changes_held(hir, d, seen),
        How::Passed(d, i) => changes_param(hir, d, i, seen),
        How::Made(class, i) => made_changes(hir, class, i, seen),
        How::Assigned | How::Given(_) | How::Slot(..) => true,
    })
}

fn is_ctor(hir: Whole<'_>, def: DefId) -> bool {
    let hir::Def::Fn(f) = hir.def(def) else {
        return false;
    };
    let class = f.self_ty.map(|t| hir.types().kind(t).clone());
    matches!(class, Some(hir::TyKind::Adt(d, _)) if ctor_of(hir, d) == Some(def))
}

struct Scan<'h> {
    hir: Whole<'h>,
    /// Each local that names a variable or a part of one, or of several (`[a, b]`).
    roots: FxHashMap<LocalId, Vec<LocalId>>,
    /// Those bound to a container the body made around them: changing that changes nothing of theirs.
    made: FxHashSet<LocalId>,
    /// The locals of `roots` the body bound to a part of one: giving such a local itself another
    /// value changes nothing of the variable's.
    bound: FxHashSet<LocalId>,
    /// The locals the body bound to what a call took out of an array of a variable's.
    taken: FxHashSet<LocalId>,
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
                    if self.takes(e) {
                        self.taken.insert(*local);
                    }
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
                let inner = |c: &hir::Capture| Some((c.inner, self.roots.get(&c.outer)?.clone()));
                let mut s = Scan {
                    hir: self.hir,
                    roots: f.captures.iter().filter_map(inner).collect(),
                    made: FxHashSet::default(),
                    bound: FxHashSet::default(),
                    taken: FxHashSet::default(),
                    found: vec![],
                };
                s.made.extend(
                    (f.captures.iter())
                        .filter(|c| self.made.contains(&c.outer))
                        .map(|c| c.inner),
                );
                s.block(&f.body.block);
                self.found.extend(s.found);
                return;
            }
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                // A closure made here: `runs_own` looks at what it captured (`o.f = () => n`).
                if !matches!(strip(value).kind, E::Closure(_)) {
                    self.changed(place);
                }
                self.expr(value);
                // A variable itself is no use of one.
                if !matches!(place.kind, E::Local(..)) {
                    crate::lower::frame_envs::children(place, &mut |x| self.expr(x));
                }
                return;
            }
            // (First what is in the arguments: a `match` there binds variables.)
            E::Call { callee, args } => {
                args.iter().for_each(|x| self.expr(x));
                if let Callee::Indirect(f) = callee {
                    self.expr(f);
                }
                self.call(callee, args);
                return;
            }
            E::New { def, args, .. } => {
                for (i, a) in args.iter().enumerate() {
                    for root in self.root(a) {
                        self.found.push((root, a.ty, How::Made(*def, i)));
                    }
                }
            }
            E::Match { scrutinee, arms } => {
                arms.iter().for_each(|a| self.bind(&a.pat, scrutinee));
            }
            _ => {}
        }
        crate::lower::frame_envs::children(e, &mut |x| self.expr(x));
    }

    /// Note that the variables of `p` are bound to parts of `e`.
    fn bind(&mut self, p: &hir::Pat, e: &Expr) {
        let mut locals = vec![];
        bindings(p, &mut locals);
        locals.into_iter().for_each(|l| self.bind_to(l, e));
    }

    fn bind_to(&mut self, l: LocalId, e: &Expr) {
        let roots = self.root(e);
        if !roots.is_empty() {
            self.roots.entry(l).or_default().extend(roots);
            self.bound.insert(l);
            let whole = match &strip(e).kind {
                E::Local(from, _) => self.made.contains(from),
                _ => makes(strip(e)),
            };
            if whole {
                self.made.insert(l);
            }
        }
    }

    /// Note what a call of `callee` may change of the variables `args` names.
    fn call(&mut self, callee: &Callee, args: &[Expr]) {
        for (i, a) in args.iter().enumerate() {
            let roots = self.root(a);
            if roots.is_empty() {
                continue;
            }
            let own = matches!(&strip(a).kind, E::Local(l, _) if self.made.contains(l));
            let changed = changed_in_place(a) || member_changed(callee, a);
            let how = match (callee, changed) {
                (_, true) if i == 0 && self.array(a.ty) => {
                    if own {
                        continue;
                    }
                    let mut given = vec![];
                    args[1..].iter().for_each(|v| self.given(v, &mut given));
                    How::Given(given)
                }
                // An object is passed as it is, whoever changes it.
                (Callee::Def(d, _), _) => How::Passed(*d, i),
                (
                    Callee::Intrinsic(
                        I::AnySet
                        | I::AnySetIndex
                        | I::AnyCall
                        | I::GeneratorResume
                        | I::GeneratorResumeWith,
                    ),
                    _,
                ) => How::Assigned,
                (Callee::Intrinsic(_), _) => continue,
                (Callee::Virtual { slot } | Callee::Dyn { slot, .. }, _) => {
                    How::Slot(args[0].ty, *slot, i)
                }
                // Code not known here may change what it is given (rw_calls/as_caller.rs).
                _ => How::Assigned,
            };
            for &root in &roots {
                self.found.push((root, a.ty, how.clone()));
            }
        }
    }

    fn array(&self, ty: TyId) -> bool {
        matches!(self.hir.types().kind(ty), hir::TyKind::Array(_))
    }

    /// Is `e` a call changing an array of a variable's, whose result is what it took out?
    fn takes(&self, e: &Expr) -> bool {
        match &strip(e).kind {
            E::Call { args, .. } => args.first().is_some_and(|a| {
                changed_in_place(a) && self.array(a.ty) && !self.root(a).is_empty()
            }),
            _ => false,
        }
    }

    /// Adds the types of the values an array is given by argument `v` that were not taken out
    /// of one before: of each element of a rest parameter's array.
    fn given(&self, v: &Expr, out: &mut Vec<TyId>) {
        match &strip(v).kind {
            E::ArrayLit(xs) => xs.iter().for_each(|x| self.given(x, out)),
            _ if self.was_taken(v) => {}
            _ => out.push(v.ty),
        }
    }

    fn was_taken(&self, e: &Expr) -> bool {
        let e = strip(e);
        matches!(&e.kind, E::Local(l, _) if self.taken.contains(l)) || self.takes(e)
    }

    /// The variables the place `e` is, or is a part of, also seen as a wider type or put into an
    /// object made here.
    fn root(&self, e: &Expr) -> Vec<LocalId> {
        let all = |xs: &[Expr]| xs.iter().flat_map(|x| self.root(x)).collect();
        match &strip(e).kind {
            E::Local(l, _) => self.roots.get(l).cloned().unwrap_or_default(),
            E::Field { base: x, .. }
            | E::Index { base: x, .. }
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::Downcast(x)
            | E::Upcast(x)
            | E::WrapSome(x)
            | E::Cast(x)
            | E::ToDyn { expr: x, .. } => self.root(x),
            E::If { then, els, .. } => [self.root(then), self.root(els)].concat(),
            E::Match { arms, .. } => arms.iter().flat_map(|a| self.root(&a.body)).collect(),
            E::Block(b) => b.value.as_deref().map(|v| self.root(v)).unwrap_or_default(),
            E::Assign { value: x, .. } => self.root(x),
            E::Logical { lhs, rhs, .. } => [self.root(lhs), self.root(rhs)].concat(),
            E::AdtLit { fields: xs, .. }
            | E::Variant { args: xs, .. }
            | E::New { args: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs) => all(xs),
            // What a method reads from it (`m.get(k)!.n = v`), or makes of it (`any` of a value).
            E::Call { args, .. } => args.first().map(|a| self.root(a)).unwrap_or_default(),
            _ => vec![],
        }
    }

    /// Note that the place `place` is given another value.
    fn changed(&mut self, place: &Expr) {
        if let E::Local(l, _) = &place.kind {
            if self.bound.contains(l) {
                return;
            }
        }
        // A field of a container made here is the container's.
        if let E::Field { base, .. } | E::Index { base, .. } = &place.kind {
            if matches!(&strip(base).kind, E::Local(l, _) if self.made.contains(l)) {
                return;
            }
        }
        for root in self.root(place) {
            self.found.push((root, place.ty, How::Assigned));
        }
    }
}
