//! Where the copies object conversions make can go ([`crate::object_copies`]): a conservative
//! flow of object values between locals, parameters and function results. A copy that reaches
//! anything else (a field, an array element, a closure called through a value, a call it cannot
//! follow) is said to reach the heap, and every value read from the heap may be it.
//!
//! The copy rule uses it for dynamic looks: converting a value to `any` shows a copy only when
//! that value may be the copy (or the copy reached the heap, where any value of a type holding
//! the converted-to type may hold it). A dynamic value is the object it was made from, so an `in`
//! test or a key listing of an `any` shows a copy only when that `any` may hold it.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{std_hook, Span};

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Conversion, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Pat, PatKind, Stmt,
    StmtKind as S, TyId,
};
use crate::visit_ref::{self as visit, Visit};

mod objects;
pub(crate) use objects::Objects;

/// Where an object value may come from or go to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Store {
    /// A local or parameter of a function (`DefId(u32::MAX)`: a constant's or a field's
    /// initializer).
    Local(DefId, LocalId),
    /// What a function returns.
    Ret(DefId),
    /// Fields, elements and everything not followed.
    Heap,
    /// The value an object conversion built (`Copies::copies[i]`).
    Copy(u32),
}

/// The function a constant's or a field's initializer is evaluated in, for [`Store::Local`].
pub(crate) const GLOBAL: DefId = DefId(u32::MAX);

/// The copies of a program (`Copies::copies`): the index of each, by the span of the object literal
/// that builds it and the converted-to type.
#[derive(Default)]
pub(crate) struct CopyIndex(FxHashMap<(Span, TyId), u32>);

impl CopyIndex {
    pub(crate) fn new(copies: impl Iterator<Item = (Span, TyId)>) -> CopyIndex {
        let mut at = FxHashMap::default();
        for (i, c) in copies.enumerate() {
            at.entry(c).or_insert(i as u32);
        }
        CopyIndex(at)
    }

    /// Which copy the object literal `e` builds: a conversion's, or a literal that loses a field of
    /// its spread (`Copy::literal`).
    fn of(&self, e: &Expr) -> Option<u32> {
        self.0.get(&(e.span, e.ty)).copied()
    }
}

/// Where the value of `e` (in function `f`) may come from.
pub(crate) fn sources(f: DefId, e: &Expr, copies: &CopyIndex) -> Vec<Store> {
    let mut out = vec![];
    collect_sources(f, e, copies, &mut out);
    out
}

fn collect_sources(f: DefId, e: &Expr, copies: &CopyIndex, out: &mut Vec<Store>) {
    let add = |s: Store, out: &mut Vec<Store>| {
        if !out.contains(&s) {
            out.push(s);
        }
    };
    match &e.kind {
        E::AdtLit { .. } => {
            if let Some(i) = copies.of(e) {
                add(Store::Copy(i), out);
            }
        }
        E::Local(l, _) => add(Store::Local(f, *l), out),
        // A value made dynamic, or a dynamic value seen as a type again, is the same object.
        E::ToDyn { expr, .. } => collect_sources(f, expr, copies, out),
        E::Call {
            callee:
                Callee::Intrinsic(
                    Intrinsic::Share
                    | Intrinsic::AnyTo
                    | Intrinsic::AnyToExact
                    | Intrinsic::AnyProxyTarget,
                ),
            args,
        } => {
            if let Some(a) = args.first() {
                collect_sources(f, a, copies, out);
            }
        }
        E::Call {
            callee: Callee::Def(d, _),
            ..
        } => add(Store::Ret(*d), out),
        // An instance made here, where it is asked about (`Objects`).
        E::New { .. } => {
            if let Some(i) = copies.of(e) {
                add(Store::Copy(i), out);
            }
        }
        // A deep copy is a new object.
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Clone),
            ..
        } => {}
        E::Call { .. } | E::Field { .. } | E::Index { .. } | E::Global(_) => add(Store::Heap, out),
        E::If { then, els, .. } => {
            collect_sources(f, then, copies, out);
            collect_sources(f, els, copies, out);
        }
        E::Logical { lhs, rhs, .. } => {
            collect_sources(f, lhs, copies, out);
            collect_sources(f, rhs, copies, out);
        }
        E::Block(b) => {
            if let Some(v) = &b.value {
                collect_sources(f, v, copies, out);
            }
        }
        E::Match { arms, .. } => {
            for a in arms {
                collect_sources(f, &a.body, copies, out);
            }
        }
        E::Assign { value: x, .. }
        | E::Cast(x)
        | E::Await(x)
        | E::WrapSome(x)
        | E::UnwrapSome(x, _)
        | E::UnwrapVariant { expr: x, .. }
        | E::Upcast(x)
        | E::Downcast(x) => collect_sources(f, x, copies, out),
        _ => {}
    }
}

/// The locals a pattern binds.
fn bindings(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().for_each(|p| bindings(p, out))
        }
        PatKind::Adt { fields } => fields.iter().for_each(|(_, p)| bindings(p, out)),
        PatKind::Array { elems, rest } => {
            elems.iter().for_each(|p| bindings(p, out));
            out.extend(rest.iter().copied());
        }
        PatKind::Some(p) => bindings(p, out),
        _ => {}
    }
}

/// Intrinsics that neither keep their arguments nor give them back.
pub(crate) fn keeps_nothing(i: Intrinsic) -> bool {
    matches!(
        i,
        Intrinsic::Print
            | Intrinsic::PrintErr
            | Intrinsic::Same
            | Intrinsic::KeyEq
            | Intrinsic::IncludesEq
            | Intrinsic::Hash
            | Intrinsic::HashBySecret
            | Intrinsic::Clone
            | Intrinsic::AnyStrictEq
            | Intrinsic::AnyLooseEq
            | Intrinsic::AnyTypeof
            | Intrinsic::AnyTruthy
            | Intrinsic::AnyTag
            | Intrinsic::AnyUnboundMethod
            | Intrinsic::AnyHasAccessor
            | Intrinsic::AnyToNumber
            | Intrinsic::Identity
            | Intrinsic::ToAny
            | Intrinsic::InspectNested
            | Intrinsic::IsTypedProxy
            | Intrinsic::KeepsKeys
            | Intrinsic::KeptKey
            | Intrinsic::SpreadClaims
            | Intrinsic::SpreadExtra
            | Intrinsic::WholeSource
            | Intrinsic::IsExactClass
            | Intrinsic::AnyReflectInfo
            | Intrinsic::AnyReflectCount
            | Intrinsic::AnyReflectName
            | Intrinsic::AnyReflectOptional
    )
}

/// Intrinsics that read or write a member of their first argument (a dynamic value) and keep
/// only their other arguments: the object itself goes nowhere (`AnyTo` gives it back, as
/// [`collect_sources`] follows).
fn reads_receiver(i: Intrinsic) -> bool {
    matches!(
        i,
        Intrinsic::AnyGet
            | Intrinsic::AnyAccessor
            | Intrinsic::AnyIndex
            | Intrinsic::AnyHas
            | Intrinsic::AnyKeys
            | Intrinsic::AnyDelete
            | Intrinsic::AnySet
            | Intrinsic::AnySetIndex
            | Intrinsic::AnyIsList
            | Intrinsic::AnyRecordSymbols
            | Intrinsic::AnySymbolField
            | Intrinsic::AnyIsArray
            | Intrinsic::AnyTo
            | Intrinsic::AnyToExact
    )
}

/// The std functions that test (`false`) or read (`true`) key argument 1 of their dynamic
/// argument 0, as `k in x` and `x[k]` do: `Reflect.has`, `Reflect.get`,
/// `Reflect.getOwnPropertyDescriptor` (whose descriptor holds the value) and the hooks of
/// `Object.hasOwn` of an `any`. Like [`reads_receiver`]'s intrinsics, they keep neither.
pub(crate) fn key_readers(cx: &Ctx) -> Vec<(DefId, bool)> {
    let reflect = [
        (reflect_static(cx, "has"), false),
        (reflect_static(cx, "get"), true),
        (reflect_static(cx, "getOwnPropertyDescriptor"), true),
    ];
    let hooks = [std_hook!(any_has_own), std_hook!(any_has_own_proxy)];
    let hooks = (hooks.into_iter()).map(|h| match cx.std_def(h) {
        Some(crate::ctx::Item::Def(d)) => (Some(d), false),
        _ => (None, false),
    });
    (reflect.into_iter().chain(hooks))
        .filter_map(|(d, read)| Some((d?, read)))
        .collect()
}

/// The std functions that list the keys of their dynamic argument 0, as `Object.keys` does:
/// `Reflect.ownKeys` (a look of `json::identity`'s listers).
pub(crate) fn reflect_listers(cx: &Ctx) -> Vec<DefId> {
    reflect_static(cx, "ownKeys").into_iter().collect()
}

/// The static method `name` of the prelude's `Reflect`.
fn reflect_static(cx: &Ctx, name: &str) -> Option<DefId> {
    let a = cx.adt(cx.prelude_adt("Reflect")?)?;
    (a.methods.get(&crate::defs::static_key(name)))
        .or_else(|| a.methods.get(name))
        .filter(|m| m.is_static)
        .map(|m| m.def)
}

/// The std hooks that read the entries of a proxy where a spread of one stands
/// (`body/expr/spread_proxy.rs`). They run only for a proxy, and a copy is a plain object: none
/// goes on to a trap through them.
fn proxy_readers(cx: &Ctx) -> Vec<DefId> {
    let hooks = [
        std_hook!(proxy_spread),
        std_hook!(proxy_spread_uncaught),
        std_hook!(proxy_spread_fields),
        std_hook!(proxy_spread_fields_uncaught),
    ];
    (hooks.into_iter())
        .filter_map(|h| match cx.std_def(h) {
            Some(crate::ctx::Item::Def(d)) => Some(d),
            _ => None,
        })
        .collect()
}

/// The flow edges of the bodies looked at: each store's possible destinations. What comes out of the
/// heap is left out, as a search ends there.
struct Edges<'a> {
    f: DefId,
    copies: &'a CopyIndex,
    /// The parameters (locals) of each function.
    params: &'a FxHashMap<DefId, Vec<LocalId>>,
    /// [`key_readers`]: a call keeps only its arguments after the key (`Reflect.get`'s
    /// receiver, which a proxy's trap or a getter is given).
    key_readers: &'a [(DefId, bool)],
    /// [`proxy_readers`]: a call takes no copy.
    proxy_readers: &'a [DefId],
    /// The places of values that are only looked at (`Objects`).
    looks: &'a FxHashSet<Span>,
    /// Where the constructors of a class have the instance they run for, by the class.
    this: &'a FxHashMap<DefId, Vec<Store>>,
    to: FxHashMap<Store, Vec<Store>>,
    /// The edges [`Self::flow`] added: of the heap's alone there are tens of thousands in a large
    /// program, and most places a value goes to take it more than once.
    seen: FxHashSet<(Store, Store)>,
}

impl Edges<'_> {
    fn flow(&mut self, from: &Expr, to: Store) {
        if self.looks.contains(&from.span) {
            return;
        }
        for s in sources(self.f, from, self.copies) {
            if self.seen.insert((s, to)) {
                self.to.entry(s).or_default().push(to);
            }
        }
    }

    /// The new instance `e` is the `this` of the constructors that run for it.
    fn made(&mut self, e: &Expr) {
        let E::New { def, .. } = &e.kind else { return };
        for s in sources(self.f, e, self.copies) {
            for &this in self.this.get(def).into_iter().flatten() {
                self.to.entry(s).or_default().push(this);
            }
        }
    }

    /// The defaults of method `d`'s parameters: a call through `any` fills them in with no code
    /// yet that says so (`any_defaults::default_entry`).
    fn defaults(&mut self, cx: &Ctx, d: DefId) {
        let params = self.params;
        for (e, l) in defaults_of(cx, d, params) {
            visit::expr(e, self);
            self.flow(e, Store::Local(d, l));
        }
    }

    fn bind(&mut self, p: &Pat, init: &Expr) {
        let mut ls = vec![];
        bindings(p, &mut ls);
        for l in ls {
            self.flow(init, Store::Local(self.f, l));
        }
    }
}

impl Visit for Edges<'_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(e),
            } => self.flow(e, Store::Local(self.f, *local)),
            S::LetPat { pat, init } => self.bind(pat, init),
            S::Return(Some(e)) => self.flow(e, Store::Ret(self.f)),
            S::ForOf { binding, iter, .. } => self.bind(binding, iter),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } => match place.kind {
                E::Local(l, _) => self.flow(value, Store::Local(self.f, l)),
                _ => self.flow(value, Store::Heap),
            },
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } if self.proxy_readers.contains(d) => {}
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if self.key_readers.iter().any(|r| r.0 == *d) => {
                (args.iter().skip(2)).for_each(|a| self.flow(a, Store::Heap))
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => match self.params.get(d) {
                Some(ps) if ps.len() == args.len() => {
                    let ps = ps.clone();
                    for (a, &p) in args.iter().zip(ps.iter()) {
                        self.flow(a, Store::Local(*d, p));
                    }
                }
                _ => args.iter().for_each(|a| self.flow(a, Store::Heap)),
            },
            E::Call {
                callee: Callee::Intrinsic(i),
                ..
            } if keeps_nothing(*i) || *i == Intrinsic::Share => {}
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } if reads_receiver(*i) => {
                (args.iter().skip(1)).for_each(|a| self.flow(a, Store::Heap))
            }
            E::Call { args, .. } => args.iter().for_each(|a| self.flow(a, Store::Heap)),
            E::New { args: xs, .. } if self.copies.of(e).is_some() => {
                xs.iter().for_each(|x| self.flow(x, Store::Heap));
                self.made(e);
            }
            E::AdtLit {
                fields: xs,
                converted: Conversion::No,
                ..
            }
            | E::Variant { args: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs)
            | E::New { args: xs, .. } => xs.iter().for_each(|x| self.flow(x, Store::Heap)),
            E::Throw(x) => self.flow(x, Store::Heap),
            E::Match { scrutinee, arms } => {
                for a in arms {
                    self.bind(&a.pat, scrutinee);
                }
            }
            _ => {}
        }
    }
}

/// What one walk over every body tells of the flow, for a search that looks at a body's edges only
/// once a copy gets there ([`CopyFlow::new`]).
#[derive(Default)]
struct Places {
    /// The functions each copy is built in, by its index.
    built: FxHashMap<u32, Vec<DefId>>,
    /// The functions that call each function directly.
    callers: FxHashMap<DefId, Vec<DefId>>,
    /// The functions used as values: what they return is the heap's.
    values: FxHashSet<DefId>,
    /// The function each closure is made in.
    outer: FxHashMap<DefId, DefId>,
}

/// The walk that fills [`Places`].
struct Finder<'a> {
    /// The function being walked.
    f: DefId,
    copies: &'a CopyIndex,
    out: Places,
}

impl Visit for Finder<'_> {
    fn expr(&mut self, e: &Expr) {
        let f = self.f;
        let add = |v: &mut Vec<DefId>| {
            if v.last() != Some(&f) {
                v.push(f);
            }
        };
        match &e.kind {
            E::AdtLit { .. } => {
                if let Some(c) = self.copies.of(e) {
                    add(self.out.built.entry(c).or_default());
                }
            }
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } => add(self.out.callers.entry(*d).or_default()),
            E::Closure(d) => {
                self.out.values.insert(*d);
                if f != GLOBAL {
                    self.out.outer.insert(*d, f);
                }
            }
            E::FnRef(d, _) => {
                self.out.values.insert(*d);
            }
            _ => {}
        }
    }
}

/// The defaults of `d`'s parameters, each with the parameter's variable.
fn defaults_of<'a>(
    cx: &'a Ctx,
    d: DefId,
    params: &FxHashMap<DefId, Vec<LocalId>>,
) -> Vec<(&'a Expr, LocalId)> {
    let locals = params.get(&d).into_iter().flatten().rev();
    (cx.fn_info(d).params.iter().rev().zip(locals))
        .filter_map(|(p, &l)| Some((p.default.as_ref()?, l)))
        .collect()
}

/// Where each copy may go.
pub(crate) struct CopyFlow {
    /// The stores each copy reaches (`None`: the heap among them).
    reach: Vec<Option<FxHashSet<Store>>>,
}

impl CopyFlow {
    /// The flow of the copies at `copies` (span and converted-to type, in `Copies::copies` order).
    ///
    /// Every body is walked once for its [`Places`]; the edges of a body, most of the work, are
    /// made only when a copy gets to one of its stores. An edge from a local or a copy comes from
    /// the body it is in (or a capture), one from a result from the bodies that call the function.
    pub(crate) fn new(cx: &Ctx, copies: &[(Span, TyId)]) -> CopyFlow {
        // Of std's unit, only the code the program has (reading another definition decodes it;
        // `lazy_std::prepare_walk`): a call of a function not looked at counts as one that keeps
        // its arguments.
        if copies.is_empty() {
            return CopyFlow::none();
        }
        let defs = crate::body::lazy_std::walked(cx, cx.defs.len());
        let index = CopyIndex::new(copies.iter().copied());
        let inits: Vec<&Expr> = crate::body::lazy_std::walked(cx, cx.info.len())
            .into_iter()
            .flat_map(|i| crate::inst_sites::inits_of(&cx.info[i]))
            .collect();
        let mut params: FxHashMap<DefId, Vec<LocalId>> = FxHashMap::default();
        let mut captures: Vec<(DefId, LocalId, LocalId)> = vec![];
        let mut methods: Vec<DefId> = vec![];
        let mut find = Finder {
            f: GLOBAL,
            copies: &index,
            out: Places::default(),
        };
        for &i in &defs {
            if let Some(Def::Fn(f)) = &cx.defs[i] {
                let d = DefId(i as u32);
                params.insert(d, f.params.iter().map(|p| p.local).collect());
                captures.extend(f.captures.iter().map(|c| (d, c.outer, c.inner)));
                find.f = d;
                visit::block(&f.body.block, &mut find);
                // Methods may be called virtually or through an interface.
                if f.self_ty.is_some() {
                    find.out.values.insert(d);
                    methods.push(d);
                }
            }
        }
        find.f = GLOBAL;
        inits.iter().for_each(|e| visit::expr(e, &mut find));
        for &d in &methods {
            (defaults_of(cx, d, &params).into_iter()).for_each(|(e, _)| visit::expr(e, &mut find));
        }
        let places = find.out;
        // A closure's captures are its enclosing function's variables: both ways. The
        // enclosing function is found from the closure expression.
        let mut captured: FxHashMap<Store, Vec<Store>> = FxHashMap::default();
        for (c, o, inner) in captures {
            if let Some(&f) = places.outer.get(&c) {
                let (out, inside) = (Store::Local(f, o), Store::Local(c, inner));
                captured.entry(out).or_default().push(inside);
                captured.entry(inside).or_default().push(out);
            }
        }
        let key_readers = key_readers(cx);
        let proxy_readers = proxy_readers(cx);
        let mut edges = Edges {
            f: GLOBAL,
            copies: &index,
            params: &params,
            key_readers: &key_readers,
            proxy_readers: &proxy_readers,
            looks: &FxHashSet::default(),
            this: &FxHashMap::default(),
            to: FxHashMap::default(),
            seen: FxHashSet::default(),
        };
        // The bodies whose edges are made.
        let mut made: FxHashSet<DefId> = FxHashSet::default();
        let mut make = |d: DefId, edges: &mut Edges| {
            if !made.insert(d) {
                return;
            }
            crate::check_work::add_flow_body();
            edges.f = d;
            if d == GLOBAL {
                for e in &inits {
                    visit::expr(e, edges);
                    edges.flow(e, Store::Heap);
                }
                methods.iter().for_each(|&d| edges.defaults(cx, d));
            } else if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                visit::block(&f.body.block, edges);
                if let Some(v) = &f.body.block.value {
                    edges.flow(v, Store::Ret(d));
                }
            }
        };
        let none = vec![];
        let mut reach = Vec::with_capacity(copies.len());
        for i in 0..copies.len() as u32 {
            let mut seen: FxHashSet<Store> = FxHashSet::default();
            let mut work = vec![Store::Copy(i)];
            let mut heap = false;
            while let Some(s) = work.pop() {
                if !seen.insert(s) {
                    continue;
                }
                let from = match s {
                    Store::Heap => &none,
                    Store::Copy(c) => places.built.get(&c).unwrap_or(&none),
                    Store::Ret(d) => places.callers.get(&d).unwrap_or(&none),
                    Store::Local(d, _) => &vec![d],
                };
                heap = match s {
                    Store::Heap => true,
                    Store::Ret(d) => places.values.contains(&d),
                    _ => false,
                };
                if heap {
                    break;
                }
                from.iter().for_each(|&d| make(d, &mut edges));
                work.extend(edges.to.get(&s).into_iter().flatten().copied());
                work.extend(captured.get(&s).into_iter().flatten().copied());
            }
            reach.push((!heap).then_some(seen));
        }
        CopyFlow { reach }
    }

    /// No flow: every value may be any copy.
    pub(crate) fn none() -> CopyFlow {
        CopyFlow { reach: vec![] }
    }

    /// May a value from `srcs` be copy `c`?
    pub(crate) fn carries(&self, c: usize, srcs: &[Store]) -> bool {
        match self.reach.get(c) {
            Some(Some(r)) => srcs.iter().any(|s| r.contains(s)),
            _ => true,
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::enums! {
    @fielded Store {
        0 => Local(f0, f1),
        1 => Ret(f0),
        2 => Heap,
        3 => Copy(f0),
    }
}
