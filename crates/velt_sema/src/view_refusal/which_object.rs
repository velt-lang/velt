//! May the object one place of the program has be the one another place has (#6861)? A write that
//! can't reach an object matters where that object is read, not where another one of its type is
//! (view_refusal/lost_writes.rs).
//!
//! The object literals and `new`s of the program's own code are followed through variables,
//! parameters, constants of a module and what functions return. One that is stored (in a field, an
//! element, a closure's call, a function that isn't known) is in the heap, and what is read from
//! there may be any of those. An object of unknown making (a parsed one, a spread's) may be any object.

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::any_iface_sites::std_def;
use crate::copy_flow::keeps_nothing;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Conversion, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Pat, PatKind, Stmt,
    StmtKind as S, TyId,
};
use crate::visit_ref::{self as visit, Visit};

/// Where an object may be.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Place {
    /// Where one is made.
    Made(Span, TyId),
    /// One made where it isn't known.
    Unknown,
    Local(DefId, LocalId),
    Ret(DefId),
    Global(DefId),
    Heap,
}

/// The function the initializers of constants are in, for [`Place::Local`].
const TOP: DefId = DefId(u32::MAX);

/// Where the objects of the program's own code go.
pub(super) struct Objects {
    to: FxHashMap<Place, Vec<Place>>,
    /// Where each is made.
    made: Vec<(Span, TyId)>,
    /// What the object at a place asked about may be: of the reads, the writes and the looks, by
    /// where they are.
    at: FxHashMap<Span, Vec<Place>>,
    /// The places the object made at one gets to, once asked for.
    reach: RefCell<FxHashMap<Place, FxHashSet<Place>>>,
}

impl Objects {
    /// `asked`: the places asked about besides the reads and writes of a field.
    pub(super) fn of(cx: &Ctx, asked: &FxHashSet<Span>) -> Objects {
        let mut params: FxHashMap<DefId, Vec<LocalId>> = FxHashMap::default();
        let mut captures = vec![];
        for (i, d) in cx.defs.iter().enumerate() {
            if let Some(Def::Fn(f)) = d {
                let d = DefId(i as u32);
                params.insert(d, f.params.iter().map(|p| p.local).collect());
                captures.extend(f.captures.iter().map(|c| (d, c.outer, c.inner)));
            }
        }
        let mut g = Gather {
            f: TOP,
            own: true,
            params: &params,
            asked,
            ctors: (cx.info.iter().enumerate())
                .filter_map(|(i, info)| match info {
                    DefInfo::Adt(a) => Some((DefId(i as u32), a.ctor?)),
                    _ => None,
                })
                .collect(),
            outer: FxHashMap::default(),
            out: Objects {
                to: FxHashMap::default(),
                made: vec![],
                at: FxHashMap::default(),
                reach: RefCell::default(),
            },
        };
        for (i, d) in cx.defs.iter().enumerate() {
            let written = matches!(d, Some(Def::Fn(f)) if cx.in_generated_file(f.span));
            g.own = !written && !std_def(cx, DefId(i as u32));
            match d {
                Some(Def::Fn(f)) => {
                    g.f = DefId(i as u32);
                    visit::block(&f.body.block, &mut g);
                    if let Some(v) = &f.body.block.value {
                        g.flow(v, Place::Ret(g.f));
                    }
                    if f.self_ty.is_some() {
                        g.called_anywhere(g.f);
                    }
                }
                Some(Def::Global(x)) => {
                    g.f = TOP;
                    visit::expr(&x.init, &mut g);
                    g.flow(&x.init, Place::Global(DefId(i as u32)));
                }
                _ => {}
            }
        }
        g.f = TOP;
        for (i, info) in cx.info.iter().enumerate() {
            g.own = !std_def(cx, DefId(i as u32));
            match info {
                DefInfo::Global(x) => {
                    if let Some(e) = &x.init {
                        visit::expr(e, &mut g);
                        g.flow(e, Place::Global(DefId(i as u32)));
                    }
                }
                DefInfo::Adt(a) => {
                    for e in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        visit::expr(e, &mut g);
                        g.flow(e, Place::Heap);
                    }
                }
                _ => {}
            }
        }
        for (c, outer, inner) in captures {
            let inner = Place::Local(c, inner);
            let outer = g
                .outer
                .get(&c)
                .map_or(Place::Heap, |&f| Place::Local(f, outer));
            g.link(outer, inner);
            g.link(inner, outer);
        }
        g.out
    }

    /// May the object of a type `is` accepts that is at `a` be the one at `b`? True where one isn't
    /// followed.
    pub(super) fn may_be_one(&self, a: Span, b: Span, is: &mut dyn FnMut(TyId) -> bool) -> bool {
        let (Some(a), Some(b)) = (self.at.get(&a), self.at.get(&b)) else {
            return true;
        };
        let gets = |from: Place, to: &[Place]| {
            let mut reach = self.reach.borrow_mut();
            let all = reach.entry(from).or_insert_with(|| self.from(from));
            to.iter().any(|p| all.contains(p))
        };
        if gets(Place::Unknown, a) || gets(Place::Unknown, b) {
            return true;
        }
        let mut known = [false; 2];
        for &(at, t) in &self.made {
            if !is(t) {
                continue;
            }
            let from = Place::Made(at, t);
            let both = [gets(from, a), gets(from, b)];
            if both == [true; 2] {
                return true;
            }
            known = [known[0] || both[0], known[1] || both[1]];
        }
        known != [true; 2]
    }

    fn from(&self, at: Place) -> FxHashSet<Place> {
        let mut seen = FxHashSet::default();
        let mut work = vec![at];
        while let Some(p) = work.pop() {
            // What is read from the heap is one made somewhere known, or of none that is
            // (`may_be_one`).
            let ends = at == Place::Unknown && p == Place::Heap;
            if seen.insert(p) && !ends {
                work.extend(self.to.get(&p).into_iter().flatten());
            }
        }
        seen
    }
}

struct Gather<'a> {
    f: DefId,
    /// Is it the program's own code?
    own: bool,
    params: &'a FxHashMap<DefId, Vec<LocalId>>,
    asked: &'a FxHashSet<Span>,
    /// Each class's constructor.
    ctors: FxHashMap<DefId, DefId>,
    /// The function each closure is in.
    outer: FxHashMap<DefId, DefId>,
    out: Objects,
}

impl Gather<'_> {
    fn link(&mut self, from: Place, to: Place) {
        let v = self.out.to.entry(from).or_default();
        if !v.contains(&to) {
            v.push(to);
        }
    }

    fn flow(&mut self, e: &Expr, to: Place) {
        for p in self.places(e) {
            self.link(p, to);
        }
    }

    /// Where the object `e` gives may be from.
    fn places(&mut self, e: &Expr) -> Vec<Place> {
        let mut out = vec![];
        self.places_of(e, &mut out);
        out
    }

    fn places_of(&mut self, e: &Expr, out: &mut Vec<Place>) {
        match &e.kind {
            E::Lit(_)
            | E::Unary { .. }
            | E::Binary { .. }
            | E::CompoundAssign { .. }
            | E::Closure(_)
            | E::FnRef(..)
            | E::ConstArray(_)
            | E::ArrayLit(_)
            | E::Tuple(_)
            | E::Throw(_) => {}
            E::Local(l, _) => out.push(Place::Local(self.f, *l)),
            E::Global(d) => out.push(Place::Global(*d)),
            E::Field { .. } | E::Index { .. } => out.push(Place::Heap),
            // A conversion's is taken for the object it is read of.
            E::AdtLit {
                converted: Conversion::Copy | Conversion::ProxyOnly,
                fields,
                ..
            } => {
                let mut of = None;
                for f in fields {
                    visit::expr(f, &mut FirstBase(&mut of));
                }
                match of {
                    Some(base) => out.push(base.map_or(Place::Heap, |l| Place::Local(self.f, l))),
                    None => self.unknown(out),
                }
            }
            E::AdtLit { .. } | E::New { .. } => {
                out.push(Place::Made(e.span, e.ty));
                if self.own && !self.out.made.contains(&(e.span, e.ty)) {
                    self.out.made.push((e.span, e.ty));
                }
            }
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } => out.push(Place::Ret(*d)),
            E::Call {
                callee:
                    Callee::Intrinsic(
                        Intrinsic::Share
                        | Intrinsic::AnyTo
                        | Intrinsic::AnyToExact
                        | Intrinsic::AnyProxyTarget,
                    ),
                args,
            } => args.iter().take(1).for_each(|a| self.places_of(a, out)),
            E::Call {
                callee: Callee::Intrinsic(i),
                ..
            } if keeps_nothing(*i) && *i != Intrinsic::Clone => {}
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyGet | Intrinsic::AnyIndex),
                ..
            } => out.push(Place::Heap),
            E::Call {
                callee: Callee::Intrinsic(_),
                ..
            } => {
                self.unknown(out);
                out.push(Place::Heap);
            }
            // A closure's or an interface's: `called_anywhere`.
            E::Call { .. } => out.push(Place::Heap),
            E::If { then, els, .. } => {
                self.places_of(then, out);
                self.places_of(els, out);
            }
            E::Logical { lhs, rhs, .. } => {
                self.places_of(lhs, out);
                self.places_of(rhs, out);
            }
            E::Block(b) => {
                if let Some(v) = &b.value {
                    self.places_of(v, out);
                }
            }
            E::Match { arms, .. } => arms.iter().for_each(|a| self.places_of(&a.body, out)),
            E::Variant { args, .. } => args.iter().for_each(|a| self.places_of(a, out)),
            E::Assign { value: x, .. }
            | E::Cast(x)
            | E::Await(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::Upcast(x)
            | E::Downcast(x)
            | E::ToDyn { expr: x, .. } => self.places_of(x, out),
        }
    }

    /// One made in a way that isn't followed. What std makes for itself is none of the program's.
    fn unknown(&self, out: &mut Vec<Place>) {
        if self.own {
            out.push(Place::Unknown);
        }
    }

    /// Notes what the object at `at` may be, `e`.
    fn note(&mut self, at: Span, e: &Expr) {
        let mut places = self.places(e);
        self.out.at.entry(at).or_default().append(&mut places);
    }

    /// [`Self::note`] of a value that is looked at with all it holds.
    fn note_whole(&mut self, e: &Expr) {
        // What is worked out of others says what they do.
        let worked_out = matches!(
            &e.kind,
            E::Call {
                callee: Callee::Intrinsic(_),
                ..
            }
        );
        if !worked_out {
            self.note(e.span, e);
        }
        // What is in it was stored there; the parts of a literal weren't yet.
        self.out.at.entry(e.span).or_default().push(Place::Heap);
        let mut parts: Vec<&Expr> = vec![e];
        while let Some(x) = parts.pop() {
            match &x.kind {
                E::ArrayLit(xs) | E::Tuple(xs) | E::AdtLit { fields: xs, .. } => parts.extend(xs),
                E::ToDyn { expr, .. } | E::WrapSome(expr) | E::Cast(expr) => parts.push(expr),
                E::Call { args, .. } => parts.extend(args),
                _ => self.note(e.span, x),
            }
        }
    }

    fn called_anywhere(&mut self, d: DefId) {
        self.link(Place::Ret(d), Place::Heap);
        let params = self.params;
        for &p in params.get(&d).into_iter().flatten() {
            self.link(Place::Heap, Place::Local(d, p));
        }
    }

    fn bind(&mut self, p: &Pat, init: &Expr) {
        let whole = matches!(p.kind, PatKind::Binding(..));
        for l in bound(p) {
            self.flow(init, Place::Local(self.f, l));
            if !whole {
                self.link(Place::Heap, Place::Local(self.f, l));
            }
        }
        if self.own {
            self.note(p.span, init);
        }
    }
}

/// The variables `p` binds.
fn bound(p: &Pat) -> Vec<LocalId> {
    let mut out = vec![];
    let mut work = vec![p];
    while let Some(p) = work.pop() {
        match &p.kind {
            PatKind::Binding(l, _) => out.push(*l),
            PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
                work.extend(ps)
            }
            PatKind::Adt { fields } => work.extend(fields.iter().map(|f| &f.1)),
            PatKind::Array { elems, rest } => {
                work.extend(elems);
                out.extend(rest.iter().copied());
            }
            PatKind::Some(p) => work.push(p),
            _ => {}
        }
    }
    out
}

/// The first field read in a conversion's literal: of which variable (`None`: of something else).
struct FirstBase<'a>(&'a mut Option<Option<LocalId>>);

impl Visit for FirstBase<'_> {
    fn expr(&mut self, e: &Expr) {
        if let (E::Field { base, .. }, None) = (&e.kind, &self.0) {
            *self.0 = Some(match &base.kind {
                E::Local(l, _) => Some(*l),
                _ => None,
            });
        }
    }
}

/// The object `place` is a field of.
fn base_of(mut place: &Expr) -> Option<&Expr> {
    while let E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) = &place.kind
    {
        place = x;
    }
    match &place.kind {
        E::Field { base, .. } => Some(base),
        _ => None,
    }
}

impl Visit for Gather<'_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(e),
            } => self.flow(e, Place::Local(self.f, *local)),
            S::LetPat { pat, init } => self.bind(pat, init),
            S::Return(Some(e)) => self.flow(e, Place::Ret(self.f)),
            S::ForOf { binding, .. } => {
                for l in bound(binding) {
                    self.link(Place::Heap, Place::Local(self.f, l));
                    // A generator's or an iterator's may be one it made.
                    self.link(Place::Heap, Place::Heap);
                }
            }
            S::Try {
                catch: Some((Some(l), _)),
                ..
            } => self.link(Place::Heap, Place::Local(self.f, *l)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        if self.own && self.asked.contains(&e.span) && !self.out.at.contains_key(&e.span) {
            match &e.kind {
                E::Call {
                    callee:
                        Callee::Intrinsic(
                            Intrinsic::AnyGet
                            | Intrinsic::AnyIndex
                            | Intrinsic::AnySet
                            | Intrinsic::AnySetIndex,
                        ),
                    args,
                } if !args.is_empty() => self.note(e.span, &args[0]),
                _ => self.note_whole(e),
            }
        }
        match &e.kind {
            E::Field { base, .. } if self.own => self.note(e.span, base),
            E::Assign { place, .. } | E::CompoundAssign { place, .. } if self.own => {
                if let Some(base) = base_of(place) {
                    self.note(e.span, base);
                }
            }
            // A setter's, which is told by the value.
            E::Call {
                callee: Callee::Dyn { .. } | Callee::ParamMethod { .. },
                args,
            } if self.own => {
                if let [of, .., value] = &args[..] {
                    self.note(value.span, of);
                }
            }
            _ => {}
        }
        if let E::New { def, .. } = &e.kind {
            // `this` in its constructor.
            let ctor = self.ctors.get(def).copied();
            let this = ctor.and_then(|c| Some(Place::Local(c, *self.params.get(&c)?.first()?)));
            if let Some(this) = this {
                self.link(Place::Made(e.span, e.ty), this);
            }
        }
        match &e.kind {
            E::Assign { place, value } => match place.kind {
                E::Local(l, _) => self.flow(value, Place::Local(self.f, l)),
                E::Global(d) => self.flow(value, Place::Global(d)),
                _ => self.flow(value, Place::Heap),
            },
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => match self.params.get(d) {
                Some(ps) if ps.len() == args.len() => {
                    for (a, &p) in args.iter().zip(ps) {
                        self.flow(a, Place::Local(*d, p));
                    }
                }
                _ => args.iter().for_each(|a| self.flow(a, Place::Heap)),
            },
            E::Call {
                callee: Callee::Intrinsic(i),
                ..
            } if keeps_nothing(*i)
                || matches!(
                    i,
                    Intrinsic::Share | Intrinsic::AnyTo | Intrinsic::AnyToExact
                ) => {}
            E::Call {
                callee:
                    Callee::Intrinsic(Intrinsic::AnyGet | Intrinsic::AnyIndex | Intrinsic::AnySet),
                args,
            } => args.iter().skip(1).for_each(|a| self.flow(a, Place::Heap)),
            E::Call { args, .. }
            | E::AdtLit {
                fields: args,
                converted: Conversion::No,
                ..
            }
            | E::Variant { args, .. }
            | E::ArrayLit(args)
            | E::Tuple(args)
            | E::New { args, .. } => args.iter().for_each(|a| self.flow(a, Place::Heap)),
            E::Throw(x) => self.flow(x, Place::Heap),
            E::Closure(d) => {
                self.outer.insert(*d, self.f);
                self.called_anywhere(*d);
            }
            E::FnRef(d, _) => self.called_anywhere(*d),
            E::Match { scrutinee, arms } => arms.iter().for_each(|a| self.bind(&a.pat, scrutinee)),
            _ => {}
        }
    }
}
