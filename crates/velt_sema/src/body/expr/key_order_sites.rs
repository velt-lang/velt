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
    pub(super) fn source_field(&mut self, h: &hir::Expr) -> Option<(DefId, u32, SourceAt)> {
        let H::Field { base, index, .. } = &field_read(h)?.kind else {
            return None;
        };
        let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
            return None;
        };
        let d = *d;
        // A class's objects list their keys in declaration order unless they carry their own
        // (`key_order::ordered_classes_in`), or keep keys the class lacks.
        let class = self.cx.adt(d)?.kind == AdtKind::Class;
        if class
            && !self.cx.spreads_extra_keys(d)
            && !crate::key_order::ordered_classes_in(self.cx).contains(&d)
        {
            return None;
        }
        Some((d, *index, self.source_at(base)))
    }

    /// The source of the spread just read, to read again, and whether it is there where it may be
    /// missing, when its type's objects may have keys the type lacks (`Ctx::spreads_extra_keys`).
    pub(super) fn extra_source(&mut self) -> Option<(hir::Expr, Option<hir::Expr>)> {
        self.spread_read.fieldless = None;
        let (base, there) = self.spread_read.base.take()?;
        let TyKind::Adt(d, _) = *self.cx.ty.kind(base.ty) else {
            return None;
        };
        self.cx.spreads_extra_keys(d).then_some((base, there))
    }

    /// Where the place `e` is ([`SourceAt`]).
    fn source_at(&self, e: &hir::Expr) -> SourceAt {
        use crate::key_order::{STEP_INDEX, STEP_SOME};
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
                H::UnwrapSome(x, _) => {
                    path.push([STEP_SOME, 0]);
                    e = x;
                }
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
    pub(super) fn plan_sources(&mut self, fields: &[(String, hir::Expr, Src)]) -> Vec<PlanItem> {
        let mut out: Vec<PlanItem> = vec![];
        if let Some(base) = self.spread_read.fieldless.take() {
            if let TyKind::Adt(d, _) = *self.cx.ty.kind(base.ty) {
                out.push(PlanItem::Source(d, self.source_at(&base), vec![]));
            }
        }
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
    /// each carry their own order (an `OPTIONAL_WRITE` entry). Returns the variables the plan
    /// reads, which it names by their index: the literal keeps them (`SpreadLit::sources`), and
    /// its `SpreadLit::kept`.
    pub(super) fn note_spread_plan(
        &mut self,
        ty: TyId,
        plan: &[PlanItem],
        span: Span,
    ) -> (Vec<hir::LocalId>, Vec<u32>) {
        self.spread_plan(ty, plan, Some(span))
    }

    /// [`Self::note_spread_plan`], which notes no order without a `span` to note it at: that of an
    /// element's props, whose keys are listed as their type declares them.
    pub(super) fn spread_plan(
        &mut self,
        ty: TyId,
        plan: &[PlanItem],
        span: Option<Span>,
    ) -> (Vec<hir::LocalId>, Vec<u32>) {
        use crate::key_order::{NO_LOCAL, OPTIONAL_WRITE, PLAN_PROXY};
        use crate::key_order::{PLAN_SOURCE, SPREAD_PLAN, STEP_INDEX, STEP_SOME};
        let mut sources: Vec<hir::LocalId> = vec![];
        let TyKind::Adt(r, _) = self.cx.ty.kind(ty) else {
            return (sources, vec![]);
        };
        let r = *r;
        let Some(fields) = self.cx.adt(r).map(|a| a.fields.clone()) else {
            return (sources, vec![]);
        };
        if self.in_generated_code() || self.cx.adt(r).is_some_and(|a| a.kind == AdtKind::Class) {
            return (sources, vec![]);
        }
        // Does an object spread here maybe keep keys its type lacks? The class instances do whose
        // type hides some (`spread_class.rs`).
        let hiding: Vec<DefId> = (plan.iter())
            .filter_map(|p| match p {
                PlanItem::Source(d, at, _) if self.is_whole_source(at.local) => Some(*d),
                _ => None,
            })
            .collect();
        let keeps = (plan.iter())
            .any(|p| matches!(p, PlanItem::Source(d, ..) if self.cx.spreads_extra_keys(*d)))
            || !hiding.is_empty();
        let ordered = span.filter(|_| fields.len() >= 2);
        if ordered.is_none() && !keeps {
            return (sources, vec![]);
        }
        let mut kept = vec![];
        let mut source = |local: u32| -> u32 {
            if local == NO_LOCAL {
                return NO_LOCAL;
            }
            let l = hir::LocalId(local);
            let i = sources.iter().position(|s| *s == l).unwrap_or_else(|| {
                sources.push(l);
                sources.len() - 1
            });
            i as u32
        };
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
                        source(order.proxy.0),
                        source(order.word.0),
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
                    if keeps {
                        kept.extend(at(n));
                    }
                }
                PlanItem::Source(d, src, keys) => {
                    let pairs: Vec<u32> = (keys.iter())
                        .filter_map(|(n, j)| Some([at(n)?, *j]))
                        .flatten()
                        .collect();
                    let missing = src.path.iter().any(|s| s[0] == STEP_SOME);
                    for (n, j) in keys {
                        varies |= maybe.contains(&n.as_str());
                        // A class's field is a key from the start unless the class only
                        // declares it.
                        let optional = (self.cx.adt(*d)).is_some_and(|a| {
                            let class = a.kind == AdtKind::Class;
                            (a.fields.get(*j as usize))
                                .is_some_and(|f| f.optional && (!class || f.declared_only))
                        });
                        if (optional || missing) && !added.contains(&n.as_str()) {
                            maybe.push(n);
                        }
                        added.push(n);
                    }
                    if !pairs.is_empty() || keeps {
                        let mut part =
                            vec![PLAN_SOURCE, d.0, source(src.local), src.path.len() as u32];
                        for &[t, i] in &src.path {
                            part.extend([t, if t == STEP_INDEX { source(i) } else { i }]);
                        }
                        part.extend([pairs.len() as u32 / 2]);
                        part.extend(&pairs);
                        if keeps {
                            kept.extend(&part);
                        }
                        if !pairs.is_empty() {
                            out.extend(part);
                        }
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
        if let Some(span) = ordered {
            self.cx.literal_orders.push((span, out.clone()));
            self.cx.key_orders.push((r, out));
            if varies {
                self.cx.key_orders.push((r, OPTIONAL_WRITE.to_vec()));
            }
        }
        // A key a source keeps that its type lacks may be a field of the new object: its value
        // is converted, which may fail (velt_vir `extra_spread.rs`).
        let lacks = |keys: &[(String, u32)]| {
            (fields.iter()).any(|f| keys.iter().all(|(n, _)| *n != f.name))
        };
        let from_object = |p: &PlanItem| matches!(p, PlanItem::Source(d, _, k) if !hiding.contains(d) && lacks(k));
        if keeps && plan.iter().any(from_object) {
            self.note_cast_fault();
        }
        if keeps {
            let from = (plan.iter()).filter_map(|p| match p {
                PlanItem::Source(d, ..) if !hiding.contains(d) => Some(*d),
                _ => None,
            });
            let from: Vec<DefId> = from.collect();
            self.note_kept_into(&from, ty);
            if !hiding.is_empty() {
                let names: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
                let claimed = crate::key_order::claimable(&kept, names.len() as u32);
                self.note_whole_copies(&hiding, ty, (&names, &claimed));
            }
        }
        (sources, kept)
    }

    /// The object at `source` (a variable or a field of one) made one of type `exp` with the
    /// same fields, or some of them: its keys come in the order `source` lists them, as in
    /// JavaScript, where it is the same object. Noted for the type as for `{ ...source }`, and
    /// what the literal building it says (`SpreadLit::copied`).
    pub(super) fn copied_order(
        &mut self,
        source: &hir::Expr,
        exp: TyId,
    ) -> Option<Box<hir::spread_lit::SpreadLit>> {
        if self.in_generated_code() {
            return None;
        }
        let at = self.source_at(source);
        if at.local == crate::key_order::NO_LOCAL {
            return None;
        }
        let orders = self.cx.parts_order(&[source.ty], exp);
        self.cx.key_orders.extend(orders);
        // It has the keys the source's type lacks too, being the same object in JavaScript.
        let kept = match self.cx.ty.kind(source.ty) {
            TyKind::Adt(d, _) if self.cx.spreads_extra_keys(*d) => {
                let path = at.path.iter().flatten().copied();
                let head = [crate::key_order::PLAN_SOURCE, d.0, 0, at.path.len() as u32];
                head.into_iter().chain(path).chain([0]).collect()
            }
            _ => vec![],
        };
        if let (false, &TyKind::Adt(d, _)) = (kept.is_empty(), self.cx.ty.kind(source.ty)) {
            self.note_kept_into(&[d], exp);
        }
        Some(Box::new(hir::spread_lit::SpreadLit {
            sources: vec![hir::LocalId(at.local)],
            finished_later: false,
            copied: Some(at.path.iter().map(|&[d, i]| (DefId(d), i)).collect()),
            kept: hir::spread_lit::Plan(kept),
            // Its fields are read or converted alone.
            quiet: true,
        }))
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

/// The object the read `h` of a spread's field is from (`source_field`).
pub(super) fn source_base(h: &hir::Expr) -> Option<&hir::Expr> {
    match &h.kind {
        H::Field { base, .. } => Some(base),
        H::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => source_base(&args[0]),
        _ => source_base(missing_source_read(h)?),
    }
}

/// The read of its field that `h` makes when it is what a spread source that may be missing gives
/// a key (`optional_source`: `there ? src.f : undefined`), the source's payload read from its
/// variable.
fn missing_source_read(h: &hir::Expr) -> Option<&hir::Expr> {
    let H::If { then, els, .. } = &h.kind else {
        return None;
    };
    if !matches!(els.kind, H::Lit(hir::Lit::Null)) {
        return None;
    }
    let mut read = &**then;
    loop {
        read = match &read.kind {
            H::WrapSome(x) => x,
            H::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            H::Field { base, .. } if matches!(base.kind, H::UnwrapSome(..)) => return Some(read),
            _ => return None,
        };
    }
}

/// The read of the source's field in `h`, a spread's read of it.
fn field_read(h: &hir::Expr) -> Option<&hir::Expr> {
    let h = match &h.kind {
        // The read where the source is no proxy (`spread_proxy.rs`).
        H::If { cond, els, .. } if matches!(cond.kind, H::Local(..)) => els,
        _ => h,
    };
    match &h.kind {
        // A borrowed field is shared (`field_read`).
        H::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => Some(&args[0]),
        _ => match missing_source_read(h) {
            Some(read) => field_read(read),
            None => Some(h),
        },
    }
}
