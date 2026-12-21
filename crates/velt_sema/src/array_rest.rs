//! Tuple types with an array rest, `readonly [X, Y, ...T[]]` (#4885): an array of any length
//! from 2 up, whose first elements have types of their own.
//!
//! - **The type** is a second read-only twin of `U[]` ([`Types::array_rest`]), with `U` the union
//!   of `X`, `Y` and `T`, and a side table with the types by position ([`ArrayRest`]). It is a
//!   read-only array in every other respect: `length`, `t[i]`, `for...of`, spreads and the
//!   methods that only read are `readonly U[]`'s, writes are refused as they are there, and it is
//!   `U[]` for lowering (`crate::readonly`).
//! - Only the read-only form is a type. Through a mutable one a `push` or an assignment could
//!   put a value where its position allows another type, also through an array it converted to:
//!   `[X, ...T[]]` is refused where it is written (`crate::variadic_tuples`), and so is an
//!   element after the rest, whose position a type can't say.
//! - **Conversions** to it check every position (`body::expr::array_rest`), and it converts to
//!   read-only arrays alone. An element read by its position still tests the value it finds: a
//!   cast (`xs as U[]`) takes `readonly` off an array this is a view of.
//! - Its parts name no type parameters: in generic code the type stays the deferred
//!   `TyOp::TupleRest` (`crate::tuple_rest`) with the array as its spread part, and is this one
//!   once the type arguments are known ([`Ctx::reduce_array_rest`]).

pub(crate) mod instances;
#[cfg(test)]
mod tests;

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{LitValue, TyId, TyKind};
use crate::types::Types;

/// The types by position of a tuple with an array rest: `X` and `Y`, then `T` of `readonly [X,
/// Y, ...T[]]`.
pub(crate) type ArrayRest = (Vec<TyId>, TyId);

impl Types {
    /// The tuple type with the types by position `parts`, as a read-only twin of `elem[]`
    /// (`elem`: the union of them, [`Ctx::array_rest_type`]).
    fn array_rest(&mut self, elem: TyId, parts: ArrayRest) -> TyId {
        let key = (elem, parts);
        if let Some(&t) = self.array_rest_ids.get(&key) {
            return t;
        }
        let t = self.table.twin(TyKind::Array(elem));
        self.readonly_elems.insert(t, elem);
        self.array_rests.insert(t, key.1.clone());
        self.array_rest_ids.insert(key, t);
        t
    }

    /// The types by position of `t` when it is a tuple with an array rest.
    pub(crate) fn array_rest_of(&self, t: TyId) -> Option<&ArrayRest> {
        match self.array_rests.is_empty() {
            true => None,
            false => self.array_rests.get(&t),
        }
    }

    /// Does `t` mention a tuple with an array rest?
    pub(crate) fn mentions_array_rest(&self, t: TyId) -> bool {
        !self.array_rests.is_empty()
            && (self.array_rests.contains_key(&t)
                || (crate::types::children(self.kind(t)).into_iter())
                    .any(|c| self.mentions_array_rest(c)))
    }

    /// `t`, a tuple with an array rest, with each type in it mapped by `f`; `None` for another
    /// type. (A rebuild of its kind, `U[]`, would lose the types by position.)
    pub(crate) fn map_array_rest(
        &mut self,
        t: TyId,
        f: &mut dyn FnMut(&mut Self, TyId) -> TyId,
    ) -> Option<TyId> {
        let (fixed, rest) = self.array_rest_of(t)?.clone();
        let elem = self.array_elem(t)?;
        let elem = f(self, elem);
        let fixed = fixed.into_iter().map(|x| f(self, x)).collect();
        let rest = f(self, rest);
        Some(self.array_rest(elem, (fixed, rest)))
    }
}

impl Ctx<'_> {
    /// [`Types::map_array_rest`] for an `f` that needs the context.
    pub(crate) fn map_array_rest(
        &mut self,
        t: TyId,
        f: &mut dyn FnMut(&mut Self, TyId) -> TyId,
    ) -> Option<TyId> {
        let (fixed, rest) = self.ty.array_rest_of(t)?.clone();
        let elem = self.ty.array_elem(t)?;
        let elem = f(self, elem);
        let fixed = fixed.into_iter().map(|x| f(self, x)).collect();
        let rest = f(self, rest);
        Some(self.ty.array_rest(elem, (fixed, rest)))
    }

    /// The read-only array type `t` (a tuple with an array rest too) with each type in it mapped
    /// by `f`; `None` for another type.
    pub(crate) fn map_readonly(
        &mut self,
        t: TyId,
        f: &mut dyn FnMut(&mut Self, TyId) -> TyId,
    ) -> Option<TyId> {
        if !self.ty.is_readonly_array(t) {
            return None;
        }
        if let Some(out) = self.map_array_rest(t, f) {
            return Some(out);
        }
        let e = self.ty.array_elem(t)?;
        let e = f(self, e);
        Some(self.ty.readonly_array(e))
    }

    /// `readonly [...fixed, ...rest[]]`, whose parts name no type parameters.
    pub(crate) fn array_rest_type(&mut self, fixed: Vec<TyId>, rest: TyId, span: Span) -> TyId {
        if fixed.is_empty() {
            return self.ty.readonly_array(rest);
        }
        let mut all = fixed.clone();
        all.push(rest);
        if all.iter().any(|&t| self.ty.has_error(t)) {
            return self.ty.error;
        }
        // A union alias being resolved (`crate::recursive_unions`) has no members yet: the
        // union of the elements would leave it out.
        let open = all.iter().find_map(|&t| {
            let core = self.ty.core(t).unwrap_or(t);
            let e = self.union_def(core).and_then(|(d, _)| self.enum_info(d))?;
            e.variants.is_empty().then_some(e.span)
        });
        if let Some(alias) = open {
            // A generic one is reduced where no place is known.
            return self.open_array_rest(if span == Span::DUMMY { alias } else { span });
        }
        // Where it is written or made (a type made from one already checked has no place).
        if span != Span::DUMMY && self.class_in_two_members(&fixed, rest, span) {
            return self.ty.error;
        }
        let elem = self.elements_union(&all, span);
        if elem == self.ty.error {
            return elem;
        }
        let rest = all.pop().expect("ICE: the rest's type");
        self.ty.array_rest(elem, (all, rest))
    }

    /// Reports a tuple with an array rest one of whose elements is the union alias it is in.
    pub(crate) fn open_array_rest(&mut self, span: Span) -> TyId {
        self.error(
            Diagnostic::error(
                "a type alias that refers to itself as an element of a tuple type with an array rest is not supported yet (#4885)",
                span,
            )
            .with_note("give the tuple a name of its own as the field of an interface (`type T = number | Node; interface Node { items: readonly [X, ...T[]] }`)"),
        );
        self.ty.error
    }

    /// The type of element `k` of a tuple with the parts `parts`.
    pub(crate) fn array_rest_at((fixed, rest): &ArrayRest, k: usize) -> TyId {
        fixed.get(k).copied().unwrap_or(*rest)
    }

    /// `TupleRest` over `[...before, ...part, ...after]` reduced where `part` is an array or a
    /// tuple with an array rest (`[X, ...A]` at `A = T[]`): `readonly [X, ...T[]]`. Read-only
    /// also where the generic code writes `[X, ...A]`: no mutable one is a type. `None` for
    /// another part.
    ///
    /// The generic code reads and writes `t[0]` as an `X` in place (velt_vir
    /// lower/tuple_rest_union.rs), so the elements before the spread must each be the element
    /// type or one member of it.
    pub(crate) fn reduce_array_rest(
        &mut self,
        before: &[TyId],
        part: TyId,
        after: &[TyId],
        span: Span,
    ) -> Option<TyId> {
        let &TyKind::Array(e) = self.ty.kind(part) else {
            return None;
        };
        if !after.is_empty() {
            self.array_rest_suffix(span);
            return Some(self.ty.error);
        }
        let mut fixed = before.to_vec();
        let rest = match self.ty.array_rest_of(part).cloned() {
            Some((more, rest)) => {
                fixed.extend(more);
                rest
            }
            None => e,
        };
        let t = self.array_rest_type(fixed, rest, span);
        let Some(elem) = self.ty.array_elem(t) else {
            return Some(t);
        };
        let core = self.ty.core(elem).unwrap_or(elem);
        let members = self.union_members(core).unwrap_or_default();
        // As the type has them.
        let parts = self.ty.array_rest_of(t).cloned();
        let read = parts.map_or_else(Vec::new, |(fixed, _)| fixed);
        let unread = (read.iter().take(before.len()))
            .find(|&&p| p != elem && p != core && !members.contains(&p))
            .copied();
        if let Some(p) = unread {
            let (shown, p, elem) = (self.display(t), self.display(p), self.display(elem));
            self.error(
                Diagnostic::error(
                    format!("this tuple type at an array, `{shown}`, is not supported yet in generic code (#4885)"),
                    span,
                )
                .with_note(format!("the generic code reads an element before the spread in place as a `{p}`, but the array holds its elements as `{elem}` values, which have no part of their own for a `{p}`")),
            );
            return Some(self.ty.error);
        }
        Some(t)
    }

    /// The pattern `[...before, ...part, ...after]` (a `TupleRest`) against the array type
    /// `actual`, as TypeScript infers: a tuple with an array rest gives its types by position
    /// to the elements before the spread, and the part the others (`A = T[]`, or `readonly [Y,
    /// ...T[]]` when some are left). A plain array doesn't match: it may have fewer elements.
    /// Why not is in `type_level.tuple_rest_miss`.
    pub(crate) fn match_array_rest(
        &mut self,
        (before, part, after): (&[TyId], TyId, &[TyId]),
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> bool {
        let parts = self.ty.array_rest_of(actual).cloned();
        let (fixed, rest) = parts.unwrap_or_else(|| (vec![], self.ty.error));
        if fixed.len() < before.len() || !after.is_empty() {
            let shown = self.display(actual);
            let needs = match after.is_empty() {
                true => format!("at least {}", before.len()),
                false => "elements after the spread".into(),
            };
            self.type_level.tuple_rest_miss = Some(format!(
                "`{shown}` may have fewer elements than the tuple type with a spread needs ({needs})"
            ));
            return false;
        }
        let mut miss = None;
        for (i, (p, a)) in before.iter().zip(&fixed).enumerate() {
            if !self.match_ty(*p, *a, slots) && miss.is_none() {
                miss = Some((i, *a));
            }
        }
        if let Some((i, a)) = miss {
            let (shown, found) = (self.display(actual), self.display(a));
            self.type_level.tuple_rest_miss = Some(format!(
                "`{shown}`'s element {i}, `{found}`, doesn't match the tuple type with a spread"
            ));
            return false;
        }
        let others = match fixed.len() == before.len() {
            true => self.ty.array(rest),
            false => self.array_rest_type(fixed[before.len()..].to_vec(), rest, Span::DUMMY),
        };
        self.match_ty(part, others, slots)
    }

    /// `t[k]` as a type (`R[0]`, `R[number]`, `R["length"]`) for a tuple `t` with an array rest;
    /// `Error`, reported at `span`, for a negative index (`R[-1]`), as TypeScript refuses it.
    pub(crate) fn array_rest_key(&mut self, t: TyId, k: TyId, span: Span) -> Option<TyId> {
        let parts = self.ty.array_rest_of(t)?.clone();
        let at = match self.ty.kind(k) {
            TyKind::Literal(LitValue::Int(_, n)) => *n as f64,
            TyKind::Literal(LitValue::Float(_, bits)) => f64::from_bits(*bits),
            TyKind::Literal(LitValue::Str(s)) if s == "length" => return Some(self.ty.f64),
            TyKind::Float(_) | TyKind::Int(_) => return self.ty.array_elem(t),
            _ => return None,
        };
        if at < 0.0 {
            let shown = self.display(t);
            self.err(
                format!("the tuple type `{shown}` can't be indexed with a negative value"),
                span,
            );
            return Some(self.ty.error);
        }
        // A large index is past the fixed elements, in the rest (`as` saturates).
        (at.fract() == 0.0).then(|| Self::array_rest_at(&parts, at as usize))
    }

    /// Is `t` a union of tuple types with an array rest whose element types differ (`readonly
    /// ["add", ...number[]] | readonly ["say", ...string[]]`)? Its values read, narrow and
    /// iterate as each member's array; an array literal converting to it and a destructuring of
    /// it are not supported yet. Ones of one element type are that array type.
    pub(crate) fn array_rests_union(&mut self, t: TyId) -> bool {
        let core = self.ty.core(t).unwrap_or(t);
        let mut elems: Vec<TyId> = vec![];
        for m in self.union_members(core).unwrap_or_default() {
            let elem = self.ty.array_rest_of(m).and_then(|_| self.ty.array_elem(m));
            if let Some(e) = elem.filter(|e| !elems.contains(e)) {
                elems.push(e);
            }
        }
        elems.len() >= 2
    }

    /// Reports `what` (a conversion to, a destructuring of) on `t`, an `array_rests_union`, with
    /// the way around it (`advice`).
    pub(crate) fn array_rests_union_error(
        &mut self,
        what: &str,
        t: TyId,
        advice: &str,
        span: Span,
    ) {
        let shown = self.display(t);
        self.error(
            Diagnostic::error(
                format!("{what} `{shown}`, a union of tuple types with an array rest, is not supported yet (#4885)"),
                span,
            )
            .with_note(advice.to_string()),
        );
    }

    /// Reports an element after an array rest (`readonly [...T[], X]`).
    pub(crate) fn array_rest_suffix(&mut self, span: Span) {
        self.error(
            Diagnostic::error(
                "a tuple type with an element after an array rest (`[...T[], X]`) is not supported yet (#4885)",
                span,
            )
            .with_note("where that element is depends on the array's length; put the rest last (`readonly [X, ...T[]]`)"),
        );
    }

    /// The union of a tuple's element types `xs`: the element type of the array it is.
    pub(crate) fn elements_union(&mut self, xs: &[TyId], span: Span) -> TyId {
        let mut types: Vec<TyId> = vec![];
        for &x in xs {
            if !types.contains(&x) {
                types.push(x);
            }
        }
        // A literal type next to its base is that base (`["a", string]`), also next to or in a
        // union (`["a", string | undefined]`): a value made of it would be one of two members
        // for one string.
        let mut nothing = None;
        let mut members: Vec<TyId> = vec![];
        for &x in &types {
            if let Some(n) = self.ty.nothing_of(x) {
                nothing = Some(nothing.map_or(n, |m: crate::hir::Nothing| m.join(n)));
            }
            let core = self.ty.core(x).unwrap_or(x);
            members.extend(self.union_members(core).unwrap_or_else(|| vec![core]));
        }
        let literal_kept: Vec<TyId> = (members.iter().copied())
            .filter(|&m| {
                let base = match self.number_literal_type(m) {
                    true => self.ty.f64,
                    false => self.widened(m),
                };
                base == m || !members.contains(&base)
            })
            .collect();
        // So is a subclass next to a base class (`[Animal, ...Dog[]]`), or a class next to an
        // interface it implements: one object would be either member, and `indexOf` would miss
        // it. Its position reads with a checked cast. A class that fits two members it would
        // fold into is not folded (`Ctx::class_in_two_members` refuses such a type).
        let kept = match self.class_roots(&literal_kept) {
            Ok(roots) => roots,
            Err(_) => literal_kept,
        };
        if kept.len() < members.len() {
            return match (&kept[..], nothing) {
                (&[one], None) => one,
                _ => self.union_with(&kept, nothing, span),
            };
        }
        match types[..] {
            [] => self.ty.never,
            [one] => one,
            _ => self.union_of(&types, false, span),
        }
    }

    /// `members` without the classes that fit another of them (a base class, an implemented
    /// interface), each of which fits exactly one of those left; `Err` with a class that fits
    /// two of those left and the two (`[Dog, Animal, ...Pet[]]` for a `Dog extends Animal
    /// implements Pet`).
    fn class_roots(&mut self, members: &[TyId]) -> Result<Vec<TyId>, (TyId, TyId, TyId)> {
        let fits: Vec<bool> = (members.iter())
            .map(|&m| self.has_base_in(m, members) || self.implements_one_of(m, members))
            .collect();
        let roots: Vec<TyId> = (members.iter().zip(&fits))
            .filter(|(_, &f)| !f)
            .map(|(&m, _)| m)
            .collect();
        for (&m, _) in members.iter().zip(&fits).filter(|(_, &f)| f) {
            let into: Vec<TyId> = (roots.iter().copied())
                .filter(|&r| self.has_base_in(m, &[r]) || self.implements_one_of(m, &[r]))
                .collect();
            if let [a, b, ..] = into[..] {
                return Err((m, a, b));
            }
        }
        Ok(roots)
    }

    /// Reports the tuple type `readonly [...fixed, ...rest[]]` whose element types hold a class
    /// that fits two other members (`class_roots`): one object would be either, and `indexOf`
    /// would miss it (#5379). `true` when reported.
    fn class_in_two_members(&mut self, fixed: &[TyId], rest: TyId, span: Span) -> bool {
        let mut members: Vec<TyId> = vec![];
        for &x in fixed.iter().chain([&rest]) {
            let core = self.ty.core(x).unwrap_or(x);
            for m in self.union_members(core).unwrap_or_else(|| vec![core]) {
                if !members.contains(&m) {
                    members.push(m);
                }
            }
        }
        let Err((m, a, b)) = self.class_roots(&members) else {
            return false;
        };
        let rest_arr = self.ty.array(rest);
        let shown: Vec<String> = fixed.iter().map(|&t| self.display(t)).collect();
        let t = format!(
            "readonly [{}, ...{}]",
            shown.join(", "),
            self.display(rest_arr)
        );
        let (m, a, b) = (self.display(m), self.display(a), self.display(b));
        self.error(
            Diagnostic::error(
                format!("the tuple type `{t}` is not supported yet with elements that fit two members of the union (#5379)"),
                span,
            )
            .with_note(format!("a `{m}` is both a `{a}` and a `{b}`, so one object could be held as either, and `indexOf` or `===` would miss it"))
            .with_note(format!("give every element one type: `{m}` if every element is one, else `{a}` with `instanceof` to read a `{m}` back")),
        );
        true
    }

    /// Is one of `t`'s base classes (with `t`'s type arguments) one of `members`?
    fn has_base_in(&mut self, t: TyId, members: &[TyId]) -> bool {
        let mut cur = t;
        for _ in 0..64 {
            match self.base_of(cur) {
                Some(b) if members.contains(&b) => return true,
                Some(b) => cur = b,
                None => return false,
            }
        }
        false
    }

    /// Is `t` a class that implements an interface of `members` (with those type arguments)?
    /// Its values are held as that interface (`[Dog, ...Pet[]]`); a position of the class reads
    /// with the checked cast of an interface value.
    fn implements_one_of(&mut self, t: TyId, members: &[TyId]) -> bool {
        if self.class_of(t).is_none() {
            return false;
        }
        members.iter().any(|&m| {
            let TyKind::Dyn(d, args) = self.ty.kind(m).clone() else {
                return false;
            };
            self.dynamic(m).is_none() && self.impl_args(t, d).is_some_and(|a| a == args)
        })
    }

    /// Is `t` a number literal type (`5`), or a union of them (`0 | 1 | 2.5`)?
    pub(crate) fn number_literal_type(&mut self, t: TyId) -> bool {
        let w = self.widened(t);
        (w != t && (w == self.ty.f64 || w == self.ty.i64)) || self.mixed_number_literal(t)
    }

    /// Is `t` a union of unsuffixed integer and float literals, both (`0 | 1 | 2.5`)? Its
    /// members have two base types, `i64` and `f64`, so [`Ctx::widened`] leaves it as it is,
    /// though in TypeScript each member, and so the union, is a `number` (#3815).
    pub(crate) fn mixed_number_literal(&mut self, t: TyId) -> bool {
        let Some(members) = self.union_members(t) else {
            return false;
        };
        let (mut int, mut float) = (false, false);
        for m in members {
            match self.lit_value(m) {
                Some(LitValue::Int(crate::hir::IntTy::I64, _)) => int = true,
                Some(LitValue::Float(crate::hir::FloatTy::F64, _)) => float = true,
                _ => return false,
            }
        }
        int && float
    }

    /// Does a value of the tuple type `from` with an array rest (or a read-only array type)
    /// convert to `to` as itself, read-only arrays aside (`Ctx::readonly_widens`, whose `out`
    /// and `depth` these are)? `None` when `to` has no types by position: the element types
    /// decide.
    pub(crate) fn array_rest_widens(
        &mut self,
        from: TyId,
        to: TyId,
        out: bool,
        depth: u32,
    ) -> Option<bool> {
        // In a function's parameter values go the other way.
        let (source, target) = match out {
            true => (from, to),
            false => (to, from),
        };
        let target = self.ty.array_rest_of(target)?.clone();
        // Any array may have fewer elements.
        let Some(source) = self.ty.array_rest_of(source).cloned() else {
            return Some(false);
        };
        let n = source.0.len().max(target.0.len());
        let fits = target.0.len() <= source.0.len()
            && (0..=n).all(|k| {
                let (s, t) = (
                    Self::array_rest_at(&source, k),
                    Self::array_rest_at(&target, k),
                );
                match out {
                    true => self.readonly_widens(s, t, true, depth),
                    false => self.readonly_widens(t, s, false, depth),
                }
            });
        Some(fits)
    }
}
