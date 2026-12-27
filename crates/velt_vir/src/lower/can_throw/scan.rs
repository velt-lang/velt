//! What may throw in a body, outside a `try` whose `catch` takes it, and the functions the body
//! makes values.

use rustc_hash::FxHashSet;
use velt_sema::hir::{
    AdtKind, Block, Callee, Def, DefId, DynMemberKind, Expr, ExprKind as E, Intrinsic as I,
    LocalId, Mentions, Pat, PatKind, Program, StmtKind as S, TyId, TyKind,
};

use super::super::any_proxy::PRELUDE_PROXY;
use super::super::frame_envs::children;
use super::super::proxy_typed::own_slots;
use super::promises::Walked;
use super::types::{alike, viewable};
use super::{Source, Viewed};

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

pub(super) struct Scan<'p, 'v> {
    p: &'p Program,
    pub views: Option<&'v Views>,
    /// The types no proxy and no view stands in for (standing.rs).
    pub never_proxies: Option<&'v FxHashSet<DefId>>,
    /// May a field read here run a proxy's trap that throws, with nothing of velt_sema's at the
    /// place to say so?
    pub traps: bool,
    /// Is it a constructor's body?
    pub ctor: bool,
    /// What a `==` of an `any` may call, which velt_sema counts as nothing: std's `anyLooseEq`.
    pub loose_eq: Option<DefId>,
    /// The array types whose values may be views of a proxy (array_view.rs), in a program with
    /// traps that may throw: what is done with one may run a trap.
    pub arrays: Option<(&'v [TyId], &'v Viewed)>,
    /// The array types an `any` is converted to, and those of fields read, which a proxy's trap
    /// answers with an `any`.
    pub from_any: Vec<TyId>,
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
            loose_eq: None,
            arrays: None,
            from_any: vec![],
            found: vec![],
            made: vec![],
            closures: vec![],
            addresses: vec![],
            raw: vec![],
            walked: None,
            caught: 0,
            finally_throws: false,
        }
    }

    fn source(&mut self, s: Source) {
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
            (Callee::Intrinsic(I::PromiseAll | I::PromiseRace), [ps]) => match &ps.kind {
                E::ArrayLit(ps) | E::Tuple(ps) => ps.iter().for_each(|p| self.awaited(p)),
                _ => self.source(self.held(x.ty)),
            },
            _ => self.source(self.held(x.ty)),
        }
    }

    /// What an `await` of a value of type `t` throws: with one error type for all, what promises of
    /// its value's type do.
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

    fn never(&self, t: TyId) -> bool {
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
                if let Some(e) = init {
                    self.value(e);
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
                self.block(then);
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
                self.generator(iter.ty);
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
        if self.p.throwing_ops.contains(&e.span) {
            self.source(Source::Always);
        }
        if let Some(s) = self.viewed_array(e.ty) {
            self.source(s);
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
                if !(self.ctor && matches!(base.kind, E::Local(LocalId(0), _))) {
                    self.viewed(Some(base.ty));
                }
                self.converted(e.ty);
            }
            // A write a view may refuse (any_set_tested.rs).
            E::Assign { place, .. } if self.refused_write(place) => self.source(Source::Always),
            E::Closure(d) => self.closures.push((*d, e.ty)),
            E::FnRef(d, targs) => self.made.push((*d, targs.clone(), e.ty)),
            E::New { def, type_args, .. } => {
                if let Def::Adt(a) = self.p.def(*def) {
                    if let Some(c) = a.ctor {
                        // An inherited one has the base's arguments: asked for any.
                        let own = matches!(self.p.def(c), Def::Fn(f) if f.self_ty.is_some_and(
                            |t| matches!(self.p.types.kind(t), TyKind::Adt(o, _) if o == def)));
                        let args = if own { type_args.clone() } else { vec![] };
                        self.source(Source::Fn(c, args));
                    }
                }
                self.source(Source::Inits(*def, Some(type_args.clone())));
            }
            E::Call { callee, args } => self.call(callee, args, e.ty),
            E::Match { scrutinee, arms } => {
                if self.asks_tag(scrutinee.ty) {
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

    /// Does a `match` on a value of type `t` read the tag of the object it is a view of
    /// (live_tags.rs)? A field of another object, which may be an accessor, or hold what is no tag.
    fn asks_tag(&self, t: TyId) -> bool {
        let types = &self.p.types;
        let t = match types.kind(t) {
            TyKind::Option(x, _) => *x,
            _ => t,
        };
        !self.p.object_views.tested.is_empty()
            && matches!(types.kind(t), TyKind::Adt(d, _)
                if matches!(self.p.def(*d), Def::Enum(e) if e.is_union))
    }

    /// What an operation on a value of type `t` may run, if that may be an array that is a view of
    /// a proxy ([`Scan::arrays`]). Of an array of a type parameter's elements each instance says.
    fn viewed_array(&self, t: TyId) -> Option<Source> {
        let (views, viewed) = self.arrays.filter(|(v, _)| !v.is_empty())?;
        let types = &self.p.types;
        if !matches!(types.kind(t), TyKind::Array(_)) || !viewed.may(self.p, types, t) {
            return None;
        }
        if types.may_mention(t, Mentions::PARAM) {
            return Some(Source::Viewed(t));
        }
        let generic = |v: &TyId| types.may_mention(*v, Mentions::PARAM);
        let may = |v: &TyId| generic(v) && alike(self.p, types, *v, t, &mut vec![]);
        (views.contains(&t) || views.iter().any(may)).then_some(Source::Getter)
    }

    /// Notes the array types in `t`, what an `any` is converted to: also those a union's members
    /// have (in the union's own type parameters, which may be anything).
    fn converted(&mut self, t: TyId) {
        let (mut open, mut seen) = (vec![t], vec![]);
        while let Some(t) = open.pop() {
            match self.p.types.kind(t) {
                TyKind::Array(e) => {
                    if !self.from_any.contains(&t) {
                        self.from_any.push(t);
                        open.push(*e);
                    }
                }
                TyKind::Option(e, _) => open.push(*e),
                TyKind::Adt(d, _) if !seen.contains(d) => {
                    if let Def::Enum(e) = self.p.def(*d) {
                        if e.is_union {
                            seen.push(*d);
                            open.extend(e.variants.iter().flat_map(|v| &v.payload));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// A pattern reads the value it takes apart, which may be a proxy.
    fn pattern(&mut self, p: &Pat) {
        if self.p.throwing_ops.contains(&p.span) {
            self.source(Source::Always);
        }
        match &p.kind {
            PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
                ps.iter().for_each(|p| self.pattern(p));
            }
            PatKind::Array { elems, .. } => elems.iter().for_each(|p| self.pattern(p)),
            PatKind::Adt { fields } => {
                self.viewed(None);
                for (_, p) in fields {
                    self.converted(p.ty);
                    self.pattern(p);
                }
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
            if self.never_proxies.is_some_and(|n| n.contains(d)) {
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
        if self.traps && t.is_none_or(object) {
            self.source(Source::Getter);
        }
        for (view, found) in self.views.into_iter().flatten() {
            let may = match (t, view) {
                (Some(t), Some(v)) => viewable(self.p, &self.p.types, t, *v),
                _ => true,
            };
            if may {
                found.iter().for_each(|s| self.source(s.clone()));
            }
        }
    }

    fn call(&mut self, callee: &Callee, args: &[Expr], ret: TyId) {
        match callee {
            Callee::Def(d, targs) => {
                // The call of an async function throws nothing: what it throws is its promise's.
                if let Def::Fn(f) = self.p.def(*d) {
                    // A generic function may give what it read of a field of its type parameter.
                    if matches!(self.p.types.kind(f.ret), TyKind::Param(_)) {
                        self.converted(ret);
                    }
                    // Lowered here where an element may have no text (template/symbol_join.rs).
                    let refuses = args.first().is_some_and(|a| self.refuses_text(a.ty, 0));
                    if refuses
                        && f.name.starts_with("std/prelude/array_")
                        && f.name.ends_with(".join")
                    {
                        self.source(Source::Always);
                    }
                }
                if matches!(self.p.def(*d), Def::Fn(_)) && !self.promises(*d) {
                    self.source(Source::Fn(*d, targs.clone()));
                }
            }
            Callee::Indirect(f) => self.called(f.ty),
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
            Callee::Intrinsic(I::Attempt) => {}
            // A view's source may refuse it.
            Callee::Intrinsic(I::ToString | I::ConcatToString | I::TemplateToString)
                if args.iter().any(|a| self.object(a.ty)) =>
            {
                match args.iter().any(|a| self.refuses_text(a.ty, 0)) {
                    true => self.source(Source::Always),
                    false => self.source(Source::Text),
                }
            }
            // Of a type parameter's object, which may be a record or an `any`, whose own access may
            // run an accessor or refuse.
            Callee::Intrinsic(I::KeyRead | I::KeyWrite) => self.source(Source::Always),
            // A type assertion or a conversion that failed is a `TypeError`.
            Callee::Intrinsic(I::Panic)
                if matches!(args, [Expr { kind: E::Lit(velt_sema::hir::Lit::Str(s)), .. }]
                    if velt_sema::hir::failed_conversion(s).or(velt_sema::hir::failed_assertion(s)).is_some()) =>
            {
                self.source(Source::Always);
            }
            Callee::Intrinsic(I::RecordViewGet) => self.source(Source::Getter),
            Callee::Intrinsic(I::RecordViewSet | I::RecordViewDelete) => {
                self.source(Source::Always);
            }
            Callee::Intrinsic(I::FnAddress | I::ExportedAddress | I::CFunctionOf) => {
                for a in args {
                    if let E::FnRef(d, _) = &a.kind {
                        self.addresses.push(*d);
                    }
                }
            }
            Callee::Intrinsic(i) => {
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
                for a in args {
                    self.called(a.ty);
                    self.generator(a.ty);
                }
                if args.iter().any(|a| self.any(a.ty)) {
                    self.converted(ret);
                }
                if let (I::AnyLooseEq | I::LooseEq, Some(d)) = (i, self.loose_eq) {
                    return self.source(Source::Fn(d, vec![]));
                }
                // What is done with an `any` may run any code, or refuse with a `TypeError`.
                if quiet(*i) {
                    return;
                }
                if self.any(ret) || args.iter().any(|a| self.any(a.ty)) {
                    self.source(Source::Always);
                }
            }
        }
    }

    /// What steps a generator of type `t` throws its errors.
    fn generator(&mut self, t: TyId) {
        if let TyKind::Adt(d, args) = self.p.types.kind(t) {
            if !args.get(1).is_some_and(|&e| !self.never(e)) {
                return;
            }
            if super::is_generator(self.p, *d) {
                self.source(Source::Value(t));
            } else if matches!(self.p.def(*d), Def::Adt(a) if a.name.ends_with("AsyncGenerator")) {
                self.source(Source::Always);
            }
        }
    }

    /// May the text of a value of type `t` be an object's?
    fn object(&self, t: TyId) -> bool {
        !matches!(
            self.p.types.kind(t),
            TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Literal(_)
        )
    }

    /// Has a value of type `t` no text, or one of its parts: a symbol, or a record made by
    /// `Object.create(null)`? A `TypeError` (template/symbol_text.rs, js_string.rs).
    fn refuses_text(&self, t: TyId, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        match self.p.types.kind(t) {
            TyKind::Symbol => true,
            TyKind::Option(x, _) | TyKind::Array(x) | TyKind::Shared(x) => {
                self.refuses_text(*x, depth + 1)
            }
            TyKind::Tuple(xs) => xs.iter().any(|&t| self.refuses_text(t, depth + 1)),
            TyKind::Adt(d, xs) => match self.p.def(*d) {
                Def::Enum(e) if e.is_union => {
                    let mut parts = e.variants.iter().flat_map(|v| &v.payload).chain(xs);
                    parts.any(|&t| self.refuses_text(t, depth + 1))
                }
                Def::Adt(a) => self.p.null_proto_records && a.name.ends_with("::Record"),
                _ => false,
            },
            _ => false,
        }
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
                    .extend(a.ctor.map(|c| Source::Fn(c, type_args.clone())));
            }
            w.calls.insert(Source::Inits(*def, Some(type_args.clone())));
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
fn quiet(i: I) -> bool {
    use I::*;
    matches!(
        i,
        Share | ArrayPush | ArrayPop | ArraySwap | ArrayRemove | ArrayTake | ArrayMove
    ) || matches!(i, Print | PrintErr | Inspect | InspectNested | Uncaught)
        || matches!(i, NeedsDrop | NeedsTransfer | HoldsNull | NullAs)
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
        || matches!(i, AnyReflectName | AnyReflectOptional)
}
