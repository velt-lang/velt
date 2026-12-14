//! Tuple types with a spread of a type parameter (`[X, ...A, Y]`, #943, #4885): the deferred
//! type `TyOp::TupleRest(k)` over the elements in written order, element #k the spread part.
//!
//! - **Reduction** ([`Ctx::reduce_tuple_rest`]): with the type arguments known, the part's
//!   elements take its place (`A = [P, Q]` gives `[X, P, Q, Y]`, `A = []` gives `[X, Y]`). A
//!   union part is refused for now: TypeScript distributes it (`[X, ...U1] | [X, ...U2]`), but
//!   the reads of a generic body (a field at a fixed position, `length` through an `any`) are
//!   not lowered per member of such a union yet.
//! - **Inference** ([`Ctx::match_tuple_rest`]): against a tuple, the fixed elements match its
//!   ends and the part binds to the tuple of the elements between them (`[X]` against `[X,
//!   ...A]` binds `A = []`); against a union of tuples, every member matches and the part binds
//!   to the union of what they give, which the reduction then refuses with its own error.
//! - A tuple with two spreads of type parameters can't be split between them; it is refused
//!   where it is written (`variadic_tuples`).

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind, TyOp};

/// A `TupleRest` as written, its elements already shown: `[X, ...A, Y]`.
pub(crate) fn shown(args: &[String], k: u32) -> String {
    let parts: Vec<String> = (args.iter().enumerate())
        .map(|(i, a)| match i == k as usize {
            true => format!("...{a}"),
            false => a.clone(),
        })
        .collect();
    format!("[{}]", parts.join(", "))
}

impl Ctx<'_> {
    /// The tuple type `elems` whose element #k is spread and mentions a type parameter.
    pub(crate) fn tuple_rest(&mut self, elems: Vec<TyId>, k: usize, span: Span) -> TyId {
        let op = self.ty.intern(TyKind::Op(TyOp::TupleRest(k as u32), elems));
        self.type_level.op_sites.entry(op).or_insert(span);
        op
    }

    /// Does `t` mention a `TupleRest`?
    pub(crate) fn has_tuple_rest(&self, t: TyId) -> bool {
        let mut found = false;
        self.ty.visit(t, &mut |k| {
            found |= matches!(k, TyKind::Op(TyOp::TupleRest(_), _))
        });
        found
    }

    /// The `TupleRest` `t` is, or its one `TupleRest` member (`[X, ...A] | null | false`).
    pub(crate) fn tuple_rest_in(&mut self, t: TyId) -> Option<TyId> {
        if self.tuple_rest_parts(t).is_some() {
            return Some(t);
        }
        let core = self.ty.opt_payload(t).unwrap_or(t);
        if core != t && self.tuple_rest_parts(core).is_some() {
            return Some(core);
        }
        let members = self.union_members(core)?;
        let mut found = members
            .into_iter()
            .filter(|m| self.tuple_rest_parts(*m).is_some());
        match (found.next(), found.next()) {
            (Some(m), None) => Some(m),
            _ => None,
        }
    }

    /// `(before, part, after)` of a `TupleRest` type.
    pub(crate) fn tuple_rest_parts(&self, t: TyId) -> Option<(Vec<TyId>, TyId, Vec<TyId>)> {
        let TyKind::Op(TyOp::TupleRest(k), args) = self.ty.kind(t) else {
            return None;
        };
        let k = *k as usize;
        let part = *args.get(k)?;
        Some((args[..k].to_vec(), part, args[k + 1..].to_vec()))
    }

    /// `TupleRest(k)` over the known `args`, reduced: the tuple with the part's elements in its
    /// place, a union of such tuples for a union part, `Error` (reported at `span`) for a part
    /// that is no tuple.
    pub(crate) fn reduce_tuple_rest(&mut self, k: u32, args: Vec<TyId>, span: Span) -> TyId {
        let k = k as usize;
        let Some(&part) = args.get(k) else {
            return self.ty.error;
        };
        let (before, after) = (&args[..k], &args[k + 1..]);
        // A union part would make the type a union of tuples of different lengths, whose element
        // reads in a generic body (a field at a fixed position, `length` through an `any`) are
        // not lowered per member yet.
        if self.union_members(part).is_some() {
            let shown = self.display(part);
            self.error(
                Diagnostic::error(
                    format!("a spread in a tuple type must be one tuple type, found the union `{shown}`"),
                    span,
                )
                .with_note("a tuple type whose spread is a union of tuples is not supported yet (#943); pass one tuple type, or write the union of the tuple types out"),
            );
            return self.ty.error;
        }
        match self.ty.kind(part).clone() {
            TyKind::Tuple(xs) => {
                let mut out = before.to_vec();
                out.extend(xs);
                out.extend_from_slice(after);
                self.ty.intern(TyKind::Tuple(out))
            }
            TyKind::Error => self.ty.error,
            _ => {
                let shown = self.display(part);
                let mut d = Diagnostic::error(
                    format!("a spread in a tuple type must be a tuple type, found `{shown}`"),
                    span,
                );
                if matches!(self.ty.kind(part), TyKind::Array(_)) {
                    d = d.with_note("a tuple with an array rest (`[X, ...T[]]`) is not supported yet (#943): its length would not be known");
                }
                self.error(d);
                self.ty.error
            }
        }
    }

    /// Pattern `pat` (a `TupleRest`) against `actual`: binds the spread part's slot to the tuple
    /// of the elements between the fixed ones (a union of them for a union of tuples). `false`
    /// when `actual` has fewer elements than the fixed ones, or isn't a tuple.
    pub(crate) fn match_tuple_rest(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> bool {
        let Some((before, part, after)) = self.tuple_rest_parts(pat) else {
            return false;
        };
        if let Some(members) = self.union_members(actual) {
            return self.match_tuple_rest_union(&before, part, &after, &members, slots);
        }
        // An array: its element type matches the fixed elements, and the part is the array
        // (whose tuple, with an array rest, is refused when it is reduced).
        if let TyKind::Array(e) = *self.ty.kind(actual) {
            let mut ok = true;
            for p in before.iter().chain(&after) {
                ok &= self.match_ty(*p, e, slots);
            }
            return self.match_ty(part, actual, slots) && ok;
        }
        let TyKind::Tuple(xs) = self.ty.kind(actual).clone() else {
            return false;
        };
        let Some(middle) = self.tuple_middle(&before, &after, &xs, slots) else {
            return false;
        };
        let mid = self.ty.intern(TyKind::Tuple(middle));
        self.match_ty(part, mid, slots)
    }

    /// The elements of tuple `xs` between `before` and `after`, those matched against them;
    /// `None` when `xs` is too short or one doesn't match.
    fn tuple_middle(
        &mut self,
        before: &[TyId],
        after: &[TyId],
        xs: &[TyId],
        slots: &mut [Option<TyId>],
    ) -> Option<Vec<TyId>> {
        if xs.len() < before.len() + after.len() {
            return None;
        }
        let end = xs.len() - after.len();
        let mut ok = true;
        for (p, a) in before.iter().zip(xs) {
            ok &= self.match_ty(*p, *a, slots);
        }
        for (p, a) in after.iter().zip(&xs[end..]) {
            ok &= self.match_ty(*p, *a, slots);
        }
        ok.then(|| xs[before.len()..end].to_vec())
    }

    /// A union of tuples against `[before, ...part, after]`: every member matches, and the part
    /// binds to the union of the tuples between their fixed elements.
    fn match_tuple_rest_union(
        &mut self,
        before: &[TyId],
        part: TyId,
        after: &[TyId],
        members: &[TyId],
        slots: &mut [Option<TyId>],
    ) -> bool {
        let mut mids = vec![];
        for &m in members {
            let TyKind::Tuple(xs) = self.ty.kind(m).clone() else {
                return false;
            };
            let Some(middle) = self.tuple_middle(before, after, &xs, slots) else {
                return false;
            };
            let mid = self.ty.intern(TyKind::Tuple(middle));
            if !mids.contains(&mid) {
                mids.push(mid);
            }
        }
        let bound = match mids[..] {
            [one] => one,
            _ => self.union_of(&mids, false, Span::DUMMY),
        };
        self.match_ty(part, bound, slots)
    }
}
