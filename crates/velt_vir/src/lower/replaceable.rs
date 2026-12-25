//! What can replace a value while a call borrows it (stabilize.rs): a borrow through a retained
//! container stays valid only as long as nothing assigns the place it points at, and sharing the
//! value costs a count update per call. Two facts keep the share to the calls that need it:
//!
//! - a field written nowhere but by its own class's constructor (`this.f = v`), or its
//!   initializer, keeps its value for good. Every body is scanned once, on the first question,
//!   for assignments and for places used to modify or move. Fields are told apart by class and
//!   name, and by name for object types, which are structural. A write through `any` or a proxy
//!   can reach any field of an object type, and of a class whose objects some `any` holds or a
//!   proxy may stand for, so a program with one has no such fields there.
//! - a direct callee, with the type arguments of the call, writes only the fields its body names,
//!   in itself and in what it calls directly. One that runs code it can't see (a function value but
//!   those of known_calls.rs, a virtual or interface method, a `dispose` a drop may run, which no
//!   body names) writes what the program's loose code does as well (loose.rs). One with a `new` of
//!   a generic class, an `await` or an intrinsic not known to run no code may write anything.

use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, AdtKind, Callee, DefId, ExprKind as K, StmtKind as S, TyId, TyKind};

use super::callee_stores::Stores;
use super::ctor_writes::LateWrites;
use super::frame_envs::children;
use super::known_calls::{Held, KnownCalls};
use super::quiet::pure_intrinsic;
use super::Cx;

/// The fields some code writes outside constructors.
#[derive(Default, PartialEq, Eq)]
struct Written {
    classes: FxHashSet<(DefId, String)>,
    /// Fields of object types and, through a write on such a view, of any class.
    plain: FxHashSet<String>,
    /// Every field name written.
    names: FxHashSet<String>,
    /// An element of a tuple is written.
    tuples: bool,
    /// The fields whose only change is a move out of them, which other names of the object never
    /// see: it is a share where the object is counted. By name, for any type.
    moved: FxHashSet<String>,
    /// A write the scan cannot name: any field of a type with an assigned field may change.
    keyed: bool,
}

/// The fields the program writes outside constructors (module docs).
#[derive(Default, PartialEq, Eq)]
pub(super) struct FieldWrites {
    /// Any code.
    all: Written,
    /// Code that may run in a call of a function that isn't known (loose.rs).
    loose: Written,
    /// Fields constructors write once others may see the object (ctor_writes.rs).
    pub(super) late: LateWrites,
    /// The direct subclasses of each class.
    subclasses: rustc_hash::FxHashMap<DefId, Vec<DefId>>,
}

/// A direct callee with the type arguments of a call (`Cx::callee_id`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CalleeId(pub(super) u32);

impl CalleeId {
    /// The id numbered `n` (`Cx::callee_stores` keys).
    pub(super) fn of(n: u32) -> CalleeId {
        CalleeId(n)
    }
}

/// A call of a function whose body is known.
pub(super) struct Called {
    pub(super) def: DefId,
    pub(super) targs: Vec<TyId>,
    /// What each argument that is a function is known to be.
    pub(super) fns: Vec<Option<Held>>,
}

/// What one body does.
#[derive(Default)]
pub(super) struct Scan {
    classes: Vec<(DefId, String)>,
    plain: Vec<String>,
    pub(super) names: Vec<String>,
    /// The names of the fields moved from rather than given another value.
    pub(super) moved: Vec<String>,
    /// The place being marked is moved from.
    moving: bool,
    pub(super) tuples: bool,
    pub(super) keyed: bool,
    /// It calls a closure whose body is known.
    pub(super) closures: bool,
    /// It calls a function value, or a method chosen at run time, that isn't known, or drops a
    /// value whose drop can run a `dispose`: what may run is the program's loose code (loose.rs).
    pub(super) unknown: bool,
    /// It runs code the scan can't see.
    pub(super) opaque: bool,
    /// The functions it uses as values.
    pub(super) taken: Vec<DefId>,
    pub(super) calls: Vec<Called>,
    /// The function arguments of its own it calls, by position.
    pub(super) params: u64,
    /// The type arguments the body is asked about with.
    pub(super) targs: Vec<TyId>,
    /// Asked of a callee: is a value it may drop one whose drop can run a `dispose`?
    pub(super) drops: bool,
    /// Asked whether it may free or move an `Atomic` (atomic_held.rs): `Some(true)` when it
    /// assigns, or changes the length of, something that holds one.
    pub(super) atomics: Option<bool>,
    /// `this` in a constructor: a write of a field of it is the field's first value.
    ctor_this: Option<hir::LocalId>,
    /// How many more expressions are looked at, when that is limited (scope_stores.rs).
    pub(super) budget: Option<u32>,
}

impl Written {
    fn add(&mut self, s: &Scan) {
        self.classes.extend(s.classes.iter().cloned());
        self.plain.extend(s.plain.iter().cloned());
        self.names.extend(s.names.iter().cloned());
        self.moved.extend(s.moved.iter().cloned());
        self.tuples |= s.tuples;
        self.keyed |= s.keyed;
    }
}

impl Scan {
    /// To ask what a callee does.
    pub(super) fn of_callee(targs: Vec<TyId>) -> Scan {
        Scan {
            drops: true,
            targs,
            ..Scan::default()
        }
    }

    /// The fields marked: of classes, and the name of each.
    pub(super) fn fields(self) -> (Vec<(DefId, String)>, Vec<String>) {
        (self.classes, self.names)
    }
}

impl<'h> Cx<'h> {
    /// Does some code write field `index` of a value of type `base` after it was made?
    pub(super) fn field_written(&mut self, base: TyId, index: u32) -> bool {
        self.field_written_as(base, index, true)
    }

    /// Does some code give field `index` of a value of type `base` another value after it was
    /// made? A move out of the field is none ([`FieldWrites::moved`]); a tuple's count.
    pub(super) fn field_assigned(&mut self, base: TyId, index: u32) -> bool {
        self.field_written_as(base, index, false)
    }

    pub(super) fn field_written_as(&mut self, base: TyId, index: u32, moves: bool) -> bool {
        super::record::answer("field_written", (base, index, moves), || {
            self.find_field_written(base, index, moves)
        })
    }

    fn find_field_written(&mut self, base: TyId, index: u32, moves: bool) -> bool {
        self.written_in(base, index, moves, |w| &w.all)
    }

    /// May a call of a function value, or of a method chosen at run time, that isn't known give
    /// field `index` of a value of type `base` another value (loose.rs)?
    pub(in crate::lower) fn loose_may_write(&mut self, base: TyId, index: u32) -> bool {
        super::record::answer("loose_may_write", (base, index), || {
            self.written_in(base, index, true, |w| &w.loose) || self.written_late(base, index)
        })
    }

    /// Does the code `of` picks write field `index` of a value of type `base`?
    fn written_in(
        &mut self,
        base: TyId,
        index: u32,
        moves: bool,
        of: impl Fn(&FieldWrites) -> &Written,
    ) -> bool {
        if self.written_by_name(base) {
            return true;
        }
        if self.field_writes.is_none() {
            self.field_writes = Some(Rc::new(self.scan_field_writes()));
        }
        let Some(writes) = self.field_writes.clone() else {
            return true;
        };
        let w = of(&writes);
        match self.kind(base) {
            TyKind::Tuple(_) => w.tuples,
            TyKind::Adt(d, _) => {
                let hir::Def::Adt(a) = self.hir.def(d) else {
                    return true;
                };
                if w.keyed && self.hir.assigned_objects().contains(&d) {
                    return true;
                }
                let Some((root, name)) = self.field_root(d, index) else {
                    return true;
                };
                if moves && w.moved.contains(name) {
                    return true;
                }
                match a.kind {
                    AdtKind::Class => {
                        w.plain.contains(name) || w.classes.contains(&(root, name.to_string()))
                    }
                    _ => w.names.contains(name),
                }
            }
            _ => true,
        }
    }

    /// Can a write by a name only the program's run knows (through `any`, a record view or a proxy)
    /// reach a field of a value of type `base`? Of a class, only where an `any` holds an object of
    /// its hierarchy, or a proxy may stand for one.
    fn written_by_name(&self, base: TyId) -> bool {
        let writes = self.boxing.any_writes.get() || self.boxing.any_try_writes.get();
        match self.class_root_of(base) {
            Some(root) => self.runs_traps(base) || writes && self.boxing.any_held.contains(&root),
            None => writes || self.has_proxies(),
        }
    }

    /// The root class of the hierarchy of the class type `t`.
    pub(super) fn class_root_of(&self, t: TyId) -> Option<DefId> {
        match self.raw_kind(self.ph_rep(t)) {
            TyKind::Adt(d, _) if self.is_class(t) => Some(self.class_root(*d)),
            _ => None,
        }
    }

    /// May reading or writing a value of type `t` run code: a proxy's trap, or a view's?
    fn runs_traps(&self, t: TyId) -> bool {
        self.proxiable(t) || self.record_view(t) || self.array_view(t) || self.tuple_view(t)
    }

    /// Can a call of direct callee `def` write field `index` of a value of type `base`? `None`
    /// for a function value or a method chosen at run time: what the program's loose code writes
    /// (loose.rs).
    pub(super) fn callee_may_write(
        &mut self,
        callee: Option<CalleeId>,
        base: TyId,
        index: u32,
    ) -> bool {
        let Some(c) = callee else {
            return self.loose_may_write(base, index);
        };
        let s = self.stores_of(c);
        self.stores_may_write(s.as_deref(), base, index)
    }

    /// Does `s` (`None`: anything) write field `index` of a value of type `base`?
    pub(super) fn stores_may_write(&mut self, s: Option<&Stores>, base: TyId, index: u32) -> bool {
        let Some(s) = s else {
            return true;
        };
        if s.unknown() && self.loose_may_write(base, index) {
            return true;
        }
        match self.kind(base) {
            TyKind::Tuple(_) => s.tuples(),
            TyKind::Adt(d, _) => match self.field_root(d, index) {
                Some((_, name)) => s.writes(name),
                None => true,
            },
            _ => true,
        }
    }

    /// Can a call of direct callee `def` run a closure? `None` as for
    /// [`callee_may_write`](Self::callee_may_write).
    pub(super) fn callee_runs_closures(&mut self, callee: Option<CalleeId>) -> bool {
        callee
            .and_then(|c| self.stores_of(c))
            .is_none_or(|s| s.closures())
    }

    /// Of a call of `callee` with `args` arguments, those that may reach a function value
    /// (`velt_sema::value_params`).
    pub(super) fn value_param_bits(&mut self, callee: CalleeId, args: usize) -> u64 {
        let def = self.callees[callee.0 as usize].0;
        self.value_param_bits_of(def, args)
    }

    /// [`Self::value_param_bits`] of a call of `def`.
    pub(super) fn value_param_bits_of(&mut self, def: DefId, args: usize) -> u64 {
        super::record::answer("value_params", (def, args), || {
            let hir = self.hir;
            let of = || Rc::new(velt_sema::value_params::of_program(hir.program()));
            let params = self.value_params.get_or_insert_with(of);
            params.of_args(def, args)
        })
    }

    /// The id of direct callee `def` with type arguments `targs`.
    pub(super) fn callee_id(&mut self, def: DefId, targs: &[TyId]) -> CalleeId {
        let known = self.callee_ids.entry(def).or_default();
        if let Some((_, id)) = known.iter().find(|(t, _)| t == targs) {
            return *id;
        }
        let id = CalleeId(self.callees.len() as u32);
        known.push((targs.to_vec(), id));
        self.callees.push((def, targs.to_vec()));
        id
    }

    /// The class or object type declaring field `index` of `d`, and its name.
    pub(super) fn field_root(&self, d: DefId, index: u32) -> Option<(DefId, &'h str)> {
        let hir::Def::Adt(first) = self.hir.def(d) else {
            return None;
        };
        let mut a = first;
        let mut root = d;
        while let Some(TyKind::Adt(b, _)) = a.base.map(|t| self.raw_kind(t)) {
            let hir::Def::Adt(up) = self.hir.def(*b) else {
                break;
            };
            if index as usize >= up.fields.len() {
                break;
            }
            (root, a) = (*b, up);
        }
        a.fields
            .get(index as usize)
            .map(|f| (root, f.name.as_str()))
    }

    pub(super) fn scan_field_writes(&mut self) -> FieldWrites {
        let mut out = FieldWrites::default();
        let hir = self.hir;
        let mut scans = Vec::new();
        for (i, def) in hir.all_defs().iter().enumerate() {
            let mut s = Scan::default();
            match def {
                hir::Def::Adt(a) => {
                    if let Some(TyKind::Adt(b, _)) = a.base.map(|t| self.raw_kind(t)) {
                        let sub = DefId(i as u32);
                        out.subclasses.entry(*b).or_default().push(sub);
                    }
                    for f in &a.fields {
                        f.default.iter().for_each(|e| self.scan_expr(e, &mut s));
                    }
                }
                hir::Def::Global(g) => self.scan_expr(&g.init, &mut s),
                hir::Def::Fn(f) => {
                    s.ctor_this = ctor_this(f);
                    self.scan_block(&f.body.block, &mut s);
                    self.scan_late_writes(f, &mut out.late);
                }
                _ => {}
            }
            scans.push(s);
        }
        let loose = super::loose::of_program(hir, &scans);
        for (s, loose) in scans.into_iter().zip(loose) {
            if loose {
                out.loose.add(&s);
            }
            out.all.add(&s);
        }
        out
    }

    /// Can dropping a value of type `t` run a `dispose`? A class counts with its subclasses, as a
    /// value of it may be one. An interface or `any` value, a function value's environment, a
    /// promise's task and a type parameter may hold anything; inside a generic type, the type
    /// arguments stand for its parameters.
    pub(in crate::lower) fn drops_dispose(&mut self, t: TyId) -> bool {
        super::record::answer("drops_dispose", t, || self.find_drops_dispose(t))
    }

    fn find_drops_dispose(&mut self, t: TyId) -> bool {
        if let Some(&d) = self.dispose_types.get(&t) {
            return d;
        }
        // A type shared by several instances answers for all of them, through its representative.
        let rep = self.ph_rep(t);
        let d = self.mentions_ph(rep) || self.drops_dispose_in(rep, false, &mut Vec::new());
        self.dispose_types.insert(t, d);
        d
    }

    fn drops_dispose_in(&mut self, t: TyId, in_adt: bool, seen: &mut Vec<TyId>) -> bool {
        if seen.contains(&t) {
            return false;
        }
        seen.push(t);
        match self.raw_kind(t).clone() {
            TyKind::Param(_) => !in_adt,
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => {
                self.drops_dispose_in(x, in_adt, seen)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) => {
                self.drops_dispose_in(a, in_adt, seen) || self.drops_dispose_in(b, in_adt, seen)
            }
            TyKind::Tuple(xs) => xs.iter().any(|&x| self.drops_dispose_in(x, in_adt, seen)),
            TyKind::Adt(d, args) => {
                args.iter().any(|&x| self.drops_dispose_in(x, in_adt, seen))
                    || self.def_drops_dispose(d, seen)
            }
            TyKind::Dyn(..)
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_)
            | TyKind::Promise(..)
            | TyKind::Op(..) => true,
            _ => false,
        }
    }

    /// [`drops_dispose_in`](Self::drops_dispose_in) for what definition `d` holds.
    fn def_drops_dispose(&mut self, d: DefId, seen: &mut Vec<TyId>) -> bool {
        let hir = self.hir;
        match hir.def(d) {
            hir::Def::Adt(a) => {
                let subclasses = self
                    .field_writes
                    .clone()
                    .and_then(|w| w.subclasses.get(&d).cloned());
                a.dispose.is_some()
                    || a.fields
                        .iter()
                        .any(|f| self.drops_dispose_in(f.ty, true, seen))
                    || subclasses
                        .iter()
                        .flatten()
                        .any(|&c| self.def_drops_dispose(c, seen))
            }
            hir::Def::Enum(e) => (e.variants.iter())
                .flat_map(|v| v.payload.iter())
                .any(|&p| self.drops_dispose_in(p, true, seen)),
            _ => true,
        }
    }

    /// [`Self::held_fn`] of the expression at `at` (keep/again.rs).
    pub(super) fn held_fn_at(&mut self, at: velt_common::Span) -> Option<Held> {
        let hir = self.hir;
        self.known_calls
            .get_or_insert_with(|| Rc::new(KnownCalls::of(hir)))
            .at(at)
    }

    /// What the callee or argument `e` of a call is known to be, when it is a function.
    fn held_fn(&mut self, e: &hir::Expr) -> Option<Held> {
        let hir = self.hir;
        super::record::answer("held_fn", e.span, || {
            self.known_calls
                .get_or_insert_with(|| Rc::new(KnownCalls::of(hir)))
                .get(e)
        })
    }

    /// Argument `x` of a call. A known function is only lent; a literal's environment is dropped
    /// after the call, with what it owns.
    fn scan_arg(&mut self, x: &hir::Expr, s: &mut Scan) {
        if self.held_fn(x).is_none() {
            return self.scan_expr(x, s);
        }
        note_taken(x, s);
        if let K::Closure(d) = &x.kind {
            self.scan_env(*d, s);
        }
    }

    /// Closure `d` is made here: its environment is dropped with what it owns.
    fn scan_env(&mut self, d: DefId, s: &mut Scan) {
        let f = self.fn_def(d);
        for c in f.captures.iter().filter(|c| c.mode == hir::PassMode::Owned) {
            let t = self.subst(f.body.locals[c.inner.0 as usize].ty, &s.targs);
            s.unknown |= self.drops_dispose(t);
        }
    }

    pub(super) fn scan_block(&mut self, b: &hir::Block, s: &mut Scan) {
        self.scan_rest(&b.stmts, b.value.as_deref(), s);
    }

    /// The statements `stmts` and the value `value` after them.
    pub(super) fn scan_rest(
        &mut self,
        stmts: &[hir::Stmt],
        value: Option<&hir::Expr>,
        s: &mut Scan,
    ) {
        for st in stmts {
            self.scan_stmt(st, s);
        }
        if let Some(e) = value {
            self.scan_expr(e, s);
        }
    }

    fn scan_stmt(&mut self, st: &hir::Stmt, s: &mut Scan) {
        match &st.kind {
            S::Let { init, .. } => {
                if let Some(e) = init {
                    match &e.kind {
                        K::Closure(d) if s.drops => self.scan_env(*d, s),
                        _ => self.scan_expr(e, s),
                    }
                }
            }
            S::LetPat { init, .. } | S::Expr(init) | S::Return(Some(init)) => {
                self.scan_expr(init, s)
            }
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.scan_expr(cond, s);
                self.scan_block(then, s);
                els.iter().for_each(|b| self.scan_block(b, s));
            }
            S::While {
                cond, body, step, ..
            } => {
                self.scan_expr(cond, s);
                self.scan_block(body, s);
                step.iter().for_each(|e| self.scan_expr(e, s));
            }
            S::ForOf { iter, body, .. } => {
                // Only an array's loop calls nothing.
                s.opaque |= !matches!(self.raw_kind(iter.ty), TyKind::Array(_));
                self.scan_expr(iter, s);
                self.scan_block(body, s);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.scan_block(body, s);
                catch.iter().for_each(|(_, b)| self.scan_block(b, s));
                finally.iter().for_each(|b| self.scan_block(b, s));
            }
            S::Block(b) => self.scan_block(b, s),
        }
    }

    pub(super) fn scan_expr(&mut self, e: &hir::Expr, s: &mut Scan) {
        if let Some(left) = &mut s.budget {
            *left = left.saturating_sub(1);
            s.opaque |= *left == 0;
            if s.opaque {
                return;
            }
        }
        if s.drops && !s.unknown {
            let t = self.subst(e.ty, &s.targs);
            s.unknown = self.drops_dispose(t);
        }
        if s.atomics == Some(false) {
            s.atomics = Some(self.changes_atomics_holder(e, &s.targs));
        }
        note_taken(e, s);
        self.scan_traps(e.ty, s);
        // An object lent to be changed is passed as its address: what it is read from keeps it.
        let t = self.subst(e.ty, &s.targs);
        let object = self.is_class(t);
        match &e.kind {
            K::Field {
                mode: hir::UseMode::BorrowMut,
                ..
            }
            | K::UnwrapSome(_, hir::UseMode::BorrowMut)
            | K::UnwrapVariant {
                mode: hir::UseMode::BorrowMut,
                ..
            } if object => {}
            K::Assign { place, value } | K::CompoundAssign { place, value, .. } => {
                // The value the place held is dropped.
                if s.drops && !s.unknown {
                    let t = self.subst(place.ty, &s.targs);
                    s.unknown = self.drops_dispose(t);
                }
                self.scan_place(place, s);
                self.scan_expr(value, s);
                return;
            }
            K::Block(b) => return self.scan_block(b, s),
            K::Field {
                base,
                index,
                mode: mode @ (hir::UseMode::BorrowMut | hir::UseMode::Move),
            } => {
                s.moving = *mode == hir::UseMode::Move;
                self.mark_field(base.ty, *index, s);
                s.moving = false;
            }
            K::UnwrapSome(base, mode @ (hir::UseMode::BorrowMut | hir::UseMode::Move))
            | K::UnwrapVariant {
                expr: base,
                mode: mode @ (hir::UseMode::BorrowMut | hir::UseMode::Move),
                ..
            } => {
                s.moving = *mode == hir::UseMode::Move;
                self.scan_place(base, s);
                s.moving = false;
            }
            K::Await(_) => s.opaque = true,
            K::New { .. } if s.drops => {
                self.scan_new(e.ty, s);
                if let K::New { args, .. } = &e.kind {
                    return args.iter().for_each(|x| self.scan_expr(x, s));
                }
            }
            K::New { .. } => s.opaque = true,
            K::Call { callee, args } => match callee {
                Callee::Def(def, t) => {
                    let targs = t.iter().map(|&x| self.subst(x, &s.targs)).collect();
                    let fns = args.iter().map(|x| self.held_fn(x)).collect();
                    let def = *def;
                    s.calls.push(Called { def, targs, fns });
                    return args.iter().for_each(|x| self.scan_arg(x, s));
                }
                // The callee itself is only read, and never the last reference.
                Callee::Indirect(c) if self.held_fn(c).is_some() => {
                    s.closures = true;
                    match self.held_fn(c) {
                        Some(Held::Closure(def)) => {
                            let targs = s.targs.clone();
                            let fns = args.iter().map(|x| self.held_fn(x)).collect();
                            s.calls.push(Called { def, targs, fns });
                        }
                        Some(Held::Param(i)) if i < 64 => s.params |= 1 << i,
                        _ => s.opaque = true,
                    }
                    note_taken(c, s);
                    return args.iter().for_each(|x| self.scan_arg(x, s));
                }
                Callee::Intrinsic(hir::Intrinsic::KeyWrite) => s.keyed = true,
                // On strings and numbers these only compare or format.
                Callee::Intrinsic(
                    hir::Intrinsic::Hash
                    | hir::Intrinsic::HashBySecret
                    | hir::Intrinsic::KeyEq
                    | hir::Intrinsic::IncludesEq
                    | hir::Intrinsic::Same
                    | hir::Intrinsic::ToString
                    | hir::Intrinsic::TemplateToString
                    | hir::Intrinsic::ConcatToString
                    | hir::Intrinsic::Print
                    | hir::Intrinsic::PrintErr,
                ) if s.drops
                    && args
                        .iter()
                        .all(|a| self.holds_text_or_number(a.ty, &s.targs)) => {}
                // On the word of a number.
                Callee::Intrinsic(i) if s.drops && self.number_atomic(*i, args, &s.targs) => {}
                // Two objects (or null) are compared by address.
                Callee::Intrinsic(hir::Intrinsic::Same)
                    if s.drops && args.iter().all(|a| self.holds_object(a.ty, &s.targs)) => {}
                Callee::Intrinsic(i) => s.opaque |= !runs_nothing(*i),
                Callee::Indirect(_)
                | Callee::Virtual { .. }
                | Callee::Dyn { .. }
                | Callee::ParamMethod { .. } => s.unknown = true,
            },
            _ => {}
        }
        children(e, &mut |x| self.scan_expr(x, s));
    }

    /// Asked of a callee: whatever is done with a value a proxy may stand for may run any code.
    fn scan_traps(&mut self, t: TyId, s: &mut Scan) {
        let b = &self.boxing;
        let views =
            !(b.array_views.is_empty() && b.tuple_views.is_empty() && b.record_views.is_empty());
        if s.drops && !s.opaque && (views || self.has_proxies()) {
            let t = self.subst(t, &s.targs);
            let t = match self.raw_kind(t) {
                TyKind::Option(x, _) => *x,
                _ => t,
            };
            s.opaque = matches!(self.raw_kind(t), TyKind::Param(_)) || self.runs_traps(t);
        }
    }

    /// `new C(…)`: the constructor and the first values of the fields of `C` and its base classes.
    /// A generic class's are given up on, and so is a `new` before which the cycle collector may run
    /// code of the program (a `dispose` of any garbage).
    fn scan_new(&mut self, t: TyId, s: &mut Scan) {
        let ty = self.subst(t, &s.targs);
        s.opaque |= self.new_may_run_code(ty);
        let hir = self.hir;
        let outer = std::mem::take(&mut s.targs);
        let mut at = Some(ty);
        while let Some(c) = at {
            let def = match self.raw_kind(c) {
                TyKind::Adt(d, args) if args.is_empty() => Some(hir.def(*d)),
                _ => None,
            };
            let Some(hir::Def::Adt(a)) = def else {
                s.opaque = true;
                break;
            };
            let inits = a.inherited_inits.iter().map(|i| &i.init);
            let first = a.fields.iter().filter_map(|f| f.default.as_ref());
            first.chain(inits).for_each(|e| self.scan_expr(e, s));
            if let (true, Some(def)) = (c == ty, a.ctor) {
                let targs = self.ctor_type_args(def, ty);
                // A function it is given may be any.
                s.calls.push(Called {
                    def,
                    targs,
                    fns: vec![],
                });
            }
            at = a.base;
        }
        s.targs = outer;
    }

    /// Is a value of type `t` an object of a class or an object type, an array, or one of them or
    /// nothing?
    fn holds_object(&mut self, t: TyId, targs: &[TyId]) -> bool {
        let t = self.subst(t, targs);
        match self.kind(t) {
            TyKind::Array(_) => true,
            TyKind::Adt(d, _) => matches!(self.hir.def(d), hir::Def::Adt(_)),
            TyKind::Option(x, _) => self.holds_object(x, &[]),
            _ => false,
        }
    }

    /// Is a value of type `t` a string, a number or a boolean, or one of them or nothing?
    pub(super) fn holds_text_or_number(&mut self, t: TyId, targs: &[TyId]) -> bool {
        let t = self.subst(t, targs);
        match self.kind(t) {
            TyKind::Str | TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Literal(_) => {
                true
            }
            TyKind::Option(x, _) => self.holds_text_or_number(x, &[]),
            _ => false,
        }
    }

    /// An assignment's target: every field on the way changes (a part stored inline), except
    /// `this.f` in a constructor. Index operands are evaluated.
    fn scan_place(&mut self, p: &hir::Expr, s: &mut Scan) {
        self.scan_traps(p.ty, s);
        if let (K::Field { base, .. }, Some(this)) = (&p.kind, s.ctor_this) {
            if matches!(base.kind, K::Local(l, _) if l == this) {
                return;
            }
        }
        match &p.kind {
            K::Field { base, index, .. } => {
                self.mark_field(base.ty, *index, s);
                self.scan_place(base, s);
            }
            K::Index { base, index, .. } => {
                let moving = std::mem::take(&mut s.moving);
                self.scan_expr(index, s);
                s.moving = moving;
                self.scan_place(base, s);
            }
            K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base)
            | K::Upcast(base)
            | K::Cast(base) => self.scan_place(base, s),
            K::Local(..) => {}
            _ => {
                s.moving = false;
                self.scan_expr(p, s)
            }
        }
    }

    pub(super) fn mark_field(&mut self, base: TyId, index: u32, s: &mut Scan) {
        match self.raw_kind(base) {
            // A `[X, ...A]` of a generic body is a tuple in every instantiation (a union of
            // tuples at a union `A`).
            TyKind::Tuple(_) | TyKind::Op(hir::TyOp::TupleRest(_), _) => s.tuples = true,
            TyKind::Adt(d, _) => {
                let d = *d;
                let Some((root, name)) = self.field_root(d, index) else {
                    s.keyed = true;
                    return;
                };
                let name = name.to_string();
                if s.moving {
                    return s.moved.push(name);
                }
                match self.hir.def(d) {
                    hir::Def::Adt(a) if a.kind == AdtKind::Class => {
                        s.classes.push((root, name.clone()))
                    }
                    _ => s.plain.push(name.clone()),
                }
                s.names.push(name);
            }
            _ => s.keyed = true,
        }
    }
}

/// Add the function `e` uses as a value, if it is one.
fn note_taken(e: &hir::Expr, s: &mut Scan) {
    if let K::FnRef(d, _) | K::Closure(d) = &e.kind {
        s.taken.push(*d);
    }
}

/// `this` of a constructor.
pub(super) fn ctor_this(f: &hir::FnDef) -> Option<hir::LocalId> {
    let ctor = f.self_ty.is_some() && f.name.ends_with(".constructor");
    ctor.then(|| f.params.first().map(|p| p.local)).flatten()
}

/// Does intrinsic `i` run no code but its own, whatever it is given?
fn runs_nothing(i: hir::Intrinsic) -> bool {
    use hir::Intrinsic as I;
    pure_intrinsic(i)
        || matches!(
            i,
            I::Share
                | I::HoldsNull
                | I::IsExactClass
                | I::NullAs
                | I::Panic
                | I::StrConcat
                | I::ArrayWithCapacity
                | I::ArrayZeroed
                | I::ArrayPush
                | I::ArrayPop
                | I::ArraySwap
                | I::ArrayRemove
                | I::ArrayTake
                | I::ArrayTruncate
                | I::ArrayClearPair
                | I::ArraySetLen
                | I::ArrayReserve
                | I::ArrayDataPtr
                | I::MayAlias
                | I::AddressArray
                | I::StrbufPushAsciiWord
                | I::StrStoreWords
                | I::StrbufPushAsciiWords
        )
}
