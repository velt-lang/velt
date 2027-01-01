//! Conversions to and from `any` / `unknown` (crate::any; hir_encodings.md "any and
//! unknown"). Every value converts to either (`ToDyn` with `Program::any_impl`, after
//! unpacking `T | null`, unions and literal types, so the box holds one concrete type). An
//! `any` converts to every type, checked at run time (`Intrinsic::AnyTo`); an `unknown` only
//! to `any`, or with `as T`.

use velt_common::{Diagnostic, Span};

use super::union_coerce::outer_mode;
use crate::any::Dynamic;
use crate::body::places::{is_place, seen_place, set_place_mode};
use crate::body::{FnCx, LocalKind};
use crate::hir::{
    self, ExprKind as H, Intrinsic, LocalId, Nothing, PatKind as P, TyId, TyKind, UseMode,
};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// Does a value of the dynamic type `from` convert to the dynamic type `to`? Every one converts
/// to `any` and `unknown`, an `any` and a `Function` to `object`, an `any` to `Function`; the
/// others only with `as` (`checked`), as in TypeScript. They share one representation.
fn dynamic_converts(from: Dynamic, to: Dynamic, checked: bool) -> bool {
    checked
        || from == to
        || matches!(
            (from, to),
            (_, Dynamic::Any | Dynamic::Unknown)
                | (Dynamic::Any, _)
                | (Dynamic::Function, Dynamic::Object)
        )
}

impl FnCx<'_, '_> {
    /// `h` converted to `exp`, one of them `any` or `unknown`. `checked_from_unknown`: an
    /// `unknown` may convert to a typed value (`as T`).
    pub(crate) fn coerce_dynamic(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        checked_from_unknown: bool,
    ) -> Result<hir::Expr, hir::Expr> {
        let to = self.cx.dynamic(exp);
        let from = self.cx.dynamic(h.ty);
        // A value seen through a callable object type whose call can't be made (`never_call`).
        let mut h = h;
        if to.is_some() && from.is_none() && !self.never_call_boxing(&mut h, exp) {
            return Ok(self.error_expr(h.span));
        }
        // A C pointer has no dynamic form (#3094): none converts to one, and none comes from one.
        if to.is_some() && from.is_none() && self.reject_ptr_dynamic(&h, exp) {
            return Ok(self.error_expr(h.span));
        }
        if from.is_some() && to.is_none() && self.reject_ptr_from_dynamic(&h, exp) {
            return Ok(self.error_expr(h.span));
        }
        if from.is_some() && exp == self.cx.ty.never {
            return Ok(self.dynamic_to_never(h));
        }
        // Into an `f16`/`bf16`: not yet (#2049), implicitly or with `as` (`any_as_storage`).
        if from.is_some() && self.cx.ty.is_storage_float(exp) {
            return Ok(self.any_as_storage(exp, h.span));
        }
        // `typeof K` (a `unique symbol`): a symbol that is `K`.
        if let (Some(_), Some(d)) = (from, self.unique_symbol_of(exp)) {
            let symbol = self.cx.ty.intern(TyKind::Symbol);
            let v = self.coerce_dynamic(h, symbol, checked_from_unknown)?;
            return Ok(self.checked_unique(v, d, exp));
        }
        // The types by position of `readonly [X, ...T[]]` would not be checked (`array_rest.rs`).
        if from.is_some() != to.is_some() && self.reject_array_rest_dynamic(&h, exp) {
            return Ok(self.error_expr(h.span));
        }
        // An `any` (`unknown`, `object`) as a record of `unknown` values is a view of its object,
        // as one of `any` values is (record_view_cast.rs): lowering sees `Record<string, any>`.
        // Not in std, whose conversions make no views (velt_vir lower/record_view.rs).
        if from.is_some() && to.is_none() && !self.cx.scopes[self.module].is_std {
            if self.record_of_unknown(exp) {
                self.cx.any_unknown_views = true;
            }
            // A record a write through which may reach an object (`Write::view`).
            if self.record_of_strings(exp) {
                self.cx.object_copies.dynamic_records = true;
            }
            self.cx.note_record_view(exp);
        }
        if from.is_none() && to.is_some() && !self.cx.scopes[self.module].is_std {
            self.cx.fn_sites.record_views.hold(h.ty);
        }
        match (from, to) {
            (None, None) => Err(h),
            (None, Some(d)) if !self.takes_static(d, h.ty) => Err(h),
            // A lock's value is read only under its lock, and what `any` holds is read (printed,
            // compared, written as JSON) without it; a class's `#` fields are never read so.
            // A typed proxy holds none of its fields.
            (None, Some(d)) if !self.typed_proxy_branch && self.cx.holds_visible_lock(h.ty) => {
                let (tn, to) = (self.cx.display(h.ty), d.name());
                self.cx.error(
                    velt_common::Diagnostic::error(
                        format!("cannot convert a `{tn}` to `{to}`: it holds a lock"),
                        h.span,
                    )
                    .with_note("its value is read only under its lock (`with`, `read`), and an `any` value is read without it: convert what a callback returns instead"),
                );
                Ok(self.error_expr(h.span))
            }
            (None, Some(d)) => self.box_value_dynamic(h, exp, d),
            (Some(f), Some(t)) if !dynamic_converts(f, t, checked_from_unknown) => Err(h),
            (Some(Dynamic::Any), _) | (Some(_), Some(_)) => Ok(self.unbox_dynamic(h, exp)),
            (Some(_), None) if self.takes_dynamic_whole(exp, h.ty) => {
                Ok(self.unbox_dynamic(h, exp))
            }
            (Some(_), None) if self.dynamic_option(exp) => self.dynamic_to_dynamic_option(h, exp),
            // An `object` where a `Record<string, any>` is expected, as TypeScript allows: the
            // record views the object it holds, as `as Record<string, any>` makes it (#3055).
            (Some(Dynamic::Object), None) if self.string_any_record(exp) => {
                Ok(self.unbox_dynamic(h, exp))
            }
            (Some(_), None) if !checked_from_unknown => Err(h),
            (Some(_), None) => Ok(self.unbox_dynamic(h, exp)),
        }
    }

    /// Is `t` a `Record<string, any>` (a value of which TypeScript lets any `object` be)? Not
    /// one with named members, which an `object` need not have.
    pub(super) fn string_any_record(&self, t: TyId) -> bool {
        self.cx.record_view(t).is_none()
            && self.record_args(t).is_some_and(|(k, v)| {
                k == self.cx.ty.str_ && self.cx.dynamic(v) == Some(Dynamic::Any)
            })
    }

    /// An `any` / `unknown` where a `never` is expected (also a `bigint` where velt/math's
    /// `BigInt` isn't loaded, #1088): no value converts.
    fn dynamic_to_never(&mut self, h: hir::Expr) -> hir::Expr {
        // A parameter declared `never`, held as an `any` (never_params.rs).
        let h = match self.pass_never_param(h) {
            Ok(kept) => return kept,
            Err(h) => h,
        };
        // `reject(e)` of a promise without a written error type: checked again with what it takes,
        // which drops this report (`throws::promise_sites`).
        let never = self.cx.ty.never;
        (self.cx).storing_at(h.span, |cx| cx.seed_reject(h.ty, never));
        let f = self.cx.display(h.ty);
        let mut d = Diagnostic::error(format!("an `{f}` value cannot be a `never`"), h.span)
            .with_note("no value has type `never`");
        if self.cx.ty.bigint_named {
            d = d.with_note(crate::types::BIGINT_NEVER_NOTE);
        }
        self.cx.error(d);
        self.error_expr(h.span)
    }

    /// Does the dynamic type `d` take a value of the static type `t`? `object` takes
    /// non-primitive types (a type parameter through its bound, `T extends object`), `Function`
    /// function types; `any` and `unknown` take every type.
    pub(super) fn dynamic_takes_static(&mut self, d: Dynamic, t: TyId) -> bool {
        let Some(defs) = self.cx.any else {
            return false;
        };
        let iface = match d {
            Dynamic::Any | Dynamic::Unknown => return true,
            Dynamic::Object => defs.object,
            Dynamic::Function => defs.function,
        };
        if let TyKind::Param(_) = self.cx.ty.kind(t) {
            let b = crate::defs::Bound {
                iface,
                args: vec![],
            };
            let bounds = self.bounds.clone();
            return self.cx.satisfies(t, &b, &bounds);
        }
        // `T & object` (or `T & …` at a `T extends object`) holds objects at every instance.
        if d == Dynamic::Object {
            if let TyKind::Op(crate::hir::TyOp::Intersect, _) = self.cx.ty.kind(t) {
                let objects = self.object_params();
                if self.cx.holds_objects(t, &objects) {
                    return true;
                }
            }
        }
        self.cx.dynamic_takes(iface, t).unwrap_or(false)
    }

    /// `h as object` for an `h` whose type is a type parameter without an `object` bound, or
    /// one or `null` (sigx's `toRaw<T>`, issue #926): lowering unpacks the instantiation (a
    /// `T | null`, a union) at run time, and a primitive is a `TypeError` there. `Err` when `h`
    /// is no such value or `exp` is not `object`.
    pub(crate) fn param_as_object(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.cx.dynamic(exp) != Some(Dynamic::Object) {
            return Err(h);
        }
        let inner = self.cx.ty.opt_payload(h.ty).unwrap_or(h.ty);
        if !matches!(self.cx.ty.kind(inner), TyKind::Param(_)) {
            return Err(h);
        }
        self.box_dynamic(h, exp)
    }

    /// The key of a weak operation (`WeakMap.set` / `get` / `has` / `delete`, `WeakSet`'s,
    /// `new WeakRef`) converted to its parameter `exp` (issue #926). A variable stays its own:
    /// the conversion to `object` takes a share of it, so the key (a fresh `WeakRef`'s target)
    /// lives to the end of the variable's scope, as a typed key does. An `any` enters `object`
    /// unchecked: a primitive reaches the operation, which finds nothing or throws
    /// JavaScript's `TypeError` (velt_vir `weak_object.rs`).
    pub(crate) fn weak_key_coerce(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        // An interface value as a weak key or target: lowering reads the `any` table its
        // interface tables keep (velt_vir `weak_object.rs`), so the program has the `any` impl,
        // whether or not something else made it.
        let core = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        if matches!(self.cx.ty.kind(core), TyKind::Dyn(..)) && self.cx.dynamic(core).is_none() {
            self.cx.any_impl();
        }
        if self.cx.dynamic(exp) != Some(Dynamic::Object) {
            return self.coerce(h, exp);
        }
        match self.cx.dynamic(h.ty) {
            Some(Dynamic::Any) => {
                let Some(imp) = self.cx.any_impl() else {
                    return self.coerce(h, exp);
                };
                let mut h = self.share_if_place(h);
                self.force_move(&mut h);
                let span = h.span;
                self.mk(
                    H::ToDyn {
                        expr: Box::new(h),
                        impl_index: imp,
                    },
                    exp,
                    span,
                )
            }
            Some(_) => self.coerce(h, exp),
            None => {
                let h = self.share_place(h);
                self.coerce(h, exp)
            }
        }
    }

    /// A typed variable (a place) passed for a borrowed `object` parameter (issue #926): a
    /// share of it, so the variable lives to the end of its scope as it does when passed to a
    /// typed parameter (a `WeakRef` made from the parameter keeps its target).
    pub(crate) fn object_arg_coerce(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        if self.cx.dynamic(exp) != Some(Dynamic::Object) || self.cx.dynamic(h.ty).is_some() {
            return self.coerce(h, exp);
        }
        let h = self.share_place(h);
        self.coerce(h, exp)
    }

    pub(super) fn share_place(&mut self, mut h: hir::Expr) -> hir::Expr {
        if is_place(&h) {
            set_place_mode(&mut h, UseMode::Borrow);
            let (ty, span) = (h.ty, h.span);
            h = self.intrinsic(Intrinsic::Share, vec![h], ty, span);
        }
        h
    }

    /// A typed value boxed as `exp` (`any` or `unknown`).
    pub(super) fn box_dynamic(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let span = h.span;
        // The payload of an `Error | null` is the value that was thrown, as an `Error` is (#7066).
        let h = match self.thrown_inside(h, exp) {
            Ok(v) => return Ok(v),
            Err(h) => h,
        };
        // Already dynamic (the payload of an `any | null`): the same value, never a box in a
        // box.
        if self.cx.dynamic(h.ty).is_some() {
            let mut h = h;
            if is_place(&h) && outer_mode(&h) == Some(UseMode::Borrow) {
                // A borrowed payload: a share of it.
                let ty = h.ty;
                h = self.intrinsic(Intrinsic::Share, vec![h], ty, span);
            } else {
                self.force_move(&mut h);
            }
            return Ok(if h.ty == exp {
                h
            } else {
                self.unbox_dynamic(h, exp)
            });
        }
        if let Some(v) = self.cx.lit_value(h.ty) {
            let b = self.lit_to_base(h, &v);
            return self.box_dynamic(b, exp);
        }
        if self.cx.union_def(h.ty).is_some() {
            return self.union_to_common(h, exp);
        }
        if let Some(def) = self.plain_enum(h.ty) {
            return Ok(self.enum_to_dynamic(h, def, exp));
        }
        // The literal `null` / `undefined` of a nullable type (`[T | null]`'s element): JavaScript's.
        if let (H::Lit(hir::Lit::Null), Some(n)) = (&h.kind, self.cx.ty.nothing_of(h.ty)) {
            let n = match n {
                Nothing::Both => Nothing::Undefined,
                n => n,
            };
            if self.cx.dynamic_nothing_ty(n) != h.ty {
                return Ok(self.dynamic_nothing(n, exp, span));
            }
        }
        if let Some(payload) = self.cx.ty.opt_payload(h.ty) {
            if !matches!(h.kind, H::Lit(hir::Lit::Null)) {
                // A `T | null | undefined`'s own nothing is `undefined` (its payload is the
                // `T | null`, boxed in turn).
                let nothing = match self.cx.ty.nothing_of(h.ty) {
                    Some(Nothing::Both) => Nothing::Undefined,
                    n => n.unwrap_or(Nothing::Null),
                };
                if payload == self.cx.ty.never {
                    // Of type `undefined` or `null` (`getU()` returning `undefined`).
                    return Ok(self.then_nothing(h, nothing, exp));
                }
                return self.option_to_dynamic(h, payload, exp, nothing);
            }
        }
        match self.cx.ty.kind(h.ty) {
            // A `void` value (a call of a function returning nothing) is `undefined`.
            TyKind::Unit => return Ok(self.then_nothing(h, Nothing::Undefined, exp)),
            // A type parameter bound by `object` / `Function` holds no `null` and no primitive
            // to unpack (issue #926); lowering boxes the instantiation's value. Into `any` or
            // `unknown`, lowering unpacks an instantiation that is an option, a union or a
            // literal type (issue #1241).
            TyKind::Param(_) => {}
            TyKind::Never | TyKind::Error => return Err(h),
            // A promise is boxed as it is; an `await` of the `any` awaits it (#924).
            _ => {}
        }
        let Some(imp) = self.cx.any_impl() else {
            return Err(h);
        };
        self.cx.note_dyn_object_source_in(h.ty, self.body_def);
        if !self.cx.scopes[self.module].is_std {
            self.cx.note_any_held(h.ty);
            self.cx.note_own_source(h.ty);
            self.note_held_text(h.ty);
            self.cx.note_empty_held(h.ty);
        }
        let mut h = h;
        self.force_move(&mut h);
        Ok(self.mk(
            H::ToDyn {
                expr: Box::new(h),
                impl_index: imp,
            },
            exp,
            span,
        ))
    }

    /// `{ h; <the dynamic nothing n> }`: `h` evaluated, then `n` as an `exp`.
    fn then_nothing(&mut self, h: hir::Expr, n: Nothing, exp: TyId) -> hir::Expr {
        let span = h.span;
        let none = self.dynamic_nothing(n, exp, span);
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(h),
                span,
            }],
            value: Some(Box::new(none)),
            span,
        };
        self.mk(H::Block(block), exp, span)
    }

    /// `h` as an `any` (`unknown`) when it is an `any | null` (`unknown | null`): the value,
    /// or the dynamic `null` / `undefined` for the nothing (TypeScript has no `any | null`).
    /// An `object | undefined` stays itself: a plain `object` takes no nothing (#2144).
    pub(crate) fn collapse_dynamic_option(&mut self, h: hir::Expr) -> hir::Expr {
        self.collapse_option(h, false)
    }

    /// `h` as an `object` holding its nothing when it is an `object | null` (or `| undefined`):
    /// what a type assertion of it converts (`o as Point`, `o as object`), since TypeScript
    /// keeps the value as it is.
    pub(crate) fn collapse_object_option(&mut self, h: hir::Expr) -> hir::Expr {
        self.collapse_option(h, true)
    }

    fn collapse_option(&mut self, mut h: hir::Expr, objects: bool) -> hir::Expr {
        let Some(payload) = self.cx.ty.opt_payload(h.ty) else {
            return h;
        };
        let d = self.cx.dynamic(payload);
        if d.is_none() || (d == Some(Dynamic::Object)) != objects {
            return h;
        }
        // A Velt-only standard library result that is `null` when absent (`Channel.receive` of
        // a closed channel) is `undefined` in an `any`, as JavaScript's "nothing there" is.
        let nothing = if self.std_result(&h) {
            Nothing::Undefined
        } else {
            self.cx.ty.nothing_of(h.ty).unwrap_or(Nothing::Null)
        };
        if is_place(&h) {
            // A field or variable keeps its value: the result is a share of it.
            set_place_mode(&mut h, UseMode::Borrow);
        }
        match self.option_to_dynamic(h, payload, payload, nothing) {
            Ok(h) | Err(h) => h,
        }
    }

    /// `s ?? rhs` on an `any` / `unknown` `s`: `rhs` (boxed) when `s` holds `null` or
    /// `undefined`, else `s`.
    pub(crate) fn dynamic_nullish(
        &mut self,
        s: hir::Expr,
        rhs: &velt_syntax::ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let dty = s.ty;
        let init = self.share_if_place(s);
        let tmp = self.new_local("<nullish>", dty, false, span, LocalKind::Temp);
        let read = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
        let nil = self.dynamic_null_compare(read, "null", false, true, span);
        let d = self.expr(rhs, Some(dty), crate::body::Want::Move);
        let d = self.coerce(d, dty);
        let value = self.mk(H::Local(tmp, UseMode::Move), dty, span);
        let kind = H::If {
            cond: Box::new(nil),
            then: Box::new(d),
            els: Box::new(value),
        };
        let result = self.mk(kind, dty, span);
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: tmp,
                    init: Some(init),
                },
                span,
            }],
            value: Some(Box::new(result)),
            span,
        };
        self.mk(H::Block(block), dty, span)
    }

    /// `null` or `undefined` as a dynamic value of type `exp`.
    pub(crate) fn dynamic_nothing(&mut self, n: Nothing, exp: TyId, span: Span) -> hir::Expr {
        let t = self.cx.dynamic_nothing_ty(n);
        let null = self.mk(H::Lit(hir::Lit::Null), t, span);
        match self.box_dynamic(null, exp) {
            Ok(h) | Err(h) => h,
        }
    }

    /// `T | null` boxed: its payload, or the dynamic `null` / `undefined`.
    fn option_to_dynamic(
        &mut self,
        h: hir::Expr,
        payload: TyId,
        exp: TyId,
        nothing: Nothing,
    ) -> Result<hir::Expr, hir::Expr> {
        let span = h.span;
        // `undefined` (or `null`) alone as a type, an option of `never`: always its nothing
        // (a value typed `undefined` passed to an `any` parameter).
        if payload == self.cx.ty.never {
            let none = self.dynamic_nothing(nothing, exp, span);
            let block = hir::Block {
                stmts: vec![hir::Stmt {
                    kind: hir::StmtKind::Expr(h),
                    span,
                }],
                value: Some(Box::new(none)),
                span,
            };
            return Ok(self.mk(H::Block(block), exp, span));
        }
        let h = self.share_module_const(h);
        let consume = !seen_place(&h) || outer_mode(&h) == Some(UseMode::Move);
        let mode = if self.cx.is_copy(payload) {
            UseMode::Copy
        } else if consume {
            UseMode::Move
        } else {
            UseMode::Borrow
        };
        let b = self.new_local("<some>", payload, false, span, LocalKind::Bind);
        let value = self.mk(H::Local(b, mode), payload, span);
        let boxed = self.box_dynamic(value, exp)?;
        let none = self.dynamic_nothing(nothing, exp, span);
        let bind = hir::Pat {
            kind: P::Binding(b, mode),
            ty: payload,
            span,
        };
        let arms = vec![
            hir::Arm {
                pat: hir::Pat {
                    kind: P::Some(Box::new(bind)),
                    ty: h.ty,
                    span,
                },
                guard: None,
                body: boxed,
            },
            hir::Arm {
                pat: hir::Pat {
                    kind: P::None,
                    ty: h.ty,
                    span,
                },
                guard: None,
                body: none,
            },
        ];
        let m = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(m, exp, span))
    }

    /// `h as target` on a dynamic `h`: checked at run time.
    pub(crate) fn cast_dynamic(&mut self, h: hir::Expr, target: TyId) -> hir::Expr {
        match self.coerce_dynamic(h, target, true) {
            Ok(h) | Err(h) => h,
        }
    }

    /// A dynamic value as `exp`: checked at run time (`Intrinsic::AnyTo`).
    pub(super) fn unbox_dynamic(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        let span = h.span;
        let h = match self.dynamic_as_error(h, exp) {
            Ok(e) => return e,
            Err(h) => h,
        };
        self.overload_any.unboxed.push(span);
        // `Partial<I>` of an interface with methods: the value would be copied into a new
        // object, where JavaScript keeps the one value (`utility_partial.rs`).
        if let Some(iface) = self.cx.partial_target(exp).filter(|_| !self.literal_view) {
            let f = self.cx.display(h.ty);
            let d = self.cx.partial_limit_error(&f, exp, iface, span);
            self.cx.error(d);
            return self.error_expr(span);
        }
        self.note_cast_fault();
        self.note_any_as_param(&h, exp);
        // A union on the way that no test tells apart, where every value would throw
        // (any_nested_unions.rs).
        self.note_nested_unions(exp, span);
        // An array of another element type becomes a view, which reads the array through `any`
        // (array_view_cast.rs).
        self.note_array_view_target(exp);
        // So does a tuple of other element types (tuple_view_cast.rs).
        self.note_tuple_view_target(exp);
        let members = match self.cx.union_members(exp) {
            Some(ms) => Some(ms),
            None if self.cx.lit_value(exp).is_some() => Some(vec![exp]),
            None => None,
        };
        // The promises it holds may reject with anything (#5937): before a union is taken apart.
        if !self.cx.scopes[self.module].is_std {
            self.cx.seed_held_promises(exp, false);
        }
        if let Some(members) = members {
            // Before the union is taken apart: the generator types are the ones written.
            self.note_generator_views(exp, span);
            // Not in a union with a float member, which holds the number.
            let keep = self.f.keep_ints && (self.integer_or_null(exp) || self.one_list(&members));
            let outer = std::mem::replace(&mut self.f.keep_ints, keep);
            let v = self.dynamic_to_members(h, exp, members);
            self.f.keep_ints = outer;
            return v;
        }
        if let Some(def) = self.plain_enum(exp) {
            return self.dynamic_to_enum(h, def, exp);
        }
        if let (Some(payload), Some(core)) =
            (self.cx.ty.opt_payload(exp), self.present_payload(exp))
        {
            if self.cx.union_def(core).is_some()
                || self.cx.lit_value(core).is_some()
                || self.plain_enum(core).is_some()
                || matches!(self.cx.ty.kind(core), TyKind::FnPtr { .. })
                || self.takes_any_thrown(core)
            {
                return self.dynamic_to_optional(h, exp, payload);
            }
        }
        // A function: called through `any`, whatever types it was made with (dynamic_as_fn).
        let mut h = h;
        if let TyKind::FnPtr { params, .. } = self.cx.ty.kind(exp).clone() {
            match self.dynamic_as_fn(h, exp, params.len()) {
                Ok(g) => return g,
                Err(back) => h = back,
            }
            // One that differs in what it throws alone is taken (dynamic_same_fn.rs).
            if !self.cx.has_type_params(exp) {
                self.cx.note_fn_view(exp, self.module, span);
            }
        }
        // A generator a function held as `any` returned (dynamic_generator.rs).
        let h = match self.dynamic_generator(h, exp) {
            Ok(g) => return g,
            Err(back) => back,
        };
        // A promise it holds may reject with anything (#5489).
        let user = !self.cx.scopes[self.module].is_std;
        self.cx.seed_any_promise(exp, user);
        self.note_generator_views(exp, span);
        self.note_dynamic_iface(exp, span);
        self.note_object_fill(exp);
        self.note_fn_views(exp, span);
        self.cx.note_dyn_object_target(exp);
        let h = self.share_if_place(h);
        let h = self.any_to_kept(h, exp, span);
        self.note_list_view(&h);
        h
    }

    /// `AnyTo` the type `t` of the owned `h`: where a number is kept or stops (`Frame::keep_ints`)
    /// and `t` is an integer type, or one that may hold integers inside, with the literal `true`.
    pub(super) fn any_to_kept(&mut self, h: hir::Expr, t: TyId, span: Span) -> hir::Expr {
        let mut args = vec![h];
        if self.f.keep_ints && (self.integer_or_null(t) || self.one_list(&[t])) {
            let b = self.cx.ty.bool_;
            args.push(self.mk(H::Lit(hir::Lit::Bool(true)), b, span));
        }
        self.intrinsic(Intrinsic::AnyTo, args, t, span)
    }

    /// Is one of `members` an array, a tuple or a record (or-null), and none of them a number?
    /// Its numbers are kept too, or stop where a read reaches them (velt_vir lower/any_kept.rs).
    fn one_list(&mut self, members: &[TyId]) -> bool {
        let mut lists = 0;
        for &m in members {
            let m = self.cx.ty.opt_payload(m).unwrap_or(m);
            match self.cx.ty.kind(m) {
                TyKind::Array(_) | TyKind::Tuple(_) => lists += 1,
                TyKind::Adt(_, args) if args.len() == 2 => lists += 1,
                TyKind::Int(_) | TyKind::Float(_) => return false,
                _ => {}
            }
        }
        lists == 1
    }

    /// Is `t` an integer type, a union a number becomes an integer in (`i32 | string`), or
    /// one of these or-null?
    fn integer_or_null(&mut self, t: TyId) -> bool {
        let t = self.cx.ty.opt_payload(t).unwrap_or(t);
        let int = |s: &Self, t: TyId| matches!(s.cx.ty.kind(t), TyKind::Int(_));
        let float = |s: &Self, t: TyId| matches!(s.cx.ty.kind(t), TyKind::Float(_));
        let members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        members.iter().any(|m| int(self, *m)) && !members.iter().any(|m| float(self, *m))
    }

    /// A variable keeps its value: a conversion out of it takes a share of it, reading the
    /// variable (which stays owned and is dropped with its scope).
    pub(crate) fn share_if_place(&mut self, mut h: hir::Expr) -> hir::Expr {
        if !is_place(&h) {
            return h;
        }
        let (ty, span) = (h.ty, h.span);
        set_place_mode(&mut h, UseMode::Borrow);
        self.intrinsic(Intrinsic::Share, vec![h], ty, span)
    }

    /// The test that the dynamic value in `tmp` (type `dty`) holds a `m`, and the value as `m`.
    pub(super) fn member_test(
        &mut self,
        tmp: LocalId,
        dty: TyId,
        m: TyId,
        span: Span,
    ) -> Option<(hir::Expr, hir::Expr)> {
        let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
        let owned = self.intrinsic(Intrinsic::Share, vec![x.clone()], dty, span);
        self.member_test_on(x, owned, m, span)
    }

    /// The test that the dynamic value `x` holds a `m`, and `owned` (the same value, owned) as
    /// `m`.
    pub(in crate::body) fn member_test_on(
        &mut self,
        x: hir::Expr,
        owned: hir::Expr,
        m: TyId,
        span: Span,
    ) -> Option<(hir::Expr, hir::Expr)> {
        let b = self.cx.ty.bool_;
        let dty = x.ty;
        let read = |_: &mut Self| x.clone();
        if let Some(v) = self.cx.lit_value(m) {
            let base = self.base_lit_expr(&v, span);
            let any = self.any_ty()?;
            let boxed = self.coerce(base, any);
            let x = read(self);
            let test = self.intrinsic(Intrinsic::AnyStrictEq, vec![x, boxed], b, span);
            return Some((test, self.lit_const(m, span)));
        }
        let test = match self.cx.ty.kind(m) {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Str | TyKind::Bool | TyKind::Symbol => {
                let tag = self.cx.typeof_tag(m);
                let str_ = self.cx.ty.str_;
                let x = read(self);
                let t = self.intrinsic(Intrinsic::AnyTypeof, vec![x], str_, span);
                let want = self.str_lit(tag, span);
                let kind = H::Binary {
                    op: hir::BinOp::Eq,
                    lhs: Box::new(t),
                    rhs: Box::new(want),
                };
                self.mk(kind, b, span)
            }
            // The one array member (`JSXChild[]` in `VNode | string | JSXChild[]`, see
            // `dynamic_to_members`): `Array.isArray`.
            TyKind::Array(_) => {
                let x = read(self);
                if self.uses_proxy() && !self.cx.scopes[self.module].is_std {
                    hooks::any_is_array_proxy(ty::Any::of(x)).emit(self, b, span)
                } else {
                    self.intrinsic(Intrinsic::AnyIsArray, vec![x], b, span)
                }
            }
            TyKind::FnPtr { rest: false, .. } => return self.fn_member_test(x, owned, m, span),
            // An overload set: any function, converted to it (`dynamic_as_set`).
            _ if self.cx.is_overload_set(m) => {
                self.note_fn_views(m, span);
                let str_ = self.cx.ty.str_;
                let x = read(self);
                let t = self.intrinsic(Intrinsic::AnyTypeof, vec![x], str_, span);
                let kind = H::Binary {
                    op: hir::BinOp::Eq,
                    lhs: Box::new(t),
                    rhs: Box::new(self.str_lit("function", span)),
                };
                self.mk(kind, b, span)
            }
            // The promise member: the value's table is a promise's (#924).
            TyKind::Promise(..) => {
                let x = read(self);
                self.intrinsic(Intrinsic::AnyIsPromise, vec![x], b, span)
            }
            _ if self.cx.class_of(m).is_none() => {
                let x = read(self);
                self.struct_test(x, m, span)?
            }
            _ => {
                let (class, _) = self.cx.class_of(m)?;
                let arms = vec![
                    hir::Arm {
                        pat: self.pat(P::InstanceOf(class), dty, span),
                        guard: None,
                        body: self.mk(H::Lit(hir::Lit::Bool(true)), b, span),
                    },
                    hir::Arm {
                        pat: self.pat(P::Wildcard, dty, span),
                        guard: None,
                        body: self.mk(H::Lit(hir::Lit::Bool(false)), b, span),
                    },
                ];
                let kind = H::Match {
                    scrutinee: Box::new(read(self)),
                    arms,
                };
                self.mk(kind, b, span)
            }
        };
        let value = self.any_to_kept(owned, m, span);
        Some((test, value))
    }

    /// The error for an `unknown` used where a typed value is needed.
    pub(crate) fn unknown_use_error(&mut self, span: Span) {
        self.cx.error(
            Diagnostic::error("an `unknown` value must be narrowed before use", span)
                .with_note("test it with `typeof`, `instanceof` or `=== null` first, or convert it with `as T` (checked at run time)"),
        );
    }
}
