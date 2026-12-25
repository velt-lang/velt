//! Record copies the program could tell from the original, as views (#5518): a `Record<string,
//! A>` where a `Record<string, B>` is expected is a copy (`body::expr::record_widen`) only where
//! nothing shows it. Where a write or an identity test may, the check runs another round
//! (`crate::rounds`) in which the conversion goes through `any`: a view of the one record
//! (velt_vir lower/record_view.rs), whose reads and writes reach the record passed, as in Node.
//! So nothing has to be proven about the program: a copy is what costs less where it is safe.
//!
//! A value the record passed has no room for, written through the view, is a `TypeError` at the
//! write (Node stores it). Where the callee writes one straight to the parameter it is a compile
//! error ([`misfit`]).

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use super::record_widen::of_record;
use super::{call_local, Copy};
use crate::ctx::Ctx;
use crate::hir::{Callee, Expr, ExprKind as E, LocalId, TyId, TyKind};
use crate::visit_ref;

/// The conversions of a record that are views, by span.
#[derive(Clone, Default)]
pub(crate) struct RecordViews {
    /// Those the rounds before found (`Assumed::record_views`).
    pub(crate) assumed: Vec<Span>,
    /// Those this round found, for the next.
    pub(crate) found: Vec<Span>,
}

impl RecordViews {
    /// Is the record copy `c`, which the program could tell from its original, to be a view in
    /// the next round? Not a closed record's (a `delete` through a view would take a key it
    /// always has), nor one this round could not make a view of.
    pub(super) fn takes(&self, cx: &Ctx, c: &Copy) -> bool {
        let open = matches!(cx.ty.kind(c.to), TyKind::Adt(_, a) if a.first() == Some(&cx.ty.str_));
        open && of_record(cx, c)
            && !c.generic
            && c.span != Span::DUMMY
            && !self.assumed.contains(&c.span)
    }
}

/// Did this round find record copies that must be views (`Assumed::record_views`)? Then the
/// program is checked again with them (`crate::rounds`).
pub(crate) fn grown(cx: &mut Ctx, assumed: &mut Vec<Span>) -> bool {
    let found = std::mem::take(&mut cx.object_copies.record_views.found);
    let before = assumed.len();
    for s in found {
        if !assumed.contains(&s) {
            eprintln!("TRACE record view {s:?}");
            assumed.push(s);
        }
    }
    assumed.len() > before
}

/// Start a round with the views the rounds before found.
pub(crate) fn assume(cx: &mut Ctx, assumed: &[Span]) {
    cx.object_copies.record_views.assumed = assumed.to_vec();
}

/// A write the callee of `f(…, copy, …)` makes straight to the parameter that takes the copy
/// `c`, of a number, string or boolean where the record passed holds none: the value's type and
/// the write.
pub(super) fn misfit(cx: &mut Ctx, c: &Copy, writes: &[(TyId, Span)]) -> Option<(TyId, Span)> {
    let kinds = value_kinds(cx, c.from)?;
    for (callee, param) in call_local::params_given(cx, c.span) {
        let Some(f) = call_local::fn_def(cx, callee) else {
            continue;
        };
        let Some(p) = f.params.get(f.captures.len() + param).map(|p| p.local) else {
            continue;
        };
        let mut hit = None;
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            let E::Call {
                callee: Callee::Def(..),
                args,
            } = &e.kind
            else {
                return;
            };
            let [r, _, v] = args.as_slice() else {
                return;
            };
            if hit.is_none() && is_local(r, p) && writes.iter().any(|w| w.1 == e.span) {
                let v = unwrapped(v);
                if primitive(cx, v.ty).is_some_and(|k| !kinds.contains(&k)) {
                    hit = Some((v.ty, e.span));
                }
            }
        });
        if hit.is_some() {
            return hit;
        }
    }
    None
}

/// The record copy `c`, given to a function that writes a value of type `v` to it at `at`.
pub(super) fn report_misfit(cx: &mut Ctx, c: &Copy, (v, at): (TyId, Span)) {
    let from = c.source.clone().unwrap_or_else(|| cx.display(c.from));
    let (to, v) = (cx.display(c.to), cx.display(v));
    cx.error(
        Diagnostic::error(
            format!("the function this `{from}` is given to writes a `{v}` to it, which a `{from}` cannot hold"),
            c.span,
        )
        .with_label(at, "written here")
        .with_note(format!(
            "TypeScript allows this and the record then holds a value its own type does not have; pass a copy, `{{ ...x }}`, or declare the record as `{to}`"
        )),
    );
}

/// The kinds of values a record of type `t` holds, `None` where one is no plain value.
fn value_kinds(cx: &mut Ctx, t: TyId) -> Option<FxHashSet<u8>> {
    let mut todo = match cx.ty.kind(t) {
        TyKind::Adt(_, args) => vec![*args.get(1)?],
        _ => return None,
    };
    let mut out = FxHashSet::default();
    while let Some(t) = todo.pop() {
        if let Some(p) = cx.ty.opt_payload(t) {
            todo.push(p);
        } else if let Some(ms) = cx.union_members(t) {
            todo.extend(ms);
        } else {
            out.insert(primitive(cx, t)?);
        }
    }
    Some(out)
}

/// The kind of plain value `t` is: a string, a number or a boolean.
fn primitive(cx: &Ctx, t: TyId) -> Option<u8> {
    match cx.ty.kind(t) {
        TyKind::Str => Some(0),
        TyKind::Int(_) | TyKind::Float(_) => Some(1),
        TyKind::Bool => Some(2),
        _ => None,
    }
}

fn is_local(e: &Expr, l: LocalId) -> bool {
    matches!(&e.kind, E::Local(x, _) if *x == l)
}

/// The value converted to the record's value type at a write.
fn unwrapped(e: &Expr) -> &Expr {
    match &e.kind {
        E::WrapSome(x) => unwrapped(x),
        E::Variant { args, .. } if args.len() == 1 => unwrapped(&args[0]),
        _ => e,
    }
}
