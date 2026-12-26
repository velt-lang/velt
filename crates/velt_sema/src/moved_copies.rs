//! Conversions that move their source (#379): `const helper = { isServer: true }` followed by
//! `ssr: helper` where an object type of other fields (or another order) is expected copies the
//! object's fields (`crate::object_copies`). When that is the variable's only use, and the
//! variable holds a value nothing else references (a literal, `new`, a fresh call result), the
//! original is never seen again: the copy is the one object the program holds, as a literal
//! written at the conversion would be. A write to it, or a comparison of it, cannot tell it from
//! the original, so the copy counts as fresh there.
//!
//! The variable must be a local of the function the conversion is in, initialized once and never
//! assigned or captured, and declared inside every loop the conversion is in (or the one object
//! would be copied once per turn).
//!
//! A copy the conversion makes of a part of the object (`{ h: { a } }` as `{ h: { a?, … } }`)
//! is the one object too when the variable's literal made that part new (`h: { a: 1 }`, not
//! `h: x`, which something else may hold).
//!
//! A variable that holds a copy a conversion made (`const m: M = src; const s: Style = m`) holds
//! `src`'s object, as the program sees it: converting it moves that object only where the first
//! conversion moved it (#6526).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E, LocalId, Stmt, StmtKind as S, TyId};
use crate::visit::{self, VisitMut};

/// The conversions among `spans` (each a copying conversion's span) that move a local holding a
/// fresh value (module docs), by span and converted-to type: the outermost copy, and the copies
/// it makes of parts the local's literal made new. `held`: every copy whose source something else
/// may hold, by the same.
pub(crate) fn moved_sources(
    cx: &mut Ctx,
    spans: &[Span],
    records: &[Span],
    held: &FxHashSet<(Span, TyId)>,
) -> FxHashSet<(Span, TyId)> {
    let wanted: FxHashSet<Span> = spans.iter().copied().collect();
    let records: FxHashSet<Span> = records.iter().copied().collect();
    let fills = match records.is_empty() {
        true => FxHashSet::default(),
        false => crate::fresh_returns::record_fills(cx),
    };
    let mut found: Vec<Found> = vec![];
    // The spans with copies in a body where they do not move their local, or in more than one
    // body (one source checked twice): each stays a copy everywhere.
    let mut kept: FxHashSet<Span> = FxHashSet::default();
    let mut in_bodies: FxHashSet<Span> = FxHashSet::default();
    for i in cx.defs_holding(spans.iter().copied()) {
        let Some(Def::Fn(f)) = &mut cx.defs[i] else {
            continue;
        };
        let mut w = Facts::new(&wanted, &records, &fills);
        visit::block(&mut f.body.block, &mut w);
        for (&span, &n) in &w.lits {
            // One conversion, made once: every copy at its span is inside the outermost one.
            let Some(&(nested, to)) = w.outer.get(&span) else {
                continue;
            };
            let moved = match n == nested {
                true => w.moved_local(span),
                false => None,
            };
            if moved.is_none() || !in_bodies.insert(span) {
                kept.insert(span);
            }
            if let Some((l, init)) = moved {
                let parts = w.parts(span, to, l);
                found.push(Found {
                    span,
                    to,
                    local: l,
                    init,
                    parts,
                    closures: w.closures.clone(),
                });
            }
        }
    }
    let cx = &*cx;
    let mut moved = FxHashSet::default();
    // What a local holds may be a copy too (`const m: M = src; const s: Style = m`): the program
    // sees one object there, `src`'s, so it is new only where that copy moves its source as well.
    let new = |e: &Expr, moved: &FxHashSet<(Span, TyId)>| {
        let old = copy_in(e, &records).map(|c| (c.span, c.ty));
        old.is_none_or(|c| !held.contains(&c) || moved.contains(&c) || copies_new(cx, e))
            && crate::fresh_returns::fresh_value(cx, e)
    };
    found.retain(|f| !kept.contains(&f.span) && !captured(cx, f.local, &f.closures));
    loop {
        let before = moved.len();
        for f in &found {
            if !new(&f.init, &moved) {
                continue;
            }
            moved.insert((f.span, f.to));
            // A part of the moved object the literal made new is the copy's alone too.
            for (ty, path) in &f.parts {
                if literal_part(&f.init, path).is_some_and(|p| new(p, &moved)) {
                    moved.insert((f.span, *ty));
                }
            }
        }
        if moved.len() == before {
            break;
        }
    }
    moved
}

/// A conversion that moves `local` (initialized with `init`), and the copies it makes of the
/// parts of `local`'s object (`Facts::parts`).
struct Found {
    span: Span,
    to: TyId,
    local: LocalId,
    init: Expr,
    parts: Vec<(TyId, Vec<u32>)>,
    closures: Vec<DefId>,
}

/// How many copies at `span` there are in an expression (itself included).
fn copies_at(e: &mut Expr, span: Span, records: &FxHashSet<Span>) -> u32 {
    struct Count<'r>(Span, u32, &'r FxHashSet<Span>);
    impl VisitMut for Count<'_> {
        fn expr(&mut self, e: &mut Expr) {
            if is_copy(e, self.2) && e.span == self.0 {
                self.1 += 1;
            }
        }
    }
    let mut c = Count(span, 0, records);
    visit::expr(e, &mut c);
    c.1
}

/// Is `e` a conversion's copy: an object conversion's literal, or the block a record copy
/// (`FnCx::widen_record_copy`) builds at one of the `records` spans?
fn is_copy(e: &Expr, records: &FxHashSet<Span>) -> bool {
    match e.kind {
        E::AdtLit {
            converted: crate::hir::Conversion::Copy,
            ..
        } => true,
        E::Block(_) => records.contains(&e.span),
        _ => false,
    }
}

/// The conversion's copy ([`is_copy`]) the value of `e` is, if it is one.
fn copy_in<'e>(e: &'e Expr, records: &FxHashSet<Span>) -> Option<&'e Expr> {
    match &e.kind {
        _ if is_copy(e, records) => Some(e),
        E::Block(b) => copy_in(b.value.as_deref()?, records),
        _ => None,
    }
}

/// Is the conversion `e` the copy of a value nothing else holds, a call's new result: a block that
/// holds it in a temporary first?
fn copies_new(cx: &Ctx, e: &Expr) -> bool {
    let E::Block(b) = &e.kind else {
        return false;
    };
    let [Stmt {
        kind: S::Let {
            init: Some(init), ..
        },
        ..
    }, rest @ ..] = &b.stmts[..]
    else {
        return false;
    };
    // (A second temporary holds a part of the first one.)
    rest.iter().all(|s| matches!(s.kind, S::Let { .. }))
        && crate::fresh_returns::fresh_value(cx, unshared(init))
}

/// Does a closure among `closures` capture local `l`?
fn captured(cx: &Ctx, l: LocalId, closures: &[DefId]) -> bool {
    closures.iter().any(|c| match cx.defs.get(c.0 as usize) {
        Some(Some(Def::Fn(cf))) => cf.captures.iter().any(|cap| cap.outer == l),
        _ => true,
    })
}

/// What one function body says about its locals and the conversions in `wanted`.
struct Facts<'a> {
    wanted: &'a FxHashSet<Span>,
    /// The spans of record copies among `wanted` ([`is_copy`]).
    records: &'a FxHashSet<Span>,
    /// std's methods that fill a record in (`fresh_returns::record_fills`).
    fills: &'a FxHashSet<DefId>,
    /// Per local, the calls of `fills` the record pattern that declares it makes on it, at its
    /// declaration (`const { a, ...rest } = r` deletes `a` from `rest`): no use that shows or
    /// keeps the record. A fill the program writes is a use.
    filled: FxHashMap<LocalId, u32>,
    /// Occurrences of each local.
    total: FxHashMap<LocalId, u32>,
    /// Occurrences of each local in a wanted conversion's own nodes (its span).
    at: FxHashMap<(Span, LocalId), u32>,
    /// Copying conversions made at each wanted span.
    lits: FxHashMap<Span, u32>,
    /// Per wanted span, the most copies at it one copy holds (itself included), and that copy's
    /// type.
    outer: FxHashMap<Span, (u32, TyId)>,
    /// Where each local's `let` is.
    declared_at: FxHashMap<LocalId, Span>,
    /// Each copy at a wanted span: its type and the place it reads (`copy_base`).
    copies: Vec<(Span, TyId, Option<Place>)>,
    /// The initializers of each local (`None`: declared without one, or bound by a pattern).
    inits: FxHashMap<LocalId, Vec<Option<Expr>>>,
    closures: Vec<DefId>,
    /// Per loop: the locals declared in it and the wanted conversions in it.
    loops: Vec<(FxHashSet<LocalId>, FxHashSet<Span>)>,
}

impl<'a> Facts<'a> {
    fn new(
        wanted: &'a FxHashSet<Span>,
        records: &'a FxHashSet<Span>,
        fills: &'a FxHashSet<DefId>,
    ) -> Self {
        Facts {
            wanted,
            records,
            fills,
            filled: FxHashMap::default(),
            total: FxHashMap::default(),
            at: FxHashMap::default(),
            lits: FxHashMap::default(),
            outer: FxHashMap::default(),
            declared_at: FxHashMap::default(),
            copies: vec![],
            inits: FxHashMap::default(),
            closures: vec![],
            loops: vec![],
        }
    }

    /// The local the conversion at `span` moves, and its initializer, when that conversion is
    /// the local's only use and every loop around it declares the local.
    fn moved_local(&self, span: Span) -> Option<(LocalId, Expr)> {
        // The conversion's own temporaries are declared at its span.
        let mut locals = (self.at.iter())
            .filter(|((s, l), _)| *s == span && self.declared_at.get(l) != Some(&span));
        let (&(_, l), &n) = locals.next()?;
        let filled = self.filled.get(&l).copied().unwrap_or(0);
        let total = self.total.get(&l).map(|t| t - filled.min(*t));
        if locals.next().is_some() || total != Some(n) {
            return None;
        }
        let in_loops = self
            .loops
            .iter()
            .all(|(declared, copies)| !copies.contains(&span) || declared.contains(&l));
        match self.inits.get(&l).map(Vec::as_slice) {
            Some([Some(init)]) if in_loops => Some((l, init.clone())),
            _ => None,
        }
    }

    /// The copies at `span` inside its outermost one, of type other than `to`, that copy a part
    /// of local `l`'s object, with the path of fields to it: a temporary of the conversion holding
    /// that part stands for it.
    fn parts(&self, span: Span, to: TyId, l: LocalId) -> Vec<(TyId, Vec<u32>)> {
        let resolve = |(t, path): &Place| -> Option<Place> {
            if *t == l {
                return Some((*t, path.clone()));
            }
            if self.declared_at.get(t) != Some(&span) {
                return None;
            }
            let Some([Some(init)]) = self.inits.get(t).map(Vec::as_slice) else {
                return None;
            };
            let (base, mut lead) = place(unshared(init))?;
            lead.extend(path.iter().copied());
            Some((base, lead))
        };
        (self.copies.iter())
            .filter(|(s, ty, _)| *s == span && *ty != to)
            .filter_map(|(_, ty, p)| Some((*ty, resolve(p.as_ref()?)?)))
            .filter(|(_, (base, path))| *base == l && !path.is_empty())
            .map(|(ty, (_, path))| (ty, path))
            .collect()
    }
}

/// A local and the fields read from it, outermost last (`p.a.b`: `p`, `[a, b]`).
type Place = (LocalId, Vec<u32>);

/// The place an expression reads, if it is one.
fn place(e: &Expr) -> Option<Place> {
    match &e.kind {
        E::Local(l, _) => Some((*l, vec![])),
        E::Field { base, index, .. } => {
            let (l, mut path) = place(base)?;
            path.push(*index);
            Some((l, path))
        }
        _ => None,
    }
}

/// `e` without the share a copied field is read with.
fn unshared(e: &Expr) -> &Expr {
    match &e.kind {
        E::Call {
            callee: crate::hir::Callee::Intrinsic(crate::hir::Intrinsic::Share),
            args,
        } if args.len() == 1 => &args[0],
        _ => e,
    }
}

/// The place a copy's fields are read from (`body::expr::object_copy`: each field is a read of
/// the source, or of the temporary holding it).
fn copy_base(e: &Expr) -> Option<Place> {
    let E::AdtLit { fields, .. } = &e.kind else {
        return None;
    };
    fields.iter().find_map(|f| match &unshared(f).kind {
        E::Field { base, .. } => place(base),
        _ => None,
    })
}

/// The value at `path` in a literal: each step a field of an object literal (not a conversion).
fn literal_part<'e>(e: &'e Expr, path: &[u32]) -> Option<&'e Expr> {
    let Some((&i, rest)) = path.split_first() else {
        return Some(e);
    };
    match &e.kind {
        E::AdtLit {
            fields,
            converted: crate::hir::Conversion::No,
            ..
        } => literal_part(unshared(fields.get(i as usize)?), rest),
        _ => None,
    }
}

impl VisitMut for Facts<'_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            S::Let { local, init } => {
                self.declared_at.insert(*local, s.span);
                self.inits.entry(*local).or_default().push(init.clone());
            }
            S::LetPat { pat, .. } => {
                let mut binds = Declared::default();
                visit::pat(pat, &mut binds);
                for l in binds.locals {
                    self.inits.entry(l).or_default().push(None);
                }
            }
            S::While { .. } | S::ForOf { .. } => {
                let mut inner = InLoop {
                    wanted: self.wanted,
                    records: self.records,
                    declared: Declared::default(),
                    copies: FxHashSet::default(),
                };
                visit::stmt(s, &mut inner);
                self.loops.push((inner.declared.locals, inner.copies));
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &e.kind {
            E::Local(l, _) => {
                *self.total.entry(*l).or_insert(0) += 1;
                if self.wanted.contains(&e.span) {
                    *self.at.entry((e.span, *l)).or_insert(0) += 1;
                }
            }
            E::Closure(c) => self.closures.push(*c),
            E::Call {
                callee: crate::hir::Callee::Def(d, _),
                args,
            } if self.fills.contains(d) => {
                // Only the pattern's own fills, which `body::object_rest` makes at the rest's
                // declaration: a `delete rest[k]` of the program is a use like any other (the
                // callee may keep the copy, which the delete would miss).
                if let Some(E::Local(l, _)) = args.first().map(|a| &a.kind) {
                    if self.declared_at.get(l) == Some(&e.span) {
                        *self.filled.entry(*l).or_insert(0) += 1;
                    }
                }
            }
            _ if is_copy(e, self.records) && self.wanted.contains(&e.span) => {
                *self.lits.entry(e.span).or_insert(0) += 1;
                self.copies.push((e.span, e.ty, copy_base(e)));
                let n = copies_at(e, e.span, self.records);
                let o = self.outer.entry(e.span).or_insert((0, e.ty));
                if n > o.0 {
                    *o = (n, e.ty);
                }
            }
            _ => {}
        }
    }
}

/// The locals a statement or pattern declares (a `for...of` binding, a `catch` parameter, a
/// pattern's bindings, a `let`).
#[derive(Default)]
struct Declared {
    locals: FxHashSet<LocalId>,
}

impl VisitMut for Declared {
    fn stmt(&mut self, s: &mut Stmt) {
        if let S::Let { local, .. } = &s.kind {
            self.locals.insert(*local);
        }
    }

    fn pat(&mut self, p: &mut crate::hir::Pat) {
        if let crate::hir::PatKind::Binding(local, _) = &p.kind {
            self.locals.insert(*local);
        }
    }
}

/// What a loop declares and which wanted conversions it holds.
struct InLoop<'a> {
    wanted: &'a FxHashSet<Span>,
    records: &'a FxHashSet<Span>,
    declared: Declared,
    copies: FxHashSet<Span>,
}

impl VisitMut for InLoop<'_> {
    fn stmt(&mut self, s: &mut Stmt) {
        self.declared.stmt(s);
    }

    fn pat(&mut self, p: &mut crate::hir::Pat) {
        self.declared.pat(p);
    }

    fn expr(&mut self, e: &mut Expr) {
        if is_copy(e, self.records) && self.wanted.contains(&e.span) {
            self.copies.insert(e.span);
        }
    }
}
