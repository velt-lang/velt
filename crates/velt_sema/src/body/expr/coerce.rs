//! Implicit conversions at typed positions (the only ones Velt has):
//! `T` → `T | null` (`WrapSome`), member → union, union → wider union and union → a type every
//! member converts to (`union_coerce`), literal type → its base (`literal_types`), string enum
//! → `string`, subclass → base class (`Upcast`), concrete type → interface value (`ToDyn`,
//! moves the value), `i8`..`i32`, `u8`..`u32` and `f32` → `number` (`expr::numbers`), `never`
//! → anything, and `Promise<T, E1>` → `Promise<T, E2>` when `E2` allows every error of `E1`
//! (`never` included: `Promise<T>` → `Promise<T, E>`; and `Promise<never, E1>` → `Promise<U, E2>`;
//! `Intrinsic::PromiseWiden`), `T | null` →
//! `U | null` when `T` converts to `U`, a fresh array or object to a wider one (`widen_fresh`),
//! an object type to one with some of its fields, or the same ones in another order
//! (`object_copy`), and a generic interface value to the same interface with `unknown` or `any`
//! type arguments (`iface_adapt`), and a `shared<T>` to the `T` it holds, read in place
//! (`frozen`).

use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Convert `h` to type `exp`, or report "mismatched types".
    pub fn coerce(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        self.literal_use_as(&h, exp);
        self.seed_any_rejection(&h, exp);
        match self.try_coerce(h, exp) {
            Ok(h) => h,
            Err(h) => match self
                .lazy_value_as(h, exp)
                .or_else(|h| self.native_handle_arg(h, exp))
            {
                Ok(h) => h,
                Err(h) => {
                    self.report_mismatch(exp, &h);
                    h
                }
            },
        }
    }

    /// Like [`coerce`](Self::coerce) without reporting; `Err` gives the expression back.
    pub fn try_coerce(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        match self
            .coerce_remembering(h, exp)
            .unwrap_or_else(|h| self.try_coerce_as_is(h, exp))
            .or_else(|h| self.literal_to(h, exp))
            .or_else(|h| self.by_mutable_form(h, exp))
        {
            Ok(h) => Ok(h),
            // An integer literal type, or a union of them, is a `number` too (#3747).
            Err(h) => self.int_literal_to(h, exp),
        }
    }

    fn try_coerce_as_is(&mut self, mut h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        // A function where a C function pointer is expected (`CFunction<F>`, #2187 step 5).
        if h.ty != exp {
            h = match self.c_function_value(h, exp) {
                Ok(c) => return Ok(c),
                Err(h) => h,
            };
        }
        // One function where a set of call signatures is expected.
        h = match self.function_as_overload_set(h, exp) {
            Ok(s) => return Ok(s),
            Err(h) => h,
        };
        // A set of call signatures as another, or as one function type.
        h = match self.set_as_fns(h, exp, false) {
            Ok(s) => return Ok(s),
            Err(h) => h,
        };
        // `K` (a constant holding a fresh symbol) where its `typeof K` is expected.
        h = self.unique_symbol_value(h, exp);
        // Nothing where a `T | void` is expected: `undefined` (#4986).
        h = match self.void_value_as_undefined(h, exp) {
            Ok(u) => return Ok(u),
            Err(h) => h,
        };
        // Read-only arrays first: a twin has its array's kind, which the rules below would take
        // as the same array (#3061).
        if h.ty != exp {
            use super::readonly_array_cast::ReadonlyCast as R;
            h = match self.readonly_array_value(h, exp) {
                R::Other(h) => h,
                R::Done(c) => return Ok(c),
                R::Refused(h) => return Err(h),
            };
            // One inside another type (`Promise<readonly T[]>`, `{ xs: readonly T[] }`).
            h = match self.readonly_nested_value(h, exp) {
                R::Other(h) => h,
                R::Done(c) => return Ok(c),
                R::Refused(h) => return Err(h),
            };
            // `T | void` is `T | undefined`, also inside function types (#4986): the value
            // converts as the one without them does, between the types without them.
            // A value that converts only as the marked type does (a `() => void` function
            // whose adapter gives `undefined` for a `T | void` result) converts below.
            if let Some(plain) = self.cx.ty.voids_apart(h.ty, exp) {
                h = match self.coerce_without_voids(h, plain, exp) {
                    Ok(c) => return Ok(c),
                    Err(h) => h,
                };
            }
        }
        // `{ p } | typeof K` where `{ p } | symbol` is expected: one layout once lowered.
        if self.cx.widens_unique(h.ty, exp) {
            return Ok(self.unique_retype(h, exp));
        }
        // A record is a view of itself with named members (`crate::index_signatures`).
        if self
            .cx
            .record_view(exp)
            .is_some_and(|(base, _)| base == h.ty)
        {
            h.ty = exp;
            return Ok(h);
        }
        let h = match self.record_to_view(h, exp) {
            Ok(r) => return Ok(r),
            Err(h) => h,
        };
        // A tuple where an `Iterable<T>` is expected.
        let h = match self.tuple_as_iterable(h, exp) {
            Ok(r) => return Ok(r),
            Err(h) => h,
        };
        // An instance of a class to a brand of it whose object part every instance has.
        let h = match self.instance_brand_target(exp) {
            Some(base) => match self.try_coerce(h, base) {
                Ok(mut c) => {
                    c.ty = exp;
                    return Ok(c);
                }
                Err(h) => h,
            },
            None => h,
        };
        if self.cx.brand_base(h.ty).is_none() {
            return self.try_coerce_value(h, exp);
        }
        // A brand as another of the same primitive whose object part it has.
        if self.brand_assignable(h.ty, exp, h.span) {
            let mut h = h;
            h.ty = exp;
            return Ok(h);
        }
        // A branded value converts as itself (`UserId` to `UserId | null`), else like its
        // primitive (a primitive never converts to a brand).
        match self.try_coerce_value(h, exp) {
            Ok(h) => Ok(h),
            Err(h) => {
                let brand = h.ty;
                let h = self.unbrand(h);
                self.try_coerce(h, exp).map_err(|mut h| {
                    h.ty = brand;
                    h
                })
            }
        }
    }

    pub(super) fn try_coerce_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.cx.is_generic_fn(h.ty) && matches!(self.cx.ty.kind(exp), TyKind::FnPtr { .. }) {
            return self.generic_as_fn(h, exp);
        }
        let h = match self.cx.is_generic_fn(h.ty) && self.cx.is_generic_fn(exp) {
            true => match self.generic_as_generic(h, exp) {
                Ok(g) => return Ok(g),
                Err(h) => h,
            },
            false => h,
        };
        let h = match self.string_bound_value(h, exp) {
            Ok(s) => return Ok(s),
            Err(h) => h,
        };
        let h = match self.primitive_bound_target(h, exp) {
            Ok(p) => return Ok(p),
            Err(h) => h,
        };
        let h = match self.union_bound_value(h, exp) {
            Ok(u) => return Ok(u),
            Err(h) => h,
        };
        let h = match (self.prim_bound_value(h, exp)).or_else(|h| self.iface_bound_value(h, exp)) {
            Ok(v) => return Ok(v),
            Err(h) => h,
        };
        let h = match self.record_view_value(h, exp) {
            Ok(r) => return Ok(r),
            Err(h) => h,
        };
        let fixed = matches!(self.cx.ty.kind(h.ty), TyKind::FnPtr { .. });
        let h = match fixed && self.cx.is_generic_fn(exp) {
            true => match self.fn_value_as_generic(h, exp) {
                Ok(g) => return Ok(g),
                Err(h) => h,
            },
            false => h,
        };
        let h = match self.fn_bound_as(h, exp) {
            Ok(f) if f.ty == exp || matches!(self.cx.ty.kind(exp), TyKind::FnPtr { .. }) => {
                return self.try_coerce_value(f, exp)
            }
            Ok(f) => match &f.kind {
                H::Upcast(inner) => (**inner).clone(),
                _ => f,
            },
            Err(h) => h,
        };
        let h = match self.generic_key_string(h, exp) {
            Ok(k) => return Ok(k),
            Err(h) => h,
        };
        // `T extends readonly number[]` where an array of the bound's elements is expected.
        let h = match self.array_bound_target(&h, exp) {
            true => match self.array_bound_value(h, true) {
                Ok(a) => return Ok(a),
                Err(h) => h,
            },
            false => h,
        };
        let h = match self.try_coerce_typed(h, exp) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        let h = match (self.class_bound_value(h, exp)).or_else(|h| self.exact_bound_value(h, exp)) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        self.coerce_as_written(h, exp, false)
            .or_else(|h| self.record_value_as(h, exp))
            .or_else(|h| {
                let span = h.span;
                self.assignable_view(h, exp, span)
            })
    }

    pub(super) fn try_coerce_typed(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        // A standard library integer where an integer type that holds it is expected.
        let h = match self.std_int_coerce(h, exp) {
            Ok(i) => return Ok(i),
            Err(h) => h,
        };
        let t = &self.cx.ty;
        if h.ty == exp
            || t.is_bottom(h.ty)
            || exp == t.error
            || (t.has_error(exp) && self.loosely_equal(exp, h.ty))
        {
            return Ok(h);
        }
        // Types equal but for their error-set variables (`throws::vars`).
        if self.cx.fn_sites.use_vars
            && (self.cx.unify_err_vars(h.ty, exp) || self.cx.unify_ctor_vars(h.ty, exp))
        {
            let mut h = h;
            h.ty = exp;
            return Ok(h);
        }
        // A promise stored into a `Promise<T>` site's variable (`throws::promise_vars`).
        if self.cx.store_into_promise_var(h.ty, exp) {
            let mut h = h;
            h.ty = exp;
            return Ok(h);
        }
        let h = match self.union_as_written(h, exp) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        // A frozen object where its fields could be written: an error once the program writes
        // one (`object_views::check_frozen`).
        if self.cx.unfreezes(h.ty, exp) {
            let frozen = crate::object_copies::Frozen {
                from: h.ty,
                to: exp,
                span: h.span,
                existing: false,
                place: None,
            };
            self.cx.object_copies.frozen.push(frozen);
        }
        // A `shared<T>` where a `T` is expected: the value inside, read (`frozen`, #36).
        if matches!(self.cx.ty.kind(h.ty), TyKind::Shared(t) if *t == exp) {
            let v = self.frozen_view(h, None);
            return match Self::is_frozen_view(&v) {
                true => Ok(v),
                false => Err(v),
            };
        }
        // A function with properties as its plain function type: its function (#921). When
        // that doesn't fit, the object itself is given back, so a union's other members (the
        // callable object type at other type arguments, #379) can still take it.
        if self.cx.is_callable_object(h.ty) && matches!(self.cx.ty.kind(exp), TyKind::FnPtr { .. })
        {
            return self.callable_coerced(h, exp);
        }
        // A function with properties as an object type with no call signature (`const o: O =
        // f` for `interface O { a: number }`): Velt would copy the properties into an object,
        // no longer the function, where TypeScript keeps the one value (`typeof o` is
        // "function", `o === f`). Refused rather than wrong (#2684; `callable_as_object`).
        if self.callable_as_object(h.ty, exp) {
            return Err(h);
        }
        // A function with properties as one whose call can't be made: the same object
        // (`never_call`).
        let h = match self.never_call_upcast(h, exp) {
            Ok(v) => return Ok(v),
            Err(h) => h,
        };
        if self.cx.dynamic(h.ty).is_some() || self.cx.dynamic(exp).is_some() {
            // The object a dynamic value holds, given where an object type is expected.
            let from_dynamic = self.cx.dynamic(h.ty).is_some();
            let out = self.coerce_dynamic(h, exp, self.adapting)?;
            if from_dynamic {
                self.note_given_fill(exp);
                self.note_given_view(&out);
            }
            return Ok(out);
        }
        // `Record<string, any>` as a `Record<string, unknown>` (or back), also in arrays,
        // nullables, maps and function types: the same value (`Ctx::same_but_any_unknown`).
        if self.cx.same_but_any_unknown(h.ty, exp) {
            self.cx.any_unknown_views = true;
            let span = h.span;
            return Ok(self.mk(H::Upcast(Box::new(h)), exp, span));
        }
        // Two forms of one anonymous object type (a generic shape at concrete arguments and the
        // written shape, crate::anon): the same values, so only the type changes.
        if self.cx.canon(h.ty) == self.cx.canon(exp) {
            let mut h = h;
            h.ty = exp;
            return Ok(h);
        }
        // `T & object` and `T` at a `T extends object` (crate::intersections).
        if self.same_under_bounds(h.ty, exp) {
            let mut h = h;
            h.ty = exp;
            return Ok(h);
        }
        // `Generator<T, E, N>` to `Generator<T, E>` or back: `N` only types `next(value)`,
        // and one side takes no value (the other never reads one).
        if self.cx.generator_next_differs(h.ty, exp) {
            let mut h = h;
            h.ty = exp;
            return Ok(h);
        }
        if self.widens_promise(h.ty, exp) || self.rejects_any_call(&h, exp) {
            let span = h.span;
            let call = H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::PromiseWiden),
                args: vec![h],
            };
            return Ok(self.mk(call, exp, span));
        }
        // A generator that throws nothing as one that throws: through a generator of that type.
        let h = match (self.promise_retype(h, exp)).or_else(|h| self.widen_generator(h, exp)) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        // A promise rejecting with error-set variables stored there: as written, the variables
        // assumed empty (`Ctx::promise_store_of_vars`).
        let h = match self.cx.promise_store_of_vars(h.ty, exp) {
            true => match self.coerce_as_written(h, exp, false) {
                Ok(h) => return Ok(h),
                Err(h) => h,
            },
            false => h,
        };
        // Stored into a `Promise<T>` written without an error type: the program is checked
        // again with this promise's errors written there (`throws::promise_sites`).
        if self.cx.seed_promise_site(h.ty, exp) {
            return Err(h);
        }
        if let Some(widens) = self.cx.fn_throws_differ(h.ty, exp) {
            if !widens {
                // Refused only for what typed proxies' traps throw: inside an adapter whose
                // trap errors end the process as uncaught (`proxy_trap_adapt`).
                if let Some(err) = self.trap_errors_only(h.ty, exp) {
                    return self.adapt_trap_uncaught(h, exp, err);
                }
                self.proxy_fn_refused(&h);
            }
            return match widens {
                true => self.adapt_fn(h, exp),
                false => Err(h),
            };
        }
        // A function that never returns (`() => { throw e; }`, typed `() => never`) as a
        // function of another result type (`() => void`, `() => number`), as `never` converts
        // to any type: wrapped, the wrapper typed by `exp` (its errors go where `exp`'s do).
        if let Some(void) = self.never_result_converts(h.ty, exp) {
            // As a function returning nothing it is the same function (it never returns): its
            // type changes, and its errors convert as any function value's do.
            if let Some(void) = void {
                let mut h = h;
                h.ty = void;
                return if void == exp {
                    Ok(h)
                } else {
                    self.try_coerce(h, exp)
                };
            }
            if !self.frameless() {
                return self.adapt_fn(h, exp);
            }
        }
        // The same for an `async` one (`Promise<never>`, an `async` arrow that always throws)
        // as a function of another promise (`[stopA]` as `Array<(s: string) => Promise<void>>`).
        if let Some(mid) = self
            .never_promise_fn(h.ty, exp)
            .filter(|_| !self.frameless())
        {
            // Its value first, its errors kept (`(s: string) => Promise<void, Error>`), then
            // that function as any whose errors the written type doesn't say.
            let h = self.adapt_fn(h, mid)?;
            return match mid == exp {
                true => Ok(h),
                false => self.try_coerce(h, exp),
            };
        }
        if self.converts_by_state(h.ty, exp) {
            return self.coerce_hidden_nothings(h, exp);
        }
        // `T | undefined` to `T | null` (or the reverse): TS2322, as in TypeScript; converting
        // would turn one nothing into the other (issue #930).
        if let (Some(found), Some(want)) = (self.cx.ty.nothing_of(h.ty), self.cx.ty.nothing_of(exp))
        {
            if !found.within(want) {
                return Err(h);
            }
        }
        // `undefined` alone (an option of `never`): always its nothing, which is `exp`'s.
        if let (Some(n), Some(_)) = (self.cx.ty.nothing_of(h.ty), self.cx.ty.nothing_of(exp)) {
            if self.cx.ty.core(h.ty) == Some(self.cx.ty.never) {
                if n == Nothing::Both {
                    return Ok(self.nothings_as(h, exp));
                }
                let span = h.span;
                let value = self.nothing_value(n, exp, span);
                if matches!(h.kind, H::Lit(_)) {
                    return Ok(value);
                }
                let kind = hir::StmtKind::Expr(h);
                let block = hir::Block {
                    stmts: vec![hir::Stmt { kind, span }],
                    value: Some(Box::new(value)),
                    span,
                };
                return Ok(self.mk(H::Block(block), exp, span));
            }
        }
        // Into a `T | null | undefined` (an option of a `T | null`): a `T | null` is its
        // payload, a `T | undefined` moves its nothing (hir_encodings.md "Undefined").
        if self.is_three_state(exp) && !self.is_three_state(h.ty) {
            match self.cx.ty.nothing_of(h.ty) {
                Some(Nothing::Undefined) => {
                    let core = self.cx.ty.core(exp).expect("ICE: option without a payload");
                    let undef = self.cx.ty.option_of(core, Nothing::Undefined);
                    let h = self.try_coerce(h, undef)?;
                    return Ok(self.undefined_to_three_state(h, exp));
                }
                Some(_) => {
                    let mid = self
                        .cx
                        .ty
                        .opt_payload(exp)
                        .expect("ICE: option without a payload");
                    let span = h.span;
                    let h = self.try_coerce(h, mid)?;
                    return Ok(self.mk(H::WrapSome(Box::new(h)), exp, span));
                }
                None => {}
            }
        }
        if self.adapting && super::iface_adapt::has_member(self.cx, h.ty, exp) {
            return self.union_as_member(h, exp);
        }
        if let Some(inner) = self.cx.ty.opt_payload(exp) {
            if self.cx.ty.opt_payload(h.ty).is_some()
                && (self.cx.union_def(inner).is_some() || !self.cx.same_layout(h.ty, exp))
            {
                // A `U | null` local narrowed to some members of `U` (`typeof x !== "number"`)
                // converts as the narrowed union: the other variants are unreachable.
                let members = self.typed_variants(&h);
                return self.option_to_option_narrowed(h, exp, members);
            }
            if self.cx.ty.opt_payload(h.ty).is_none() {
                let span = h.span;
                let inner_h = self.try_coerce(h, inner)?;
                return Ok(self.mk(H::WrapSome(Box::new(inner_h)), exp, span));
            }
        }
        if self.cx.union_def(exp).is_some() {
            return self.coerce_to_union(h, exp);
        }
        if self.cx.lit_value(exp).is_some() {
            // Only the same literal converts to a literal type (checked above).
            return Err(h);
        }
        if let Some(v) = self.cx.lit_value(h.ty) {
            let original = h.clone();
            let b = self.lit_to_base(h, &v);
            return if b.ty == exp {
                Ok(b)
            } else {
                // The literal-typed value back, so `try_coerce` can try it as a `number` (#3747).
                self.try_coerce(b, exp).map_err(|_| original)
            };
        }
        if self.cx.union_def(h.ty).is_some() {
            return self.union_to_common(h, exp);
        }
        if self.cx.enum_base(h.ty) == Some(exp) {
            return Ok(self.enum_as_base(h));
        }
        if self.cx.same_layout(h.ty, exp) {
            // Object types that differ only in `readonly`, or containers of a base and its
            // extension (`collect::extended_layouts`, also `Map`s): the same object, seen through
            // the other type (`crate::readonly` makes them one type before lowering).
            let span = h.span;
            return Ok(self.mk(H::Upcast(Box::new(h)), exp, span));
        }
        let h = match self.as_rejecting(h, exp) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        if self.cx.class_of(exp).is_some() && self.cx.class_of(h.ty).is_some() {
            return self.upcast(h, exp).or_else(|h| self.widen_fresh(h, exp));
        }
        if let TyKind::Dyn(iface, args) = self.cx.ty.kind(exp).clone() {
            return self.dyn_value(h, exp, iface, &args);
        }
        // `i8`..`i32`, `u8`..`u32`, `f32`, `f16` and `bf16` are numbers too (exactly).
        if exp == self.cx.ty.f64 && self.exact_in_number(h.ty) {
            return Ok(self.int_to_float(h, exp));
        }
        // An `f16` or `bf16` is an `f32` too, exactly (#2049); never the other way round.
        if matches!(self.cx.ty.kind(exp), TyKind::Float(hir::FloatTy::F32))
            && self.cx.ty.is_storage_float(h.ty)
        {
            let span = h.span;
            return Ok(self.mk(H::Cast(Box::new(h)), exp, span));
        }
        if self.adapting
            && matches!(self.cx.ty.kind(h.ty), TyKind::FnPtr { .. })
            && matches!(self.cx.ty.kind(exp), TyKind::FnPtr { .. })
        {
            return self.adapt_fn(h, exp);
        }
        if self.adapting
            && matches!(self.cx.ty.kind(h.ty), TyKind::Array(_))
            && matches!(self.cx.ty.kind(exp), TyKind::Array(_))
        {
            return self.adapt_array(h, exp);
        }
        if self.adapting
            && matches!(self.cx.ty.kind(h.ty), TyKind::Promise(..))
            && matches!(self.cx.ty.kind(exp), TyKind::Promise(..))
        {
            return self.adapt_promise(h, exp);
        }
        if self.drops_void_params(h.ty, exp) {
            // `(value: void) => void` where `() => void` is expected (a `Promise<void>`'s
            // `resolve` stored in a `() => void`): TypeScript lets a trailing `void`
            // parameter be left out, so a wrapper calls it without the argument. Not a hide
            // (`crate::fn_hiding`): a `void` parameter holds nothing Velt keeps, whatever it is
            // passed.
            return self.adapt_fn(h, exp);
        }
        let h = match self.deferred_convert(h, exp) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        let h = match self.iface_as_object(h, exp) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        let h = match self.copy_object(h, exp) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        // `(v: any) => …` as a `(x: number) => void`: wrapped, converting each argument.
        self.widen_fresh(h, exp)
            .or_else(|h| self.widened_params(h, exp))
    }

    /// Types equal up to `Error` components (an expected type with unknown parts).
    fn loosely_equal(&self, exp: TyId, found: TyId) -> bool {
        let (a, b) = (self.cx.ty.kind(exp).clone(), self.cx.ty.kind(found).clone());
        match (a, b) {
            (TyKind::Error, _) => true,
            (TyKind::Array(x), TyKind::Array(y)) | (TyKind::Option(x, _), TyKind::Option(y, _)) => {
                self.loosely_equal(x, y)
            }
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) | (TyKind::Dyn(d, xs), TyKind::Dyn(e, ys)) => {
                d == e
                    && xs.len() == ys.len()
                    && xs.iter().zip(&ys).all(|(x, y)| self.loosely_equal(*x, *y))
            }
            (
                TyKind::FnPtr {
                    params: p,
                    ret: r,
                    throws: t,
                    rest: rest_a,
                },
                TyKind::FnPtr {
                    params: q,
                    ret: s,
                    throws: u,
                    rest: rest_b,
                },
            ) => {
                p.len() == q.len()
                    && rest_a == rest_b
                    && p.iter().zip(&q).all(|(x, y)| self.loosely_equal(*x, *y))
                    && self.loosely_equal(r, s)
                    && self.loosely_equal(t, u)
            }
            (TyKind::Promise(x, e), TyKind::Promise(y, f)) => {
                self.loosely_equal(x, y) && self.loosely_equal(e, f)
            }
            (x, y) => x == y,
        }
    }

    /// `Promise<T, E1>` → `Promise<T, E2>`: the same `T` (the wrapper copies the value as it is),
    /// or a `Promise<never, E1>`, which gives no value, as any `Promise<U, E2>` (`E2` may be
    /// `never` too); and `E2` allows every error `E1` can reject with (an unrelated error type is
    /// still a mismatch).
    pub(super) fn widens_promise(&mut self, from: TyId, to: TyId) -> bool {
        let (&TyKind::Promise(x, e), &TyKind::Promise(y, f)) =
            (self.cx.ty.kind(from), self.cx.ty.kind(to))
        else {
            return false;
        };
        // A `Promise<never, E>` (`Promise.resolve().then(() => { throw e; })`) never gives a
        // value, so it is a promise of any value type, as in TypeScript (#3644).
        let value = x == y || self.cx.ty.is_bottom(x);
        value && (e != f || x != y) && self.cx.error_outside(Some(f), Some(e)).is_none()
    }

    fn dyn_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        iface: hir::DefId,
        args: &[TyId],
    ) -> Result<hir::Expr, hir::Expr> {
        if self.reject_ptr_dynamic(&h, exp) {
            return Ok(self.error_expr(h.span));
        }
        // `I<A>` where `I<unknown>` is expected: wrapped (`iface_adapt`).
        if let TyKind::Dyn(have, from) = self.cx.ty.kind(h.ty).clone() {
            if have == iface && self.cx.dynamic(h.ty).is_none() {
                return self.adapt_iface(h, exp, iface, &from, args);
            }
            // An interface value where an interface whose members it has is expected (a part
            // of an intersection, a `Pick` of it, an interface it extends): the same object
            // (`crate::synth_ifaces`).
            // (Not a generic function type's: a generic closure's table holds no other tables.)
            if self.cx.dynamic(h.ty).is_none()
                && self.cx.dynamic(exp).is_none()
                && !self.cx.is_generic_fn(exp)
                && self.cx.iface_upcast((have, &from), (iface, args))
            {
                let mut h = h;
                self.force_move(&mut h);
                self.cx.generic_called.upcasts.insert((have, iface));
                let span = h.span;
                return Ok(self.mk(H::Upcast(Box::new(h)), exp, span));
            }
        }
        let Some((index, iargs, imp_ty)) = self.cx.find_impl(h.ty, iface) else {
            return self.object_as_iface(h, exp, iface, args);
        };
        let exact = matches!(h.kind, H::New { .. });
        if !exact && self.check_generic_override_dyn(h.ty, iface, h.span) {
            return Ok(self.error_expr(h.span));
        }
        // Arguments that differ only in their error-set variables are one (`throws::vars`).
        if iargs != args && !self.cx.unify_err_var_lists(&iargs, args) {
            // A value implementing `I<A>`: an `I<A>` first, then adapted.
            if !self.iface_adapts(iface, &iargs, args) {
                return Err(h);
            }
            let mid = self.cx.ty.intern(TyKind::Dyn(iface, iargs.clone()));
            let h = self.dyn_value(h, mid, iface, &iargs)?;
            return self.adapt_iface(h, exp, iface, &iargs, args);
        }
        let mut h = if imp_ty != h.ty {
            self.upcast(h, imp_ty)?
        } else {
            h
        };
        self.force_move(&mut h);
        let span = h.span;
        Ok(self.mk(
            H::ToDyn {
                expr: Box::new(h),
                impl_index: index,
            },
            exp,
            span,
        ))
    }

    /// Is `h` the result of a standard library function or method (`Channel.receive`)?
    pub(crate) fn std_result(&self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Call {
                callee: Callee::Def(d, _),
                ..
            } => self
                .cx
                .try_fn(*d)
                .is_some_and(|fi| self.cx.scopes[fi.module].is_std),
            H::Call {
                callee: Callee::Intrinsic(_),
                ..
            } => true,
            H::Block(b) => b.value.as_deref().is_some_and(|v| self.std_result(v)),
            H::Await(x) => self.std_result(x),
            _ => false,
        }
    }

    /// Is `found` acceptable where `expected` is required (without conversion)?
    pub fn compatible(&self, expected: TyId, found: TyId) -> bool {
        expected == found || self.cx.ty.is_bottom(found) || expected == self.cx.ty.error
    }
}

impl FnCx<'_, '_> {
    /// Is `from` a function type returning `never` with the parameters of function type `to`,
    /// which returns something else? `Some(Some(f))` when `to` returns nothing: `f` is `from`
    /// returning nothing (with the errors of `from`).
    fn never_result_converts(&mut self, from: TyId, to: TyId) -> Option<Option<TyId>> {
        let (
            TyKind::FnPtr {
                params: fp,
                ret: fr,
                rest: fx,
                ..
            },
            TyKind::FnPtr {
                params: tp,
                ret: tr,
                rest: tx,
                ..
            },
        ) = (self.cx.ty.kind(from), self.cx.ty.kind(to))
        else {
            return None;
        };
        if fp != tp || fx != tx || *fr != self.cx.ty.never || tr == fr {
            return None;
        }
        let (params, rest, ret) = (fp.clone(), *fx, *tr);
        let TyKind::FnPtr { throws, .. } = *self.cx.ty.kind(from) else {
            return None;
        };
        if ret != self.cx.ty.unit {
            return Some(None);
        }
        let void = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        });
        Some(Some(void))
    }

    /// Is function type `from` function type `to` with trailing `void` parameters added?
    fn drops_void_params(&self, from: TyId, to: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params: fp,
                ret: fr,
                throws: ft,
                rest: false,
            },
            TyKind::FnPtr {
                params: tp,
                ret: tr,
                throws: tt,
                rest: false,
            },
        ) = (self.cx.ty.kind(from), self.cx.ty.kind(to))
        else {
            return false;
        };
        fp.len() > tp.len()
            && fp[..tp.len()] == tp[..]
            && fp[tp.len()..].iter().all(|&p| p == self.cx.ty.unit)
            && fr == tr
            && (ft == tt || *ft == self.cx.ty.never)
    }
}
