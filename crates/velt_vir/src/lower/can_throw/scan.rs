//! What may throw in a body, outside a `try` whose `catch` takes it, and the functions the body
//! makes values.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{
    AdtKind, Block, Callee, Def, DefId, DynMemberKind, Expr, ExprKind as E, Intrinsic as I,
    LocalDef, LocalId, Mentions, Pat, PatKind, Program, StmtKind as S, TyId, TyKind,
};

use super::super::any_eq::nothing_lit;
use super::super::any_proxy::PRELUDE_PROXY;
use super::super::async_fn::embedded_call;
use super::super::frame_envs::children;
use super::super::live_tags::picks_member;
use super::super::proxy_typed::{own_slots, private_name};
use super::promises::Walked;
use super::stored_lists::place;
use super::traps::{handler_by_std, is_proxy_ctor, Makes};
use super::types::viewable;
use super::{record_views, texts, Source, Viewed};

mod marks;

/// The types views have (`Program::object_views`), each with the accessors of the objects they are
/// views of: `None` for one at a type known only per instantiation.
pub(super) type Views = Vec<(Option<TyId>, Vec<Source>)>;

/// The [`Views`] of `p`. Only where every function type has one error type: elsewhere an object with
/// an accessor that throws has no view (velt_sema `Ctx::accessor_throws`).
pub(super) fn views(p: &Program) -> Views {
    let Some(members) = p
        .dyn_members
        .as_ref()
        .filter(|_| p.types.one_error.is_some())
    else {
        return vec![];
    };
    let of = |s: TyId| -> Vec<Source> {
        let d = match p.types.kind(s) {
            TyKind::Adt(d, _) => d,
            // A literal with accessors, by the interface of its own.
            TyKind::Dyn(i, _) => {
                let Def::Interface(def) = p.def(*i) else {
                    return vec![];
                };
                let slots = 0..def.methods.len() as u32;
                return slots.map(|k| Source::Slot(*i, k)).collect();
            }
            _ => return vec![],
        };
        let accessors = (members.get(d).into_iter().flatten())
            .filter(|m| matches!(m.kind, DynMemberKind::Getter | DynMemberKind::Setter));
        accessors.map(|m| Source::Fn(m.def, vec![])).collect()
    };
    (p.object_views.pairs.iter())
        .map(|&(s, t)| ((!p.object_views.anywhere).then_some(t), of(s)))
        .filter(|(_, found)| !found.is_empty())
        .collect()
}

/// The closure that a callee is known to be.
pub(super) type KnownCallee<'v> = dyn Fn(&Expr) -> Option<DefId> + 'v;

pub(super) struct Scan<'p, 'v> {
    pub(super) p: &'p Program,
    pub views: Option<&'v Views>,
    /// The types no proxy and no view stands in for (standing.rs).
    pub never_proxies: Option<&'v FxHashSet<DefId>>,
    /// May a field read here run a proxy's trap that throws, with nothing of velt_sema's at the place to say so?
    pub traps: bool,
    /// Is it a constructor's body?
    pub ctor: bool,
    /// Does it ask for an accessor as a function (`Intrinsic::AnyAccessor`)?
    pub asks_accessors: bool,
    /// Is it a function of std whose assertions never fail, as it says that it throws nothing?
    pub sure: bool,
    /// Does it make a proxy, and one whose handler std writes ([`handler_by_std`])?
    pub makes: Makes,
    /// The constants that hold an object that is no array.
    pub no_arrays: FxHashSet<LocalId>,
    /// The body's variables, where it is a function's.
    pub locals: &'p [LocalDef],
    /// What a `==` of an `any` may call, which velt_sema counts as nothing: std's `anyLooseEq`.
    pub loose_eq: Option<DefId>,
    /// The array types whose values may be views (array_view.rs), in a program with traps that may
    /// throw: what is done with one may run a trap.
    pub arrays: Option<&'v Viewed>,
    /// The closure a callee is known to hold, where that says what the call throws.
    pub known: Option<&'v KnownCallee<'v>>,
    /// The record types whose values may be views (record_views.rs); `None`: any may.
    pub records: Option<&'v Viewed>,
    pub found: Vec<Source>,
    /// The named functions made values, and the closures, each with the value's type.
    pub made: Vec<(DefId, Vec<TyId>, TyId)>,
    pub closures: Vec<(DefId, TyId)>,
    /// The functions whose address is taken.
    pub addresses: Vec<DefId>,
    /// The function types whose values go into memory as they are, or come out of it.
    pub raw: Vec<TyId>,
    /// What it calls and which promises it makes, where one error type is all's (promises.rs).
    pub walked: Option<Walked>,
    /// Does a `finally` block have a source, or is another generator embedded?
    finally_throws: bool,
    /// In how many `try` blocks with a `catch` this is.
    caught: u32,
    /// The variables that hold a generator a call has just made, with its function.
    pub(super) made_here: FxHashMap<LocalId, (DefId, Vec<TyId>)>,
    /// The list literals that are only stored ([`Scan::stored`]), by their place.
    pub(super) fresh: FxHashSet<usize>,
}

/// Is there a `finally` block in `b`, the body of a generator, that has something that may throw,
/// or a loop over another generator, whose close may?
pub(in crate::lower) fn finally_may_throw(p: &Program, b: &Block) -> bool {
    let mut w = Scan::new(p);
    w.block(b);
    w.finally_throws
}

/// The classes of std no proxy stands in for, whose methods lowering calls where an expression has
/// no call: a bigint is a value (compared, tested, a key of a `Map`), and a `Proxy` is one itself
/// (proxy_close.rs `add_proxiable`), whose own fields tell what it is.
const NO_PROXY: [&str; 2] = [velt_common::std_item!(math_bigint, "BigInt"), PRELUDE_PROXY];

impl<'p> Scan<'p, '_> {
    pub(super) fn new(p: &'p Program) -> Self {
        Scan {
            p,
            views: None,
            never_proxies: None,
            traps: false,
            ctor: false,
            asks_accessors: false,
            sure: false,
            makes: Makes::default(),
            no_arrays: FxHashSet::default(),
            locals: &[],
            loose_eq: None,
            arrays: None,
            known: None,
            records: None,
            found: vec![],
            made: vec![],
            closures: vec![],
            addresses: vec![],
            raw: vec![],
            walked: None,
            caught: 0,
            made_here: FxHashMap::default(),
            fresh: FxHashSet::default(),
            finally_throws: false,
        }
    }

    pub(super) fn source(&mut self, s: Source) {
        if self.caught == 0 && !self.found.contains(&s) {
            self.found.push(s);
        }
    }

    /// What an `await` of the promise `x` throws, or a join of it.
    fn awaited(&mut self, x: &Expr) {
        match self.p.types.kind(x.ty) {
            TyKind::Promise(_, err) if self.never(*err) => return,
            _ => {}
        }
        let E::Call { callee, args } = &x.kind else {
            return self.source(self.held(x.ty));
        };
        match (callee, args.as_slice()) {
            (Callee::Def(d, _), _) if self.promises(*d) => self.source(Source::Body(*d)),
            // What the executor or C settles has no slot for an error, only what the host does.
            (Callee::Def(d, _), _) if matches!(self.p.def(*d), Def::ExternFn(x) if x.is_async && x.host.is_none()) =>
                {}
            (Callee::Intrinsic(I::Sleep | I::YieldNow | I::PromiseAt), _) => {}
            // It rejects with what the generator throws, not with what others of a `bool` do.
            (Callee::Intrinsic(I::AsyncGeneratorResume | I::AsyncGeneratorReturn), [g]) => {
                self.generator(g);
            }
            (Callee::Intrinsic(I::PromiseAll | I::PromiseRace), [ps]) => match &ps.kind {
                E::ArrayLit(ps) | E::Tuple(ps) => ps.iter().for_each(|p| self.awaited(p)),
                _ => self.source(self.held(x.ty)),
            },
            _ => self.source(self.held(x.ty)),
        }
    }

    /// What an `await` of a value of type `t` throws: with one error type for all, what promises of its value's type do.
    fn held(&self, t: TyId) -> Source {
        match self.p.types.kind(t) {
            TyKind::Promise(v, _)
                if self.p.types.one_error.is_some()
                    && !self.p.types.may_mention(*v, Mentions::PARAM) =>
            {
                Source::Promise(*v)
            }
            _ => Source::Always,
        }
    }

    /// Is `d` an async function (no generator)?
    fn promises(&self, d: DefId) -> bool {
        matches!(self.p.def(d), Def::Fn(f) if f.is_async && !f.is_generator)
    }

    pub(super) fn never(&self, t: TyId) -> bool {
        matches!(self.p.types.kind(t), TyKind::Never)
    }

    /// A call of a value of type `t`, where that is a function type.
    fn called(&mut self, t: TyId) {
        if let TyKind::FnPtr { throws, .. } = self.p.types.kind(t) {
            if !self.never(*throws) {
                self.source(Source::Value(t));
            }
        }
    }

    pub(super) fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            if self.p.throwing_ops.contains(&s.span) {
                self.source(Source::Always);
            }
            self.stmt(&s.kind);
        }
        if let Some(e) = &b.value {
            self.value(e);
        }
    }

    fn stmt(&mut self, s: &S) {
        match s {
            S::Let { init, .. } | S::Return(init) => {
                if let (S::Let { local, .. }, Some(made)) =
                    (s, init.as_ref().and_then(embedded_call))
                {
                    self.made_here.insert(*local, (made.0, made.1.to_vec()));
                }
                if let Some(e) = init {
                    self.kept(e);
                    self.value(e);
                    if let S::Let { local, .. } = s {
                        self.declared(*local, e);
                    }
                }
            }
            S::LetPat { pat, init } => {
                self.apart(init.ty, pat);
                self.pattern(pat);
                self.value(init);
            }
            S::Expr(e) => self.value(e),
            S::If { cond, then, els } => {
                self.value(cond);
                if !self.known_false(cond) {
                    self.block(then);
                }
                if let Some(b) = els {
                    self.block(b);
                }
            }
            S::While {
                cond, body, step, ..
            } => {
                self.value(cond);
                self.block(body);
                if let Some(e) = step {
                    self.value(e);
                }
            }
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                match self.p.types.kind(iter.ty) {
                    TyKind::Array(x) => self.apart(*x, binding),
                    _ => self.apart(iter.ty, binding),
                }
                self.pattern(binding);
                self.generator(iter);
                self.value(iter);
                self.block(body);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                // Without a local nothing was found to catch: what throws there is no error.
                let takes = matches!(catch, Some((Some(_), _)));
                self.caught += u32::from(takes);
                self.block(body);
                self.caught -= u32::from(takes);
                if let Some((_, b)) = catch {
                    self.block(b);
                }
                if let Some(b) = finally {
                    // Alone: what is in it may be found in the body already.
                    let found = std::mem::take(&mut self.found);
                    let caught = std::mem::take(&mut self.caught);
                    self.block(b);
                    self.finally_throws |= !self.found.is_empty();
                    self.caught = caught;
                    let own = std::mem::replace(&mut self.found, found);
                    own.into_iter().for_each(|s| self.source(s));
                }
            }
            S::Break(_) | S::Continue(_) => {}
            S::Block(b) => self.block(b),
        }
    }

    fn apart(&mut self, t: TyId, pat: &Pat) {
        if let Some(w) = &mut self.walked {
            w.taken_apart(self.p, t, pat);
        }
    }

    pub(super) fn value(&mut self, e: &Expr) {
        // (velt_sema marks a field's read in a program that makes a proxy, whatever the type.)
        let trapless = self.trapless(e) || self.wraps_read(e);
        if self.p.throwing_ops.contains(&e.span) && !trapless {
            let of = self.record_marked(e).unwrap_or(Source::Always);
            self.source(of);
        }
        if !self.fresh.remove(&place(e)) {
            if let Some(s) = self.viewed_array(e.ty) {
                self.source(s);
            }
        }
        if let Some(w) = &mut self.walked {
            walk(self.p, w, e);
        }
        match &e.kind {
            E::Block(b) => return self.block(b),
            E::Throw(x) if !self.never(x.ty) => self.source(Source::Always),
            E::Await(x) => {
                self.awaited(x);
            }
            // (`this` in a constructor is a new object, no proxy.)
            E::Field { base, .. } => {
                let new = self.ctor && matches!(base.kind, E::Local(LocalId(0), _));
                if !new && !trapless {
                    self.viewed(Some(base.ty));
                }
            }
            // A write a view may refuse (any_set_tested.rs).
            E::Assign { place, .. } if self.refused_write(place) => self.source(Source::Always),
            E::Assign { place, value } => self.assigned(place, value),
            E::AdtLit { fields, .. } | E::ArrayLit(fields) | E::Tuple(fields) => {
                fields.iter().for_each(|x| self.stored(x));
            }
            E::Closure(d) => self.closures.push((*d, e.ty)),
            E::FnRef(d, targs) => self.made.push((*d, targs.clone(), e.ty)),
            E::New {
                def,
                type_args,
                args,
            } => {
                args.iter().for_each(|x| self.stored(x));
                if let Def::Adt(a) = self.p.def(*def) {
                    if let Some(c) = a.ctor {
                        // (Of a class of the program's that has none of its own too.)
                        if matches!(self.p.def(c), Def::Fn(f) if is_proxy_ctor(&f.name)) {
                            self.makes_proxy(args.first(), false);
                        }
                        // An inherited one has the base's arguments: asked for any.
                        let own = matches!(self.p.def(c), Def::Fn(f) if f.self_ty.is_some_and(
                            |t| matches!(self.p.types.kind(t), TyKind::Adt(o, _) if o == def)));
                        let args = if own { type_args.to_vec() } else { vec![] };
                        self.source(Source::Fn(c, args));
                    }
                }
                self.source(Source::Inits(*def, Some(type_args.to_vec())));
            }
            E::Call { callee, args } => self.call(callee, args, e.ty),
            E::Match { scrutinee, arms } => {
                if arms.iter().any(|a| picks_member(&a.pat)) && self.asks_tag(scrutinee.ty) {
                    self.source(Source::Always);
                }
                arms.iter().for_each(|a| self.pattern(&a.pat));
            }
            _ => {}
        }
        children(e, &mut |x| self.value(x));
    }

    /// Is `place` a field whose writes velt_sema had tested (view_refusal/tested.rs)?
    fn refused_write(&self, place: &Expr) -> bool {
        let tested = &self.p.object_views.tested;
        let E::Field { base, index, .. } = &place.kind else {
            return false;
        };
        let (false, TyKind::Adt(d, _)) = (tested.is_empty(), self.p.types.kind(base.ty)) else {
            return false;
        };
        let Def::Adt(a) = self.p.def(*d) else {
            return false;
        };
        let name = a.fields.get(*index as usize).map(|f| f.name.as_str());
        tested.iter().any(|(_, _, f)| Some(f.as_str()) == name)
    }

    /// What an operation on a value of type `t` may run, if that may be an array or a tuple that is a
    /// view of a proxy ([`Scan::arrays`]). Of an array of a type parameter's elements each instance says.
    fn viewed_array(&self, t: TyId) -> Option<Source> {
        let viewed = self.arrays?;
        let types = &self.p.types;
        let list = matches!(types.kind(t), TyKind::Array(_) | TyKind::Tuple(_));
        if !list || !viewed.may(self.p, types, t) {
            return None;
        }
        Some(match types.kind(t) {
            TyKind::Array(_) => Source::Viewed(t),
            _ => Source::View,
        })
    }

    /// Is `e` a read of a field or a call of a method that runs no trap ([`Scan::no_trap`])?
    fn trapless(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Field { base, index, .. } => self.no_trap(base.ty, *index),
            E::Call { callee, args } => {
                self.method_no_trap(callee, args) || self.says_itself(callee, args)
            }
            _ => false,
        }
    }

    /// Does `e` only show what a read or a call within it, written at the same place, gives as
    /// another type (`this.left` where it is known not to be `null`)? What velt_sema says of the place
    /// is said of that one, which is visited next.
    fn wraps_read(&self, e: &Expr) -> bool {
        let (E::UnwrapSome(x, _)
        | E::UnwrapVariant { expr: x, .. }
        | E::ToDyn { expr: x, .. }
        | E::WrapSome(x)
        | E::Upcast(x)
        | E::Downcast(x)
        | E::Cast(x)) = &e.kind
        else {
            return false;
        };
        let read = matches!(&x.kind, E::Field { .. })
            || matches!(&x.kind, E::Call { callee, args }
                if self.method(callee, args).is_some() || self.says_itself(callee, args));
        x.span == e.span && (read || self.wraps_read(x))
    }

    /// Does a read of field `index` of a value of type `t` run no trap whatever the program's proxies
    /// do: one of a type none of them stands in for, or a private field, which no trap answers for
    /// (`Cx::private_field`)?
    fn no_trap(&self, t: TyId, index: u32) -> bool {
        let TyKind::Adt(d, _) = self.p.types.kind(t) else {
            return false;
        };
        let private = matches!(self.p.def(*d), Def::Adt(a)
            if a.fields.get(index as usize).is_some_and(|f| private_name(a, f)));
        private || self.stands_for_none(*d)
    }

    /// Is `d` a class or an object type that no proxy stands in for ([`Scan::never_proxies`])?
    fn stands_for_none(&self, d: DefId) -> bool {
        self.never_proxies.is_some_and(|n| n.contains(&d))
    }

    /// A pattern reads the value it takes apart, which may be a proxy.
    fn pattern(&mut self, p: &Pat) {
        if self.p.throwing_ops.contains(&p.span) {
            self.source(Source::Always);
        }
        if let (PatKind::Array { .. } | PatKind::Tuple(_), Some(s)) =
            (&p.kind, self.viewed_array(p.ty))
        {
            self.source(s);
        }
        match &p.kind {
            PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
                ps.iter().for_each(|p| self.pattern(p));
            }
            PatKind::Array { elems, .. } => elems.iter().for_each(|p| self.pattern(p)),
            PatKind::Adt { fields } => {
                let adt = match self.p.types.kind(p.ty) {
                    TyKind::Adt(d, _) => Some(*d),
                    _ => None,
                };
                self.viewed(adt.map(|_| p.ty));
                // (velt_sema marks the read of a field at the name it gives.)
                let none = adt.is_some_and(|d| self.stands_for_none(d));
                let names = |p: &Pat| matches!(p.kind, PatKind::Binding(..));
                (fields.iter().filter(|(_, p)| !(none && names(p))))
                    .for_each(|(_, p)| self.pattern(p));
            }
            PatKind::Some(p) => self.pattern(p),
            PatKind::Wildcard
            | PatKind::Binding(..)
            | PatKind::Lit(_)
            | PatKind::None
            | PatKind::InstanceOf(_) => {}
        }
    }

    /// A read or a write of a field of a value of type `t` (`None`: any), which may be a view.
    fn viewed(&mut self, t: Option<TyId>) {
        if let Some(TyKind::Adt(d, _)) = t.map(|t| self.p.types.kind(t)) {
            if self.stands_for_none(*d) {
                return;
            }
        }
        // (A `struct` is a value of its own, never a proxy.)
        let object = |t| match self.p.types.kind(t) {
            TyKind::Adt(d, _) => !matches!(self.p.def(*d), Def::Adt(a) if a.kind == AdtKind::Struct
                    || NO_PROXY.contains(&a.name.as_str()) || own_slots(a)),
            TyKind::Dyn(..) => true,
            _ => false,
        };
        match t {
            _ if !self.traps => {}
            None => self.source(Source::Getter),
            Some(t) if object(t) => self.source(Source::View),
            Some(_) => {}
        }
        for (view, found) in self.views.into_iter().flatten() {
            let may = match (t, view) {
                (Some(t), Some(v)) => viewable(self.p, &self.p.types, t, *v),
                // (A view of any type: of an object, as a proxy is.)
                (Some(t), None) => object(t),
                (None, _) => true,
            };
            if may {
                found.iter().for_each(|s| self.source(s.clone()));
            }
        }
    }

    /// The class and the receiver of the method that `callee` calls, if it does.
    fn method<'e>(&self, callee: &Callee, args: &'e [Expr]) -> Option<(DefId, &'e Expr)> {
        let own = match callee {
            Callee::Virtual { .. } => true,
            Callee::Def(d, _) => matches!(self.p.def(*d), Def::Fn(f) if f.self_ty.is_some()),
            _ => false,
        };
        let of = args.first().filter(|_| own)?;
        match self.p.types.kind(of.ty) {
            TyKind::Adt(d, _) if matches!(self.p.def(*d), Def::Adt(a) if a.kind == AdtKind::Class) => {
                Some((*d, of))
            }
            _ => None,
        }
    }

    /// Does the call of a method read it past every trap: is its receiver of a class that no proxy
    /// stands in for? (A `Record`'s own refuse for themselves.)
    fn method_no_trap(&self, callee: &Callee, args: &[Expr]) -> bool {
        let record = |d: DefId| matches!(self.p.def(d), Def::Adt(a) if a.name == velt_common::std_item!(prelude_record, "Record"));
        self.method(callee, args)
            .is_some_and(|(d, _)| !record(d) && self.stands_for_none(d))
    }

    fn call(&mut self, callee: &Callee, args: &[Expr], ret: TyId) {
        // A proxy's method is read by its trap first.
        if let Some((_, of)) = self.method(callee, args) {
            let private = matches!(callee, Callee::Def(d, _)
                if matches!(self.p.def(*d), Def::Fn(f) if f.name.contains(".#")));
            if !private && !(self.ctor && matches!(of.kind, E::Local(LocalId(0), _))) {
                self.viewed(Some(of.ty));
            }
        }
        match callee {
            Callee::Def(d, targs) => {
                self.arguments(self.p.def(*d), args);
                if let Def::Fn(f) = self.p.def(*d) {
                    if handler_by_std(&f.name) {
                        self.makes_proxy(args.first(), true);
                    } else if is_proxy_ctor(&f.name) {
                        // (Of a class of its own: after `this`.)
                        self.makes_proxy(args.get(1), false);
                    }
                    if crate::lower::fault_variants::ranged(self.p, f, args) {
                        self.source(Source::Always);
                    }
                    // Lowered here where an element may have no text (template/symbol_join.rs).
                    let refuses = args
                        .first()
                        .is_some_and(|a| texts::refused(self.p, &self.p.types, a.ty));
                    if refuses
                        && f.name.starts_with("std/prelude/array_")
                        && f.name.ends_with(".join")
                    {
                        self.source(Source::Always);
                    }
                }
                // The call of an async function throws nothing, what it throws is its promise's; nor that
                // of a generator function, whose errors come out of its generator's steps.
                if matches!(self.p.def(*d), Def::Fn(_)) && !super::solve::quiet_call(self.p, *d) {
                    self.source(Source::Fn(*d, targs.clone()));
                }
            }
            Callee::Indirect(f) => match self.known.and_then(|callee| callee(f)) {
                Some(d) if !super::solve::quiet_call(self.p, d) => self.source(Source::Known(d)),
                _ => self.called(f.ty),
            },
            Callee::Virtual { slot } => {
                let of = args.first().map(|r| self.p.types.kind(r.ty));
                if let (Some(TyKind::Adt(d, _)), true) = (of, self.p.types.one_error.is_some()) {
                    let class = super::solve::slot_class(self.p, *d, *slot);
                    return self.source(Source::Slot(class, *slot));
                }
                let m = match of {
                    Some(TyKind::Adt(d, _)) => match self.p.def(*d) {
                        Def::Adt(a) => a.vtable.get(*slot as usize).copied(),
                        _ => None,
                    },
                    _ => None,
                };
                match m {
                    Some(m) => self.source(Source::Fn(m, vec![])),
                    None => self.source(Source::Always),
                }
            }
            Callee::Dyn { slot, .. } => match args.first().map(|r| self.p.types.kind(r.ty)) {
                Some(TyKind::Dyn(i, _)) => self.source(Source::Slot(*i, *slot)),
                _ => self.source(Source::Always),
            },
            Callee::ParamMethod { iface, slot, .. } => self.source(Source::Slot(*iface, *slot)),
            // (`FnMayThrow` asks of a function, and calls none.)
            Callee::Intrinsic(I::Attempt | I::FnMayThrow) => {}
            Callee::Intrinsic(I::ToString | I::ConcatToString | I::TemplateToString) => {
                args.iter().for_each(|a| self.text(a.ty));
            }
            // Of a type parameter's object, which may be a record or an `any`, whose own access may
            // run an accessor or refuse.
            Callee::Intrinsic(I::KeyRead | I::KeyWrite) => self.source(Source::Always),
            // A type assertion or a conversion that failed, and a value that isn't there, are a
            // `TypeError`.
            Callee::Intrinsic(I::Panic) if velt_sema::hir::panic_leaves(args, self.sure) => {
                self.source(Source::Always);
            }
            Callee::Intrinsic(
                i @ (I::RecordViewGet | I::RecordViewSync | I::RecordViewSet | I::RecordViewDelete),
            ) => {
                let of = args.first().map(|r| r.ty);
                let throws = of.and_then(|t| record_views::source(self.p, self.records, *i, t));
                if let Some(s) = throws {
                    self.source(s);
                }
            }
            Callee::Intrinsic(I::FnAddress | I::ExportedAddress | I::CFunctionOf) => {
                for a in args {
                    if let E::FnRef(d, _) = &a.kind {
                        self.addresses.push(*d);
                    }
                }
            }
            // Lowered with a call of the class's copying method (whole_copies.rs).
            Callee::Intrinsic(I::WholeSource) => {
                if let TyKind::Adt(d, targs) = self.p.types.kind(args[0].ty) {
                    if let Some((copy, ..)) = self.p.whole_copies.get(d) {
                        self.source(Source::Fn(*copy, targs.clone()));
                    }
                }
            }
            Callee::Intrinsic(i) => {
                self.asks_accessors |= matches!(i, I::AnyAccessor);
                let of = match i {
                    I::SlotTake => Some(ret),
                    I::SlotPut | I::SlotStore | I::SlotTransfer => args.last().map(|a| a.ty),
                    _ => None,
                };
                self.raw.extend(of.filter(|&t| {
                    let own = self.p.types.may_mention(t, Mentions::PARAM);
                    !own && matches!(self.p.types.kind(t), TyKind::FnPtr { .. })
                }));
                self.finally_throws |= matches!(i, I::GeneratorEmbed | I::YieldDelegate);
                // (A function pushed to a list isn't called, and a generator shared runs no step.)
                for a in args.iter().filter(|_| !quiet(*i)) {
                    self.called(a.ty);
                    // (Nor does what makes a generator run a step of it.)
                    if !matches!(i, I::GeneratorEmbed) {
                        self.generator(a);
                    }
                }
                // (`x == null` compares no object with anything.)
                if matches!(i, I::AnyLooseEq | I::LooseEq) && args.iter().any(nothing_lit) {
                    return;
                }
                if let (I::AnyLooseEq | I::LooseEq, Some(d)) = (i, self.loose_eq) {
                    return self.source(Source::Fn(d, vec![]));
                }
                // What is done with an `any` may run any code, or refuse with a `TypeError`.
                if quiet(*i) {
                    return;
                }
                if self.any(ret) || args.iter().any(|a| self.any(a.ty)) {
                    // (Handed on, moved or compared as it is; only `object` asks what it is.)
                    let moved = matches!(i, I::AnyTo) && self.any(ret) && !self.object(ret)
                        || matches!(i, I::SlotTake | I::SlotPut | I::SlotStore | I::SlotTransfer)
                        || matches!(i, I::SameValue);
                    if !moved && !self.tested(*i, args) {
                        self.source(Source::Always);
                    }
                }
            }
        }
    }

    /// Is it the read of a variable that holds what a test before it found, as nothing assigns it?
    fn tested(&self, i: I, args: &[Expr]) -> bool {
        let [x] = args else { return false };
        let read = match &x.kind {
            E::Call {
                callee: Callee::Intrinsic(I::Share),
                args,
            } => args.first(),
            _ => Some(x),
        };
        let kept = |x: &Expr| {
            matches!(x.kind, E::Local(l, _)
                if self.locals.get(l.0 as usize).is_some_and(|l| !l.mutable && !l.boxed))
        };
        i == I::AnyTo && self.p.tested_reads.contains(&x.span) && read.is_some_and(kept)
    }

    fn object(&self, t: TyId) -> bool {
        matches!(self.p.types.kind(t), TyKind::Dyn(d, _) if self.p.object == Some(*d))
    }

    fn any(&self, t: TyId) -> bool {
        matches!(self.p.types.kind(t), TyKind::Dyn(d, _)
            if [self.p.unknown, self.p.object, self.p.function].contains(&Some(*d))
                || self.p.any_impl.is_some_and(|i| self.p.impls[i as usize].iface == *d))
    }
}

/// Notes what `e` itself calls and which promises it makes.
fn walk(p: &Program, w: &mut Walked, e: &Expr) {
    w.settling(p, e);
    match &e.kind {
        E::Local(l, _) => w.reject_read |= w.reject == Some(*l),
        E::FnRef(d, targs) => _ = w.calls.insert(Source::Fn(*d, targs.clone())),
        E::Closure(d) => {
            w.calls.insert(Source::Body(*d));
            if let Def::Fn(c) = p.def(*d) {
                w.reject_read |= (c.captures.iter()).any(|c| w.reject == Some(c.outer));
            }
        }
        E::New { def, type_args, .. } => {
            if let Def::Adt(a) = p.def(*def) {
                w.calls
                    .extend(a.ctor.map(|c| Source::Fn(c, type_args.to_vec())));
            }
            w.calls
                .insert(Source::Inits(*def, Some(type_args.to_vec())));
        }
        E::Call { callee, args } => match callee {
            Callee::Def(d, targs) => match p.def(*d) {
                Def::Fn(_) => _ = w.calls.insert(Source::Fn(*d, targs.clone())),
                Def::ExternFn(x) if x.is_async && x.host.is_none() => {}
                _ => w.given(p, e.ty),
            },
            Callee::Intrinsic(i) => w.intrinsic(p, *i, args, e.ty),
            _ => {}
        },
        _ => {}
    }
}

/// Is `i` one that throws nothing whatever its operands hold: that moves, shares, stores or prints a
/// value, or tells what it is?
pub(super) fn quiet(i: I) -> bool {
    use I::*;
    matches!(
        i,
        Share | ArrayPush | ArrayPop | ArraySwap | ArrayRemove | ArrayTake | ArrayMove
    ) || matches!(i, Print | PrintErr | Inspect | InspectNested | Uncaught)
        || matches!(i, NeedsDrop | NeedsTransfer | HoldsNull | NullAs | IsObject)
        || matches!(i, IsNull | IsNullish | MayBeUndefined | HoldsDynamic)
        || matches!(
            i,
            FieldAbsent | FieldPresent | SharedNew | MutexNew | RwLockNew
        )
        || matches!(
            i,
            ThreadLocalGet | ThreadLocalSet | Identity | ToAny | NoteStdUse
        )
        || matches!(
            i,
            AnyTypeof | AnyTruthy | AnyStrictEq | AnyTag | AnyZeroSign
        )
        || matches!(
            i,
            AnyUnboundMethod | AnyMethodCalled | AnyIsList | AnyIsArray
        )
        || matches!(i, AnyRecordSymbols | AnySymbolField | AnyProxyTarget)
        || matches!(i, AnyPromise | AnyIsPromise | AnyAccessor | AnyHasAccessor)
        || matches!(i, AnyToExact | AnyReflectInfo | AnyReflectCount)
        || matches!(i, AnyReflectName | AnyReflectOptional | AnyClassText)
}
