//! Aggregate values: array and tuple literals, struct literals (`P { .. }` and `{ .. }` typed by
//! context), anonymous objects (synthesized `AdtKind::Anon` defs, one per shape), `new C(..)`.
//!
//! Struct literal fields are emitted in declaration order (omitted fields take their default;
//! an omitted `T | null` field of an anonymous object type is `null`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::mixed_array::first_typed_elem;
use super::setters::synth;
use crate::anon::ShapeField;
use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::defs::FieldInfo;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    pub(crate) fn array_lit(
        &mut self,
        elems: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let exp = self.array_expected(exp);
        let exp = exp.map(|t| self.nested_member(elems, t).unwrap_or(t));
        self.beside_f32s(&[], |s| s.array_lit_in(elems, exp, span))
    }

    /// The type an array literal is checked against when `exp` is expected.
    pub(super) fn array_expected(&mut self, exp: Option<TyId>) -> Option<TyId> {
        let exp = self.hint(exp);
        // A union expected (`string | i64[]`): its one array or tuple member types the literal.
        exp.map(|t| {
            self.union_member(t, |s, m| {
                s.cx.ty.array_elem(m).is_some() || matches!(s.cx.ty.kind(m), TyKind::Tuple(_))
            })
            .unwrap_or(t)
        })
    }

    /// [`Self::array_lit`] against `exp` from [`Self::array_expected`].
    pub(super) fn array_lit_in(
        &mut self,
        elems: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if let Some(TyKind::Tuple(ts)) = exp.map(|t| self.cx.ty.kind(t).clone()) {
            return self.tuple_lit(elems, &ts, exp.expect("ICE: tuple"), span);
        }
        if let Some(h) = exp.and_then(|t| self.array_rest_lit(elems, t, span)) {
            return h;
        }
        match exp.and_then(|t| self.tuple_rest_elems(t, elems, span)) {
            Some(Ok(ts)) => {
                let ty = self.cx.ty.intern(TyKind::Tuple(ts.clone()));
                return self.tuple_lit(elems, &ts, ty, span);
            }
            Some(Err(h)) => return h,
            None => {}
        }
        // `const d: any = [null, "s"]`, written through later.
        let written = exp.filter(|&t| self.written_literal(t, elems, span));
        let raw_elem = written.or_else(|| exp.and_then(|t| self.literal_elem(t, elems)));
        let exp_elem = raw_elem.filter(|t| !self.cx.ty.has_error(*t));
        // A tuple element type that is only partly known (`[K, V][]` while inferring `K` and
        // `V`) still says the elements are tuples: the first one is checked against it. So does a
        // tuple with a spread still being inferred (`[string, ...A][]`, `type_level.open_rest`).
        let tuple_shape = raw_elem.filter(|t| {
            matches!(self.cx.ty.kind(*t), TyKind::Tuple(_))
                || self.cx.tuple_rest_parts(*t).is_some()
        });
        // A function type unknown only in what it throws (from a generic callee's expected
        // result) still types the parameters of an arrow element.
        let first_hint = tuple_shape.or_else(|| raw_elem.and_then(|t| self.error_types_unknown(t)));
        if elems
            .iter()
            .any(|e| matches!(e.kind, ast::ExprKind::Spread(_)))
        {
            return self.spread_array(elems, exp_elem, span);
        }
        if elems.is_empty() {
            // Nothing says what it holds (`JSON.stringify([])`, `[].length`): `never[]`, as in TS.
            let e = exp_elem.unwrap_or_else(|| self.empty_literal_elem(exp));
            let ty = self.cx.ty.array(e);
            return self.mk(H::ArrayLit(vec![]), ty, span);
        }
        let expected = (raw_elem, tuple_shape, first_hint);
        if exp_elem.is_none() {
            if let Some(h) = self.differing_objects(elems, exp, expected, span) {
                return h;
            }
        }
        self.array_lit_typed(elems, expected, span)
    }

    /// An array literal without spreads, that isn't empty, against the element type expected (in
    /// part), the tuple it says each element is, and the type it gives the first one.
    pub(super) fn array_lit_typed(
        &mut self,
        elems: &[ast::Expr],
        (raw_elem, tuple_shape, first_hint): (Option<TyId>, Option<TyId>, Option<TyId>),
        span: Span,
    ) -> hir::Expr {
        let exp_elem = raw_elem.filter(|t| !self.cx.ty.has_error(*t));
        let mut out: Vec<Option<hir::Expr>> = elems.iter().map(|_| None).collect();
        let elem = match exp_elem {
            Some(e) => e,
            None => {
                if let Some(t) = self.all_nothings_ty(elems) {
                    return self.nothings_array(elems, t, span);
                }
                // `["ltr" as const, "rtl" as const]` as a `("ltr" | "rtl")[]` (`kept_elems`).
                if let Some(t) = self.kept_elems(elems, &mut out, span) {
                    return self.kept_array(elems, out, t, span);
                }
                let first = first_typed_elem(elems);
                // A literal that the expected element type still being inferred has as a member
                // of its own (`[false]` for `(T | false)[]`) is that member, so it fixes no type
                // parameter, as in TypeScript.
                let member = raw_elem.and_then(|r| self.literal_member(r, &elems[first]));
                let h = match out[first].take() {
                    Some(h) => h,
                    None => self.expr(&elems[first], member.or(first_hint), Want::Move),
                };
                // `[c.kind, "x"]` is a `string[]`: literal types widen for inference.
                let t = match member {
                    Some(m) if h.ty == m => m,
                    _ => self.cx.widened(h.ty),
                };
                // What the others take their type from (`number_reads`).
                self.f32_beside.extend(self.f32_places(&h));
                out[first] = Some(h);
                // `[1, null]` is a `(number | null)[]`.
                self.with_literal_nothings(elems, t)
            }
        };
        // `[x, y]` with `x: A` (narrowed) and `y: A | null`: an `(A | null)[]`, as in TS.
        let elem = match exp_elem {
            None => {
                let elem = self.number_beside_f32(elems, &mut out, elem, span);
                self.nullable_elem(elems, &mut out, elem)
            }
            Some(_) => elem,
        };
        let elem = match exp_elem {
            // `[undefined, 1]`: the elements' union (`number | undefined`), as in TypeScript.
            None if self.cx.ty.core(elem) == Some(self.cx.ty.never) => {
                let mut tys = vec![];
                for (i, e) in elems.iter().enumerate() {
                    if out[i].is_none() {
                        out[i] = Some(self.expr(e, None, Want::Move));
                    }
                    let t = out[i].as_ref().map_or(elem, |h| self.cx.widened(h.ty));
                    tys.push(t);
                }
                self.cx.union_of(&tys, false, span)
            }
            // Promises join first, a class holding them too (`[new Box(p), new Box(q)]`); a
            // class's elements that don't join find their common base.
            None if self.promise_elems(elem) => {
                match self.common_rejection(elems, &mut out, elem, tuple_shape) {
                    Some(j) => j,
                    None if self.cx.class_of(elem).is_some() => {
                        self.common_base(elems, &mut out, elem)
                    }
                    None => elem,
                }
            }
            None if self.cx.class_of(elem).is_some() => self.common_base(elems, &mut out, elem),
            None if self.promise_fn(elem) => self.common_fn_rejection(elems, &mut out, elem),
            None if self.never_result_fn(elem) => self.never_fn_elem(elems, &mut out, elem),
            None if self.is_fn_elem(elem) => self.common_fn_rejection(elems, &mut out, elem),
            None if self.fn_container(elem) => self.common_fn_container(elems, &mut out, elem),
            _ => elem,
        };
        if exp_elem.is_none() && !self.is_fn_elem(elem) {
            return self.mixed_array(elems, out, (elem, raw_elem), span);
        }
        // A table of number literals (std's powers of ten, a lookup table): each element is a
        // literal of the element type, checked as one without the bookkeeping every other
        // expression gets (temporaries, module constants taken over, std integers in user
        // code), none of which a literal has. The editor's analysis takes the general path.
        let literals = matches!(self.cx.ty.kind(elem), TyKind::Int(_) | TyKind::Float(_))
            && !self.cx.recording();
        self.note_kept_expected(elems, elem, span);
        let mut hs = vec![];
        for (i, e) in elems.iter().enumerate() {
            let h = match out[i].take() {
                Some(h) => self.coerce(h, elem),
                None => match &e.kind {
                    ast::ExprKind::Lit(l @ (ast::Lit::Int { .. } | ast::Lit::Float { .. }))
                        if literals && !self.stores_as_number(elem, None, e) =>
                    {
                        crate::check_work::add_expr_check();
                        let h = self.lit(l, Some(elem), e.span, false);
                        self.coerce(h, elem)
                    }
                    _ if self.may_return_promise(elem) => self.fn_element(e, elem),
                    _ => self.element_lit_coerce(e, elem),
                },
            };
            hs.push(h);
        }
        let ty = self.cx.ty.array(elem);
        self.mk(H::ArrayLit(hs), ty, span)
    }

    /// The member of union `u` that is the literal type of literal `e` (`false` of `T | false`).
    pub(super) fn literal_member(&mut self, u: TyId, e: &ast::Expr) -> Option<TyId> {
        let lit = crate::body::narrow::literal_of(e)?;
        let members = self.cx.union_members(u)?;
        (members.into_iter()).find(|m| {
            (self.cx.lit_value(*m)).is_some_and(|v| crate::literals::lit_matches(&v, &lit))
        })
    }

    fn tuple_lit(&mut self, elems: &[ast::Expr], ts: &[TyId], ty: TyId, span: Span) -> hir::Expr {
        if elems.len() != ts.len() {
            let tn = self.cx.display(ty);
            self.cx.err(
                format!("expected a tuple of type `{tn}` ({} elements)", ts.len()),
                span,
            );
            self.check_args_loose(elems);
            return self.error_expr(span);
        }
        if !self.cx.ty.has_error(ty) {
            // Stored where the tuple type is written (`[Promise<A>, Promise<B>]`): an element
            // seeds the promise sites at its own place.
            let places = (self.cx.fn_sites.target).and_then(|r| self.cx.element_ranges(r, ty));
            let mut hs = vec![];
            for (i, (e, t)) in elems.iter().zip(ts).enumerate() {
                let place = places.as_ref().and_then(|p| p[i]);
                let outer = place.map(|p| self.set_target(Some(p)));
                hs.push(self.expr_coerce(e, *t, Want::Move));
                if let Some(o) = outer {
                    self.set_target(o);
                }
            }
            return self.mk(H::Tuple(hs), ty, span);
        }
        // Partly known (an element type still being inferred): the unknown elements get the
        // types they have on their own, widened like an array literal's.
        let mut hs = vec![];
        let mut tys = vec![];
        for (e, &t) in elems.iter().zip(ts) {
            let h = if self.cx.ty.has_error(t) {
                // A nested tuple still says the element is a tuple (`[[Promise<A>, number], …]`).
                let shape = matches!(self.cx.ty.kind(t), TyKind::Tuple(_)).then_some(t);
                let h = self.expr(e, shape, Want::Move);
                let w = self.cx.widened(h.ty);
                self.coerce(h, w)
            } else {
                self.expr_coerce(e, t, Want::Move)
            };
            tys.push(h.ty);
            hs.push(h);
        }
        let ty = self.cx.ty.intern(TyKind::Tuple(tys));
        self.mk(H::Tuple(hs), ty, span)
    }

    /// `(name, value)` pairs of an object literal.
    pub(super) fn props<'e>(
        &mut self,
        props: &'e [ast::ObjectProp],
    ) -> Vec<(ast::Ident, Option<&'e ast::Expr>)> {
        let mut out: Vec<(ast::Ident, Option<&ast::Expr>)> = vec![];
        for p in props {
            let (name, value) = match p {
                ast::ObjectProp::KeyValue(k, v) => (k.clone(), Some(v)),
                ast::ObjectProp::Shorthand(k) => (k.clone(), None),
                ast::ObjectProp::Spread(e) => {
                    self.cx
                        .err("object spread (`...x`) is not supported yet", e.span);
                    continue;
                }
                // Literals with methods are checked by `object_method.rs`.
                ast::ObjectProp::Method(_) => continue,
            };
            let name = self.literal_key_name(name);
            if out.iter().any(|(n, _)| n.name == name.name) {
                self.cx.err(
                    format!("duplicate field `{}` in object literal", name.name),
                    name.span,
                );
                continue;
            }
            out.push((name, value));
        }
        out
    }

    pub(crate) fn object_lit(
        &mut self,
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        self.instance_spreads(props);
        // A literal with getters where a union with a view is expected: the view (union_view.rs).
        if let Some(h) = self.union_view_literal(props, exp, span) {
            return h;
        }
        if props
            .iter()
            .any(|p| matches!(p, ast::ObjectProp::Method(_)))
        {
            return self.method_object_for(props, exp, span);
        }
        // A union's member by the literal's discriminants or fields (`union_member_for`).
        let exp = match self.union_literal_member(props, exp) {
            Ok(Some(d)) if self.cx.dynamic(d).is_some() => {
                let h = self.object_lit(props, None, span);
                return self.coerce(h, d);
            }
            Ok(Some(m)) => Some(m),
            Ok(None) => {
                self.note_union_context(props, exp);
                exp
            }
            Err(()) => return self.error_expr(span),
        };
        if let Some(target) = self.literal_iface(exp) {
            if let Some(h) = self.plain_literal_as_iface(props, &target, span) {
                return h;
            }
            return self.iface_object(props, target, span);
        }
        if let Some(h) = self.accessor_literal(props, exp, span) {
            return h;
        }
        if let Some(props) = self.local_computed_keys(props) {
            return self.object_lit(&props, exp, span);
        }
        if let Some(props) = self.enum_computed_keys(props) {
            return self.object_lit(&props, exp, span);
        }
        let target = self
            .hint(exp)
            .map(|t| self.cx.record_view(t).map_or(t, |(base, _)| base))
            .and_then(|t| self.adt_of(t));
        if let Some((d, args)) = target {
            if let Some((k, v)) = self.hint(exp).and_then(|t| self.record_args(t)) {
                if self.proto_key(props) {
                    return self.error_expr(span);
                }
                let hint = self.hint(exp);
                return self.record_view_literal(d, hint, (k, v), props, span);
            }
            if self.reserved_keys(props) {
                return self.error_expr(span);
            }
            if self.is_class_def(d) {
                let cn = self.cx.adt(d).map(|a| a.name.clone()).unwrap_or_default();
                self.cx.error(
                    Diagnostic::error(
                        format!("expected an instance of class `{cn}`, found an object literal"),
                        span,
                    )
                    .with_note(self.cx.creation_note(d)),
                );
                return self.error_expr(span);
            }
            // Unknown type arguments (a generic callee's `T` not inferred yet) come from the fields;
            // one unknown only in its error types (a function type) is still a hint for them.
            let error = self.cx.ty.error;
            let hints: Vec<Option<TyId>> =
                args.iter().map(|a| self.error_types_unknown(*a)).collect();
            let slots = args
                .iter()
                .zip(&hints)
                .map(|(a, h)| (*a != error && h.is_none()).then_some(*a))
                .collect();
            if super::spread::has_spread(props) {
                return self.spread_object(props, Some((d, slots)), None, span);
            }
            return self.fill_struct(d, slots, &hints, props, None, span);
        }
        if self.reserved_keys(props) {
            return self.error_expr(span);
        }
        if super::record_literal::has_computed_entry(props) || self.spreads_record(props, exp) {
            // `{ [k]: v }` with a key known only at run time, or `{ ...r }` of a record:
            // TypeScript's type has a string index signature (`{ [x: string]: V }`), which is a
            // `Record<string, V>`.
            if let Some(d) = self.cx.prelude_adt("Record") {
                let error = self.cx.ty.error;
                return self.record_literal(d, error, error, props, span);
            }
        }
        if super::spread::has_spread(props) {
            if let Some((d, v)) = self.spread_string_record(props) {
                // `{ ...r, z: 1 }` of a `Record<string, V>`: TypeScript's type has a string
                // index signature (`{ [x: string]: V; z: number }`), a `Record<string, V>`.
                let k = self.cx.ty.str_;
                return self.record_literal(d, k, v, props, span);
            }
            return self.spread_object(props, None, self.hint(exp), span);
        }
        let ps = self.props(props);
        let (mut fields, mut hs, mut ms) = (vec![], vec![], vec![]);
        let dynamic = self.hint(exp).is_some_and(|t| self.cx.dynamic(t).is_some());
        for (name, value) in &ps {
            let h = self.prop_value_site(name, *value, dynamic, (fields.len(), &mut ms));
            let h = if dynamic { h } else { self.held_to_first(h) };
            let mut f = ShapeField::plain(&name.name, h.ty);
            f.optional = dynamic && self.may_be_deleted(name, h.ty);
            let h = match f.optional {
                true => {
                    let maybe = self.cx.ty.option_of(h.ty, hir::Nothing::Undefined);
                    self.coerce(h, maybe)
                }
                false => h,
            };
            fields.push(f);
            hs.push(h);
        }
        let (def, type_args) = self.cx.anon_def_with(&fields, self.module);
        self.cx.note_method_field_sites(def, ms);
        self.note_anon_written(def, ps.iter().map(|(_, v)| *v));
        // Its own order, the declaration's: a field-only interface of these fields shares this
        // type after erasure, and its literals' orders must not decide this one's (#1593).
        self.note_literal_order(def, fields.len(), (0..fields.len() as u32).collect(), None);
        let ty = self.cx.ty.intern(TyKind::Adt(def, type_args.clone()));
        let kind = H::AdtLit {
            def,
            type_args,
            fields: hs,
            converted: hir::Conversion::No,
            spread: None,
        };
        self.mk(kind, ty, span)
    }

    /// Does an object literal with `props` spread a record (`{ ...r, a: 1 }`)?
    fn spreads_record(&mut self, props: &[ast::ObjectProp], exp: Option<TyId>) -> bool {
        let dynamic = self.hint(exp).is_some_and(|t| self.cx.dynamic(t).is_some());
        props.iter().any(|p| match p {
            // An `any` (or `object`) spread too: its keys are known only at run time.
            ast::ObjectProp::Spread(e) => self.trial_type(e).is_some_and(|t| {
                // An overloaded function's result, where no `any` is expected (`held_to_first`).
                let held = self.cx.ty.overload_first(t).filter(|_| !dynamic);
                let t = held.unwrap_or(t);
                self.record_args(t).is_some() || self.spreads_dynamic(t)
            }),
            _ => false,
        })
    }

    /// `props` with each `[x]: v` whose `x` is a local (a key known only at run time, not a
    /// module constant naming a symbol or string) written as the parser writes other such keys
    /// (`...computedKey(x, v)`, `record_literal::computed_entry`); `None` if there is none.
    fn local_computed_keys(&self, props: &[ast::ObjectProp]) -> Option<Vec<ast::ObjectProp>> {
        let local = |p: &ast::ObjectProp| match p {
            ast::ObjectProp::KeyValue(k, _) if crate::symbols::is_computed_key(k) => {
                let inner = &k.name[1..k.name.len() - 1];
                // A local, or a module variable whose value is not a key the compiler knows
                // (`const k = prefix + "x"`).
                !inner.contains('.')
                    && (self.local_hides(inner)
                        || (self.cx.resolve_key(self.module, k).is_err()
                            && matches!(self.cx.lookup_item(self.module, inner),
                                Some(Item::Def(d)) if matches!(self.cx.info[d.0 as usize], crate::defs::DefInfo::Global(_)))))
            }
            _ => false,
        };
        if !props.iter().any(local) {
            return None;
        }
        let out = props
            .iter()
            .map(|p| match p {
                ast::ObjectProp::KeyValue(k, v) if local(p) => {
                    let name = ast::Ident {
                        name: k.name[1..k.name.len() - 1].to_string(),
                        span: k.span,
                    };
                    let key = synth(ast::ExprKind::Ident(name), k.span);
                    let callee = ast::Ident {
                        name: ast::COMPUTED_KEY_FN.into(),
                        span: k.span,
                    };
                    let call = ast::ExprKind::Call {
                        callee: Box::new(synth(ast::ExprKind::Ident(callee), k.span)),
                        type_args: vec![],
                        args: vec![key, v.clone()],
                        optional: false,
                    };
                    ast::ObjectProp::Spread(synth(call, k.span.to(v.span)))
                }
                _ => p.clone(),
            })
            .collect();
        Some(out)
    }

    /// The anonymous object def of this shape (generic over the type params it mentions).
    /// Is property `name`, of type `t`, of an object literal held as an `any` one the module deletes
    /// (`FnCx::deletes_member`), so that it may be absent? Not one that holds anything or a function,
    /// which can't be deleted yet.
    fn may_be_deleted(&mut self, name: &ast::Ident, t: TyId) -> bool {
        let ty = &self.cx.ty;
        ty.opt_payload(t).is_none()
            && !matches!(
                ty.kind(t),
                TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Dyn(..)
            )
            && !ty.is_bottom(t)
            && self.cx.dynamic(t).is_none()
            && self.deletes_member(&name.name)
    }

    pub(super) fn anon_def(&mut self, fields: &[(String, TyId)]) -> (DefId, Vec<TyId>) {
        self.cx.anon_def(fields, self.module)
    }

    pub(crate) fn struct_lit(
        &mut self,
        name: &ast::TypeExpr,
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let found = self.struct_name(name);
        // `struct_name` reported why the name is no struct: the literal form is not the problem.
        let Some((d, slots)) = found else {
            self.props(props).iter().for_each(|(n, v)| {
                self.prop_value(n, *v, None, true);
            });
            return self.error_expr(span);
        };
        // A generic struct written without type arguments: the fix names the ones inferred.
        let inferred = !slots.is_empty() && slots.iter().all(|s| s.is_none());
        let e = if super::spread::has_spread(props) {
            self.spread_object(props, Some((d, slots)), self.hint(exp), span)
        } else {
            self.fill_struct(d, slots, &[], props, self.hint(exp), span)
        };
        let shown = inferred.then(|| self.cx.display(e.ty));
        self.removed_struct_lit(name, Some(d), shown, exp, span);
        e
    }

    /// `P` / `P<T>` in `P { .. }`: the struct def and its (possibly unknown) type args.
    fn struct_name(&mut self, t: &ast::TypeExpr) -> Option<(DefId, Vec<Option<TyId>>)> {
        let ast::TypeExprKind::Named { path, args } = &t.kind else {
            self.cx.err("expected a struct name", t.span);
            return None;
        };
        let name = path
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let item = self.lookup_type_path(path);
        let Some(Item::Def(d)) = item else {
            self.cx
                .err(format!("cannot find struct `{name}` in this scope"), t.span);
            return None;
        };
        let Some(a) = self.cx.adt(d) else {
            self.cx.err(format!("`{name}` is not a struct"), t.span);
            return None;
        };
        if a.kind == AdtKind::Class {
            let note = self.cx.creation_note(d);
            self.cx
                .error(Diagnostic::error(format!("`{name}` is a class"), t.span).with_note(note));
            return None;
        }
        let n = a.generics.len();
        if !args.is_empty() && args.len() != n {
            self.cx.err(
                format!("struct `{name}` takes {n} type argument(s)"),
                t.span,
            );
            return None;
        }
        let slots = if args.is_empty() {
            vec![None; n]
        } else {
            args.iter().map(|a| Some(self.resolve(a))).collect()
        };
        Some((d, slots))
    }

    pub(crate) fn fill_struct(
        &mut self,
        d: DefId,
        mut slots: Vec<Option<TyId>>,
        hints: &[Option<TyId>],
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let fields = self.cx.adt(d).expect("ICE: struct").fields.clone();
        let sname = self.literal_name(d);
        let (mut values, written) =
            self.struct_values(d, &sname, &fields, (&mut slots, hints), props);
        // The order JavaScript adds these keys in (#1593).
        self.note_literal_order(d, fields.len(), written, Some(span));
        let lets = self.bind_in_written_order(&mut values, &fields, props);
        let lit = self.finish_struct(d, slots, values, exp, span);
        self.with_lets(lets, lit)
    }

    /// The name of `d` for messages about a literal of it: the alias an anonymous object type is
    /// declared as (`AB` for `type AB = A & B`), else `d`'s own name.
    fn literal_name(&mut self, d: DefId) -> String {
        let a = self.cx.adt(d).expect("ICE: struct");
        let name = crate::namespaces::written(&a.name).into_owned();
        if a.kind != AdtKind::Anon || !a.generics.names.is_empty() {
            return name;
        }
        let t = self.cx.ty.intern(TyKind::Adt(d, vec![]));
        match self.cx.alias_names.get(&t) {
            Some(n) => crate::namespaces::written(n).into_owned(),
            None => name,
        }
    }

    /// A struct literal from its values by field index (omitted ones take their default).
    pub(super) fn finish_struct(
        &mut self,
        d: DefId,
        mut slots: Vec<Option<TyId>>,
        mut values: Vec<Option<hir::Expr>>,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        crate::body::field_defaults(self.cx, d);
        let a = self.cx.adt(d).expect("ICE: struct");
        let (fields, kind) = (a.fields.clone(), a.kind);
        let anon_kind = kind == AdtKind::Anon;
        let sname = self.literal_name(d);
        // Object types (anonymous ones and field-only interfaces) may leave out nullable fields.
        let anon = anon_kind || self.cx.field_only_of.contains_key(&d);
        if let Some(e) = exp {
            let pat = crate::collect::self_type(self.cx, d, slots.len());
            self.cx.match_ty(pat, e, &mut slots);
        }
        self.never_fields(&fields, &values, &mut slots);
        self.member_only_fields(&fields, &values, &mut slots);
        let names = self
            .cx
            .adt(d)
            .map(|a| a.generics.names.clone())
            .unwrap_or_default();
        let type_args: Vec<TyId> = slots
            .iter()
            .zip(names)
            .map(|(s, pn)| {
                s.unwrap_or_else(|| {
                    self.cx.err(
                        format!("cannot infer type parameter `{pn}` of `{sname}`"),
                        span,
                    );
                    self.cx.ty.error
                })
            })
            .collect();
        let mut hs = vec![];
        for (i, f) in fields.iter().enumerate() {
            let fty = self.cx.subst(f.ty, &type_args);
            let h = match (values[i].take(), &f.default) {
                (Some(h), _) => self.literal_field(h, fty, span),
                // `a?: T | null` left out is absent, not a present `null`.
                (None, _) if crate::anon::has_presence(&self.cx.ty, kind, f) => {
                    self.intrinsic(hir::Intrinsic::FieldAbsent, vec![], fty, span)
                }
                (None, Some(dflt)) => {
                    let h = self.placed_default(dflt, &type_args, dflt.span);
                    for s in &f.default_throws {
                        let s = s.used_at(span, |t| self.cx.subst(t, &type_args));
                        self.throw_src(s);
                    }
                    h
                }
                // `{ b?: any }` left out: the dynamic `undefined`.
                (None, None) if f.optional && self.cx.dynamic(fty).is_some() => {
                    self.dynamic_nothing(hir::Nothing::Undefined, fty, span)
                }
                // `{ b?: T }` is `{ b: T | null }`: an object literal may leave such a field out.
                (None, None) if anon && self.cx.ty.opt_payload(fty).is_some() => {
                    self.mk(H::Lit(hir::Lit::Null), fty, span)
                }
                (None, None) if self.callable_def(d) => {
                    self.missing_member(&sname, &f.name, span);
                    self.error_expr(span)
                }
                (None, None) => {
                    self.cx.err(
                        format!(
                            "missing field `{}` in `{sname}` literal",
                            self.cx.shown_name(&f.name)
                        ),
                        span,
                    );
                    self.error_expr(span)
                }
            };
            hs.push(h);
        }
        let ty = self.cx.ty.intern(TyKind::Adt(d, type_args.clone()));
        let kind = H::AdtLit {
            def: d,
            type_args,
            fields: hs,
            converted: hir::Conversion::No,
            spread: None,
        };
        self.mk(kind, ty, span)
    }

    /// The literal's values by field index, inferring type args from them.
    fn struct_values(
        &mut self,
        d: DefId,
        sname: &str,
        fields: &[FieldInfo],
        (slots, hints): (&mut [Option<TyId>], &[Option<TyId>]),
        props: &[ast::ObjectProp],
    ) -> (Vec<Option<hir::Expr>>, Vec<u32>) {
        let ps = self.props(props);
        let mut values: Vec<Option<hir::Expr>> = fields.iter().map(|_| None).collect();
        let mut written: Vec<u32> = vec![];
        for (pname, value) in &ps {
            let Some(i) = fields.iter().position(|f| f.name == pname.name) else {
                if self.finished_result_value(fields, &pname.name, *value) {
                    continue;
                }
                if crate::collect::exports::def_member_maybe_dropped(self.cx, d, &pname.name) {
                    // The parser may have dropped its declaration (`Ctx::recovered`).
                    self.prop_value(pname, *value, None, true);
                    continue;
                }
                self.cx.error(
                    Diagnostic::error(
                        format!(
                            "no field `{}` on type `{sname}`",
                            self.cx.shown_name(&pname.name)
                        ),
                        pname.span,
                    )
                    .with_note(
                        "objects have a fixed shape; use a `Map<string, V>` for dynamic keys",
                    ),
                );
                self.prop_value(pname, *value, None, true);
                continue;
            };
            self.check_private(fields[i].private_to, &pname.name, pname.span);
            self.cx
                .rec_ref(pname.span, crate::ide::record::Target::Field(d, i as u32));
            let known: Vec<Option<TyId>> = slots
                .iter()
                .enumerate()
                .map(|(k, s)| s.or(hints.get(k).copied().flatten()))
                .collect();
            let expected = self.cx.subst_known(fields[i].ty, &known);
            if fields[i].optional {
                let slot = crate::body::OptionalSlot::Field;
                match value {
                    Some(v) => self.optional_slot(v, slot),
                    None => self.optional_slots.push((pname.span, slot)),
                }
            }
            let kind = self.cx.adt(d).map_or(AdtKind::Struct, |a| a.kind);
            let watched = crate::anon::absent_is_null(&self.cx.ty, kind, &fields[i]);
            // Stored into the field's site (`throws::fn_flows`).
            let site = (self.cx.decl_site(fields[i].span, fields[i].declared)).or_else(|| {
                let object = self.cx.fn_sites.target?;
                self.cx.object_field_range(object, &pname.name)
            });
            let h = self.stored_into(site, |s| {
                s.field_value(pname, *value, Some(expected), watched)
            });
            self.cx.match_ty(fields[i].ty, h.ty, slots);
            values[i] = Some(h);
            written.push(i as u32);
        }
        (values, written)
    }

    /// `value: undefined` in a literal of a finished iterator result without a `value` (an object
    /// type with a field `done: true` and no `value`, as a program may declare one): TS's
    /// `IteratorReturnResult` carries it, so the property is left out (issue #930). Only the
    /// `undefined` literal is left out: it has no effect.
    fn finished_result_value(
        &mut self,
        fields: &[FieldInfo],
        name: &str,
        value: Option<&ast::Expr>,
    ) -> bool {
        let is_undefined =
            value.is_some_and(|v| crate::body::narrow::nothing_word(v) == Some("undefined"));
        name == "value"
            && is_undefined
            && fields.iter().any(|f| {
                f.name == "done" && self.cx.lit_value(f.ty) == Some(hir::LitValue::Bool(true))
            })
    }

    /// `t` when only its error types are unknown (`Error`): a hint, though not a type yet.
    fn error_types_unknown(&self, t: TyId) -> Option<TyId> {
        (self.cx.ty.has_error(t) && !self.cx.ty.has_error_outside_error_types(t)).then_some(t)
    }
}
