//! What the program puts in its records (`r[k] = f`, `{ [k]: f }`, `Object.assign(r, more)`). A record may be
//! a view of an object (`x as Record<string, () => void>` of an `any`), and what is put in one is stored in
//! the object then: in each field of the name.
//!
//! Only in one that can be a view: of a type the program takes a dynamic value as, or of one that such a
//! record converts to, and not one that is always made where it is written (`const handlers: Record<string,
//! () => void> = {}`), whatever it is of.

use rustc_hash::FxHashSet;

use super::any_stores::Stored;
use super::dynamic::is_param;
use super::{Graph, Node, To, Walk};
use crate::body::lazy_std::record_args;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E, Lit, TyId, TyKind};
use crate::ownership::local_async::types;

/// A value put in a record.
#[derive(Clone, PartialEq)]
pub(super) struct Put {
    /// Under which key, where that is known.
    pub name: Option<String>,
    /// The value's node.
    pub value: usize,
    /// The type of the record's values.
    values: TyId,
    /// The variable that holds the record; `None`: another expression.
    record: Option<usize>,
}

impl Walk<'_, '_> {
    /// Notes a function the program puts in a record, where `g` called with `args` is that.
    pub(super) fn put_in_record(&mut self, g: DefId, args: &[Expr]) {
        let name = match &self.cx.defs[g.0 as usize] {
            Some(Def::Fn(f)) if !self.std => crate::record_traps::record_method(&f.name),
            _ => None,
        };
        let is_put = name.is_some_and(|n| {
            let n = n.trim_start_matches("\u{FFFF}Symbol(");
            n.starts_with("recordSet") || n.starts_with("recordExtend")
        });
        let (true, [into, rest @ .., v]) = (is_put, args) else {
            return;
        };
        if !may_be_fn(self.cx, v.ty) {
            return;
        }
        let name = rest.first().and_then(|k| match &k.kind {
            E::Lit(Lit::Str(s)) => Some(s.to_string()),
            _ => None,
        });
        let value = self.g.node(Node::Conv(self.g.nodes.len() as u32), v.ty);
        self.value(v, To::Node(value, None));
        let values = record_args(self.cx, into.ty).map_or(into.ty, |(_, values)| values);
        let record = match into.kind {
            E::Local(l, _) => Some(self.local(l, into.ty)),
            _ => None,
        };
        self.g.fn_fields.in_records.push(Put {
            name,
            value,
            values,
            record,
        });
    }

    /// Notes what variable `n` gets from `e`, which the graph follows no further: a record made there
    /// (`{}`, before its entries are put in), or anything else.
    pub(super) fn note_record(&mut self, n: usize, e: &Expr) {
        let made = matches!(&e.kind, E::New { args, .. } if args.is_empty());
        if made && record_args(self.cx, e.ty).is_some() {
            self.g.fn_fields.made_records.insert(n);
        } else {
            self.g.fn_fields.other_values.insert(n);
        }
    }
}

/// May what a record is given as `t`, a value or another record's values, be a function itself? Not an
/// object or a list with one in it, which is found by its own type.
fn may_be_fn(cx: &Ctx, t: TyId) -> bool {
    let t = record_args(cx, t).map_or(t, |(_, values)| values);
    let itself = match cx.ty.kind(t) {
        TyKind::Option(x, _) => *x,
        _ => t,
    };
    let object = match cx.ty.kind(itself) {
        TyKind::Adt(d, _) => cx.adt(*d).is_some(),
        TyKind::Array(_) | TyKind::Map(..) | TyKind::Tuple(_) => true,
        _ => false,
    };
    !object && types::carries_fn(cx, t)
}

/// The puts that may be stores in an object; `viewed`: the types of the values of the records the program
/// takes dynamic values as.
pub(super) fn into_objects(cx: &Ctx, g: &Graph, viewed: &FxHashSet<TyId>) -> Vec<Stored> {
    let puts = g.fn_fields.in_records.iter();
    puts.filter(|p| may_be_view(cx, p.values, viewed) && !p.record.is_some_and(|n| made(cx, g, n)))
        .map(|p| Stored::in_any(p.name.clone(), p.value))
        .collect()
}

/// May a record with values of type `t` be a view? One of a type in `viewed`, or of one it converts to,
/// which stays the same record: with `null` or `undefined` beside, as `any` or `unknown`, as a union.
fn may_be_view(cx: &Ctx, t: TyId, viewed: &FxHashSet<TyId>) -> bool {
    if viewed.is_empty() {
        return false;
    }
    let wider = match cx.ty.kind(t) {
        TyKind::Option(x, _) if viewed.contains(x) => true,
        TyKind::Option(x, _) => !types::fn_like(cx, *x),
        _ => !types::fn_like(cx, t),
    };
    wider || viewed.contains(&t) || types::mentions_param(cx, t)
}

/// Is the record in variable `n` always one made where it is written?
fn made(cx: &Ctx, g: &Graph, n: usize) -> bool {
    let (mut seen, mut work) = (FxHashSet::default(), vec![n]);
    while let Some(m) = work.pop() {
        if !seen.insert(m) {
            continue;
        }
        let captured = |d: DefId, l| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.captures.iter().any(|c| c.inner == l));
        let variable = match g.nodes[m] {
            Node::Local(d, l) => !is_param(cx, d, l) || captured(d, l),
            _ => false,
        };
        let known = g.fn_fields.made_records.contains(&m) || !g.srcs[m].is_empty();
        if !variable || !known || g.fn_fields.other_values.contains(&m) {
            return false;
        }
        work.extend(g.srcs[m].iter().map(|&(s, _)| s));
    }
    true
}
