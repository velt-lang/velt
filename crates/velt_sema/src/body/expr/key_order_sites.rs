//! The orders an object's keys are written in, as sema sees them, for lowering's key order
//! (`hir::Program::key_orders`, #1593): a literal's own order, a spread's keys in their
//! source's order, and the assignments that make a type keep its declaration order.
//!
//! Code a source generator wrote notes none of them: it is checked after the generator model
//! (`generated::model`) took the program's orders, which `JSON.stringify`'s writers follow, so
//! lowering must merge the same ones (std's JSON reader builds a parsed object with a literal in
//! declaration order and assigns its optional fields).

use velt_common::Span;

use super::spread::Src;
use crate::body::FnCx;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, Intrinsic, TyId, TyKind};

/// A part of a spread literal, in order ([`FnCx::note_spread_plan`]).
pub(crate) enum PlanItem {
    /// A key written (`k: v`, `k`).
    Key(String),
    /// A source's keys, with the index of the source field each reads, and where the source is.
    Source(DefId, SourceAt, Vec<(String, u32)>),
    /// The next items (so many) are a source that may be a proxy, whose entries come in an
    /// order of their own (`spread_proxy.rs`).
    Proxy(super::spread_proxy::ProxyOrder, usize),
}

/// Where a spread's source is, when it is a place (`h.p.q`, `xs[i].k`): the variable
/// (`hir::LocalId`, `key_order::NO_LOCAL` otherwise) and the steps from it, each
/// `(type, field index)` or `(key_order::STEP_INDEX, index variable)`, so lowering reads the
/// source's own order even when a later source of its type gives every key
/// (`{ ...xs[0], ...xs[1] }`). Calls, awaits and module bindings are read into a variable first.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SourceAt {
    pub local: u32,
    pub path: Vec<[u32; 2]>,
}

impl FnCx<'_, '_> {
    /// The struct or object type field `h` reads (a spread's read of its source), as
    /// `(type, field index, where its base is)`.
    pub(super) fn source_field(&self, h: &hir::Expr) -> Option<(DefId, u32, SourceAt)> {
        let h = match &h.kind {
            // The read where the source is no proxy (`spread_proxy.rs`).
            H::If { els, .. } => els,
            _ => h,
        };
        let h = match &h.kind {
            // A borrowed field is shared (`field_read`).
            H::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            _ => h,
        };
        let H::Field { base, index, .. } = &h.kind else {
            return None;
        };
        let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
            return None;
        };
        let a = self.cx.adt(*d)?;
        (a.kind != AdtKind::Class).then(|| (*d, *index, self.source_at(base)))
    }

    /// Where the place `e` is ([`SourceAt`]).
    fn source_at(&self, e: &hir::Expr) -> SourceAt {
        use crate::key_order::STEP_INDEX;
        let mut path = vec![];
        let mut e = e;
        loop {
            match &e.kind {
                H::Local(id, _) => {
                    path.reverse();
                    return SourceAt { local: id.0, path };
                }
                H::Field { base, index, .. } => match self.cx.ty.kind(base.ty) {
                    TyKind::Adt(d, _) => {
                        path.push([d.0, *index]);
                        e = base;
                    }
                    _ => break,
                },
                H::Index { base, index, .. } => match (&index.kind, self.cx.ty.kind(base.ty)) {
                    (H::Local(i, _), TyKind::Array(_)) => {
                        path.push([STEP_INDEX, i.0]);
                        e = base;
                    }
                    _ => break,
                },
                _ => break,
            }
        }
        let local = crate::key_order::NO_LOCAL;
        SourceAt {
            local,
            path: vec![],
        }
    }

    /// The place `e` a spread reads its source from, as a variable and steps lowering can read
    /// again ([`SourceAt`]): what the field and index steps start from, unless it is a variable
    /// (a call, a module binding, an unwrapped or narrowed value), and each index that is not a
    /// variable, are evaluated once, in order, into temporaries in `lets`, as JavaScript reads
    /// them once (`{ ...f().p }` and `{ ...xs[f()] }` call `f` once, and the fields are read
    /// from that one result).
    pub(super) fn pin_indices(&mut self, e: hir::Expr, lets: &mut Vec<hir::Stmt>) -> hir::Expr {
        let hir::Expr { kind, ty, span } = e;
        let kind = match kind {
            H::Field { base, index, mode } => H::Field {
                base: Box::new(self.pin_indices(*base, lets)),
                index,
                mode,
            },
            H::Index { base, index, mode } => {
                let base = Box::new(self.pin_indices(*base, lets));
                let index = match index.kind {
                    H::Local(..) => index,
                    _ => Box::new(self.temp("<index>", *index, lets)),
                };
                H::Index { base, index, mode }
            }
            H::Local(..) => kind,
            kind => return self.temp("<spread>", hir::Expr { kind, ty, span }, lets),
        };
        hir::Expr { kind, ty, span }
    }

    /// The plan's parts a spread's `fields` (key, value, source) give: per source, its keys and
    /// the index of the source field each reads, and where it is; a key whose value is not such
    /// a read (a class's field, a source that may be `undefined`) in its place, in the order
    /// the spread gives the keys.
    pub(super) fn plan_sources(&self, fields: &[(String, hir::Expr, Src)]) -> Vec<PlanItem> {
        let mut out: Vec<PlanItem> = vec![];
        for (n, h, _) in fields {
            let Some((d, j, at)) = self.source_field(h) else {
                out.push(PlanItem::Key(n.clone()));
                continue;
            };
            let same =
                |p: &&mut PlanItem| matches!(p, PlanItem::Source(s, a, _) if *s == d && *a == at);
            match out.iter_mut().find(same) {
                Some(PlanItem::Source(_, _, keys)) => keys.push((n.clone(), j)),
                _ => out.push(PlanItem::Source(d, at, vec![(n.clone(), j)])),
            }
        }
        if let Some(order) = fields.first().and_then(|f| f.2.proxy.clone()) {
            out.insert(0, PlanItem::Proxy(order, out.len()));
        }
        out
    }

    /// The order the keys of `{ ...a, k: v }` (of type `ty`, at `span`) are added in, its
    /// `plan`: each source's keys in the order its object lists them, a key written in its
    /// place, a key added again keeping the place it was added at, as in JavaScript (#1593). A
    /// `crate::key_order::SPREAD_PLAN` entry for the type (whose order follows its sources', or
    /// is each object's own when a source's is), and the same for the literal at `span`, from
    /// which lowering builds the word of an object that carries its own. A key an earlier source
    /// may lack and a later part adds goes where it is first present: the type's objects then
    /// each carry their own order (an `OPTIONAL_WRITE` entry).
    pub(super) fn note_spread_plan(&mut self, ty: TyId, plan: &[PlanItem], span: Span) {
        use crate::key_order::{OPTIONAL_WRITE, PLAN_PROXY, PLAN_SOURCE, SPREAD_PLAN};
        if self.in_generated_code() {
            return;
        }
        let TyKind::Adt(r, _) = self.cx.ty.kind(ty) else {
            return;
        };
        let r = *r;
        let Some(fields) = self.cx.adt(r).map(|a| a.fields.clone()) else {
            return;
        };
        if fields.len() < 2 || self.cx.adt(r).is_some_and(|a| a.kind == AdtKind::Class) {
            return;
        }
        let at = |name: &str| fields.iter().position(|f| f.name == name).map(|i| i as u32);
        let mut out = vec![SPREAD_PLAN];
        // The keys added so far, and those an earlier source may lack.
        let (mut added, mut maybe): (Vec<&str>, Vec<&str>) = (vec![], vec![]);
        let mut varies = false;
        // Where a source that may be a proxy counts its parts, and its items still to come.
        let mut proxy: Option<(usize, usize)> = None;
        for item in plan {
            let before = out.len();
            match item {
                PlanItem::Proxy(order, items) => {
                    varies = true;
                    out.extend([
                        PLAN_PROXY,
                        order.proxy,
                        order.word,
                        0,
                        order.names.len() as u32,
                    ]);
                    out.extend(order.names.iter().map(|n| at(n).unwrap_or(u32::MAX)));
                    proxy = Some((before + 3, *items));
                    continue;
                }
                PlanItem::Key(n) => {
                    varies |= maybe.contains(&n.as_str());
                    added.push(n);
                    out.extend(at(n));
                }
                PlanItem::Source(d, src, keys) => {
                    let pairs: Vec<u32> = (keys.iter())
                        .filter_map(|(n, j)| Some([at(n)?, *j]))
                        .flatten()
                        .collect();
                    for (n, j) in keys {
                        varies |= maybe.contains(&n.as_str());
                        let optional = (self.cx.adt(*d))
                            .and_then(|a| a.fields.get(*j as usize))
                            .is_some_and(|f| f.optional);
                        if optional && !added.contains(&n.as_str()) {
                            maybe.push(n);
                        }
                        added.push(n);
                    }
                    if !pairs.is_empty() {
                        out.extend([PLAN_SOURCE, d.0, src.local, src.path.len() as u32]);
                        out.extend(src.path.iter().flatten());
                        out.extend([pairs.len() as u32 / 2]);
                        out.extend(pairs);
                    }
                }
            }
            if let Some((count, left)) = &mut proxy {
                out[*count] += u32::from(out.len() > before);
                *left -= 1;
                if *left == 0 {
                    proxy = None;
                }
            }
        }
        self.cx.literal_orders.push((span, out.clone()));
        self.cx.key_orders.push((r, out));
        if varies {
            self.cx.key_orders.push((r, OPTIONAL_WRITE.to_vec()));
        }
    }

    /// An assignment of an optional field of a struct or object type (`b.p = 2`, a `delete`):
    /// an absent key that becomes present goes last, so the type keeps its declaration order
    /// (`hir::Program::key_orders`, #1593). Code the compiler makes (a spread's presence
    /// writes) builds its assignments without this.
    pub(super) fn note_optional_write(&mut self, place: &hir::Expr) {
        if self.in_generated_code() {
            return;
        }
        let mut p = place;
        // A narrowed or cast place assigns the field under it.
        while let H::UnwrapSome(x, _) | H::UnwrapVariant { expr: x, .. } | H::Downcast(x) = &p.kind
        {
            p = x;
        }
        let H::Field { base, index, .. } = &p.kind else {
            return;
        };
        let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
            return;
        };
        let d = *d;
        let Some(a) = self.cx.adt(d) else {
            return;
        };
        let optional = (a.fields.get(*index as usize)).is_some_and(|f| f.optional);
        if optional && a.kind != AdtKind::Class {
            self.cx.key_orders.push((d, vec![u32::MAX]));
        }
    }

    /// The order a literal of struct or object type `d` (`n` fields) writes its keys in, as
    /// field indices (`written`): lowering lists the type's keys in the order its literals
    /// agree on, and a literal at `at` of a type whose objects carry their own order stores its
    /// own (`hir::Program::literal_orders`) when that is not the declaration order of all `n`.
    pub(super) fn note_literal_order(
        &mut self,
        d: DefId,
        n: usize,
        written: Vec<u32>,
        at: Option<velt_common::Span>,
    ) {
        if n > 1 && !self.in_generated_code() {
            if let Some(at) = at.filter(|_| written.len() < n || !written.is_sorted()) {
                self.cx.literal_orders.push((at, written.clone()));
            }
            self.cx.key_orders.push((d, written));
        }
    }

    /// Is this body a generated module's (module docs)?
    fn in_generated_code(&self) -> bool {
        self.cx.is_generated_module(self.module)
    }
}
