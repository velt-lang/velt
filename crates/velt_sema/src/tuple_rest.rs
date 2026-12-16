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

#[cfg(test)]
mod memo_tests;

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind, TyOp};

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

    /// Does `t` mention a `TupleRest`, also as a member of a union (`[X, ...A] | false`, whose
    /// members are its variants' payloads, not type arguments `visit` walks)?
    pub(crate) fn has_tuple_rest(&self, t: TyId) -> bool {
        self.tuple_rest_within(t, &mut FxHashSet::default())
    }

    /// [`Self::has_tuple_rest`], `seen` holding the unions already looked into (a union may
    /// name itself: `KeyJson = string | readonly KeyJson[]`).
    fn tuple_rest_within(&self, t: TyId, seen: &mut FxHashSet<DefId>) -> bool {
        let mut found = false;
        let mut unions = vec![];
        self.ty.visit(t, &mut |k| match k {
            TyKind::Op(TyOp::TupleRest(_), _) => found = true,
            TyKind::Adt(d, _) => unions.push(*d),
            _ => {}
        });
        if found {
            return true;
        }
        unions.into_iter().any(|d| {
            let Some(e) = self.enum_info(d).filter(|e| e.is_union) else {
                return false;
            };
            let payloads: Vec<TyId> = e
                .variants
                .iter()
                .filter_map(|v| v.payload.first().copied())
                .collect();
            seen.insert(d)
                && payloads
                    .into_iter()
                    .any(|p| self.tuple_rest_within(p, seen))
        })
    }

    /// Does `t` mention a `TupleRest`, or is it an object type with a field that does (`{ t:
    /// [X, ...A] }`, an interface `Holder<A>` with one): a literal checked against it holds a
    /// tuple for the spread (`body::expr::args`)?
    pub(crate) fn has_tuple_rest_field(&self, t: TyId) -> bool {
        if self.has_tuple_rest(t) {
            return true;
        }
        let core = self.ty.core(t).unwrap_or(t);
        match self.ty.kind(core) {
            TyKind::Adt(d, _) => {
                (self.adt(*d)).is_some_and(|a| a.fields.iter().any(|f| self.has_tuple_rest(f.ty)))
            }
            TyKind::Dyn(d, _) => {
                (self.iface(*d)).is_some_and(|i| i.fields.iter().any(|f| self.has_tuple_rest(f.ty)))
            }
            _ => false,
        }
    }

    /// The `TupleRest` `t` is, or its one `TupleRest` member (`[X, ...A] | null | false`).
    pub(crate) fn tuple_rest_in(&mut self, t: TyId) -> Option<TyId> {
        if self.tuple_rest_parts(t).is_some() {
            return Some(t);
        }
        let core = self.ty.core(t).unwrap_or(t);
        if core != t && self.tuple_rest_parts(core).is_some() {
            return Some(core);
        }
        // A spread still being inferred keeps its shape in the members (`[X, ...?] | false`
        // of an arrow's expected result), as it does in an option's payload.
        let open = std::mem::replace(&mut self.type_level.open_rest, true);
        let members = self.union_members(core);
        self.type_level.open_rest = open;
        let mut found = members?
            .into_iter()
            .filter(|m| self.tuple_rest_parts(*m).is_some());
        match (found.next(), found.next()) {
            (Some(m), None) => Some(m),
            _ => None,
        }
    }

    /// Remembers `out` as `t`'s canonical form, except while open tuple shapes are kept
    /// (`type_level.open_rest`), whose forms differ from the usual ones.
    pub(crate) fn memo_canon(&mut self, t: TyId, out: TyId) {
        if !self.type_level.open_rest {
            self.canon_memo.insert(t, out);
        }
    }

    /// Does deferred type `op` (made by `o`) keep its shape where `canon` would reduce it: a
    /// tuple whose spread part is still unknown (`[X, ...?]` while a call infers it), where
    /// an array literal or an arrow is checked against it (`type_level.open_rest`), so the
    /// literal is typed as a tuple.
    pub(crate) fn keeps_open_rest(&self, o: TyOp, op: TyId) -> bool {
        self.type_level.open_rest && matches!(o, TyOp::TupleRest(_)) && self.ty.has_error(op)
    }

    /// `TupleRest(k)` over `args` flattened when its part is itself a tuple (`[X, ...[P, Q]]`
    /// is `[X, P, Q]`, also with type parameters in the other elements) or another
    /// `TupleRest` (`[X, ...[P, ...B]]` is `[X, P, ...B]`), as substituting a type argument
    /// makes it; `None` when the part is neither.
    pub(crate) fn flatten_tuple_rest(&mut self, o: TyOp, args: &[TyId]) -> Option<TyId> {
        let TyOp::TupleRest(k) = o else {
            return None;
        };
        let k = k as usize;
        let part = *args.get(k)?;
        let (before, after) = (&args[..k], &args[k + 1..]);
        if let TyKind::Tuple(xs) = self.ty.kind(part).clone() {
            let mut out = before.to_vec();
            out.extend(xs);
            out.extend_from_slice(after);
            return Some(self.ty.intern(TyKind::Tuple(out)));
        }
        let (ib, ipart, ia) = self.tuple_rest_parts(part)?;
        let mut out = before.to_vec();
        out.extend(ib);
        let at = out.len();
        out.push(ipart);
        out.extend(ia);
        out.extend_from_slice(after);
        let span = self
            .type_level
            .op_sites
            .get(&part)
            .copied()
            .unwrap_or(Span::DUMMY);
        Some(self.tuple_rest(out, at, span))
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
        // A `never` part holds no tuple: so is the whole, as in TypeScript (a member of a union
        // nothing fixed, `default_slots`).
        if part == self.ty.never {
            return self.ty.never;
        }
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
        // Another tuple with a spread (`[string, ...B]` passed on from a generic body): the
        // fixed elements match the ones at its ends, and the part takes what is between them,
        // its own spread included (`A = B`, or `[number, ...B]` for a longer fixed start).
        if let Some((ab, apart, aa)) = self.tuple_rest_parts(actual) {
            if ab.len() < before.len() || aa.len() < after.len() {
                return false;
            }
            let mut ok = true;
            for (p, a) in before.iter().zip(&ab) {
                ok &= self.match_ty(*p, *a, slots);
            }
            for (p, a) in after.iter().zip(&aa[aa.len() - after.len()..]) {
                ok &= self.match_ty(*p, *a, slots);
            }
            let lead = &ab[before.len()..];
            let tail = &aa[..aa.len() - after.len()];
            let mid = match (lead.is_empty(), tail.is_empty()) {
                (true, true) => apart,
                _ => {
                    let mut elems = lead.to_vec();
                    elems.push(apart);
                    elems.extend_from_slice(tail);
                    self.tuple_rest(elems, lead.len(), Span::DUMMY)
                }
            };
            return self.match_ty(part, mid, slots) && ok;
        }
        let TyKind::Tuple(xs) = self.ty.kind(actual).clone() else {
            return false;
        };
        let Some(middle) = self.tuple_middle(&before, &after, &xs, slots) else {
            return false;
        };
        let mid = self.ty.intern(TyKind::Tuple(middle.clone()));
        // `as const` elements (`[byId, 7] as const`) where the slot is already their widened
        // tuple (`A = [number]` from `Ref<A, R>`): TypeScript takes the literal as a `number`.
        if let TyKind::Param(i) = *self.ty.kind(part) {
            if let Some(Some(bound)) = slots.get(i as usize).copied() {
                if bound != mid && self.literals_of(&middle, bound) {
                    return true;
                }
            }
        }
        self.match_ty(part, mid, slots)
    }

    /// Is `xs` tuple `bound`'s elements, but for literals of their base types where it has
    /// those (a number literal for any number type)?
    fn literals_of(&mut self, xs: &[TyId], bound: TyId) -> bool {
        let TyKind::Tuple(bs) = self.ty.kind(bound).clone() else {
            return false;
        };
        bs.len() == xs.len()
            && bs.iter().zip(xs).all(|(&b, &x)| {
                let Some(v) = self.lit_value(x) else {
                    return b == x;
                };
                let base = self.lit_base(&v);
                base == b || (self.ty.is_numeric(base) && self.ty.is_numeric(b))
            })
    }

    /// The elements of tuple `xs` between `before` and `after`, those matched against them;
    /// `None` when `xs` is too short or one doesn't match, with why in
    /// `type_level.tuple_rest_miss`.
    fn tuple_middle(
        &mut self,
        before: &[TyId],
        after: &[TyId],
        xs: &[TyId],
        slots: &mut [Option<TyId>],
    ) -> Option<Vec<TyId>> {
        let fixed = before.len() + after.len();
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        if xs.len() < fixed {
            let tuple = self.ty.intern(TyKind::Tuple(xs.to_vec()));
            let why = format!(
                "`{}` has {} element{}, and the tuple type with a spread needs at least {fixed} element{} (those before and after the spread)",
                self.display(tuple),
                xs.len(),
                plural(xs.len()),
                plural(fixed),
            );
            self.type_level.tuple_rest_miss = Some(why);
            return None;
        }
        let end = xs.len() - after.len();
        let pairs = (before.iter().zip(xs).enumerate()).chain(
            after
                .iter()
                .zip(&xs[end..])
                .enumerate()
                .map(|(i, p)| (end + i, p)),
        );
        let pairs: Vec<(usize, (&TyId, &TyId))> = pairs.collect();
        let mut miss = None;
        for (i, (p, a)) in pairs {
            if !self.match_ty(*p, *a, slots) && miss.is_none() {
                miss = Some((i, *p, *a));
            }
        }
        if let Some((i, p, a)) = miss {
            let tuple = self.ty.intern(TyKind::Tuple(xs.to_vec()));
            let tuple = self.display(tuple);
            let found = self.display(a);
            // `the union's member ` goes before it for a union's member (`match_tuple_rest_union`).
            let why = match self.has_type_params(p) {
                true => format!(
                    "`{tuple}`'s element {i}, `{found}`, doesn't match the tuple type with a spread"
                ),
                false => format!(
                    "`{tuple}`'s element {i} is `{found}`, where the tuple type with a spread has `{}`",
                    self.display(p)
                ),
            };
            self.type_level.tuple_rest_miss = Some(why);
            return None;
        }
        Some(xs[before.len()..end].to_vec())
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
                let why = format!("the union's member `{}` is not a tuple", self.display(m));
                self.type_level.tuple_rest_miss = Some(why);
                return false;
            };
            let Some(middle) = self.tuple_middle(before, after, &xs, slots) else {
                // Which member of the union failed.
                if let Some(why) = self.type_level.tuple_rest_miss.take() {
                    let why = format!("the union's member {why}");
                    self.type_level.tuple_rest_miss = Some(why);
                }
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
