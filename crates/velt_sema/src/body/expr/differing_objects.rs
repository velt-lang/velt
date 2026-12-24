//! Array literals of object literals that differ (#5854): `[{ id: 1 }, { id: 2, name: "x" }]` with no
//! type from context. TypeScript's type is a union in which each object has the others' fields as
//! absent ones (`{ id: number; name?: undefined } | { id: number; name: string }`). Here it is one
//! object type: every field of any of them, optional where one leaves it out, of the union of the
//! types its values have (`{ id: number; name?: string }`). An absent field reads as `undefined`, is
//! no key of the object and isn't written by `JSON.stringify`, as in JavaScript. Objects and arrays
//! written in the same field are joined the same way, and so are arrays that are the elements
//! (`[[{ a: 1 }], [{ a: 2, b: 3 }]]`).
//!
//! The objects list their keys in the order each was written, but for a type of more than
//! `key_order::MAX_PER_OBJECT_KEYS` keys whose literals disagree about the order: they list them in
//! the type's.
//!
//! `c ? { a: 1 } : { a: 1, b: 2 }` has the same type. The literals a function without a written
//! result type returns stay a union, whose members a test tells apart (`"b" in r`), and a field that
//! one of them leaves out reads as `undefined` there (`union_field`,
//! `body::literal_unions`, #5896).
//!
//! Only literals join: an element that is a variable or a call keeps its own type, beside which they
//! are one more in the array's union. An array whose first element's type fits the others has that
//! type, as before.

use std::borrow::Cow;

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use super::setters::synth;
use crate::anon::ShapeField;
use crate::body::narrow::{nothing_word, Fact};
use crate::body::recheck::Mark;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, ExprKind as H, Nothing, TyId, TyKind};

/// What a body's check found about its array literals of object literals.
#[derive(Default)]
pub(crate) struct ObjectElems {
    /// Those that the first element's type did not fit, by span.
    differing: rustc_hash::FxHashSet<Span>,
    /// How many object literals kept a type of their own in an array of another's (`own_object`).
    pub(super) own: u32,
}

/// A value written in a literal that is joined, and what the conditions around it say where it is
/// evaluated.
struct Written<'e> {
    e: Cow<'e, ast::Expr>,
    facts: Vec<Fact>,
}

impl<'e> Written<'e> {
    fn plain(e: &'e ast::Expr) -> Self {
        Written {
            e: Cow::Borrowed(e),
            facts: vec![],
        }
    }

    /// `e`, a part of this one.
    fn at(&self, e: Cow<'e, ast::Expr>) -> Self {
        Written {
            e,
            facts: self.facts.clone(),
        }
    }
}

/// Do two literals have one type, as far as their syntax tells?
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Same {
    Yes,
    /// They hold an expression, whose type decides.
    Unknown,
    No,
}

impl FnCx<'_, '_> {
    /// The array literal `elems` with no type from context, when its elements are object literals
    /// that differ (module docs); `None` for any other. `exp`: the type expected; `expected`: what it
    /// says about the elements (`array_lit_typed`).
    pub(super) fn differing_objects(
        &mut self,
        elems: &[ast::Expr],
        exp: Option<TyId>,
        expected: (Option<TyId>, Option<TyId>, Option<TyId>),
        span: Span,
    ) -> Option<hir::Expr> {
        let mut leaves = vec![];
        let only = elem_leaves(&elems.iter().collect::<Vec<_>>(), &mut leaves);
        if leaves.len() < 2 {
            return None;
        }
        let same = (leaves[1..].iter()).map(|l| compare(leaves[0], l)).max()?;
        let differ = same == Same::No;
        // Another element's type may take the literals (`[known, { a: 1 }, { a: 1, b: 2 }]`).
        let same = match only {
            true => same,
            false => same.min(Same::Unknown),
        };
        if same == Same::Yes {
            return None;
        }
        // The first element's type may fit the others: the array is checked as any other, and by
        // the joined type only when that fails. The next check of the same literal starts there.
        if same != Same::No && !self.object_elems.differing.contains(&span) {
            let mark = Mark::here(self.cx);
            let frames = self.trial_frames();
            let temps = self.call_temps.len();
            self.object_elems.differing.insert(span);
            let own = self.object_elems.own;
            let h = self.array_lit_typed(elems, expected, span);
            // Literals that did not fit another element join each other, and those of an array of
            // nothing else do where a spread adds a field.
            let apart = (differ || only) && self.object_elems.own > own;
            if !mark.own_failed(self.cx) && !apart {
                self.object_elems.differing.remove(&span);
                return Some(h);
            }
            mark.rollback(self.cx);
            self.call_temps.truncate(temps);
            self.restore_trial_frames(frames);
        }
        // Where an `any` or `unknown` is expected, each object keeps its own type in one.
        if let Some(any) = exp.filter(|t| self.cx.dynamic(*t).is_some()) {
            let anys = self.cx.ty.array(any);
            return Some(self.array_lit_in(elems, Some(anys), span));
        }
        let all: Vec<Written> = elems.iter().map(Written::plain).collect();
        let Some(elem) = self.join_literals(all, span) else {
            return self.own_errors(elems, span);
        };
        let hs = (elems.iter())
            .map(|e| self.expr_coerce(e, elem, Want::Move))
            .collect();
        let ty = self.cx.ty.array(elem);
        Some(self.mk(H::ArrayLit(hs), ty, span))
    }

    /// The errors the elements have on their own, not those of one checked as another's type; `None`
    /// when they have none.
    fn own_errors(&mut self, elems: &[ast::Expr], span: Span) -> Option<hir::Expr> {
        let mark = Mark::here(self.cx);
        let frames = self.trial_frames();
        let temps = self.call_temps.len();
        for e in elems {
            self.expr(e, None, Want::Move);
        }
        if mark.own_failed(self.cx) {
            return Some(self.error_expr(span));
        }
        mark.rollback(self.cx);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        None
    }

    /// The type of `c ? then : els` with no type from context, when both are object literals that
    /// differ (module docs). `facts`: what `c` says in each. `inferred`: a type still being inferred is
    /// expected, which the literals give as they always did but for a spread's fields.
    pub(super) fn differing_branches(
        &mut self,
        (then, els): (&ast::Expr, &ast::Expr),
        facts: [&[Fact]; 2],
        span: Span,
        inferred: bool,
    ) -> Option<TyId> {
        let mut leaves = vec![];
        if !(object_leaves(then, &mut leaves) && object_leaves(els, &mut leaves)) {
            return None;
        }
        if leaves.len() < 2 {
            return None;
        }
        let same = (leaves[1..].iter()).map(|l| compare(leaves[0], l)).max()?;
        let differ = same == Same::No && !inferred
            || same != Same::Yes && self.spreads_differ([then, els], facts, span);
        match differ {
            true => {
                let written = |(e, facts): (_, &[Fact])| Written {
                    e: Cow::Borrowed(e),
                    facts: facts.to_vec(),
                };
                let both = [then, els].into_iter().zip(facts).map(written).collect();
                self.join_literals(both, span)
            }
            false => None,
        }
    }

    /// Does either of the literals `es`, where the `facts` of each hold, have a field from a spread
    /// that the other lacks, which the conditional at `at` is to keep (`spread_apart`)?
    fn spreads_differ(&mut self, es: [&ast::Expr; 2], facts: [&[Fact]; 2], at: Span) -> bool {
        [(0, 1), (1, 0)].into_iter().any(|(e, other)| {
            if !super::spread_lost::has_spread(es[e]) {
                return false;
            }
            let t = self.scoped(facts[other], |s| s.remembered_type(es[other]));
            t.is_some_and(|t| self.scoped(facts[e], |s| s.spread_apart(es[e], t, at)))
        })
    }

    /// Adds the values `w` may be to `rest`: the branches of a conditional, each where its condition
    /// says what it does, and the `null` and `undefined` among them to `nothing`.
    fn written_values<'e>(
        &mut self,
        w: Written<'e>,
        rest: &mut Vec<Written<'e>>,
        nothing: &mut Option<Nothing>,
    ) {
        let e = match &w.e {
            Cow::Borrowed(e) => strip_parens(e),
            Cow::Owned(_) => return rest.push(w),
        };
        if let ast::ExprKind::Cond { cond, then, els } = &e.kind {
            let (yes, no) = self.scoped(&w.facts, |s| s.narrowing(cond));
            for (branch, facts) in [(then, yes), (els, no)] {
                let facts = w.facts.iter().cloned().chain(facts).collect();
                let e = Cow::Borrowed(&**branch);
                self.written_values(Written { e, facts }, rest, nothing);
            }
            return;
        }
        let n = match nothing_word(e) {
            Some("null") => Nothing::Null,
            Some(_) => Nothing::Undefined,
            None => {
                let e = Cow::Borrowed(e);
                return rest.push(Written { e, ..w });
            }
        };
        *nothing = Some(nothing.map_or(n, |m| m.join(n)));
    }

    /// The one type that takes each of `es`, values written at the same place: literals of objects
    /// and of arrays joined (module docs), the union of the types of anything else. `None`: one has
    /// an error of its own, or is no literal that joins.
    fn join_literals(&mut self, es: Vec<Written>, span: Span) -> Option<TyId> {
        let mut nothing: Option<Nothing> = None;
        let mut rest: Vec<Written> = vec![];
        for w in es {
            self.written_values(w, &mut rest, &mut nothing);
        }
        // `[]` fits any array beside it.
        if rest.iter().any(|w| !empty_array(&w.e)) {
            rest.retain(|w| !empty_array(&w.e));
        }
        // The objects join, the arrays do, and anything else has the type it has.
        let (objects, rest): (Vec<_>, Vec<_>) =
            (rest.into_iter()).partition(|w| matches!(w.e.kind, ast::ExprKind::Object(_)));
        let (arrays, rest): (Vec<_>, Vec<_>) = (rest.into_iter()).partition(|w| plain_array(&w.e));
        let mut tys = vec![];
        if !objects.is_empty() {
            tys.push(self.join_objects(&objects, span)?);
        }
        if !arrays.is_empty() {
            let mut items: Vec<Written> = vec![];
            for w in &arrays {
                if let Cow::Borrowed(ast::Expr {
                    kind: ast::ExprKind::Array(xs),
                    ..
                }) = w.e
                {
                    items.extend(xs.iter().map(|x| w.at(Cow::Borrowed(x))));
                }
            }
            let elem = match items.is_empty() {
                true => self.cx.ty.never,
                false => self.join_literals(items, span)?,
            };
            tys.push(self.cx.ty.array(elem));
        }
        for w in rest {
            let t = self.scoped(&w.facts, |s| s.remembered_type(&w.e))?;
            tys.push(match self.kept_tag(&w.e) {
                Some(_) => t,
                None => self.cx.widened(t),
            });
        }
        let t = match tys[..] {
            [] => self.cx.ty.never,
            [t] => t,
            _ => self.cx.union_of(&tys, false, span),
        };
        if self.cx.ty.has_error(t) {
            return None;
        }
        Some(match nothing {
            Some(n) => self.or_nothing(t, n),
            None => t,
        })
    }

    /// `t | n`.
    fn or_nothing(&mut self, t: TyId, n: Nothing) -> TyId {
        if self.cx.dynamic(t).is_some() {
            return t;
        }
        let ty = &self.cx.ty;
        match (ty.nothing_of(t), ty.core(t)) {
            (Some(m), Some(core)) => self.cx.ty.option_of(core, m.join(n)),
            _ => self.cx.ty.option_of(t, n),
        }
    }

    /// The object literals `es` by their tag, a member of each that is a literal under an `as const`
    /// whose type the program needs (`crate::body::tag_tests`); `None` when they have one tag or none.
    fn by_tag<'e>(&mut self, es: &[Written<'e>]) -> Option<Vec<Vec<Written<'e>>>> {
        let props = |w: &Written<'e>| match w.e {
            Cow::Borrowed(ast::Expr {
                kind: ast::ExprKind::Object(props),
                ..
            }) => Some(props),
            _ => None,
        };
        for p in props(es.first()?)? {
            let ast::ObjectProp::KeyValue(k, _) = p else {
                continue;
            };
            let tags: Option<Vec<hir::LitValue>> = (es.iter())
                .map(|w| self.kept_tag(field(props(w)?, &k.name)??))
                .collect();
            let Some(tags) = tags else {
                continue;
            };
            let mut groups: Vec<(hir::LitValue, Vec<Written>)> = vec![];
            for (w, tag) in es.iter().zip(tags) {
                let w = w.at(w.e.clone());
                match groups.iter_mut().find(|(t, _)| *t == tag) {
                    Some((_, ws)) => ws.push(w),
                    None => groups.push((tag, vec![w])),
                }
            }
            if groups.len() > 1 {
                return Some(groups.into_iter().map(|(_, ws)| ws).collect());
            }
        }
        None
    }

    /// The object type that has every field of the object literals `es` (module docs).
    fn join_objects(&mut self, es: &[Written], span: Span) -> Option<TyId> {
        if let Some(groups) = self.by_tag(es) {
            let mut tys = vec![];
            for es in groups {
                tys.push(self.join_objects(&es, span)?);
            }
            let u = self.cx.union_of(&tys, false, span);
            // A field that one of them leaves out reads as `undefined`.
            self.cx.returns_literals(u);
            return Some(u);
        }
        // Each field with the values written for it, the types a spread gives it, and how many of
        // the literals surely have it.
        struct Joined<'e> {
            name: String,
            values: Vec<Written<'e>>,
            types: Vec<TyId>,
            present: usize,
        }
        let mut fields: Vec<Joined> = vec![];
        for w in es {
            let Cow::Borrowed(ast::Expr {
                kind: ast::ExprKind::Object(props),
                ..
            }) = w.e
            else {
                return None;
            };
            let mut own: Vec<(String, Result<Written, TyId>, bool)> = vec![];
            let written = (props.iter()).all(|p| match p {
                ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => {
                    !crate::symbols::is_computed_key(k) && k.name != "__proto__"
                }
                _ => false,
            });
            if written {
                for p in props {
                    let (name, value) = match p {
                        ast::ObjectProp::KeyValue(k, v) => (k.name.clone(), Cow::Borrowed(v)),
                        ast::ObjectProp::Shorthand(k) => {
                            let e = synth(ast::ExprKind::Ident(k.clone()), k.span);
                            (k.name.clone(), Cow::Owned(e))
                        }
                        _ => return None,
                    };
                    own.push((name, Ok(w.at(value)), true));
                }
            } else {
                // With a spread or a computed key: the fields of its own type.
                let t = self.scoped(&w.facts, |s| s.remembered_type(&w.e))?;
                let TyKind::Adt(d, args) = self.cx.ty.kind(t).clone() else {
                    return None;
                };
                if self.cx.adt(d)?.kind != AdtKind::Anon {
                    return None;
                }
                for (name, t, optional) in self.cx.shape_fields(d, &args)? {
                    let t = self.cx.canon(t);
                    let t = match self.cx.ty.opt_payload(t) {
                        Some(p) if optional => p,
                        _ => t,
                    };
                    own.push((name, Err(self.cx.widened(t)), !optional));
                }
            }
            for (name, value, present) in own {
                let at = match fields.iter().position(|f| f.name == name) {
                    Some(at) => at,
                    None => {
                        fields.push(Joined {
                            name,
                            values: vec![],
                            types: vec![],
                            present: 0,
                        });
                        fields.len() - 1
                    }
                };
                match value {
                    Ok(v) => fields[at].values.push(v),
                    Err(t) => fields[at].types.push(t),
                }
                fields[at].present += usize::from(present);
            }
        }
        let mut shape = vec![];
        for f in fields {
            let mut tys = f.types;
            if !f.values.is_empty() {
                tys.push(self.join_literals(f.values, span)?);
            }
            let ty = match tys[..] {
                [t] => t,
                _ => self.cx.union_of(&tys, false, span),
            };
            if self.cx.ty.has_error(ty) {
                return None;
            }
            shape.push(ShapeField {
                name: f.name,
                ty,
                readonly: false,
                optional: f.present < es.len(),
            });
        }
        Some(self.cx.anon_type_with(&shape, self.module))
    }
}

/// `f` for each value `e` may be: the branches of a conditional, else `e`.
fn branches<'e>(e: &'e ast::Expr, f: &mut dyn FnMut(&'e ast::Expr)) {
    let e = strip_parens(e);
    match &e.kind {
        ast::ExprKind::Cond { then, els, .. } => {
            branches(then, f);
            branches(els, f);
        }
        _ => f(e),
    }
}

/// Adds the object literals `e` may be to `out`, `null` and `undefined` aside; false when it may be
/// anything else. One with a method counts as that: it isn't joined.
fn object_leaves<'e>(e: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) -> bool {
    let mut all = true;
    branches(e, &mut |b| match &b.kind {
        ast::ExprKind::Object(props) => {
            match (props.iter()).any(|p| matches!(p, ast::ObjectProp::Method(_))) {
                true => all = false,
                false => out.push(b),
            }
        }
        _ => all &= nothing_word(b).is_some(),
    });
    all
}

/// [`object_leaves`] of the elements `es` of an array literal, or of the elements of those when each
/// is an array literal itself (`[[{ a: 1 }], [{ a: 2, b: 3 }]]`).
fn elem_leaves<'e>(es: &[&'e ast::Expr], out: &mut Vec<&'e ast::Expr>) -> bool {
    let mut items = vec![];
    let mut arrays = !es.is_empty();
    for e in es {
        branches(e, &mut |b| match &b.kind {
            ast::ExprKind::Array(xs) if plain_array(b) => items.extend(xs),
            _ => arrays &= nothing_word(b).is_some(),
        });
        if !arrays {
            break;
        }
    }
    if arrays && !items.is_empty() {
        return elem_leaves(&items, out);
    }
    let mut all = true;
    for e in es {
        all &= object_leaves(e, out);
    }
    all
}

fn empty_array(e: &ast::Expr) -> bool {
    matches!(&e.kind, ast::ExprKind::Array(xs) if xs.is_empty())
}

/// Is `e` an object literal, or a conditional of them?
pub(crate) fn is_object_literal(e: &ast::Expr) -> bool {
    let mut leaves = vec![];
    object_leaves(e, &mut leaves) && !leaves.is_empty()
}

/// Is `e` an array literal without a spread?
fn plain_array(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Array(xs) => {
            !(xs.iter()).any(|x| matches!(x.kind, ast::ExprKind::Spread(_)))
        }
        _ => false,
    }
}

/// The value of field `name` in the props of an object literal, `None` inside for `{ name }`.
fn field<'e>(props: &'e [ast::ObjectProp], name: &str) -> Option<Option<&'e ast::Expr>> {
    props.iter().find_map(|p| match p {
        ast::ObjectProp::KeyValue(k, v) if k.name == name => Some(Some(v)),
        ast::ObjectProp::Shorthand(k) if k.name == name => Some(None),
        _ => None,
    })
}

/// Do literals `a` and `b` have one type?
fn compare(a: &ast::Expr, b: &ast::Expr) -> Same {
    use ast::ExprKind as E;
    let (a, b) = (strip_parens(a), strip_parens(b));
    if nothing_word(a).is_some() != nothing_word(b).is_some() {
        return Same::No;
    }
    match (&a.kind, &b.kind) {
        (E::Object(xs), E::Object(ys)) => {
            let named = |p: &ast::ObjectProp| match p {
                ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => {
                    !crate::symbols::is_computed_key(k)
                }
                _ => false,
            };
            if !xs.iter().chain(ys).all(named) {
                return Same::Unknown;
            }
            if xs.len() != ys.len() {
                return Same::No;
            }
            let of = |p: &ast::ObjectProp| match p {
                ast::ObjectProp::KeyValue(k, v) => match field(ys, &k.name) {
                    Some(Some(w)) => compare(v, w),
                    Some(None) => Same::Unknown,
                    None => Same::No,
                },
                ast::ObjectProp::Shorthand(k) => match field(ys, &k.name) {
                    Some(_) => Same::Unknown,
                    None => Same::No,
                },
                _ => Same::Unknown,
            };
            xs.iter().map(of).max().unwrap_or(Same::Yes)
        }
        (E::Lit(x), E::Lit(y)) => {
            match std::mem::discriminant(x) == std::mem::discriminant(y) || (number(x) && number(y))
            {
                true => Same::Yes,
                false => Same::No,
            }
        }
        (E::Lit(_), E::Object(_) | E::Array(_)) | (E::Object(_) | E::Array(_), E::Lit(_)) => {
            Same::No
        }
        (E::NumArray(_), E::NumArray(_)) => Same::Yes,
        _ => Same::Unknown,
    }
}

fn number(l: &ast::Lit) -> bool {
    matches!(l, ast::Lit::Int { .. } | ast::Lit::Float { .. })
}
