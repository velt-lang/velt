//! Which field writes may reach an element of an array, a tuple or a record that the program
//! converts from a dynamic value (`(x as Row[])[0].n = 1`): such a write is lost in a copy of the
//! element, so its type takes views (`Ctx::element_pairs`, #5879). A view is slower to read than
//! a copy, so a write to another object of the type (`const own: Row = { n: 1 }; own.n = 2`)
//! must not ask for one.
//!
//! The flow is one of whole values, between locals, module variables, parameters, results and
//! everything else, the heap: an element, and what holds one, counts as the array it came from.
//! What it can't follow goes to the heap, and every read from the heap may give it back. A path
//! it misses leaves a copy, as without views.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{FileId, Span};

use crate::body::lazy_std::record_args;
use crate::copy_flow::bindings;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Pat, PatKind, Stmt, StmtKind as S,
    TyId, TyKind,
};
use crate::object_copies::Write;
use crate::visit_ref::{self as visit, Visit};

/// Where a value may be.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    /// A local or parameter of a function.
    Local(DefId, LocalId),
    /// What a function returns.
    Ret(DefId),
    /// A module variable or a static field.
    Global(DefId),
    /// Fields, elements and everything not followed.
    Heap,
    /// An array, a tuple or a record made from a dynamic value.
    Converted,
}

/// The edges of the flow, and the program's own writes.
struct Edges<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// The function walked; `None` in a module variable's initializer.
    f: Option<DefId>,
    params: FxHashMap<DefId, Vec<LocalId>>,
    /// The files of std, whose own conversions hold nothing the program converts.
    std: FxHashSet<FileId>,
    to: FxHashMap<Place, Vec<Place>>,
    /// Each write of a field, with where the object written may be: its key's or name's place in
    /// the source is within the span.
    written: Vec<(Span, Vec<Place>)>,
}

/// The writes among `writes` that may reach an element of a converted array (module docs).
pub(crate) fn element_writes(cx: &Ctx, writes: &[Write]) -> Vec<(Option<TyId>, String)> {
    let std: FxHashSet<FileId> = (cx.modules.iter().filter(|m| m.is_std))
        .map(|m| m.file)
        .collect();
    let reached = reached_writes(cx, std.clone());
    let mut out: Vec<(Option<TyId>, String)> = vec![];
    for w in writes {
        if std.contains(&w.span.file) {
            continue;
        }
        // A write in a form the walk doesn't know may reach one.
        let mut sites = (reached.iter())
            .filter(|(s, _)| s.file == w.span.file && s.lo <= w.span.lo && w.span.hi <= s.hi)
            .peekable();
        let known = sites.peek().is_some();
        if (!known || sites.any(|s| s.1)) && !out.iter().any(|o| o.0 == w.ty && o.1 == w.name) {
            out.push((w.ty, w.name.clone()));
        }
    }
    out
}

/// The program's writes of fields, and whether each may reach an element.
fn reached_writes(cx: &Ctx, std: FxHashSet<FileId>) -> Vec<(Span, bool)> {
    let fns = || {
        (cx.defs.iter().enumerate()).filter_map(|(i, d)| match d {
            Some(Def::Fn(f)) => Some((DefId(i as u32), f)),
            _ => None,
        })
    };
    let params = fns().map(|(d, f)| (d, f.params.iter().map(|p| p.local).collect()));
    let mut edges = Edges {
        cx,
        f: None,
        params: params.collect(),
        std,
        to: FxHashMap::default(),
        written: vec![],
    };
    let mut outer: FxHashMap<DefId, DefId> = FxHashMap::default();
    for (d, f) in fns() {
        edges.f = Some(d);
        visit::block(&f.body.block, &mut edges);
        if let Some(v) = &f.body.block.value {
            edges.flow(v, Place::Ret(d));
        }
        if f.self_ty.is_some() {
            edges.called_anywhere(d);
        }
        visit::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Closure(c) = e.kind {
                outer.insert(c, d);
            }
        });
    }
    // A closure's captures are its enclosing function's variables.
    for (d, f) in fns() {
        for c in &f.captures {
            let inner = Place::Local(d, c.inner);
            let of = outer.get(&d).map(|&o| Place::Local(o, c.outer));
            edges.link(of.unwrap_or(Place::Heap), inner);
            edges.link(inner, of.unwrap_or(Place::Heap));
        }
    }
    edges.f = None;
    for (i, info) in cx.info.iter().enumerate() {
        if let DefInfo::Global(g) = info {
            if let Some(e) = &g.init {
                visit::expr(e, &mut edges);
                edges.flow(e, Place::Global(DefId(i as u32)));
            }
        }
    }
    let mut reached: FxHashSet<Place> = FxHashSet::default();
    let mut work = vec![Place::Converted];
    while let Some(p) = work.pop() {
        if reached.insert(p) {
            work.extend(edges.to.get(&p).into_iter().flatten());
        }
    }
    (edges.written.iter())
        .map(|(s, from)| (*s, from.iter().any(|p| reached.contains(p))))
        .collect()
}

impl Edges<'_, '_> {
    /// Can a value of type `t` hold no object?
    fn plain(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Option(t, _) => self.plain(*t),
            k => matches!(
                k,
                TyKind::Int(_)
                    | TyKind::Float(_)
                    | TyKind::Bool
                    | TyKind::Str
                    | TyKind::Unit
                    | TyKind::Never
                    | TyKind::Literal(_)
                    | TyKind::Symbol
                    | TyKind::Simd(_)
            ),
        }
    }

    /// Where the value of `e` may come from.
    fn sources(&self, e: &Expr, out: &mut Vec<Place>) {
        if self.plain(e.ty) {
            return;
        }
        let mut add = |p: Place| {
            if !out.contains(&p) {
                out.push(p);
            }
        };
        match &e.kind {
            E::Local(l, _) => match self.f {
                Some(f) => add(Place::Local(f, *l)),
                None => add(Place::Heap),
            },
            E::Global(d) => add(Place::Global(*d)),
            E::Field { base, .. } | E::Index { base, .. } => {
                add(Place::Heap);
                self.sources(base, out);
            }
            E::Call { callee, args } => match callee {
                Callee::Def(d, _) if self.params.contains_key(d) => add(Place::Ret(*d)),
                Callee::Intrinsic(Intrinsic::Clone) => {}
                Callee::Intrinsic(i) => {
                    match i {
                        Intrinsic::Share => {}
                        Intrinsic::AnyTo | Intrinsic::AnyToExact => {
                            if !self.std.contains(&e.span.file) && self.container(e.ty) {
                                add(Place::Converted);
                            }
                        }
                        _ => add(Place::Heap),
                    }
                    args.iter().for_each(|a| self.sources(a, out));
                }
                _ => add(Place::Heap),
            },
            E::If { then, els, .. } => {
                self.sources(then, out);
                self.sources(els, out);
            }
            E::Logical { lhs, rhs, .. } => {
                self.sources(lhs, out);
                self.sources(rhs, out);
            }
            E::Block(b) => b.value.iter().for_each(|v| self.sources(v, out)),
            E::Match { arms, .. } => arms.iter().for_each(|a| self.sources(&a.body, out)),
            E::Assign { value: x, .. }
            | E::Cast(x)
            | E::Await(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::Upcast(x)
            | E::Downcast(x)
            | E::ToDyn { expr: x, .. } => self.sources(x, out),
            // A new value: what is stored in it went to the heap.
            _ => {}
        }
    }

    /// Is `t` an array, a tuple or a record, or an optional one?
    fn container(&self, t: TyId) -> bool {
        let t = self.cx.ty.opt_payload(t).unwrap_or(t);
        matches!(self.cx.ty.kind(t), TyKind::Array(_) | TyKind::Tuple(_))
            || record_args(self.cx, t).is_some()
    }

    fn flow(&mut self, from: &Expr, to: Place) {
        let mut of = vec![];
        self.sources(from, &mut of);
        of.into_iter().for_each(|p| self.link(p, to));
    }

    fn link(&mut self, from: Place, to: Place) {
        let v = self.to.entry(from).or_default();
        if from != to && !v.contains(&to) {
            v.push(to);
        }
    }

    /// `d` may be called where the flow can't follow: through a value, or virtually.
    fn called_anywhere(&mut self, d: DefId) {
        self.link(Place::Ret(d), Place::Heap);
        for p in self.params.get(&d).cloned().unwrap_or_default() {
            self.link(Place::Heap, Place::Local(d, p));
        }
    }

    fn bind(&mut self, p: &Pat, init: &Expr) {
        let Some(f) = self.f else { return };
        let mut locals = vec![];
        bindings(p, &mut locals);
        let whole = matches!(p.kind, PatKind::Binding(..));
        for l in locals {
            self.flow(init, Place::Local(f, l));
            if !whole {
                self.link(Place::Heap, Place::Local(f, l));
            }
        }
    }

    /// A write to a field of the object `base` is.
    fn write(&mut self, at: Span, base: &Expr) {
        let mut of = vec![];
        self.sources(base, &mut of);
        self.written.push((at, of));
    }
}

impl Visit for Edges<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let Some(f) = self.f else { return };
        match &s.kind {
            S::Let {
                local,
                init: Some(e),
            } => self.flow(e, Place::Local(f, *local)),
            S::LetPat { pat, init } => self.bind(pat, init),
            S::Return(Some(e)) => self.flow(e, Place::Ret(f)),
            S::ForOf { binding, iter, .. } => {
                self.bind(binding, iter);
                let mut locals = vec![];
                bindings(binding, &mut locals);
                for l in locals {
                    self.link(Place::Heap, Place::Local(f, l));
                }
            }
            S::Try {
                catch: Some((Some(l), _)),
                ..
            } => self.link(Place::Heap, Place::Local(f, *l)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                let mut at = &**place;
                while let E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) =
                    &at.kind
                {
                    at = x;
                }
                match (&at.kind, self.f) {
                    (E::Local(l, _), Some(f)) => self.flow(value, Place::Local(f, *l)),
                    (E::Global(d), _) => self.flow(value, Place::Global(*d)),
                    (kind, _) => {
                        if let E::Field { base, .. } = kind {
                            self.write(at.span, base);
                        }
                        self.flow(value, Place::Heap);
                    }
                }
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => match self.params.get(d) {
                Some(ps) if ps.len() == args.len() => {
                    for (a, p) in args.iter().zip(ps.clone()) {
                        self.flow(a, Place::Local(*d, p));
                    }
                }
                _ => args.iter().for_each(|a| self.flow(a, Place::Heap)),
            },
            // The first argument is what the intrinsic works on, and it gives it back at most.
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => {
                if let (Intrinsic::AnySet | Intrinsic::AnySetIndex, Some(x)) = (i, args.first()) {
                    self.write(e.span, x);
                }
                (args.iter().skip(1)).for_each(|a| self.flow(a, Place::Heap));
            }
            E::Call { args: xs, .. }
            | E::AdtLit { fields: xs, .. }
            | E::Variant { args: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs)
            | E::New { args: xs, .. } => xs.iter().for_each(|x| self.flow(x, Place::Heap)),
            E::Throw(x) => self.flow(x, Place::Heap),
            E::Closure(d) | E::FnRef(d, _) => self.called_anywhere(*d),
            E::Match { scrutinee, arms } => {
                for a in arms {
                    self.bind(&a.pat, scrutinee);
                }
            }
            _ => {}
        }
    }
}
