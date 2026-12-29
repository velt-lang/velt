//! Type predicates (TypeScript's user-defined type guards, https://veltlang.com/docs/reference/types/ "Type predicates"): a call
//! `isFoo(x)` of `function isFoo(v: A | B): v is A` narrows the local `x` in a condition as a
//! test of its type would: to the members of its union that are `A` (or instances of class `A`)
//! when the call returns `true`, to the others when it returns `false`, and a `T | null` local
//! to `T` when `A` does not admit `null`.
//!
//! TypeScript does not check what a predicate's body returns, so the narrowing cannot be
//! trusted as a `typeof` or `instanceof` test is: a call that narrows checks at run time that
//! the value is what its result says (a tag or class test of the local, like the one `typeof`
//! or `instanceof` compiles to) and throws a `TypeError` when it is not. For a predicate that
//! answers correctly this is the program Node runs.
//!
//! A predicate type that is a literal of a member's type (`x is "a"` on `string | number`)
//! narrows to that member when `true` and excludes nothing when `false`; a `string` is then one of
//! the literals (`s is "left" | "right"`, `s is keyof T`) where one is expected, checked there
//! (`literal_facts`). One with a part no member of the local's type holds (`x is Dog | Cat` on
//! `Animal | string`) does not narrow.

use velt_common::Span;
use velt_syntax::ast;

use super::expr::downcast::{instance_leaf, Instance};
use super::narrow::Fact;
use super::FnCx;
use crate::collect::{lookup_method, Found};
use crate::ctx::Item;
use crate::defs::{DefInfo, FnSource};
use crate::hir::{self, DefId, ExprKind as H, LocalId, PatKind as P, TyId, TyKind, UseMode};
use crate::resolve::TyEnv;

/// A predicate call whose result narrows a local (`Frame::checked_predicates`).
#[derive(Clone, Debug)]
pub(crate) struct CheckedPredicate {
    pub local: LocalId,
    pub when_true: Vec<Fact>,
    pub when_false: Vec<Fact>,
    /// The predicate's name and type, for the run-time error.
    pub name: String,
    pub ty: String,
}

impl FnCx<'_, '_> {
    /// Facts of a call `f(args)` (at `span`) in a condition, when `f` is a function declared
    /// with a type predicate `p is T` as its result (not generic, so `T` is one type). The call
    /// is recorded so that its lowering checks them ([`Self::predicate_checked`]).
    pub(super) fn predicate_facts(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> (Vec<Fact>, Vec<Fact>) {
        let held = self.guard_const(callee);
        let guard = match held {
            Some((t, index)) => Some((Some(t), index)),
            None => self.predicate_of(callee, false),
        };
        let Some((Some(target), index)) = guard else {
            return (vec![], vec![]);
        };
        let Some(arg) = args.get(index) else {
            return (vec![], vec![]);
        };
        self.believe(arg);
        // A guard that a constant holds narrows where the program needs it (`asked_guards`), but
        // for the literals of a `string`, which change nothing until one is expected.
        if held.is_some() && !self.guards_string(arg, target) {
            let of = tested_name(arg);
            if !of.is_some_and(|x| self.cx.note_guard_call(span, Some(&x))) {
                return (vec![], vec![]);
            }
        }
        // On an `any` / `unknown`, the conversion where the value is read checks it.
        if let Some(facts) = self.dynamic_predicate_facts(arg, target, span) {
            return facts;
        }
        if let Some(facts) = self.enum_predicate_facts((Some(target), index), args) {
            return facts;
        }
        let Some(found) = self.predicate_facts_of(callee, arg, target, span) else {
            return (self.field_predicate_facts(arg, target, span)).unwrap_or_default();
        };
        let out = (found.when_true.clone(), found.when_false.clone());
        self.f.checked_predicates.insert((span.lo, span.hi), found);
        out
    }

    /// Does a predicate `x is target` make the `string` (or nullable one) `arg` one of some
    /// literals?
    fn guards_string(&mut self, arg: &ast::Expr, target: TyId) -> bool {
        let of = match self.local_with_members(arg) {
            Some((_, _, u)) => Some(u),
            None => self.field_with_members(arg).map(|f| f.2),
        };
        let literals = self.cx.ty.core(target).unwrap_or(target);
        of == Some(self.cx.ty.str_) && self.string_literals(literals).is_some()
    }

    /// Facts of a predicate call `isA(o.f)` on a field path, whose type is no class: each read
    /// of the field checks the narrowing where it happens (`field_narrow`), so the call does not.
    fn field_predicate_facts(
        &mut self,
        arg: &ast::Expr,
        target: TyId,
        span: Span,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        if self.cx.class_of(target).is_some() {
            return None;
        }
        let (token, nullable, u, _) = self.field_with_members(arg)?;
        self.predicate_type_facts(token, nullable, u, target, (arg, span))
    }

    fn predicate_facts_of(
        &mut self,
        callee: &ast::Expr,
        arg: &ast::Expr,
        target: TyId,
        span: Span,
    ) -> Option<CheckedPredicate> {
        // The variable itself (not `(x = next())`): the check reads it again after the call.
        if !is_plain_name(arg) {
            return None;
        }
        let (l, nullable, u) = self.local_with_members(arg)?;
        let (when_true, when_false) = match self.cx.class_of(target) {
            Some((class, _)) => self.class_facts(arg, class),
            None => self.predicate_type_facts(l, nullable, u, target, (arg, span))?,
        };
        if when_true.is_empty() && when_false.is_empty() {
            return None;
        }
        let name = match &callee.kind {
            ast::ExprKind::Ident(id) => id.name.clone(),
            _ => String::new(),
        };
        let ty = self.cx.display(target);
        Some(CheckedPredicate {
            local: l,
            when_true,
            when_false,
            name,
            ty,
        })
    }

    /// Facts of a predicate `v is target` (not a class) on local `l` of type `u` (`u | null`
    /// when `nullable`), for the call at `at` on that argument: when `true`, the members that a
    /// value of `target` can be (a member `target` or one of its parts is, whose type a literal
    /// part has, or that `target` covers: `predicate_covers`); when `false`, those `target`
    /// neither names exactly nor covers. `None` when a part of `target` is no member.
    pub(super) fn predicate_type_facts(
        &mut self,
        l: LocalId,
        nullable: bool,
        u: TyId,
        target: TyId,
        at: (&ast::Expr, Span),
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let null_matches = self.cx.ty.opt_payload(target).is_some();
        let wanted: Vec<TyId> = self
            .cx
            .union_members(target)
            .unwrap_or_else(|| vec![target])
            .into_iter()
            .map(|t| self.cx.ty.core(t).unwrap_or(t))
            .collect();
        let parts = self.cx.union_members(u).unwrap_or_else(|| vec![u]);
        let mut holds: Vec<TyId> = vec![];
        for w in &wanted {
            let base = self.cx.lit_value(*w).map(|v| self.cx.lit_base(&v));
            let found: Vec<TyId> = parts
                .iter()
                .copied()
                .filter(|m| m == w || Some(*m) == base)
                .collect();
            if found.is_empty() {
                return self.unrelated_predicate_facts(l, nullable, u, target, &parts);
            }
            holds.extend(found);
        }
        // Another member may be a `target` too (a `{ size, n }` for a `{ size }`): the predicate
        // may be `true` for it, and never is `false`, as in TypeScript.
        let covered: Vec<TyId> = (parts.iter().copied())
            .filter(|&m| !holds.contains(&m) && self.predicate_covers(m, target))
            .collect();
        // Several members can't be all that one can (`x === f`, `{ ...x }`): where that is an error,
        // the program is checked with the one `target` is, and the call stops at another.
        let one = !covered.is_empty()
            && tested_name(at.0).is_some_and(|x| self.cx.note_one_member(at.1, &x));
        if !one {
            holds.extend(&covered);
        }
        let (mut t, mut f) = (vec![], vec![]);
        if self.cx.union_def(u).is_some() {
            let all = 0..parts.len() as u32;
            let yes = all.clone().filter(|&i| holds.contains(&parts[i as usize]));
            let no = all.filter(|&i| {
                let m = parts[i as usize];
                !wanted.contains(&m) && !covered.contains(&m)
            });
            t.push(Fact::Members(l, yes.collect()));
            f.push(Fact::Members(l, no.collect()));
        }
        // `s is "left" | "right"` on a `string`: it is one of them where a literal is expected,
        // and nothing is known when `false` (`literal_facts`).
        if holds.iter().all(|h| *h == self.cx.ty.str_) {
            let literals = self.cx.ty.core(target).unwrap_or(target);
            if let Some(vs) = self.string_literals(literals) {
                t.push(Fact::Literals(l, vs.into()));
            }
        }
        if nullable {
            if null_matches {
                f.push(Fact::NonNull(l));
            } else if self.cx.union_def(u).is_some() || holds.contains(&u) {
                t.push(Fact::NonNull(l));
            }
        }
        Some((t, f))
    }

    /// The lowered call `call` (at `span`) of a predicate whose result narrows a local in a
    /// condition, checked against a run-time test of the local so that the narrowing holds
    /// (module docs): `call ? (test_true ? true : throw) : (test_false ? false : throw)`.
    pub(crate) fn predicate_checked(&mut self, call: hir::Expr, span: Span) -> hir::Expr {
        let b = self.cx.ty.bool_;
        if call.ty != b {
            return call;
        }
        let Some(p) = self.f.checked_predicates.get(&(span.lo, span.hi)).cloned() else {
            return call;
        };
        let yes = self.fact_test(p.local, &p.when_true, span);
        let no = self.fact_test(p.local, &p.when_false, span);
        if yes.is_none() && no.is_none() {
            return call;
        }
        let branch = |s: &mut Self, test: Option<hir::Expr>, result: bool| {
            let value = s.mk(H::Lit(hir::Lit::Bool(result)), b, span);
            let Some(test) = test else {
                return value;
            };
            let msg = if result {
                format!(
                    "TypeError: the type predicate `{}` returned true for a value that is not `{}`",
                    p.name, p.ty
                )
            } else {
                format!(
                    "TypeError: the type predicate `{}` returned false for a value that is `{}`",
                    p.name, p.ty
                )
            };
            let msg = s.str_lit(&msg, span);
            let never = s.cx.ty.never;
            let fail = s.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
            let kind = H::If {
                cond: Box::new(test),
                then: Box::new(value),
                els: Box::new(fail),
            };
            s.mk(kind, b, span)
        };
        let then = branch(self, yes, true);
        let els = branch(self, no, false);
        let kind = H::If {
            cond: Box::new(call),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, b, span)
    }

    /// A test that local `l` (read as its declared type, not as narrowed) satisfies `facts`
    /// about it (`None`: it always does).
    fn fact_test(&mut self, l: LocalId, facts: &[Fact], span: Span) -> Option<hir::Expr> {
        let ty = self.local_ty(l);
        let non_null = facts.contains(&Fact::NonNull(l));
        let mut members: Option<Vec<u32>> = None;
        let mut class: Option<DefId> = None;
        for f in facts {
            match f {
                Fact::Members(x, vs) if *x == l => {
                    members = Some(match members {
                        Some(cur) => cur.into_iter().filter(|v| vs.contains(v)).collect(),
                        None => vs.clone(),
                    });
                }
                Fact::Class(x, t) if *x == l => class = self.cx.class_of(*t).map(|(d, _)| d),
                _ => {}
            }
        }
        let mut alts = vec![];
        let mut restricted = false;
        let mut index = 0u32;
        for (pat, t) in self.member_patterns(ty, span) {
            let Some(t) = t else {
                if non_null {
                    restricted = true;
                } else {
                    alts.push(pat);
                }
                continue;
            };
            let i = index;
            index += 1;
            if members.as_ref().is_some_and(|vs| !vs.contains(&i)) {
                restricted = true;
                continue;
            }
            match class {
                None => alts.push(pat),
                Some(c) => match self.instance_kind(t, c) {
                    Ok(Instance::Yes) => alts.push(pat),
                    Ok(Instance::Maybe(_)) => {
                        restricted = true;
                        alts.push(instance_leaf(pat, c));
                    }
                    _ => restricted = true,
                },
            }
        }
        if !restricted {
            return None;
        }
        let yes = match alts.len() {
            0 => None,
            1 => alts.pop(),
            _ => Some(self.pat(P::Or(alts), ty, span)),
        };
        let read = self.mk(H::Local(l, UseMode::Borrow), ty, span);
        Some(self.bool_match(read, yes, span))
    }

    /// The facts that hold after the expression statement `e` when it is a call of an
    /// assertion function (`asserts v is T`, `asserts v`) on a local: what a `true` result of
    /// the predicate `v is T` (or of the test `v`) gives.
    pub(super) fn assertion_facts(&mut self, e: &ast::Expr) -> Option<CheckedPredicate> {
        let ast::ExprKind::Call {
            callee,
            args,
            optional: false,
            ..
        } = &e.kind
        else {
            return None;
        };
        let (target, index) = self.predicate_of(callee, true)?;
        let arg = args.get(index)?;
        if !is_plain_name(arg) {
            return None;
        }
        self.believe(arg);
        if let Some(l) = self.named_local(arg) {
            self.f.untested.retain(|u| *u != l);
        }
        let when_true = match target {
            None => self.narrowing(arg).0,
            Some(target) => {
                let (l, nullable, u) = self.local_with_members(arg)?;
                match self.cx.class_of(target) {
                    Some((class, _)) => self.class_facts(arg, class).0,
                    None => {
                        self.predicate_type_facts(l, nullable, u, target, (arg, e.span))?
                            .0
                    }
                }
            }
        };
        let local = self.named_local(arg)?;
        if when_true.is_empty() {
            return None;
        }
        let name = match &callee.kind {
            ast::ExprKind::Ident(id) => id.name.clone(),
            _ => String::new(),
        };
        let ty = match target {
            Some(t) => self.cx.display(t),
            None => "truthy".into(),
        };
        Some(CheckedPredicate {
            local,
            when_true,
            when_false: vec![],
            name,
            ty,
        })
    }

    /// After the call of assertion function `p` (at `span`): checks that its local is what the
    /// assertion says (a `TypeError` when the function returned although it is not, as for a
    /// predicate that answers wrongly), and narrows it for the rest of the block.
    pub(super) fn assertion_checked(
        &mut self,
        p: CheckedPredicate,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        if let Some(test) = self.fact_test(p.local, &p.when_true, span) {
            let msg = format!(
                "TypeError: the assertion function `{}` returned for a value that is not {}",
                p.name,
                match p.ty.as_str() {
                    "truthy" => "truthy".to_string(),
                    t => format!("`{t}`"),
                }
            );
            let msg = self.str_lit(&msg, span);
            let never = self.cx.ty.never;
            let fail = self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
            let unit = self.unit_expr(span);
            let kind = H::If {
                cond: Box::new(test),
                then: Box::new(unit),
                els: Box::new(fail),
            };
            let check = self.mk(kind, self.cx.ty.unit, span);
            out.push(hir::Stmt {
                kind: hir::StmtKind::Expr(check),
                span,
            });
        }
        p.when_true.iter().for_each(|f| self.narrow(f));
    }

    /// A predicate of the program says what the variable `arg` holds.
    fn believe(&mut self, arg: &ast::Expr) {
        if let Some(l) = self.named_local(super::expr::object_builtins::strip_parens(arg)) {
            self.mark_local(l, super::readonly_arrays::BELIEVED);
        }
    }

    /// The type and the parameter's index of the predicate of the constant or function `callee`
    /// names ([`Self::predicate_of`]).
    pub(in crate::body) fn guard_of(
        &mut self,
        callee: &ast::Expr,
    ) -> Option<(Option<TyId>, usize)> {
        match self.guard_const(callee) {
            Some((t, index)) => Some((Some(t), index)),
            None => self.predicate_of(callee, false),
        }
    }

    /// The type predicate's type (`None` for `asserts v`) and parameter index of the function
    /// `callee` names: of a predicate `v is T`, or with `asserts` of an assertion. `None` for a
    /// generic function's.
    pub(super) fn predicate_of(
        &mut self,
        callee: &ast::Expr,
        asserts: bool,
    ) -> Option<(Option<TyId>, usize)> {
        let (_, ty, index, generic) = self.declared_predicate(callee, asserts)?;
        (!generic).then_some((ty, index))
    }

    /// The generic function `callee` names whose predicate `v is T` is one of its first
    /// parameter, with `T` in terms of its type parameters.
    pub(in crate::body) fn generic_predicate(
        &mut self,
        callee: &ast::Expr,
    ) -> Option<(DefId, TyId)> {
        match self.declared_predicate(callee, false)? {
            (d, Some(ty), 0, true) => Some((d, ty)),
            _ => None,
        }
    }

    /// The function `callee` names, its predicate's type and parameter index, and whether it is
    /// generic.
    fn declared_predicate(
        &mut self,
        callee: &ast::Expr,
        asserts: bool,
    ) -> Option<(DefId, Option<TyId>, usize, bool)> {
        let d = self.predicate_fn(callee)?;
        let (decl, module, generics) = match &self.cx.info[d.0 as usize] {
            DefInfo::Fn(f) => match f.source.get() {
                Some(FnSource::Decl(decl)) => (decl, f.module, &f.generics.names),
                _ => return None,
            },
            _ => return None,
        };
        let ast::TypeExprKind::Predicate {
            param,
            ty,
            asserts: a,
        } = &decl.sig.ret.as_ref()?.kind
        else {
            return None;
        };
        if *a != asserts || (ty.is_none() && !asserts) {
            return None;
        }
        let index = decl
            .sig
            .params
            .iter()
            .position(|p| p.name.name == param.name)?;
        let generic = !decl.sig.generics.is_empty();
        let Some(ty) = ty else {
            return Some((d, None, index, generic));
        };
        // Resolved again here (its errors were reported with the signature), quietly.
        let env = TyEnv::new(module, generics);
        let mark = crate::body::recheck::Mark::here(self.cx);
        let t = self.cx.resolve_type(ty, &env);
        mark.rollback(self.cx);
        (!self.cx.ty.has_error(t)).then_some((d, Some(t), index, generic))
    }
}

impl FnCx<'_, '_> {
    /// The condition `c` of `if (g(x))` (`cond` in the source), where `g` is a type predicate
    /// whose type has only primitive members and `x` a local of a type parameter's type, as
    /// `g(x) && MayHoldPrimitive(x)` (hir_encodings.md "Type predicates on a type parameter"):
    /// an instantiation of the function with an object type for that parameter does not lower
    /// the branch (issue #1251). Any other condition is `c` itself.
    pub(super) fn primitive_guard(&mut self, cond: &ast::Expr, c: hir::Expr) -> hir::Expr {
        match self.primitive_predicate(cond) {
            Some(l) => self.guarded(l, c),
            None => c,
        }
    }

    /// `c && MayHoldPrimitive(l)`, where `l` has a type parameter's type; `c` itself otherwise.
    pub(super) fn guarded(&mut self, l: hir::LocalId, c: hir::Expr) -> hir::Expr {
        let ty = self.local_ty(l);
        if !matches!(self.cx.ty.kind(ty), TyKind::Param(_)) {
            return c;
        }
        let (b, span) = (self.cx.ty.bool_, c.span);
        let probe = self.mk(H::Local(l, UseMode::Borrow), ty, span);
        let may = self.intrinsic(hir::Intrinsic::MayHoldPrimitive, vec![probe], b, span);
        self.cx.primitive_guards = true;
        let kind = H::Logical {
            op: hir::LogicOp::And,
            lhs: Box::new(c),
            rhs: Box::new(may),
        };
        self.mk(kind, b, span)
    }

    /// The local `x` of a call `g(x)` of a type predicate whose type has only primitive members.
    fn primitive_predicate(&mut self, cond: &ast::Expr) -> Option<hir::LocalId> {
        let ast::ExprKind::Call {
            callee,
            args,
            optional: false,
            ..
        } = &cond.kind
        else {
            return None;
        };
        let (target, index) = self.predicate_of(callee, false)?;
        let l = args.get(index).and_then(|a| self.named_local(a))?;
        self.cx.primitive_only(target?).then_some(l)
    }
}

impl crate::ctx::Ctx<'_> {
    /// Does every value of `t` hold a primitive (string, number, boolean, bigint, symbol,
    /// `null`, `undefined`, a literal or a brand of one)?
    pub(crate) fn primitive_only(&mut self, t: TyId) -> bool {
        let t = self.ty.core(t).unwrap_or(t);
        if let Some(members) = self.union_members(t) {
            return members.into_iter().all(|m| self.primitive_only(m));
        }
        match self.ty.kind(t) {
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::Never => true,
            // `bigint`, velt/math's `BigInt` (#1088), is a primitive in JavaScript.
            _ if self.is_bigint_ty(t) => true,
            // A brand is its base (a primitive, or a record viewed with named members).
            _ => self.brand_base(t).is_some_and(|b| self.primitive_only(b)),
        }
    }

    /// Is every value of `t` an object (a struct, class, object type, array, tuple, map or
    /// function type), never a primitive? What `MayHoldPrimitive` is `false` for once `t` is
    /// a type argument; `t` may still mention type parameters inside.
    pub(crate) fn object_only(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Array(_)
            | TyKind::Map(..)
            | TyKind::Tuple(_)
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_) => true,
            TyKind::Adt(d, _) => {
                self.adt(*d).is_some()
                    && !self.is_bigint_ty(t)
                    && self.brand_base(t).is_none_or(|b| self.object_only(b))
            }
            _ => false,
        }
    }
}

impl FnCx<'_, '_> {
    /// The function `callee` names: a module-level function (or `const` arrow) `f`, a static
    /// method `C.m` of a class (`ArrayBuffer.isView`), or a method of `this` or a local.
    fn predicate_fn(&mut self, callee: &ast::Expr) -> Option<DefId> {
        let (id, method) = match &callee.kind {
            ast::ExprKind::Ident(id) => (id, None),
            ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } => match &object.kind {
                ast::ExprKind::This => return self.predicate_method(object, &prop.name),
                ast::ExprKind::Ident(id) if self.is_local_name(&id.name) => {
                    return self.predicate_method(object, &prop.name);
                }
                ast::ExprKind::Ident(id) => (id, Some(prop)),
                _ => return None,
            },
            _ => return None,
        };
        if self.is_local_name(&id.name) {
            return None;
        }
        let Item::Def(d) = self.cx.lookup_item_at(self.module, &id.name, id.span)? else {
            return None;
        };
        let Some(m) = method else {
            return Some(d);
        };
        let r = self.cx.adt(d)?.methods.get(&m.name)?;
        r.is_static.then_some(r.def)
    }

    /// Method `name` of the class of `object` (`this`, a local), when it is an instance method.
    fn predicate_method(&mut self, object: &ast::Expr, name: &str) -> Option<DefId> {
        let t = self.peek_ty(object)?;
        let (class, args) = self.cx.class_of(t)?;
        match lookup_method(self.cx, class, &args, name)? {
            Found::Class { m, .. } if !m.is_static => Some(m.def),
            _ => None,
        }
    }
}

/// `x` or `this` (possibly parenthesized).
fn is_plain_name(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Paren(inner) => is_plain_name(inner),
        _ => false,
    }
}

/// What a guard's argument `e` is, for `Ctx::note_guard_call`: the variable that `x`, `x.a.b` or
/// `(x)` starts from, or `.b` for `this.a.b`.
fn tested_name(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ast::ExprKind::Ident(x) => Some(x.name.clone()),
        ast::ExprKind::Paren(x) => tested_name(x),
        ast::ExprKind::Member { object, prop, .. } => match &object.kind {
            ast::ExprKind::This => Some(format!(".{}", prop.name)),
            _ => match tested_name(object)? {
                root if root.starts_with('.') => Some(format!(".{}", prop.name)),
                root => Some(root),
            },
        },
        ast::ExprKind::Index { object, .. } => tested_name(object),
        _ => None,
    }
}
