//! The "mismatched types" report of a value that does not convert to the type expected
//! (`coerce.rs`), with the notes that say why: a nullable value, a brand, a class instance
//! where a data type is expected, optional fields, an interface the value does not implement.

use velt_common::{Diagnostic, Span};

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    pub fn report_mismatch(&mut self, expected: TyId, found: &hir::Expr) {
        self.note_f32_mismatch(expected, found.ty);
        // `reject(v)` of a promise without a written error type, a union with a `Promise<T>`
        // member or a closure's `return`: the program is checked again with what was stored
        // there, which drops this report (`throws::promise_sites`).
        // What they add to sites is stored there by this value (`throws::store_origins`).
        let before = self.cx.fn_sites.added;
        self.cx.note_wrapper_refused(found.ty);
        self.cx.storing_at(found.span, |cx| {
            cx.seed_reject(found.ty, expected);
            cx.seed_reject_fn(found.ty, expected);
            cx.seed_promise_site(found.ty, expected);
            cx.seed_source_sites(found.ty, expected);
            cx.seed_returned_fn(found.ty, expected);
        });
        // A function value whose errors take a `ReferenceError` of a `const` read before its
        // declaration: checked again with those reads stopping the program instead
        // (`throws::tdz_stops`), which drops this report when that was the cause. Not when the
        // value's errors were added to the site it is stored into (`fn_throws_differ`): the next
        // check takes them there, and a `catch` around a call through the site takes the
        // `ReferenceError`, as in JavaScript.
        // A typed sort's comparator whose type throws `any`, or such a `ReferenceError`: checked
        // again, sorting as an `any[]`'s (`in_place_chain.rs`), which drops this report; the
        // reads keep throwing, to a `catch` around the sort (#4505).
        if self.any_sort_mismatch(found) {
            return;
        }
        // Nor when something was added just now: the next check says whether that was the cause.
        let seeded =
            self.cx.fn_sites.fn_value_seeded == Some(found.ty) || self.cx.fn_sites.added != before;
        // (With one error type for all, no value fails to convert for what it throws.)
        let types = crate::throws::common::common().types;
        if self.cx.holds_fn(found.ty) && !seeded && !types {
            let decls = match self.tdz_thrown.is_empty() {
                false => self.tdz_thrown.clone(),
                true => self.cx.fn_sites.tdz_thrown.clone(),
            };
            self.cx.seed_tdz_stops(&decls);
        }
        if self.cx.dynamic(found.ty) == Some(crate::any::Dynamic::Unknown) {
            return self.unknown_use_error(found.span);
        }
        // A `[X, ...A]` value where an array (`unknown[]`) or another type is expected (#943).
        if self.cx.has_tuple_rest(found.ty) {
            if self.tuple_rest_array_error(found, expected) {
                return;
            }
            let what = format!("using it where `{}` is expected", self.cx.display(expected));
            if self.refuse_tuple_rest(found.ty, &what, found.span) {
                return;
            }
        }
        self.cx.ask_literals(expected, found.ty, found.span);
        self.cx.ask_defaults(expected, found.ty);
        if self.array_rest_error(expected, found) {
            return;
        }
        // A read-only array where a mutable one is expected (#3061): TypeScript's TS4104 (also
        // the elaboration of its TS2322 and TS2345). Before the widening report, which says
        // TypeScript allows a conversion it refuses here.
        let core = self.cx.ty.core(expected).unwrap_or(expected);
        let mutable = matches!(self.cx.ty.kind(core), TyKind::Array(_))
            && !self.cx.ty.is_readonly_array(core);
        let top = self.cx.ty.is_readonly_array(found.ty) && mutable;
        // Or one inside (`{ xs: readonly T[] }` where `{ xs: T[] }` is expected).
        let nested = !top
            && self.cx.ty.has_readonly_arrays()
            && self.cx.erased_alike_but_errors(found.ty, expected)
            && !self.cx.readonly_widens(found.ty, expected, true, 0)
            && self.cx.readonly_widens(expected, found.ty, true, 0);
        if top || nested {
            let (s, d) = (self.cx.display(found.ty), self.cx.display(expected));
            self.cx.error(
                velt_common::Diagnostic::error(
                    match top {
                        true => format!("the type `{s}` is 'readonly' and cannot be assigned to the mutable type `{d}` (TypeScript's TS4104)"),
                        false => format!("the type `{s}` cannot be assigned to `{d}`: a 'readonly' array in it would be a mutable one (TypeScript's TS4104)"),
                    },
                    found.span,
                )
                .with_note("code could change the array through the mutable type; copy it (`[...xs]`) to get an array you may change"),
            );
            return;
        }
        // A pointer to another C type (#3094): never converted implicitly, and says how.
        let from = self.cx.ty.core(found.ty).unwrap_or(found.ty);
        if matches!(self.cx.ty.kind(from), TyKind::Ptr(_)) {
            if let Some(d) =
                crate::collect::c_sig::ptr_conversion(self.cx, from, expected, found.span)
            {
                return self.cx.error(d);
            }
        }
        if self.shared_widening_error(expected, found) || self.tuple_shared_error(expected, found) {
            return;
        }
        if self.callable_as_object(found.ty, expected) {
            let (s, d) = (self.cx.display(found.ty), self.cx.display(expected));
            self.cx.error(
                velt_common::Diagnostic::error(
                    format!("a function with properties (`{s}`) can't convert to `{d}`, which has no call signature"),
                    found.span,
                )
                .with_note("the value would be a copy of the properties, no longer the function: `typeof` would say \"object\" and `===` would fail, where JavaScript keeps the one value (#2684)")
                .with_note(format!("give `{d}` a call signature (`(): R;`), or pass an object literal of the properties")),
            );
            return;
        }
        let undefined = |t: TyId| self.cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined());
        if undefined(found.ty)
            && !undefined(expected)
            && (self.json_chain_error(expected, found)
                || self.optional_slot_error(found.span, true))
        {
            return;
        }
        if self.partial_conversion_error(expected, found.ty, found.span) {
            return;
        }
        // Which member an array would be isn't kept (`crate::array_rest`).
        if !self.cx.array_rests_union(found.ty) && self.cx.array_rests_union(expected) {
            let advice = "give the value one member's type first (a `const` annotated with that tuple type), then use the `const`";
            return self
                .cx
                .array_rests_union_error("converting to", expected, advice, found.span);
        }
        let e = self.cx.display(expected);
        let f = self.cx.display(found.ty);
        if self.throws_where_none_may(expected, found, &e, &f) {
            return;
        }
        let note = match self.field_throws_note(expected, found.ty) {
            Some(n) => Some(n),
            None => self.error_class_note(expected, found.ty),
        };
        if let Some(note) = note {
            self.cx.error(
                Diagnostic::error("mismatched types", found.span)
                    .with_note(format!("expected {e}, found {f}"))
                    .with_note(note),
            );
            return;
        }
        if let (Some(have), Some(want)) = (
            self.cx.ty.nothing_of(found.ty),
            self.cx.ty.nothing_of(expected),
        ) {
            if !have.within(want) {
                // The nothing `want` lacks: on a `T | null | undefined` the other one.
                let missing = match (have, want) {
                    (Nothing::Both, Nothing::Null) => Nothing::Undefined,
                    (Nothing::Both, Nothing::Undefined) => Nothing::Null,
                    (h, _) => h,
                };
                let (x, y) = (missing.word(), want.word());
                self.cx.error(
                    Diagnostic::error(
                        format!("type `{f}` is not assignable to type `{e}` (TypeScript's TS2322)"),
                        found.span,
                    )
                    .with_note(format!(
                        "`{x}` is not `{y}`; convert it with `?? {y}`, or change the type"
                    )),
                );
                return;
            }
        }
        let mut d = Diagnostic::error("mismatched types", found.span)
            .with_note(format!("expected {e}, found {f}"));
        // What their functions throw, which a function type written without `throws` doesn't
        // print (both types may print alike).
        if let Some(note) = self.error_sets_note(found.ty, expected) {
            d = d.with_note(note);
        }
        if self.cx.ty.is_float(expected) && matches!(found.kind, H::Lit(hir::Lit::Int(_))) {
            d = d.with_note(
                "integer literals are not floats; write it with a decimal point, e.g. `1.0`",
            );
        }
        match self
            .float_division_note(found)
            .filter(|_| self.cx.ty.is_int(expected))
        {
            Some(note) => d = d.with_note(note),
            None => {
                if let Some(note) = self.number_expr_note(expected, found) {
                    d = d.with_note(note);
                }
            }
        }
        d = self.gpu_number_note(expected, found, d);
        d = self.gpu_struct_note(expected, found, d);
        if self.numbers_for_bytes(expected, found.ty) {
            d = d.with_note(
                "a `number[]` is not a byte array (`u8[]`): `Uint8Array.from(xs)` converts its numbers to bytes as JavaScript does (256 is 0, -1 is 255), or declare the array `u8[]`",
            );
        }
        if let Some(note) = self.null_element_note(expected, found) {
            d = d.with_note(note);
        }
        if let Some(note) = self.narrowing_note(found.ty) {
            d = d.with_note(note);
        }
        if let Some(note) = self.signature_part_note(expected, found.ty) {
            d = d.with_note(note);
        }
        if self.cx.names_itself(expected) && self.cx.holds_itself(found.ty) {
            d = d.with_note("a value of a type that names itself is used as another such type only when the two are equal but for their names: converting it to a wider one would convert what its functions return again at every call, which is not supported yet");
        }
        if let Some(note) = self.shared_fields_note(expected, found.ty) {
            d = d.with_note(note);
        }
        if let Some(note) = self.packs_absent_note(expected, found.ty) {
            d = d.with_note(note);
        }
        if matches!(self.cx.ty.kind(found.ty), TyKind::Shared(t) if *t == expected) {
            d = d.with_note(self.unreadable_shared_note(found.ty));
        }
        if self.cx.is_generic_fn(expected) && self.cx.is_generic_fn(found.ty) {
            d = d.with_note("its function was checked at the type parameters' bounds of its own type arguments; as a value at other type arguments, whose bounds differ, it is not supported yet (#943)");
        } else if self.cx.is_generic_fn(expected) {
            d = d.with_note(super::generic_conversions::fixed_note(&e, &f));
        } else if let Some(name) = self.bound_only_iface(expected) {
            d = d.with_note(format!(
                "`{name}` is only a bound for type parameters (`T extends {name}`): no value has it as its type"
            ));
        } else if let TyKind::Dyn(..) = self.cx.ty.kind(expected) {
            d = match (
                self.adapt_refusal(expected, found.ty),
                self.extends_note(expected, found.ty),
            ) {
                (Some(why), _) => d.with_note(format!(
                    "`{f}` converts to `{e}` through a wrapper that checks each call's arguments, but {why}"
                )),
                (None, Some(note)) => d.with_note(note),
                (None, None) => d.with_note(format!("`{f}` does not declare `implements {e}`")),
            };
            if let Some(note) = self.other_args_note(expected, found.ty) {
                d = d.with_note(note);
            }
        }
        if let Some(base) = self.cx.brand_base(expected) {
            let b = self.cx.display(base);
            let from = match self.cx.brand_base(found.ty) {
                Some(_) => format!("`{}`, another brand,", self.cx.display(found.ty)),
                None => format!("a plain `{b}`"),
            };
            d = d.with_note(format!(
                "`{e}` is a branded `{b}`: {from} does not convert to it; brand a value with `x as {e}`"
            ));
        }
        if let Some(note) = self.cx.wider_base_note(expected, found.ty) {
            d = d.with_note(note);
        }
        if let Some(note) = self.class_to_data_note(expected, found) {
            d = d.with_note(format!("`{e}` has only fields, so it is a data type, like `type {e} = {{ … }}`: a class instance is shared by reference and is not one"))
                .with_note(note);
        }
        if let Some(note) = self.cx.object_part_note(expected, found.ty) {
            d = d.with_note(note);
        }
        if self.only_optional_differs(expected, found.ty) {
            d = d.with_note(
                "an optional field (`a?: T`) may be absent, so it is not a `T | undefined` field: the two object types differ in which fields may be left out; copy the value to convert it: `{ ...x }`",
            );
        } else if e == f && self.is_anon(expected) && self.is_anon(found.ty) {
            // Instances are canonical (crate::anon), except a generic union whose members are
            // themselves unions or nullable: `U | string` at `U = i64 | bool` keeps its own
            // variants (#350).
            d = d.with_note(
                "the two object types look the same but a field's union type was built differently (a generic union instantiated with a union or nullable member is not the written union yet); write the union type the same way in both",
            );
        }
        if self.cx.settled_mismatch(expected, found.ty) {
            self.cx.settle(&d);
        }
        self.cx.error(d);
    }

    /// For a class instance where a field-only interface's object type is expected: how to build
    /// one from the instance (copying is explicit, so later writes to the instance are not
    /// silently lost).
    fn class_to_data_note(&mut self, expected: TyId, found: &hir::Expr) -> Option<String> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(expected).clone() else {
            return None;
        };
        self.cx.field_only_of.get(&d)?;
        self.cx.class_of(found.ty)?;
        let src = match &found.kind {
            H::Local(l, _) => self.f.locals[l.0 as usize].name.clone(),
            _ => "x".into(),
        };
        let fields: Vec<String> = self
            .cx
            .adt(d)?
            .fields
            .iter()
            .map(|f| format!("{0}: {src}.{0}", f.name))
            .collect();
        let e = self.cx.display(expected);
        Some(format!(
            "build one from it: `{{ {} }}`, or give `{e}` a method to make it an interface classes implement",
            fields.join(", ")
        ))
    }

    /// Is `found` a `number[]` where a union expected takes both a byte array and std's buffer
    /// views (`string | u8[] | ViewBytes`, as `Buffer.from` takes)? Then `Uint8Array.from(xs)`
    /// is an argument it takes; a union of the program's own with a `u8[]` gets no such note.
    fn numbers_for_bytes(&mut self, expected: TyId, found: TyId) -> bool {
        const VIEW_BYTES: &str = velt_common::std_item!(lang_bytes_view_bytes, "ViewBytes");
        if !matches!(self.cx.ty.kind(found), TyKind::Array(e) if *e == self.cx.ty.f64) {
            return false;
        }
        let Some(members) = self.cx.union_members(expected) else {
            return false;
        };
        let bytes = members.iter().any(|&m| {
            matches!(self.cx.ty.kind(m), TyKind::Array(e)
                if matches!(self.cx.ty.kind(*e), TyKind::Int(crate::hir::IntTy::U8)))
        });
        bytes
            && members.iter().any(|&m| {
                (self.cx.class_of(m).and_then(|(d, _)| self.cx.adt(d)))
                    .is_some_and(|a| a.qual_name == VIEW_BYTES)
            })
    }

    /// For a value of type `from` refused as a `to`: the first place where a function in them
    /// throws (or its promise rejects with) other errors, with both sets.
    /// Error-set variables (`site_vars`) that both stand for the same set (`never` and `never`)
    /// are different types but no difference: only a pair that prints differently is one.
    fn error_sets_note(&mut self, from: TyId, to: TyId) -> Option<String> {
        let mut shown = None;
        for (f, have, want) in self.cx.error_set_differences(from, to) {
            let [have, want] = [have, want].map(|t| match t {
                Some(t) => format!("throws `{}`", self.cx.display(t)),
                None => "throws nothing".to_string(),
            });
            if have != want {
                shown = Some((f, have, want));
                break;
            }
        }
        let (f, have, want) = shown?;
        let ft = self.cx.display(f);
        Some(format!(
            "they differ in what a function in them throws: the `{ft}` found {have}, the one expected {want} (a function type written without `throws` throws what is stored into it)"
        ))
    }

    /// Is `t` an anonymous object type (`{ v: number }`, a generic alias's instance)?
    fn is_anon(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Adt(d, _)
            if self.cx.adt(*d).is_some_and(|a| a.kind == crate::hir::AdtKind::Anon))
    }

    /// `a` and `b` are anonymous object types with the same field names and read types that
    /// differ only in which fields are optional (`{ a?: T }` and `{ a: T | null }`).
    fn only_optional_differs(&mut self, a: TyId, b: TyId) -> bool {
        let (TyKind::Adt(da, aa), TyKind::Adt(db, ab)) =
            (self.cx.ty.kind(a).clone(), self.cx.ty.kind(b).clone())
        else {
            return false;
        };
        if !self.cx.same_anon_shape(da, db) {
            return false;
        }
        let fa: Vec<TyId> = self.cx.anon_field_tys(da);
        let fb: Vec<TyId> = self.cx.anon_field_tys(db);
        let fa: Vec<TyId> = fa.iter().map(|t| self.cx.subst(*t, &aa)).collect();
        let fb: Vec<TyId> = fb.iter().map(|t| self.cx.subst(*t, &ab)).collect();
        let opt = |cx: &crate::ctx::Ctx, d| {
            cx.adt(d)
                .map(|x| x.fields.iter().map(|f| f.optional).collect::<Vec<_>>())
        };
        fa == fb && opt(self.cx, da) != opt(self.cx, db)
    }

    /// Is `from` a function with properties (a callable object type) and `to` an object type
    /// without a call signature (an anonymous object type or an interface of fields), to which
    /// it would convert as a copy of its properties, losing the function (#2684)?
    pub(crate) fn callable_as_object(&self, from: TyId, to: TyId) -> bool {
        let crate::hir::TyKind::Adt(d, _) = *self.cx.ty.kind(to) else {
            return false;
        };
        let object = self.cx.field_only_of.contains_key(&d)
            || self
                .cx
                .adt(d)
                .is_some_and(|a| a.kind == crate::hir::AdtKind::Anon);
        object && self.cx.is_callable_object(from) && !self.cx.is_callable_object(to)
    }

    /// `I` (or a class implementing it) where `Partial<I>` is expected (`Ctx::partial_source`),
    /// reported as the limit it is. `true` when reported.
    pub(super) fn partial_conversion_error(
        &mut self,
        expected: TyId,
        found: TyId,
        span: Span,
    ) -> bool {
        let Some(iface) = self.cx.partial_source(expected, found) else {
            return false;
        };
        // The check starts over with this interface's `Partial` as an interface.
        if let TyKind::Dyn(i, _) = *self.cx.ty.kind(iface) {
            if let Some(i) = self.cx.iface(i).map(|i| i.span) {
                crate::field_inference::note_partial(self.cx, i, span);
            }
        }
        let f = self.cx.display(found);
        let d = self.cx.partial_limit_error(&f, expected, iface, span);
        self.cx.error(d);
        true
    }
}
