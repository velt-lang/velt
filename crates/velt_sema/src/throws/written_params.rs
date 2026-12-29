//! The written parameter types of an interface method and of a method implementing it (a
//! class's, an object literal's): the sites of each take what is stored into the other's
//! (#379).

use velt_common::Span;
use velt_syntax::ast;

use super::fn_types::is_call_site;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The type of the parameter or field named at `name` is written at `ty`.
    pub(crate) fn note_written_type(&mut self, name: Span, ty: Span) {
        if name != Span::DUMMY && ty != Span::DUMMY {
            self.fn_sites.written.insert(name, ty);
        }
    }

    /// Is the type of the variable, parameter or field named at `name` written?
    pub(crate) fn has_written_type(&self, name: Span) -> bool {
        self.fn_sites.written.get(&name).is_some()
    }

    /// Note where the types of an arrow's `params` are written (`Ctx::note_written_type`).
    pub(crate) fn note_written_params(&mut self, params: &[ast::ArrowParam]) {
        for p in params {
            if let Some(t) = &p.ty {
                self.note_written_type(p.name.span, t.span);
            }
        }
    }

    /// The parameter declared at `iface` (an interface method's, its type written there) is
    /// implemented by the one declared at `own` (a class's method or an object literal's, each
    /// writing its own type): each site of the interface's type and the site written at the
    /// same place in the implementation's take what is stored into either (#379). Sites are
    /// paired in the order they are written, through the aliases the types name (`f:
    /// Thunk<T>`: the sites written in `Thunk`'s body). False when they can't be paired (a
    /// type written with another shape that has sites of its own, which the interface's
    /// callers' values would never reach): the caller refuses it.
    pub(crate) fn link_written_params(&mut self, iface: Span, own: Span) -> bool {
        let (Some(a), Some(b)) = (self.written_range(iface), self.written_range(own)) else {
            return true;
        };
        let (from, to) = (self.sites_within(a, 0), self.sites_within(b, 0));
        // A type with no sites of its own (`f: any`) holds whatever is passed: nothing to pair.
        if from.is_empty() || to.is_empty() {
            return true;
        }
        if from.len() != to.len() {
            return false;
        }
        // Both ways: a call through the interface passes the interface's type to the
        // implementation, so the two hold the same errors (one layout), and a call of the
        // implementation itself reaches the interface's callers' values too.
        for (f, t) in from.into_iter().zip(to) {
            self.site_flow(f, t);
            self.site_flow(t, f);
        }
        true
    }

    /// Note where the fields of the object type written as `t`, or in it (`{ … }[]`, `Opts<T> |
    /// null`), are written. Where a generic one is instantiated its fields are of a type of their
    /// own, which no site is typed by: a value stored into one finds where the field's type is
    /// written by its name ([`Self::object_field_range`]).
    pub(crate) fn note_object_written(&mut self, t: &ast::TypeExpr) {
        if let ast::TypeExprKind::Object(fields) = &t.kind {
            (self.fn_sites.object_written.entry(t.span)).or_insert_with(|| {
                (fields.iter())
                    .map(|f| (f.name.name.clone(), f.ty.span))
                    .collect()
            });
        } else if let Some(inner) = held_object(t) {
            self.fn_sites.object_inside.insert(t.span, inner);
        }
    }

    /// Where the type of field `name` is written in the object type written at `range`: that type
    /// itself, one an array or a union there holds, or the body of the alias named there.
    pub(crate) fn object_field_range(&self, mut range: Span, name: &str) -> Option<Span> {
        for _ in 0..16 {
            if let Some(fields) = self.fn_sites.object_written.get(&range) {
                return (fields.iter()).find(|(n, _)| n == name).map(|(_, t)| *t);
            }
            range = *(self.fn_sites.object_inside.get(&range))
                .or_else(|| self.fn_sites.alias_written.get(&range))?;
        }
        None
    }

    /// The sites written within `range`, in the order written (a call site is its type's),
    /// with those of the aliases named there in their place.
    pub(super) fn sites_within(&self, range: Span, depth: u32) -> Vec<Span> {
        let Some(ids) = self.fn_sites.by_file.get(&range.file) else {
            return vec![];
        };
        let within = |s: &Span| s.file == range.file && s.lo >= range.lo && s.hi <= range.hi;
        let mut at: Vec<(u32, u32, Vec<Span>)> = (ids.iter().map(|&i| self.fn_sites.sites[i].0))
            .filter(|s| !is_call_site(*s) && within(s))
            .map(|s| (s.lo, u32::MAX - s.hi, vec![s]))
            .collect();
        if depth < 8 {
            for (&used, &body) in self.fn_sites.alias_written.iter() {
                if used != body && within(&used) {
                    at.push((
                        used.lo,
                        u32::MAX - used.hi,
                        self.sites_within(body, depth + 1),
                    ));
                }
            }
        }
        at.sort_by_key(|(lo, hi, _)| (*lo, *hi));
        let mut out: Vec<Span> = at.into_iter().flat_map(|(_, _, s)| s).collect();
        out.dedup();
        out
    }

    /// Are `a` and `b` one type but for what promises in them reject with and functions in
    /// them throw?
    pub(crate) fn same_up_to_errors(&mut self, a: TyId, b: TyId, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if depth > 32 {
            return false;
        }
        if let (Some(ma), Some(mb)) = (self.union_members(a), self.union_members(b)) {
            return self.all_up_to_errors(&ma, &mb, depth);
        }
        match (self.ty.kind(a).clone(), self.ty.kind(b).clone()) {
            (TyKind::Promise(x, _), TyKind::Promise(y, _))
            | (TyKind::Array(x), TyKind::Array(y)) => self.same_up_to_errors(x, y, depth + 1),
            (
                TyKind::FnPtr {
                    params: p,
                    ret: r,
                    rest: x,
                    ..
                },
                TyKind::FnPtr {
                    params: q,
                    ret: s,
                    rest: y,
                    ..
                },
            ) => {
                x == y
                    && self.same_up_to_errors(r, s, depth + 1)
                    && self.all_up_to_errors(&p, &q, depth)
            }
            (TyKind::Option(x, n), TyKind::Option(y, m)) => {
                n == m && self.same_up_to_errors(x, y, depth + 1)
            }
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => self.all_up_to_errors(&xs, &ys, depth),
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) | (TyKind::Dyn(d, xs), TyKind::Dyn(e, ys)) => {
                d == e && self.all_up_to_errors(&xs, &ys, depth)
            }
            _ => false,
        }
    }

    fn all_up_to_errors(&mut self, xs: &[TyId], ys: &[TyId], depth: u32) -> bool {
        xs.len() == ys.len()
            && xs
                .iter()
                .zip(ys)
                .all(|(x, y)| self.same_up_to_errors(*x, *y, depth + 1))
    }
}

/// The object type (or the name of one) array type `t` has as its elements, or union `t` as its
/// only such member.
fn held_object(t: &ast::TypeExpr) -> Option<Span> {
    use ast::TypeExprKind as T;
    let holds = |t: &&ast::TypeExpr| matches!(t.kind, T::Object(_) | T::Named { .. } | T::Array(_));
    match &t.kind {
        T::Array(e) => Some(&**e).filter(holds).map(|e| e.span),
        T::Union(parts) => {
            let mut found = parts.iter().filter(holds);
            let one = found.next()?;
            found.next().is_none().then_some(one.span)
        }
        _ => None,
    }
}
