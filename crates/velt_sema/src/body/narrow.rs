//! Flow narrowing of locals by the conditions of `if` / `while` / `&&` / `||` / ternaries:
//! - `T | null` locals by null tests (`x != null`, `x == null`) and truthiness (`if (x)`,
//!   `if (!x) return;`): a narrowed local reads as its payload (`ExprKind::UnwrapSome`);
//! - union locals by `typeof x === "tag"`, `x instanceof C` and `x == literal`: a local narrowed
//!   to one member reads as that member (`ExprKind::UnwrapVariant`);
//! - base class and interface locals (or such a union member) by `x instanceof C`: the local
//!   reads as the subclass `C` (`ExprKind::Downcast`).
//!
//! `!`, `&&` and `||` combine facts; narrowing lasts until the local is reassigned.

use velt_syntax::ast;

use super::chain_eq_facts::without_optional;
use super::expr::generic_instance::Tested;
use super::FnCx;
use crate::hir::{DefId, LocalId, Nothing, TyId};

#[path = "literal_facts.rs"]
pub(crate) mod literal_facts;

/// What a condition establishes about a local.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Fact {
    /// The `T | null` local is not null.
    NonNull(LocalId),
    /// The `T | null | undefined` local is not this nothing (`x !== undefined`, `x !== null`);
    /// with both excluded it is narrowed as by `NonNull`. `Nothing::Both`: a value cast to a
    /// type without them was assigned to it (`FnCx::cast_narrowed`).
    Excludes(LocalId, Nothing),
    /// The union local's `boolean` member is not this value (`x !== true`); with both excluded
    /// that member is.
    NotBool(LocalId, bool),
    /// The `object` the local holds has this key (`"k" in x`, an index in `FnCx::known_keys`).
    HasKey(LocalId, u32),
    /// The union local (or, for `U | null`, its payload when not null) is one of these variants.
    Members(LocalId, Vec<u32>),
    /// The class or interface local (or the union member it is narrowed to) holds an instance
    /// of this class type (`instanceof` on a base class or interface value; read through
    /// `ExprKind::Downcast`).
    Class(LocalId, TyId),
    /// The `string` local is one of these literals (`literal_facts`).
    Literals(LocalId, std::rc::Rc<[String]>),
}

impl Fact {
    /// The local or token it is about.
    pub(crate) fn local(&self) -> LocalId {
        match self {
            Fact::NonNull(l)
            | Fact::Excludes(l, _)
            | Fact::NotBool(l, _)
            | Fact::HasKey(l, _)
            | Fact::Members(l, _)
            | Fact::Class(l, _)
            | Fact::Literals(l, _) => *l,
        }
    }

    /// The same of local or token `l`.
    pub(crate) fn about(&self, l: LocalId) -> Fact {
        match self.clone() {
            Fact::NonNull(_) => Fact::NonNull(l),
            Fact::Excludes(_, n) => Fact::Excludes(l, n),
            Fact::NotBool(_, b) => Fact::NotBool(l, b),
            Fact::Members(_, vs) => Fact::Members(l, vs),
            Fact::Class(_, t) => Fact::Class(l, t),
            Fact::HasKey(_, k) => Fact::HasKey(l, k),
            Fact::Literals(_, xs) => Fact::Literals(l, xs),
        }
    }
}

impl FnCx<'_, '_> {
    /// Facts that hold when `cond` is true / when it is false.
    pub fn narrowing(&mut self, cond: &ast::Expr) -> (Vec<Fact>, Vec<Fact>) {
        use ast::BinaryOp as B;
        if let Some(facts) = self.destructured_facts(cond, true) {
            return facts;
        }
        match &cond.kind {
            ast::ExprKind::Paren(inner) => self.narrowing(inner),
            // `(x = f(), x !== null)`: what the last operand says, read after the others.
            ast::ExprKind::Comma(items) => match items.last() {
                Some(last) => self.narrowing(last),
                None => (vec![], vec![]),
            },
            ast::ExprKind::Unary {
                op: ast::UnaryOp::Not,
                expr,
            } => {
                let (t, f) = self.narrowing(expr);
                (f, t)
            }
            ast::ExprKind::Binary {
                op: B::And,
                lhs,
                rhs,
            } => {
                let (mut t, lhs_f) = self.narrowing(lhs);
                self.soften_moved(&mut t, rhs);
                self.note_run_after(&t, rhs);
                // `n instanceof Add && n.left instanceof Num`: the right side is read as narrowed
                // by the left one. A variable the right side assigns no longer holds what the
                // left side tested (`x instanceof D && (x = b) && …`).
                self.drop_assigned_facts(&mut t, rhs);
                let (rhs_t, rhs_f) = self.narrowing_under(&t, rhs);
                // False when either side is: what both cases establish (the left side false, or
                // it true and the right one false), the complement of `||`'s join (#4000): after
                // `if (!(x instanceof A) && !(x instanceof B)) return;`, `x` is `A | B`.
                let f = match lhs_f.is_empty() {
                    true => vec![],
                    false => {
                        let mut right = t.clone();
                        right.extend(rhs_f);
                        self.join_facts(&lhs_f, &right)
                    }
                };
                t.extend(rhs_t);
                (t, f)
            }
            ast::ExprKind::Binary {
                op: B::Or,
                lhs,
                rhs,
            } => {
                let (lhs_t, mut f) = self.narrowing(lhs);
                self.drop_assigned_facts(&mut f, rhs);
                self.note_run_after(&f, rhs);
                let (rhs_t, rhs_f) = self.narrowing_under(&f, rhs);
                // True when either side is: what both sides establish (the right one read
                // after the left one failed), `x instanceof S || x instanceof S2` narrowing to
                // their nearest common class (#747).
                let mut right = f.clone();
                right.extend(rhs_t);
                let t = self.join_facts(&lhs_t, &right);
                f.extend(rhs_f);
                (t, f)
            }
            ast::ExprKind::Binary {
                op: op @ (B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq),
                lhs,
                rhs,
            } => {
                let (t, f) = self.eq_facts(lhs, rhs, op.is_strict());
                if op.loose() == B::Eq {
                    (t, f)
                } else {
                    (f, t)
                }
            }
            ast::ExprKind::InstanceOf { expr, ty } => self.instanceof_facts(expr, ty),
            // `isFoo(x)` of a function declared `(v: …): v is Foo`.
            ast::ExprKind::Call {
                callee,
                args,
                optional: false,
                ..
            } => self.call_facts(cond, callee, args),
            ast::ExprKind::Call { optional: true, .. } => (self.chain_facts(cond), vec![]),
            // `#x in o` is `o instanceof C`, `C` the class declaring `#x`.
            ast::ExprKind::Binary {
                op: B::In,
                lhs,
                rhs,
            } => match self.brand_class(lhs, false) {
                Some(class) => self.class_facts(rhs, class),
                None => self.key_in_facts(lhs, rhs),
            },
            // `if (r.done)` on a union discriminated by a field (`crate::discriminants`).
            ast::ExprKind::Member {
                optional: false, ..
            }
            | ast::ExprKind::Index {
                optional: false, ..
            } => match self.truthy_discriminant(cond) {
                Some(facts) => facts,
                None => {
                    self.note_tag_test(cond);
                    let (lt, lf) = self.falsy_member_facts(cond).unwrap_or_default();
                    let mut t = self.truthy_facts(cond);
                    t.extend(lt);
                    (t, lf)
                }
            },
            ast::ExprKind::Ident(_) => {
                let (lt, lf) = self.falsy_member_facts(cond).unwrap_or_default();
                let mut t = self.truthy_facts(cond);
                t.extend(lt);
                (t, lf)
            }
            ast::ExprKind::Member { .. } | ast::ExprKind::Assign { op: None, .. } => {
                (self.truthy_facts(cond), vec![])
            }
            _ => (vec![], vec![]),
        }
    }

    /// Drops from `facts` those about a variable `e` assigns, or about a field path of one.
    fn drop_assigned_facts(&mut self, facts: &mut Vec<Fact>, e: &ast::Expr) {
        let mut names = super::assigned::Assigned::default();
        super::assigned::assigned_in_expr(e, &mut names);
        if names.is_empty() {
            return;
        }
        let mut gone = vec![];
        for name in names.into_keys() {
            let found = self
                .f
                .scopes
                .iter()
                .rev()
                .find_map(|s| s.names.get(name).copied());
            if let Some(l) = found {
                gone.push(l);
                gone.extend(self.field_tokens_of(l));
            }
            for t in self.global_tokens_named(name) {
                gone.push(t);
                gone.extend(self.field_tokens_of(t));
            }
        }
        facts.retain(|f| {
            let l = match f {
                Fact::NonNull(l)
                | Fact::Members(l, _)
                | Fact::Class(l, _)
                | Fact::Literals(l, _)
                | Fact::Excludes(l, _)
                | Fact::HasKey(l, _)
                | Fact::NotBool(l, _) => l,
            };
            !gone.contains(l)
        });
    }

    /// [`narrowing`](Self::narrowing) of `cond` with `facts` assumed.
    fn narrowing_under(&mut self, facts: &[Fact], cond: &ast::Expr) -> (Vec<Fact>, Vec<Fact>) {
        self.push_scope();
        for f in facts {
            self.narrow(f);
        }
        let out = self.narrowing(cond);
        self.pop_scope();
        out
    }

    /// Facts of `done == b` (`if (done)` for `b` true) where `done` is the discriminant binding
    /// of `const { value, done } = r` (`Frame::destructured_discriminants`): the bindings not
    /// null when it holds / does not hold `b`.
    fn destructured_facts(&mut self, e: &ast::Expr, b: bool) -> Option<(Vec<Fact>, Vec<Fact>)> {
        if !matches!(e.kind, ast::ExprKind::Ident(_)) {
            return None;
        }
        let l = self.named_local(e)?;
        let facts = self.f.destructured_discriminants.get(&l)?;
        let when = |v: bool| -> Vec<Fact> {
            facts
                .iter()
                .filter(|(w, _)| *w == v)
                .map(|(_, l)| Fact::NonNull(*l))
                .collect()
        };
        Some((when(b), when(!b)))
    }

    /// Facts of a nullable tested for truthiness (`if (user)`): when true, it is not null.
    pub(super) fn truthy_facts(&mut self, e: &ast::Expr) -> Vec<Fact> {
        if super::expr::in_optional_chain(e) {
            // `a?.b` is truthy: `a` is not null, and `a.b` is truthy (`if (def?.transform)`).
            let mut facts = self.chain_facts(e);
            facts.extend(self.truthy_facts(&without_optional(e)));
            return facts;
        }
        if let Some(l) = self.nullable_local(e) {
            return vec![Fact::NonNull(l)];
        }
        if super::expr::member::member_view(e).is_some() || self.keyed_view(e).is_some() {
            return self.field_token(e).map(Fact::NonNull).into_iter().collect();
        }
        self.chain_facts(e)
    }

    /// Facts of `lhs == rhs` (true / false).
    pub(super) fn eq_facts(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        strict: bool,
    ) -> (Vec<Fact>, Vec<Fact>) {
        if let Some(facts) = self.chain_eq_facts(lhs, rhs, strict) {
            return facts;
        }
        if is_null(lhs) || is_null(rhs) {
            let (other, word) = match nothing_word(rhs) {
                Some(w) => (lhs, w),
                None => (rhs, nothing_word(lhs).unwrap_or("null")),
            };
            // `x === null` on a `T | undefined` is constant: it narrows nothing.
            if strict && self.lacks_nothing(other, word) {
                return (vec![], vec![]);
            }
            // `r.issues === undefined` on `{ issues: E[] } | { value: T; issues?: undefined }`.
            if let Some(facts) = self.nothing_discriminant(other, word, strict) {
                return facts;
            }
            // `x === null` / `x === undefined` on a `T | null | undefined` rules out one
            // nothing when false; both ruled out narrow the local to its value.
            if strict && self.three_state_operand(other) {
                let which = if word == "null" {
                    Nothing::Null
                } else {
                    Nothing::Undefined
                };
                let token = match self.nullable_local(other) {
                    Some(l) => Some(l),
                    None => self.field_token(other),
                };
                return match token {
                    Some(l) => (vec![], vec![Fact::Excludes(l, which)]),
                    None => (vec![], vec![]),
                };
            }
            return match self.nullable_local(other) {
                Some(l) => (vec![], vec![Fact::NonNull(l)]),
                None => match self.field_token(other) {
                    Some(t) => (vec![], vec![Fact::NonNull(t)]),
                    None => (vec![], vec![]),
                },
            };
        }
        if let Some((operand, tag)) = typeof_compare(lhs, rhs) {
            return self.typeof_facts(operand, tag);
        }
        // `u === "a"` of an `unknown`: that value (`==` converts, so it says nothing).
        if strict {
            let facts =
                (self.unknown_eq_facts(lhs, rhs)).or_else(|| self.unknown_eq_facts(rhs, lhs));
            if let Some(facts) = facts {
                return (facts, vec![]);
            }
        }
        let (other, lit) = match (literal_of(lhs), literal_of(rhs)) {
            (None, Some(l)) => (lhs, l),
            (Some(l), None) => (rhs, l),
            // `x === K` for a constant `K` of a `unique symbol` type.
            _ => {
                let facts = self.unique_symbol_facts(lhs, rhs);
                return facts
                    .or_else(|| self.enum_test_facts(lhs, rhs))
                    .or_else(|| self.local_eq_facts(lhs, rhs))
                    .unwrap_or_default();
            }
        };
        if let ast::Lit::Bool(b) = lit.lit {
            if let Some(facts) = self.destructured_facts(other, b) {
                return facts;
            }
        }
        if let Some(facts) = self.discriminant_facts(other, &lit) {
            return facts;
        }
        self.note_tag_test(other);
        // A union local, or a field path of one (`info.strategy === "only"`).
        let found = match self.union_local(other) {
            Some(x) => Some(x),
            None => (self.field_with_members(other))
                .map(|(l, nullable, u, _)| (l, nullable, u))
                .filter(|(_, _, u)| self.cx.union_def(*u).is_some()),
        };
        let Some((l, nullable, u)) = found else {
            return match &lit.lit {
                ast::Lit::Str(s) => (self.string_literal_facts(other, s), vec![]),
                _ => (vec![], vec![]),
            };
        };
        let bool_lit = match lit.lit {
            ast::Lit::Bool(b) => Some(b),
            _ => None,
        };
        let numbers = self.number_lit_members(u, &lit).filter(|f| !f.is_empty());
        let enums = self.enum_lit_members(u, &lit);
        let mut f = vec![];
        let mut vs: Vec<u32> = match numbers {
            // `x === 1` on `f64 | u8`: either number member may hold the 1.
            Some(found) => found.into_iter().map(|(v, ..)| v).collect(),
            None => match self.lit_member_quiet(u, lit) {
                Some((v, m)) => {
                    // A literal-type member is that one value: when the test is false the
                    // local is one of the others (`s !== "only"` on `"load" | "only"`).
                    if self.cx.lit_value(m).is_some() {
                        let n = self.cx.union_members(u).map_or(0, |ms| ms.len() as u32);
                        f.push(Fact::Members(l, (0..n).filter(|w| *w != v).collect()));
                    } else if let (true, Some(b)) = (m == self.cx.ty.bool_, bool_lit) {
                        f.push(Fact::NotBool(l, b));
                    }
                    vec![v]
                }
                None if enums.is_empty() => return (vec![], vec![]),
                None => vec![],
            },
        };
        // `x === "a"` on `Kind | "a"`: the enum's member may be it too.
        vs.extend(enums.into_iter().map(|(v, ..)| v));
        // Either way it reads as the string or number it is, as after a `typeof` test.
        let view = self.enum_view(l, u, &vs);
        let mut t = vec![Fact::Members(l, vs)];
        t.extend(view);
        if nullable {
            t.push(Fact::NonNull(l));
        }
        (t, f)
    }

    /// Facts of `typeof x === tag`.
    pub(super) fn typeof_split(&mut self, e: &ast::Expr, tag: &str) -> (Vec<Fact>, Vec<Fact>) {
        if let Some(facts) = self.typeof_optional_chain(e, tag) {
            return facts;
        }
        // `any` / `unknown`: read as the primitive type the tag names.
        if let Some(l) = self.own_dynamic_local(e) {
            return (self.dynamic_tag_facts(l, tag), vec![]);
        }
        let (l, nullable, u, nothing) = match self.local_with_members(e) {
            Some((l, nullable, u)) => (l, nullable, u, self.cx.ty.nothing_of(self.local_ty(l))),
            // A field path of a local (`typeof node.text === "string"`).
            None => match self.field_with_members(e) {
                Some(f) => match self.dynamic_field_typeof(f.0, f.2, tag) {
                    Some(facts) => return facts,
                    None => f,
                },
                None => return (vec![], vec![]),
            },
        };
        let pred = |cx: &crate::ctx::Ctx, t: TyId| cx.typeof_tag(t) == tag;
        // A `T | null | undefined`: `"object"` also holds for its `null`, `"undefined"` only for
        // its `undefined`; the false branch rules that nothing out.
        if nothing == Some(Nothing::Both) {
            return match tag {
                "undefined" => (vec![], vec![Fact::Excludes(l, Nothing::Undefined)]),
                "object" => {
                    let (mut t, mut f) = self.split_facts(l, false, u, &pred, false);
                    t.push(Fact::Excludes(l, Nothing::Undefined));
                    f.push(Fact::Excludes(l, Nothing::Null));
                    (t, f)
                }
                _ => self.split_facts(l, nullable, u, &pred, false),
            };
        }
        let none_matches = match tag {
            "object" => nothing.is_none_or(|n| n.has_null()),
            "undefined" => nothing.is_some_and(|n| n.has_undefined()),
            _ => false,
        };
        self.split_facts(l, nullable, u, &pred, none_matches)
    }

    pub(super) fn instanceof_facts(
        &mut self,
        e: &ast::Expr,
        ty: &ast::TypeExpr,
    ) -> (Vec<Fact>, Vec<Fact>) {
        if let Some(facts) = self.chain_instanceof_facts(e, ty) {
            return facts;
        }
        if self.is_promise_ctor(ty) {
            if let Some(facts) = self.open_instance_facts(e, Tested::Promise) {
                return facts;
            }
            let Some((l, nullable, u)) = self.local_with_members(e) else {
                return (vec![], vec![]);
            };
            let pred = |cx: &crate::ctx::Ctx, t: TyId| cx.ty.promise_payload(t).is_some();
            return self.split_facts(l, nullable, u, &pred, false);
        }
        if self.is_function_ctor(ty) {
            return self.typeof_facts(e, "function");
        }
        match self.instanceof_class_quiet(ty) {
            Some(class) if self.cx.is_object_class(class) => {
                let Some((l, nullable, u)) = self.local_with_members(e) else {
                    return (vec![], vec![]);
                };
                self.split_facts(l, nullable, u, &|cx, t| cx.is_object_ty(t), false)
            }
            Some(class) => self.class_facts(e, class),
            None => self.dom_or_ctor_facts(e, ty),
        }
    }

    /// Facts for `e instanceof class`.
    pub(super) fn class_facts(&mut self, e: &ast::Expr, class: DefId) -> (Vec<Fact>, Vec<Fact>) {
        use super::expr::downcast::Instance;
        if let Some(facts) = self.open_instance_facts(e, Tested::Class(class)) {
            return facts;
        }
        let found = match self.local_with_members(e) {
            Some(x) => Some(x),
            None => self
                .readonly_field_path(e)
                .map(|(token, t)| match self.cx.ty.core(t) {
                    Some(p) => (token, true, p),
                    None => (token, false, t),
                }),
        };
        let Some((l, nullable, u)) = found else {
            if let Some(token) = self.nullable_instance_field(e, class) {
                return (vec![Fact::NonNull(token)], vec![]);
            }
            if let Some(facts) = self.dynamic_instance_field(e, class) {
                return facts;
            }
            let facts = self.union_instance_field(e, class);
            if !facts.as_ref().is_some_and(|(_, whole)| *whole) {
                self.note_mutable_test(e);
            }
            return facts.map(|(f, _)| f).unwrap_or_default();
        };
        let members = self.cx.union_members(u);
        let parts = members.clone().unwrap_or_else(|| vec![u]);
        let kinds: Vec<Instance> = parts
            .iter()
            .map(|t| self.instance_kind(*t, class).unwrap_or(Instance::No))
            .collect();
        let (mut t, mut f) = (vec![], vec![]);
        if members.is_some() {
            let all = 0..kinds.len() as u32;
            let yes = all.clone().filter(|&i| kinds[i as usize] != Instance::No);
            let no = all.filter(|&i| kinds[i as usize] != Instance::Yes);
            t.push(Fact::Members(l, yes.collect()));
            f.push(Fact::Members(l, no.collect()));
        }
        if let Some(target) = kinds.iter().find_map(|k| match k {
            Instance::Maybe(target) => Some(*target),
            _ => None,
        }) {
            t.push(Fact::Class(l, target));
        }
        if nullable && kinds.iter().any(|k| *k != Instance::No) {
            t.push(Fact::NonNull(l));
        }
        (t, f)
    }

    /// Facts for `Array.isArray(e)`: its array members.
    pub(super) fn is_array_facts(&mut self, e: &ast::Expr) -> (Vec<Fact>, Vec<Fact>) {
        // A variable of a type parameter (`T`, `T & object`) reads as an `any` where the test
        // holds (TypeScript's `T & any[]`), boxed per instantiation (`downcast_narrowed`).
        if let Some(l) = self.own_generic_local(e) {
            return match self.any_ty() {
                Some(any) => (vec![Fact::Class(l, any)], vec![]),
                None => (vec![], vec![]),
            };
        }
        let Some((l, nullable, u)) = self.local_with_members(e) else {
            return self.field_is_array_facts(e);
        };
        if let Some(facts) = self.generic_member_array_facts(l, nullable, u) {
            return facts;
        }
        let pred = crate::body::expr::object_builtins::is_array_ty;
        self.split_facts(l, nullable, u, &pred, false)
    }

    /// Facts for a test that holds for the members satisfying `pred` (and for `null` iff
    /// `null_matches`).
    pub(super) fn split_facts(
        &mut self,
        l: LocalId,
        nullable: bool,
        u: TyId,
        pred: &dyn Fn(&crate::ctx::Ctx, TyId) -> bool,
        null_matches: bool,
    ) -> (Vec<Fact>, Vec<Fact>) {
        let (mut t, mut f) = (vec![], vec![]);
        if let Some(members) = self.cx.union_members(u) {
            let (yes, no): (Vec<u32>, Vec<u32>) =
                (0..members.len() as u32).partition(|&i| pred(self.cx, members[i as usize]));
            t.push(Fact::Members(l, yes));
            f.push(Fact::Members(l, no));
        } else if !nullable
            && !self.f.may_be_undefined(l)
            && self.cx.ty.opt_payload(self.local_ty(l)).is_none()
            && crate::unions::typeof_exact(self.cx, u)
            && pred(self.cx, u)
        {
            // A test every value passes (`typeof x === "string"` on a `string`, which may be a
            // `string | bigint`): nothing is left where it fails, as in TypeScript. Only for
            // types whose `typeof` the static type fixes.
            f.push(Fact::Members(l, vec![]));
        }
        if nullable {
            if null_matches {
                f.push(Fact::NonNull(l));
            } else if self.cx.union_def(u).is_some() || pred(self.cx, u) {
                t.push(Fact::NonNull(l));
            }
        }
        (t, f)
    }

    /// A loop may run its body again after an assignment in it: narrowing of every local the
    /// loop assigns does not hold inside (or after) it.
    pub(crate) fn unnarrow_assigned_in(&mut self, lp: &ast::Stmt) {
        let mut names = super::assigned::Assigned::default();
        super::assigned::assigned_in_stmt(lp, &mut names);
        for name in names.into_keys() {
            let found = self
                .f
                .scopes
                .iter()
                .rev()
                .find_map(|s| s.names.get(name).copied());
            if let Some(l) = found {
                self.unnarrow(l);
            }
            for t in self.global_tokens_named(name) {
                self.unnarrow(t);
            }
        }
    }

    /// A named local of the current function: (local, is `T | null`, `T`).
    pub(super) fn local_with_members(&mut self, e: &ast::Expr) -> Option<(LocalId, bool, TyId)> {
        let l = self.named_local(e)?;
        let ty = self.local_ty(l);
        Some(match self.cx.ty.core(ty) {
            Some(p) => (l, true, p),
            None => (l, false, ty),
        })
    }

    /// Like [`local_with_members`](Self::local_with_members), for union-typed locals only.
    pub(super) fn union_local(&mut self, e: &ast::Expr) -> Option<(LocalId, bool, TyId)> {
        let found = self.local_with_members(e);
        found.filter(|(_, _, u)| self.cx.union_def(*u).is_some())
    }

    /// `x` / `this` naming an `Option`-typed local of the current function.
    /// Is `e` (a variable or a path of fields) of an option type without nothing `word`
    /// (`"null"` / `"undefined"`)?
    fn lacks_nothing(&mut self, e: &ast::Expr, word: &str) -> bool {
        let ty = match self.named_local(e) {
            Some(l) => Some(self.local_ty(l)),
            None => self.peek_ty(e),
        };
        ty.and_then(|t| self.cx.ty.nothing_of(t))
            .is_some_and(|n| match word {
                "undefined" => !n.has_undefined(),
                _ => !n.has_null(),
            })
    }

    fn three_state_operand(&mut self, e: &ast::Expr) -> bool {
        let ty = match self.named_local(e) {
            Some(l) => Some(self.local_ty(l)),
            None => self.peek_ty(e),
        };
        ty.is_some_and(|t| self.is_three_state(t))
    }

    /// `x` naming a `T | null` local, or the token of such a module variable
    /// (`global_narrow`).
    fn nullable_local(&mut self, e: &ast::Expr) -> Option<LocalId> {
        let Some(l) = self.named_local(e) else {
            return self.nullable_global(e);
        };
        self.cx.ty.opt_payload(self.local_ty(l)).map(|_| l)
    }

    /// `x` / `this` naming a local of the current function. Inside a closure, a variable of an
    /// enclosing function names the closure's capture of it (created here if needed), so
    /// `(t) => want == null || t === want` narrows `want` in the closure body.
    pub(crate) fn named_local(&mut self, e: &ast::Expr) -> Option<LocalId> {
        let (name, span) = match &e.kind {
            ast::ExprKind::Ident(i) => (i.name.as_str(), i.span),
            ast::ExprKind::This => ("this", e.span),
            ast::ExprKind::Paren(inner) => return self.named_local(inner),
            // `(x = next()) != null` tests the value just stored in `x`.
            ast::ExprKind::Assign {
                op: None, target, ..
            } => return self.named_local(target),
            _ => return None,
        };
        let own = self
            .f
            .scopes
            .iter()
            .rev()
            .find_map(|s| s.names.get(name).copied());
        match own {
            Some(l) => Some(l),
            None if self.is_local_name(name) => self.lookup_local(name, span),
            None => None,
        }
    }
}

/// `null` or `undefined` (possibly parenthesized): compared with either, a value of a type
/// with one nothing (`T | null`, `T | undefined`) tests for that nothing (issue #930).
pub(crate) fn is_null(e: &ast::Expr) -> bool {
    nothing_word(e).is_some()
}

/// `null`, `undefined`, or a conditional whose arms are only those
/// (`i > 2 ? null : undefined`): an expression whose type comes from the other values.
pub(crate) fn only_nothings(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => only_nothings(inner),
        ast::ExprKind::Cond { then, els, .. } => only_nothings(then) && only_nothings(els),
        _ => is_null(e),
    }
}

/// `"null"` / `"undefined"` for those literals (possibly parenthesized).
pub(crate) fn nothing_word(e: &ast::Expr) -> Option<&'static str> {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Null) => Some("null"),
        ast::ExprKind::Lit(ast::Lit::Undefined) => Some("undefined"),
        ast::ExprKind::Paren(inner) => nothing_word(inner),
        _ => None,
    }
}

/// `typeof x` compared with a string literal (either order): (x, tag).
pub(crate) fn typeof_compare<'e>(
    lhs: &'e ast::Expr,
    rhs: &'e ast::Expr,
) -> Option<(&'e ast::Expr, &'e str)> {
    let operand = |e: &'e ast::Expr| match &e.kind {
        ast::ExprKind::Unary {
            op: ast::UnaryOp::TypeOf,
            expr,
        } => Some(&**expr),
        ast::ExprKind::Paren(inner) => match &inner.kind {
            ast::ExprKind::Unary {
                op: ast::UnaryOp::TypeOf,
                expr,
            } => Some(&**expr),
            _ => None,
        },
        _ => None,
    };
    let tag = |e: &'e ast::Expr| match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Str(s)) => Some(s.as_str()),
        _ => None,
    };
    match (operand(lhs), tag(rhs), tag(lhs), operand(rhs)) {
        (Some(x), Some(t), _, _) | (_, _, Some(t), Some(x)) => Some((x, t)),
        _ => None,
    }
}

/// A literal operand (`5`, `-2.5`, `"a"`, `` `a` ``, `true`) as a pattern literal: a template
/// without substitutions is its string, as TypeScript types it.
pub(crate) fn literal_of(e: &ast::Expr) -> Option<ast::SignedLit> {
    match &e.kind {
        ast::ExprKind::Template { quasis, exprs } if exprs.is_empty() => match quasis.as_slice() {
            [s] => Some(ast::SignedLit {
                lit: ast::Lit::Str(s.clone()),
                negative: false,
            }),
            _ => None,
        },
        ast::ExprKind::Lit(l @ (ast::Lit::Int { .. } | ast::Lit::Float { .. })) => {
            Some(ast::SignedLit {
                lit: l.clone(),
                negative: false,
            })
        }
        ast::ExprKind::Lit(l @ (ast::Lit::Str(_) | ast::Lit::Bool(_))) => Some(ast::SignedLit {
            lit: l.clone(),
            negative: false,
        }),
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => match &expr.kind {
            ast::ExprKind::Lit(l @ (ast::Lit::Int { .. } | ast::Lit::Float { .. })) => {
                Some(ast::SignedLit {
                    lit: l.clone(),
                    negative: true,
                })
            }
            _ => None,
        },
        ast::ExprKind::Paren(inner) => literal_of(inner),
        _ => None,
    }
}
