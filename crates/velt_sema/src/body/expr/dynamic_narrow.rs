//! Narrowing `any` and `unknown` (phase 1b of #924; hir_encodings.md "any and unknown") where
//! the tested type has no single static type: `Array.isArray(x)` (`any[]` in TypeScript),
//! `x instanceof C` for a generic class `C` (`C<any>`) and `typeof x === "function"`. The
//! value keeps its dynamic representation, so its members are read through the descriptor of
//! the value held (an `unknown` reads as an `any` there). `typeof` tests for primitives and
//! `instanceof` of a class without type parameters narrow to the static type instead
//! (`body::narrow`, `downcast`).

use velt_common::Span;
use velt_syntax::ast;

use super::downcast::Instance;
use super::setters::synth;
use crate::any::Dynamic;
use crate::body::narrow::Fact;
use crate::body::readonly_arrays::TESTED;
use crate::body::{FnCx, Want};
use crate::hir::{self, Intrinsic, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// The argument of `Array.isArray(arg)` (the built-in: no local or item named `Array`)
    /// when it is a variable or path of type `any` / `unknown`.
    fn dynamic_is_array_arg<'a>(
        &mut self,
        callee: &ast::Expr,
        args: &'a [ast::Expr],
    ) -> Option<&'a ast::Expr> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return None;
        };
        let (ast::ExprKind::Ident(ns), [arg]) = (&object.kind, args) else {
            return None;
        };
        if crate::global_this::global_spelling(&ns.name) != "Array"
            || prop.name != "isArray"
            || self.is_local_name(&ns.name)
        {
            return None;
        }
        if self
            .cx
            .lookup_item_at(self.module, "Array", ns.span)
            .is_some()
        {
            return None;
        }
        let t = self.peek_ty(arg)?;
        self.cx.dynamic(t).map(|_| arg)
    }

    /// `Array.isArray(x)` on an `any` / `unknown` `x`: whether the value held is an array
    /// (`Intrinsic::AnyIsArray`).
    pub(crate) fn dynamic_is_array_call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let arg = self.dynamic_is_array_arg(callee, args)?;
        let x = self.expr(arg, None, Want::Borrow);
        let b = self.cx.ty.bool_;
        if self.uses_proxy() && !self.cx.scopes[self.module].is_std {
            // A proxy of an array is one too.
            return Some(hooks::any_is_array_proxy(ty::Any::of(x)).emit(self, b, span));
        }
        Some(self.intrinsic(Intrinsic::AnyIsArray, vec![x], b, span))
    }

    /// Facts of `Array.isArray(x)` on a dynamic variable `x`: an `unknown` reads as an `any`
    /// where it holds (TypeScript's `any[]`).
    pub(crate) fn dynamic_is_array_facts(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let arg = self.dynamic_is_array_arg(callee, args)?;
        let facts = match self.own_dynamic_local(arg) {
            Some(l) => self.dynamic_to_any_fact(l),
            None => vec![],
        };
        Some((facts, vec![]))
    }

    /// `x` (an `unknown` variable) reads as an `any` where a test that leaves its type open
    /// holds; nothing for an `any` variable, which already does.
    fn dynamic_to_any_fact(&mut self, l: hir::LocalId) -> Vec<Fact> {
        let t = self.local_ty(l);
        match (self.cx.dynamic(t), self.any_ty()) {
            (Some(Dynamic::Unknown | Dynamic::Object), Some(any)) => vec![Fact::Class(l, any)],
            _ => vec![],
        }
    }

    /// The facts of `typeof l === tag` for an `any` / `unknown` variable `l` (also a `case` of
    /// `switch (typeof l)`): it reads as the type the tag names.
    pub(crate) fn dynamic_tag_facts(&mut self, l: hir::LocalId, tag: &str) -> Vec<Fact> {
        let unknown = self.cx.dynamic(self.local_ty(l)) == Some(Dynamic::Unknown);
        let t = match tag {
            "number" => self.cx.ty.f64,
            "string" => self.cx.ty.str_,
            "boolean" => self.cx.ty.bool_,
            "symbol" => self.cx.ty.intern(hir::TyKind::Symbol),
            "bigint" => self.cx.bigint_type(),
            "undefined" if unknown => self.cx.ty.undefined(),
            // TypeScript's `Function` (issue #926): called through the descriptor.
            "function" => return self.dynamic_to_function_fact(l),
            // TypeScript's `object | null` (issue #926), which is `object` here.
            "object" => return self.dynamic_to_object_fact(l),
            _ => return vec![],
        };
        self.mark_local(l, TESTED);
        vec![Fact::Class(l, t)]
    }

    /// `x` (an `unknown` variable) reads as an `object` where `typeof x === "object"` holds
    /// (TypeScript's `object | null`; issue #926).
    fn dynamic_to_object_fact(&mut self, l: hir::LocalId) -> Vec<Fact> {
        let t = self.local_ty(l);
        let Some(defs) = self.cx.any else {
            return vec![];
        };
        if self.cx.dynamic(t) != Some(Dynamic::Unknown) {
            return vec![];
        }
        let object = self.cx.ty.intern(hir::TyKind::Dyn(defs.object, vec![]));
        vec![Fact::Class(l, object)]
    }

    /// `x` reads as a `Function` where `typeof x === "function"` holds, as in TypeScript, when
    /// it is an `unknown` (issue #926); an `object` reads as an `any` there, and an `any` stays.
    fn dynamic_to_function_fact(&mut self, l: hir::LocalId) -> Vec<Fact> {
        let t = self.local_ty(l);
        match (self.cx.dynamic(t), self.cx.any) {
            (Some(Dynamic::Unknown), Some(defs)) => {
                let function = self.cx.ty.intern(hir::TyKind::Dyn(defs.function, vec![]));
                vec![Fact::Class(l, function)]
            }
            _ => self.dynamic_to_any_fact(l),
        }
    }

    /// Facts of `typeof x.f === tag` on field path `x.f` (its token `token`) of type `u`, when
    /// that is `any` or `unknown`: the path reads as the type the tag names where the test
    /// holds, as a variable does (`typeof_split`; reads: `FnCx::narrowed_field`). `None`
    /// when `u` is no dynamic type.
    pub(crate) fn dynamic_field_typeof(
        &mut self,
        token: hir::LocalId,
        u: TyId,
        tag: &str,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let kind = self.cx.dynamic(u)?;
        let defs = self.cx.any?;
        let t = match (tag, kind) {
            ("number", _) => self.cx.ty.f64,
            ("string", _) => self.cx.ty.str_,
            ("boolean", _) => self.cx.ty.bool_,
            ("symbol", _) => self.cx.ty.intern(hir::TyKind::Symbol),
            ("bigint", _) => self.cx.bigint_type(),
            ("function", Dynamic::Unknown) => {
                self.cx.ty.intern(hir::TyKind::Dyn(defs.function, vec![]))
            }
            ("object", Dynamic::Unknown) => {
                self.cx.ty.intern(hir::TyKind::Dyn(defs.object, vec![]))
            }
            _ => return Some((vec![], vec![])),
        };
        Some((vec![Fact::Class(token, t)], vec![]))
    }

    /// Facts of a call `f(x)` of a type predicate `v is T` (`target`) whose argument `x` is a
    /// variable or field path of type `unknown` (`object`, `Function`; not `any`): `x` reads as a `T` where the call
    /// returned `true`, converted from the value held, which checks it (`downcast_narrowed`).
    pub(crate) fn dynamic_predicate_facts(
        &mut self,
        arg: &ast::Expr,
        target: TyId,
        span: Span,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        // An `any` reads its members as it is (it needs no narrowing to use them).
        if let Some(facts) = self.view_predicate_facts(arg, target, span) {
            return Some(facts);
        }
        if let Some(l) = self.dynamic_local(arg) {
            let ok = self.cx.dynamic(self.local_ty(l)) != Some(Dynamic::Any);
            return ok.then(|| (vec![Fact::Class(l, target)], vec![]));
        }
        if !matches!(arg.kind, ast::ExprKind::Member { .. }) {
            return None;
        }
        let token = self.dynamic_path(arg)?;
        Some((vec![Fact::Class(token, target)], vec![]))
    }

    /// Facts of `x.f instanceof C` on a field path of type `unknown` or `object`: it reads as a
    /// `C` where the test holds, checked again at each read (`FnCx::narrowed_field`). An `any`
    /// reads its members as it is.
    pub(crate) fn dynamic_instance_field(
        &mut self,
        e: &ast::Expr,
        class: hir::DefId,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let (token, _, u, _) = self.field_with_members(e)?;
        if self.cx.dynamic(u).is_none_or(|d| d == Dynamic::Any) {
            return None;
        }
        match self.instance_kind(u, class) {
            Ok(Instance::Maybe(target)) => Some((vec![Fact::Class(token, target)], vec![])),
            _ => None,
        }
    }

    /// The type an `any` / `unknown` value `t` narrows to by `instanceof` of the generic class
    /// `class`: `any` (TypeScript's `C<any>`), since the type arguments of the instance held are
    /// known only at run time.
    pub(crate) fn dynamic_generic_instance(&mut self, t: TyId, generic: bool) -> Option<TyId> {
        if !generic || self.cx.dynamic(t).is_none() {
            return None;
        }
        self.any_ty()
    }

    /// Two narrowings of the dynamic local `l` to different types joined by `||`: it reads as an
    /// `any` (an `unknown`) where either holds.
    pub(crate) fn dynamic_join(&mut self, l: hir::LocalId) -> Option<TyId> {
        let t = self.local_ty(l);
        self.cx.dynamic(t)?;
        self.any_ty()
    }

    /// Facts of `x === test`, `x` a variable of type `unknown`: where it holds, `x` reads as the
    /// value it equals, as in TypeScript. `None` where `test` is no value of a primitive type.
    pub(crate) fn unknown_eq_facts(
        &mut self,
        x: &ast::Expr,
        test: &ast::Expr,
    ) -> Option<Vec<Fact>> {
        let l = self.own_dynamic_local(x)?;
        if self.cx.dynamic(self.local_ty(l)) != Some(Dynamic::Unknown) {
            return None;
        }
        self.mark_local(l, TESTED);
        self.eq_value_type(test).map(|t| vec![Fact::Class(l, t)])
    }

    /// The type a value has that equals (`===`) `test`: the literal's, also of a constant that
    /// is one, a `number` for a number, or the primitive type of a variable. `None` for any
    /// other expression, and for a variable of a union, which TypeScript doesn't narrow by.
    pub(crate) fn eq_value_type(&mut self, test: &ast::Expr) -> Option<TyId> {
        let test = match &test.kind {
            ast::ExprKind::Paren(x) => return self.eq_value_type(x),
            _ => test,
        };
        let id = match &test.kind {
            ast::ExprKind::Ident(id) => Some(id),
            _ => None,
        };
        let lit = crate::body::narrow::literal_of(test).or_else(|| self.const_lit(id?));
        if let Some(l) = lit {
            return Some(match l.lit {
                ast::Lit::Str(s) => self.cx.lit_type(hir::LitValue::Str(s)),
                ast::Lit::Bool(b) => self.cx.lit_type(hir::LitValue::Bool(b)),
                ast::Lit::Int { .. } | ast::Lit::Float { .. } => self.cx.ty.f64,
                _ => return None,
            });
        }
        let t = self.peek_local_ty(&id?.name)?;
        (self.cx.union_members(t).is_none() && self.is_value_type(t)).then_some(t)
    }

    /// The type a value of type `unknown` has whose `typeof` is the string `test`: also `object`
    /// (TypeScript's `object | null`) and `Function`.
    pub(crate) fn typeof_value_type(&mut self, test: &ast::Expr) -> Option<TyId> {
        let ast::Lit::Str(tag) = crate::body::narrow::literal_of(test)?.lit else {
            return None;
        };
        let defs = self.cx.any?;
        Some(match tag.as_str() {
            "string" => self.cx.ty.str_,
            "number" => self.cx.ty.f64,
            "boolean" => self.cx.ty.bool_,
            "object" => self.cx.ty.intern(hir::TyKind::Dyn(defs.object, vec![])),
            "function" => self.cx.ty.intern(hir::TyKind::Dyn(defs.function, vec![])),
            _ => return None,
        })
    }

    /// The read `e` of an `unknown` a guard's `x is T` narrowed, converted as `x as T` is: an
    /// object with more keys than `T` stays the one object, and what a generator or a function
    /// throws, which `T` can't say, reaches a `catch` (#6754).
    pub(super) fn guarded_as_cast(&mut self, e: hir::Expr, target: TyId) -> hir::Expr {
        // A function of the very type is read where it is, and only another is shared
        // (`exact_or_forwarding`).
        let value = match self.cx.ty.kind(target) {
            hir::TyKind::FnPtr { .. } => e,
            _ => self.share_if_place(e),
        };
        let h = self.cast_dynamic(value, target);
        self.note_view_cast(&h);
        h
    }

    /// Is a value of type `t` more than a primitive or an instance of a class: a function, an
    /// object, a record, an interface, an array, a generator or a union with one?
    pub(crate) fn converts_as_cast(&mut self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            // In a `try`, one of other parameter types is refused where it is read, for the `catch`
            // to take the `TypeError`, which the closure calling it would not give it.
            hir::TyKind::FnPtr { .. } => return self.f.catch_depth == 0,
            hir::TyKind::Array(_) | hir::TyKind::Tuple(_) => return true,
            hir::TyKind::Adt(..) if self.cx.is_object_type(t) => return true,
            hir::TyKind::Adt(..) if self.record_args(t).is_some() => return true,
            // An interface with methods, which an object literal may be too.
            hir::TyKind::Dyn(..) if self.cx.dynamic(t).is_none() => return true,
            _ => {}
        }
        !self.cx.generators_in(t).is_empty()
            || self.cx.union_members(t).is_some() && !self.is_value_type(t)
    }

    /// Is `t` a string, number, boolean or literal type, or a union of those?
    pub(crate) fn is_value_type(&mut self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            hir::TyKind::Str
            | hir::TyKind::Bool
            | hir::TyKind::Int(_)
            | hir::TyKind::Float(_)
            | hir::TyKind::Literal(_) => true,
            _ => (self.cx.union_members(t))
                .is_some_and(|ms| ms.into_iter().all(|m| self.is_value_type(m))),
        }
    }

    /// What the `unknown` local `l` reads as where it is a value of type `a` or one of type `b`
    /// ([`Self::eq_value_type`]).
    pub(crate) fn unknown_values_join(
        &mut self,
        l: hir::LocalId,
        a: TyId,
        b: TyId,
    ) -> Option<TyId> {
        self.cx.dynamic(self.local_ty(l))?;
        (self.is_value_type(a) && self.is_value_type(b))
            .then(|| self.cx.union_of(&[a, b], false, Span::DUMMY))
    }

    /// `Number.isFinite(x)`, `Number.isNaN(x)`, `Number.isInteger(x)` and
    /// `Number.isSafeInteger(x)` of a dynamic `x` (TypeScript's parameter is `unknown`): `false`
    /// unless `x` holds a number, as in JavaScript (`typeof x === "number" && Number.isNaN(x)`).
    pub(crate) fn dynamic_number_test(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return None;
        };
        let ast::ExprKind::Ident(ns) = &object.kind else {
            return None;
        };
        let tests = ["isFinite", "isNaN", "isInteger", "isSafeInteger"];
        if crate::global_this::global_spelling(&ns.name) != "Number"
            || self.is_local_name(&ns.name)
            || !tests.contains(&prop.name.as_str())
        {
            return None;
        }
        let [arg] = args else {
            return None;
        };
        let t = self.trial_type(arg)?;
        self.cx.dynamic(t)?;
        Some(self.operand_once(arg, span, |lw, v| {
            let of = synth(
                ast::ExprKind::Unary {
                    op: ast::UnaryOp::TypeOf,
                    expr: Box::new(v.clone()),
                },
                span,
            );
            let number = synth(ast::ExprKind::Lit(ast::Lit::Str("number".into())), span);
            let is_number = synth(
                ast::ExprKind::Binary {
                    op: ast::BinaryOp::StrictEq,
                    lhs: Box::new(of),
                    rhs: Box::new(number),
                },
                span,
            );
            let test = synth(
                ast::ExprKind::Call {
                    callee: Box::new(callee.clone()),
                    type_args: vec![],
                    args: vec![v.clone()],
                    optional: false,
                },
                span,
            );
            let both = synth(
                ast::ExprKind::Binary {
                    op: ast::BinaryOp::And,
                    lhs: Box::new(is_number),
                    rhs: Box::new(test),
                },
                span,
            );
            lw.expr(&both, None, Want::Move)
        }))
    }

    /// The variable of this function `e` names, when its type is `any` or `unknown` and no type
    /// predicate made it a union or an optional, which a test narrows by its members
    /// (`guard_views`).
    pub(crate) fn own_dynamic_local(&mut self, e: &ast::Expr) -> Option<hir::LocalId> {
        let l = self.dynamic_local(e)?;
        self.view_of(l, self.local_ty(l)).is_none().then_some(l)
    }

    /// The variable of this function `e` names, when it is declared as an `any` or `unknown`.
    fn dynamic_local(&mut self, e: &ast::Expr) -> Option<hir::LocalId> {
        use ast::ExprKind as A;
        let name = match &e.kind {
            A::Paren(x) => return self.dynamic_local(x),
            A::Ident(i) => i.name.as_str(),
            _ => return None,
        };
        let l = self
            .f
            .scopes
            .iter()
            .rev()
            .find_map(|s| s.names.get(name).copied())?;
        self.cx.dynamic(self.local_ty(l)).map(|_| l)
    }

    /// `x.prop` where `x`, a variable or field path of type `unknown`, is narrowed to an object
    /// type `T` (a type predicate): the member read from the value held, as an `any` reads it,
    /// converted to the type `T` gives it. The value itself is not converted to `T`, so a
    /// function with properties held there (`isComponent(t)`, then `t.__setup`) reads too.
    /// `None` for any other read.
    pub(crate) fn narrowed_dynamic_member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        self.guarded_member(object, prop, want, span, false)
    }

    /// [`Self::narrowed_dynamic_member`]. `test`: `x.prop` is compared with a literal, which may be
    /// another member's where one is left (`x.kind === "a" || x.kind === "b"` of an `x` that is the
    /// `"a"`): it is read as any member of the guard's type has it.
    pub(super) fn guarded_member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        want: Want,
        span: Span,
        test: bool,
    ) -> Option<hir::Expr> {
        if let Some(h) = self.known_key_member(object, prop, want, span) {
            return Some(h);
        }
        // Most reads are in scopes no test narrowed to a type.
        if want == Want::BorrowMut || self.f.scopes.iter().all(|s| s.classes.is_empty()) {
            return None;
        }
        let (token, path) = match &object.kind {
            ast::ExprKind::Ident(_) => (self.dynamic_local(object)?, false),
            ast::ExprKind::Member { .. } => (self.existing_field_token(object)?, true),
            _ => return None,
        };
        let target = self.narrowed_to(token)?;
        let one = test && self.cx.union_members(target).is_none();
        let whole = match self.narrowed_class(token).filter(|_| one) {
            Some(t) => {
                let t = self.cx.ty.core(t).unwrap_or(t);
                self.guarded_field_ty(t, &prop.name)
            }
            None => None,
        };
        let fty = match whole {
            Some(t) => t,
            None => self.guarded_field_ty(target, &prop.name)?,
        };
        if path {
            // The field's own type, read as it is (`dynamic_raw`).
            let saved = self.dynamic_raw.replace(object.span);
            let declared = self.peek_ty(object);
            self.dynamic_raw = saved;
            declared.and_then(|t| self.cx.dynamic(t))?;
        }
        let any = self.any_ty()?;
        let saved = self.dynamic_raw.replace(object.span);
        let obj = self.expr(object, None, Want::Borrow);
        self.dynamic_raw = saved;
        let boxed = match self.coerce_dynamic(obj, any, true) {
            Ok(h) | Err(h) => h,
        };
        match self.dynamic_get(boxed, &prop.name, want, span) {
            Ok(read) => {
                let h = self.cast_dynamic(read, fty);
                self.note_view_cast(&h);
                let h = self.narrowed_field(object, prop, h, want, None);
                Some(self.downcast_field(object, prop, h))
            }
            Err(_) => Some(self.error_expr(span)),
        }
    }

    /// The type of field `name` of the object type `target`, or of a union of such types that each
    /// have it as a plain value (`x.kind`): to test it, the value held is not converted to the
    /// whole union, which takes a test of every member at every read.
    fn guarded_field_ty(&mut self, target: TyId, name: &str) -> Option<TyId> {
        let members = self.cx.union_members(target);
        let mut found = vec![];
        for &m in members.as_deref().unwrap_or(&[target]) {
            let plain = self.cx.class_of(m).is_none() && self.cx.dynamic(m).is_none();
            if !plain || !self.cx.is_object_type(m) {
                return None;
            }
            let fields = self.cx.public_fields(m);
            let f = fields.into_iter().find(|f| f.name == name)?;
            if members.is_some() && !self.is_value_type(self.cx.ty.core(f.ty).unwrap_or(f.ty)) {
                return None;
            }
            let t = match f.optional && self.cx.dynamic(f.ty).is_none() {
                true => self.cx.ty.option_of(f.ty, hir::Nothing::Undefined),
                false => f.ty,
            };
            if !found.contains(&t) {
                found.push(t);
            }
        }
        match found.as_slice() {
            [t] => Some(*t),
            _ => Some(self.cx.union_of(&found, false, Span::DUMMY)),
        }
    }

    /// The fact `"key" in x` gives where it holds and `x`, a variable or a field path, is an
    /// `object` here: `x.key` is an `unknown` then, as TypeScript's `object & Record<"key",
    /// unknown>` has it.
    pub(super) fn object_key_fact(&mut self, key: &str, x: &ast::Expr) -> Option<Fact> {
        let t = self.peek_ty(x)?;
        if self.cx.dynamic(t) != Some(Dynamic::Object) {
            return None;
        }
        let l = match self.named_local(x) {
            Some(l) => l,
            None => self.field_token(x)?,
        };
        let known = self.known_keys.iter().position(|k| k == key);
        let k = known.unwrap_or_else(|| {
            self.known_keys.push(key.to_string());
            self.known_keys.len() - 1
        });
        Some(Fact::HasKey(l, k as u32))
    }

    /// The type of the last field of `path` from local `root` where a test found it in the
    /// `object` before it ([`Self::object_key_fact`]).
    pub(crate) fn known_key_ty(&mut self, root: hir::LocalId, path: &[String]) -> Option<TyId> {
        let (key, before) = path.split_last()?;
        let k = self.known_keys.iter().position(|k| k == key)? as u32;
        let l = match before.is_empty() {
            true => root,
            false => self.find_token(root, before)?,
        };
        let defs = self.cx.any.filter(|_| self.knows_key(l, k))?;
        Some(self.cx.ty.intern(hir::TyKind::Dyn(defs.unknown, vec![])))
    }

    /// Did a test find `key` in the `object` that `x`, a variable or a field path, holds?
    fn key_known(&mut self, x: &ast::Expr, key: &str) -> bool {
        let Some(k) = self.known_keys.iter().position(|k| k == key) else {
            return false;
        };
        let l = self.key_local(x);
        l.is_some_and(|l| self.knows_key(l, k as u32))
    }

    /// The string `index` is: a literal, or a `const` of one.
    pub(super) fn constant_key(&mut self, index: &ast::Expr) -> Option<String> {
        let ast::ExprKind::Ident(id) = &index.kind else {
            return super::member::literal_key(index);
        };
        match self.const_lit(id)?.lit {
            ast::Lit::Str(s) => Some(s),
            _ => None,
        }
    }

    fn key_local(&mut self, x: &ast::Expr) -> Option<hir::LocalId> {
        // `x!` of an `x` that is an object.
        let x = match &x.kind {
            ast::ExprKind::NonNull(x) => x,
            _ => x,
        };
        match self.named_local(x) {
            Some(l) => Some(l),
            None => self.existing_field_token(x),
        }
    }

    /// The keys tests found in the `object` that `x` holds, as facts of local `to`, given it.
    pub(crate) fn key_facts(&mut self, x: &ast::Expr, to: hir::LocalId) -> Vec<Fact> {
        if self.known_keys.is_empty() {
            return vec![];
        }
        let Some(l) = self.key_local(x) else {
            return vec![];
        };
        let all = 0..self.known_keys.len() as u32;
        let known: Vec<u32> = all.filter(|&k| self.knows_key(l, k)).collect();
        known.into_iter().map(|k| Fact::HasKey(to, k)).collect()
    }

    /// `x["k"]` where `"k" in x` holds: `x.k`.
    pub(super) fn known_key_index(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let prop = ast::Ident {
            name: self.constant_key(index)?,
            span: index.span,
        };
        self.known_key_member(object, &prop, want, span)
    }

    /// `x.key` where `"key" in x` holds ([`Self::object_key_fact`]): the member read as an `any`
    /// reads it, an `unknown`.
    pub(in crate::body) fn known_key_member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut || !self.key_known(object, &prop.name) {
            return None;
        }
        let defs = self.cx.any?;
        let unknown = self.cx.ty.intern(hir::TyKind::Dyn(defs.unknown, vec![]));
        let any = self.any_ty()?;
        let obj = self.expr(object, None, Want::Borrow);
        let (Ok(boxed) | Err(boxed)) = self.coerce_dynamic(obj, any, true);
        let (Ok(read) | Err(read)) = self.dynamic_get(boxed, &prop.name, want, span);
        let h = self.cast_dynamic(read, unknown);
        let h = self.narrowed_field(object, prop, h, want, None);
        Some(self.downcast_field(object, prop, h))
    }
}
