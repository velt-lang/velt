//! Tuple types with a spread of a type parameter (`[X, ...A, Y]`, #943, #4885): the deferred
//! type `TyOp::TupleRest(k)` over the elements in written order, element #k the spread part.
//!
//! - **Reduction** ([`Ctx::reduce_tuple_rest`]): with the type arguments known, the part's
//!   elements take its place (`A = [P, Q]` gives `[X, P, Q, Y]`, `A = []` gives `[X, Y]`). A
//!   union part distributes, as in TypeScript (`[X, ...(U1 | U2)]` is `[X, ...U1] | [X,
//!   ...U2]`); a generic body's reads of such a value (a field before the spread, `length`
//!   through an `any`) are lowered per member (velt_vir lower/tuple_rest_union.rs).
//! - **Inference** ([`Ctx::match_tuple_rest`]): against a tuple, the fixed elements match its
//!   ends and the part binds to the tuple of the elements between them (`[X]` against `[X,
//!   ...A]` binds `A = []`); against a union of tuples, every member matches and the part binds
//!   when they all give the same tuple (a member that doesn't match is named in a note).
//!   Members that give different tuples are refused, as in TypeScript: the call passes `A`.
//! - A tuple with two spreads of type parameters can't be split between them; it is refused
//!   where it is written (`variadic_tuples`).

#[cfg(test)]
mod memo_tests;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Mentions, TyId, TyKind, TyOp};

/// A `TupleRest` as written, its elements already shown: `[X, ...A, Y]`. One whose part is an
/// array (`array`) is only written as a `readonly` one: `readonly [X, ...T[]]`.
pub(crate) fn shown(args: &[String], k: u32, array: bool) -> String {
    let parts: Vec<String> = (args.iter().enumerate())
        .map(|(i, a)| match i == k as usize {
            true => format!("...{a}"),
            false => a.clone(),
        })
        .collect();
    let kw = if array { "readonly " } else { "" };
    format!("{kw}[{}]", parts.join(", "))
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
        if !self.ty.table.may_mention(t, Mentions::OP) {
            return false;
        }
        let mut found = false;
        self.ty.visit(t, &mut |k| {
            found |= matches!(k, TyKind::Op(TyOp::TupleRest(_), _))
        });
        found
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
    /// (`type_level.open_rest`), whose forms differ from the usual ones, and where the form
    /// gained an `Error` (a deferred type whose reduction failed): each later use goes through
    /// `Ctx::reduce_op` again, which reports the reduction's errors again where a trial check
    /// dropped them (a cast's or a `+` operand's trial), so no use of the form is left with an
    /// `Error` and no error.
    pub(crate) fn memo_canon(&mut self, t: TyId, out: TyId) {
        let gained_error = out != t && self.ty.has_error(out) && !self.ty.has_error(t);
        if !self.type_level.open_rest && !gained_error {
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
    /// place, a union of such tuples for a union part, the tuple with an array rest for an array
    /// part (`Ctx::reduce_array_rest`), `Error` (reported at `span`) for another part.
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
        // A union part distributes, as in TypeScript: `[X, ...([P] | [P, Q])]` is
        // `[X, P] | [X, P, Q]`. A generic body's reads of such a value (a field before the
        // spread, `length` through an `any`) are lowered per member (velt_vir
        // lower/tuple_rest_union.rs).
        if let Some(members) = self.union_members(part) {
            let mut out = vec![];
            for m in members {
                let mut a = before.to_vec();
                a.push(m);
                a.extend_from_slice(after);
                let r = self.reduce_tuple_rest(k as u32, a, span);
                if r == self.ty.error {
                    return r;
                }
                out.push(r);
            }
            return self.union_of(&out, false, span);
        }
        if let Some(t) = self.reduce_array_rest(before, part, after, span) {
            return t;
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
                self.err(
                    format!(
                        "a spread in a tuple type must be a tuple or array type, found `{shown}`"
                    ),
                    span,
                );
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
        if matches!(self.ty.kind(actual), TyKind::Array(_)) {
            return self.match_array_rest((&before, part, &after), actual, slots);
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
        // An array part (`readonly [X, ...T[]]`) takes its element from the elements between
        // the ends, as one union (`T = number` for `["a", 1, 2]`).
        if let TyKind::Array(elem) = self.ty.kind(part).clone() {
            return match middle.is_empty() {
                true => true,
                false => {
                    let all = self.elements_union(&middle, Span::DUMMY);
                    self.match_ty(elem, all, slots)
                }
            };
        }
        let mid = self.ty.intern(TyKind::Tuple(middle));
        self.match_ty(part, mid, slots)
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
    /// binds when they all give the same tuple between their fixed elements; different ones
    /// are refused, with why in `type_level.tuple_rest_miss`.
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
        // Members that give different tuples aren't joined into a union, as in TypeScript (it
        // takes the first member's and refuses the others): the caller passes `A` instead.
        if let [one] = mids[..] {
            return self.match_ty(part, one, slots);
        }
        let members: Vec<String> = members.iter().map(|m| self.display(*m)).collect();
        let mids: Vec<String> = mids.iter().map(|m| self.display(*m)).collect();
        let listed: Vec<String> = mids.iter().map(|m| format!("`{m}`")).collect();
        // The slot's own name isn't known here: the error before the note names it.
        let why = format!(
            "the union of tuples `{}` gives the spread a different tuple for each member ({}), \
             and the type parameter isn't inferred from them; pass it at the call, e.g. \
             `f<{}>(...)`",
            members.join(" | "),
            listed.join(", "),
            mids.join(" | "),
        );
        self.type_level.tuple_rest_miss = Some(why);
        false
    }
}
