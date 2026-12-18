//! Type parameter defaults in a generic call (`function f<T = {}>(…)`).
//!
//! - [`FnCx::default_slots`]: slots nothing inferred take their defaults once every argument is
//!   checked.
//! - [`FnCx::fix_for_context_sensitive`]: before an arrow function with an unannotated parameter
//!   (or a bare `undefined` for a `T | undefined`) is checked, the type parameters in those
//!   parameters' types that nothing inferred yet are fixed, as TypeScript fixes them before checking a context-sensitive function: sigx's
//!   `component(({ signal }) => …)` types `ctx` as `ComponentSetupContext<…, {}, …>` from
//!   `component<TCombined = {}, …>`. A type parameter only in the function's result still comes
//!   from what the arrow returns, and so does one in the result and in a position an arrow leaves
//!   out (`both(() => 1)`).

use velt_syntax::ast;

use super::args::{as_arrow, Callable};
use super::error_slots::{error_only, nested_member_only, occurs_plain, union_member_only};
use super::method_value::strip_parens;
use super::ops::untyped;
use super::setters::synth;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// Slots nothing inferred take their defaults (while the slots before them are known); an
    /// error type parameter nothing fixed (it appears only as a promise's or function's error
    /// type) is `never`.
    pub(super) fn default_slots(
        &mut self,
        c: &Callable,
        slots: &mut [Option<TyId>],
        signature_result: Option<TyId>,
    ) {
        for (k, slot) in slots.iter_mut().enumerate() {
            if slot.is_some() || c.defaults.get(k).is_some_and(|d| d.is_some()) {
                continue;
            }
            let tys: Vec<TyId> = c.params.iter().map(|p| p.ty).collect();
            let unconstrained_error = tys.iter().any(|t| error_only(self.cx, *t, k as u32))
                && !tys.iter().any(|t| occurs_plain(self.cx, *t, k as u32));
            // A type parameter only ever a member of a parameter's union (`x: T | string`)
            // that the arguments left open (`f("s")`, which the `string` member takes) holds
            // nothing here: TypeScript infers `unknown`, under which `T | string` is `unknown`;
            // `never` keeps it `string`.
            let mut member_only = || {
                let mut any_member = false;
                for t in &tys {
                    match union_member_only(self.cx, *t, k as u32) {
                        Some(m) => any_member |= m,
                        None => return false,
                    }
                }
                any_member
            };
            if unconstrained_error || member_only() {
                *slot = Some(self.cx.ty.never);
            }
        }
        for k in 0..slots.len() {
            let Some(Some(d)) = c.defaults.get(k) else {
                continue;
            };
            if slots[k].is_some() {
                continue;
            }
            let Some(before) = slots[..k].iter().copied().collect::<Option<Vec<TyId>>>() else {
                break;
            };
            slots[k] = Some(self.cx.subst(*d, &before));
        }
        // An overload signature calling its implementation (`signature_result`, its result
        // type): a type parameter of the implementation that the signature's parameters leave
        // open comes from that result (`signature_slots`), after the defaults above, so a slot
        // they fix keeps it; one it doesn't fix either is `void` (TypeScript infers `unknown`), as
        // in `function f(x: string): string;` over `function f<T>(x: string | T[]): string | T`.
        if let Some(hint) = signature_result {
            self.slots_from_signature_result(c, slots, hint);
        }
        // A type parameter only ever inside a member of a parameter's union that has a member
        // without it (`key: () => [Ref<A, R>, ...A] | false`), which the arguments left open
        // (`() => false`): no candidate reached it. It is `never`, as for a member itself above:
        // the member holds nothing then (`[Ref<never, never>, ...never]` is `never`, as in
        // TypeScript), where the constraint TypeScript infers (`A = KeyTuple`) would make a
        // tuple with an array rest, which is not supported yet (#943). Only where the result
        // doesn't have it: `never` there would let any use of the result through (`R |
        // undefined` would be `undefined`). An unconstrained one in the result is `unknown`, as
        // TypeScript infers it; a constrained one stays unknown ("cannot infer"). Not for an
        // overload signature calling its implementation: a slot it leaves open is `void` below.
        let in_signature = self.signature_body().is_some();
        let tys: Vec<TyId> = c.params.iter().map(|p| p.ty).collect();
        let mut in_result = vec![];
        crate::types::collect_params(&self.cx.ty, c.ret, &mut in_result);
        let unknown = self
            .cx
            .any
            .map(|d| self.cx.ty.intern(TyKind::Dyn(d.unknown, vec![])));
        for (k, slot) in slots.iter_mut().enumerate() {
            if in_signature || slot.is_some() || c.defaults.get(k).is_some_and(Option::is_some) {
                continue;
            }
            let mut inside = false;
            for &t in &tys {
                match nested_member_only(self.cx, t, k as u32) {
                    Some(b) => inside |= b,
                    None => {
                        inside = false;
                        break;
                    }
                }
            }
            if !inside {
                continue;
            }
            let constrained = c.constraints.get(k).copied().flatten().is_some();
            *slot = match in_result.contains(&(k as u32)) {
                false => Some(self.cx.ty.never),
                true if !constrained => unknown,
                true => None,
            };
        }
        if slots.iter().any(Option::is_none) && self.signature_body().is_some() {
            for slot in slots.iter_mut().filter(|s| s.is_none()) {
                *slot = Some(self.cx.ty.unit);
            }
        }
    }

    /// Fix what `arg`'s context-sensitive arrows need before they are checked against `pty`:
    /// each slot in the parameter types they leave unannotated that nothing inferred, and the
    /// slots its default names, in order. A slot with a default takes it, one with a constraint
    /// the constraint, and any other is `unknown`, TypeScript's result for no candidates
    /// (`slots` and `known`, the types the arrow is checked with, both get it).
    pub(super) fn fix_for_context_sensitive(
        &mut self,
        c: &Callable,
        arg: &ast::Expr,
        pty: TyId,
        slots: &mut [Option<TyId>],
        known: &mut [Option<TyId>],
    ) {
        if known.iter().all(Option::is_some) {
            return;
        }
        let mut open = OpenSlots::default();
        // A bare `undefined` (or `null`) passed where the parameter has that nothing (`o: T |
        // undefined`) is a candidate for no type parameter of the rest: checked after every
        // argument that may be one (`arg_order`), it fixes those still open as with nothing
        // inferred, as TypeScript infers `number` for `g(undefined, 1)` and the constraint or
        // `unknown` for `g(undefined)` (#2683). Only the argument itself: an `undefined` element
        // of an array literal leaves `T` to its siblings (`ga([undefined, 1])`).
        let bare = self.bare_nothing_for(arg, pty);
        if bare {
            let core = self.cx.ty.core(pty).unwrap_or(pty);
            crate::types::collect_params(&self.cx.ty, core, &mut open.fix);
        } else {
            // An object literal leaving out the optional fields that name a slot (`count({})`
            // for `count<S>(o: { input?: S })`, also nested) offers it nothing: as with no
            // candidate (#3116).
            // A field written as `undefined` (`{ input: undefined }`) offers `undefined`, one
            // written as `null` offers `null`, as TypeScript infers them. Fixed before the
            // literal's other fields are tried as candidates (`open_slots`), which would type a
            // nested `{ input: null }` on its own.
            let left_out = self.left_out_slots(arg, pty);
            let written = (left_out.undefined.iter().map(|&k| (k, true)))
                .chain(left_out.null.iter().map(|&k| (k, false)));
            for (k, undefined) in written.collect::<Vec<_>>() {
                let k = k as usize;
                if k < known.len() && known[k].is_none() {
                    let t = match undefined {
                        true => self.cx.ty.undefined(),
                        false => self.cx.ty.null_alone(),
                    };
                    known[k] = Some(t);
                    slots[k] = Some(t);
                }
            }
            self.open_slots(arg, pty, known, &mut open);
            // A slot a nested literal leaves out is no sibling's to infer (`{ opts: {} }`).
            open.keep.retain(|s| !left_out.none.contains(s));
            open.fix.extend(left_out.none);
        }
        if open.fix.is_empty() {
            return;
        }
        let mut fix = open.fix;
        let mut at = 0;
        while at < fix.len() {
            if let Some(Some(d)) = c.defaults.get(fix[at] as usize) {
                crate::types::collect_params(&self.cx.ty, *d, &mut fix);
            }
            at += 1;
        }
        fix.sort_unstable();
        let mut in_result = vec![];
        crate::types::collect_params(&self.cx.ty, c.ret, &mut in_result);
        for k in fix {
            let k = k as usize;
            if k >= known.len() || known[k].is_some() || open.keep.contains(&(k as u32)) {
                continue;
            }
            let Some(mut t) = self.nothing_inferred(c, k, known, arg.span) else {
                continue;
            };
            // The spread part of a tuple (`t: [string, ...A] | null` given `null`): its
            // constraint is an array (`unknown[]`), which would make a tuple with an array rest
            // (#943). Nothing fixed it, so the tuple holds nothing: `never`, as in `default_slots`,
            // and only where the result doesn't have it (`tail(null).push(3)` of an `A` result
            // would push into a `never`).
            if bare
                && !in_result.contains(&(k as u32))
                && self.rest_part_slot(pty, k as u32)
                && !matches!(self.cx.ty.kind(t), TyKind::Tuple(_))
            {
                t = self.cx.ty.never;
            }
            known[k] = Some(t);
            slots[k] = Some(t);
        }
    }

    /// An arrow's annotated parameter fixes a slot before a literal argument for that slot, when
    /// the literal has no type of its own to offer (`xs.reduce((acc: number[], x) => …, [])`, with
    /// `null`, `{}`, `new Map()`), or when what the arrow returns doesn't fit the literal's type
    /// (`fold((a: number | string) => a, 1)`). TypeScript prefers what a value gives over what a
    /// parameter takes (`on((x: number | string) => {}, 1)` and `fold((a: number | string) => 2, 1)`
    /// are `number`s), but what a result gives is a value too, and the wider candidate wins.
    /// Callbacks whose annotations for one slot differ leave it to the literal.
    pub(super) fn annotations_before_literals(
        &mut self,
        c: &Callable,
        args: &[ast::Expr],
        slots: &mut [Option<TyId>],
    ) {
        if slots.iter().all(Option::is_some) || !args.iter().any(|a| as_arrow(a).is_some()) {
            return;
        }
        let mut found: Vec<(usize, TyId, bool)> = vec![];
        for (arg, p) in args.iter().zip(&c.params) {
            let Some(arrow) = as_arrow(arg) else {
                continue;
            };
            let ast::ExprKind::Arrow {
                type_params,
                params,
                ..
            } = &arrow.kind
            else {
                continue;
            };
            if !type_params.is_empty() {
                continue;
            }
            let core = self.cx.ty.core(p.ty).unwrap_or(p.ty);
            let TyKind::FnPtr {
                params: ptys, ret, ..
            } = self.cx.ty.kind(core).clone()
            else {
                continue;
            };
            let mut in_result = vec![];
            crate::types::collect_params(&self.cx.ty, ret, &mut in_result);
            for (t, written) in ptys.iter().zip(params) {
                let Some(written) = &written.ty else {
                    continue;
                };
                // Only a slot a literal argument is passed for directly.
                let TyKind::Param(k) = *self.cx.ty.kind(*t) else {
                    continue;
                };
                if slots.get(k as usize).is_none_or(Option::is_some) {
                    continue;
                }
                let literals: Vec<&ast::Expr> = (args.iter().zip(&c.params))
                    .filter(|(_, p)| matches!(*self.cx.ty.kind(p.ty), TyKind::Param(s) if s == k))
                    .map(|(a, _)| a)
                    .collect();
                let before = self.cx.diags.len();
                let resolved = self.resolve(written);
                self.cx.diags.truncate(before);
                let mut takes = false;
                for a in literals {
                    takes |= self.has_no_type_of_its_own(a)
                        || (in_result.contains(&k)
                            && literal_arg(a)
                            && self.result_needs_annotation(
                                (c, arrow, core),
                                (k as usize, resolved),
                                a,
                                slots,
                            ));
                }
                found.push((k as usize, resolved, takes));
            }
        }
        // Only annotations a literal is passed beside count, and they must agree.
        for &(k, t, takes) in &found {
            if !takes {
                continue;
            }
            let agree = found
                .iter()
                .filter(|(other, _, _)| *other == k)
                .all(|&(_, u, _)| u == t || (self.converts_to(u, t) && self.converts_to(t, u)));
            if agree {
                slots[k] = Some(t);
            }
        }
    }

    /// Does what `arrow` returns for slot `k`, checked with `written` for it, not fit the type of
    /// the literal argument for that slot? The check is a trial; one that fails says yes, and the
    /// real check reports what is wrong.
    fn result_needs_annotation(
        &mut self,
        (c, arrow, core): (&Callable, &ast::Expr, TyId),
        (k, written): (usize, TyId),
        literal: &ast::Expr,
        slots: &[Option<TyId>],
    ) -> bool {
        let TyKind::FnPtr { ret, .. } = *self.cx.ty.kind(core) else {
            return true;
        };
        let mut with = slots.to_vec();
        with[k] = Some(written);
        let expected = self.cx.subst_known(core, &with);
        let open_ret = self.cx.subst_known(ret, slots);
        let TyKind::FnPtr {
            params,
            throws,
            rest,
            ..
        } = self.cx.ty.kind(expected).clone()
        else {
            return true;
        };
        // The arrow's result is what the body gives, not the annotation.
        let expected = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret: open_ret,
            throws,
            rest,
        });
        let notes = match self.cx.ty.kind(core) {
            TyKind::FnPtr { params, .. } if c.js_api => {
                Some(params.iter().map(|t| self.cx.ty.is_int(*t)).collect())
            }
            _ => None,
        };
        let found = self.remembered_trial(arrow, expected, |lw| {
            lw.std_callback = notes;
            lw.closure(arrow, Some(expected), false).ty
        });
        let Some(found) = found else {
            return true;
        };
        let TyKind::FnPtr { ret: returned, .. } = *self.cx.ty.kind(found) else {
            return true;
        };
        self.arrow_tried(arrow, found);
        let mut from_result = slots.to_vec();
        self.cx.match_ty(ret, returned, &mut from_result);
        // Nothing for the slot: the arrow doesn't return a value, which the annotation can't help.
        let Some(given) = from_result[k].filter(|t| *t != self.cx.ty.unit) else {
            return false;
        };
        // A literal value's check changes nothing, so it needs no trial.
        let literal_ty = match &strip_parens(literal).kind {
            ast::ExprKind::Lit(_) => Some(self.expr(literal, None, crate::body::Want::Borrow).ty),
            _ => self.remembered_type(literal),
        };
        let Some(literal_ty) = literal_ty else {
            return true;
        };
        if self.cx.ty.has_error(given) {
            return true;
        }
        let (given, literal_ty) = (self.cx.widened(given), self.cx.widened(literal_ty));
        !self.converts_to(given, literal_ty)
    }

    /// `null`, `undefined`, `[]`, `{}`, or `new C()` of a generic class without type arguments:
    /// nothing in it says what type it is.
    fn has_no_type_of_its_own(&mut self, e: &ast::Expr) -> bool {
        match &strip_parens(e).kind {
            ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined) => true,
            ast::ExprKind::Array(xs) => xs.is_empty(),
            ast::ExprKind::Object(props) => props.is_empty(),
            ast::ExprKind::New { class, .. } => match &class.kind {
                ast::TypeExprKind::Named { path, args } if args.is_empty() => {
                    match self.lookup_type_path(path) {
                        Some(crate::ctx::Item::Def(d)) => {
                            self.cx.adt(d).is_some_and(|a| !a.generics.names.is_empty())
                        }
                        _ => false,
                    }
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// A callback returning an array without elements, where the function type's result is `U[]`
    /// or `U | U[]`, fixes an open `U` to `never` (`xs.flatMap((x) => { return []; })`), as
    /// TypeScript's only candidate for it is `never`.
    pub(super) fn never_element(&mut self, pat: TyId, actual: TyId, slots: &mut [Option<TyId>]) {
        let (TyKind::FnPtr { ret: want, .. }, TyKind::FnPtr { ret: got, .. }) = (
            self.cx.ty.kind(pat).clone(),
            self.cx.ty.kind(actual).clone(),
        ) else {
            return;
        };
        if !self
            .cx
            .ty
            .array_elem(got)
            .is_some_and(|e| self.cx.ty.is_bottom(e))
        {
            return;
        }
        let members = self.cx.union_members(want).unwrap_or_else(|| vec![want]);
        for m in members {
            if let Some(&TyKind::Param(k)) = self.cx.ty.array_elem(m).map(|e| self.cx.ty.kind(e)) {
                if let Some(slot @ None) = slots.get_mut(k as usize) {
                    *slot = Some(self.cx.ty.never);
                }
            }
        }
    }

    /// What slot `k`, which no candidate reached, is: its default, its constraint (a type, or
    /// the interfaces it extends), or `unknown`. `None` when that still depends on an open slot,
    /// or when its place as an error type decides later.
    pub(super) fn nothing_inferred(
        &mut self,
        c: &Callable,
        k: usize,
        known: &[Option<TyId>],
        span: velt_common::Span,
    ) -> Option<TyId> {
        let bounds = c.bounds.get(k).map_or(&[][..], Vec::as_slice);
        let parts: Vec<TyId> = (bounds.iter())
            .map(|b| self.cx.ty.intern(TyKind::Dyn(b.iface, b.args.clone())))
            .collect();
        let interface = match parts.as_slice() {
            [] => None,
            [one] => Some(*one),
            _ => Some(self.cx.intersect_parts(parts, self.module, span)),
        };
        let written = match (c.defaults.get(k), c.constraints.get(k)) {
            (Some(Some(d)), _) => Some(*d),
            (_, Some(Some(b))) => Some(*b),
            _ => interface,
        };
        if let Some(t) = written {
            let mut names = vec![];
            crate::types::collect_params(&self.cx.ty, t, &mut names);
            let open = names
                .iter()
                .any(|&n| !known.get(n as usize).is_some_and(|s| s.is_some()));
            if open {
                return None;
            }
            let t = self.cx.subst_known(t, known);
            // The function may convert an `any` to it (`g({ n: 1 } as any)`), as for an explicit
            // type argument.
            self.cx.note_dyn_object_target(t);
            return Some(t);
        }
        let error_slot = c.params.iter().any(|p| error_only(self.cx, p.ty, k as u32));
        if error_slot {
            return None;
        }
        let defs = self.cx.any?;
        Some(self.cx.ty.intern(TyKind::Dyn(defs.unknown, vec![])))
    }

    /// The type an arrow's body `null` (or `undefined`) is checked against where the context
    /// expects a result `r` that holds that nothing and that a call is still inferring (`() =>
    /// { v: T } | null`, `() => [Ref<A, R>, ...A] | Falsy`): a type argument still to infer, as
    /// for a bare `f(null)`, so the body is the nothing alone and fixes no type parameter.
    pub(super) fn nothing_result_shape(&self, body: &ast::ArrowBody, r: TyId) -> Option<TyId> {
        let ast::ArrowBody::Expr(e) = body else {
            return None;
        };
        (self.nothing_lit_held(e, r) && self.cx.ty.has_error(r)).then_some(self.cx.ty.error)
    }

    /// Is type parameter `k` the spread part of the tuple `pty` is, or of its one member that is
    /// one (`[string, ...A] | null`)?
    fn rest_part_slot(&mut self, pty: TyId, k: u32) -> bool {
        let Some(m) = self.cx.tuple_rest_in(pty) else {
            return false;
        };
        (self.cx.tuple_rest_parts(m)).is_some_and(
            |(_, part, _)| matches!(*self.cx.ty.kind(part), TyKind::Param(n) if n == k),
        )
    }

    /// Is `e` a bare `undefined` (or `null`) that type `t` holds as its nothing?
    pub(super) fn nothing_lit_held(&self, e: &ast::Expr, t: TyId) -> bool {
        let ast::ExprKind::Lit(lit @ (ast::Lit::Undefined | ast::Lit::Null)) =
            &strip_parens(e).kind
        else {
            return false;
        };
        self.cx.ty.nothing_of(t).is_some_and(|n| match lit {
            ast::Lit::Undefined => n.has_undefined(),
            _ => n.has_null(),
        })
    }

    /// Is `arg` a bare `undefined` (or `null`) passed for a parameter of type `pty` that has
    /// that nothing next to a type parameter (`o: T | undefined`)?
    pub(super) fn bare_nothing_for(&self, arg: &ast::Expr, pty: TyId) -> bool {
        let held = self.nothing_lit_held(arg, pty);
        let core = self.cx.ty.core(pty).unwrap_or(pty);
        let mut names = vec![];
        crate::types::collect_params(&self.cx.ty, core, &mut names);
        held && core != pty && !names.is_empty()
    }

    /// The slots the context-sensitive arrows in `arg`, checked against `pty`, need fixed:
    /// directly, inside an array or object literal, or returned by another arrow.
    fn open_slots(
        &mut self,
        arg: &ast::Expr,
        pty: TyId,
        known: &mut [Option<TyId>],
        open: &mut OpenSlots,
    ) {
        let core = self.cx.ty.core(pty).unwrap_or(pty);
        match &strip_parens(arg).kind {
            ast::ExprKind::Arrow {
                type_params,
                params,
                body,
                ..
            } => {
                let TyKind::FnPtr {
                    params: ptys,
                    ret,
                    rest,
                    ..
                } = self.cx.ty.kind(core).clone()
                else {
                    return;
                };
                let sensitive = params.iter().any(|p| p.ty.is_none());
                let mut undeclared = vec![];
                for (i, t) in ptys.iter().enumerate() {
                    // A rest parameter typed by a type parameter is the tuple of the arrow's
                    // parameters there (`rest_tuple`), not the first of them.
                    let rest_slot = rest
                        && i + 1 == ptys.len()
                        && matches!(self.cx.ty.kind(*t), TyKind::Param(_));
                    if rest_slot && params.len() > i && !params[i].rest {
                        continue;
                    }
                    match params.get(i) {
                        // An annotated parameter is a candidate first (`(x: number, y) => …` for
                        // `(x: T, y: T) => …`), as in TypeScript.
                        Some(ast::ArrowParam { ty: Some(w), .. }) => {
                            if sensitive && type_params.is_empty() {
                                let before = self.cx.diags.len();
                                let written = self.resolve(w);
                                self.cx.diags.truncate(before);
                                self.cx.match_ty(*t, written, known);
                            }
                        }
                        // Its default types it when the context has nothing.
                        Some(p) if p.default.is_some() => {}
                        Some(_) => crate::types::collect_params(&self.cx.ty, *t, &mut open.fix),
                        None => crate::types::collect_params(&self.cx.ty, *t, &mut undeclared),
                    }
                }
                // A position the arrow doesn't declare types nothing in it: what the result also
                // names comes from what the arrow returns (`both(() => 1)`), the rest has no
                // other source.
                let mut in_result = vec![];
                crate::types::collect_params(&self.cx.ty, ret, &mut in_result);
                // That has to be known before the arrow is checked against the function type: try
                // an arrow that can be checked on its own.
                let from_result = |s: &u32| {
                    in_result.contains(s) && known.get(*s as usize).is_some_and(|k| k.is_none())
                };
                if undeclared.iter().any(from_result) && !sensitive {
                    if let Some(found) = self.remembered_type(arg) {
                        if let TyKind::FnPtr { ret: returned, .. } = *self.cx.ty.kind(found) {
                            self.cx.match_ty(ret, returned, known);
                        }
                    }
                }
                open.fix
                    .extend(undeclared.into_iter().filter(|s| !in_result.contains(s)));
                if let ast::ArrowBody::Expr(e) = body {
                    self.open_slots(e, ret, known, open);
                }
            }
            ast::ExprKind::Array(xs) => {
                if let Some(elem) = self.cx.ty.array_elem(core) {
                    for x in xs {
                        self.open_slots(x, elem, known, open);
                    }
                }
            }
            ast::ExprKind::Object(props) => {
                // A type parameter the object type has as a type argument but no field of it
                // names (`Pair<A, B = A[]>` with no `B` field): the literal offers it nothing.
                if let Some((d, targs)) = self.adt_of(core) {
                    let field_tys: Vec<TyId> = match self.cx.adt(d) {
                        Some(a) => a.fields.iter().map(|f| f.ty).collect(),
                        None => vec![],
                    };
                    let mut in_fields = vec![];
                    for f in field_tys {
                        let f = self.cx.subst(f, &targs);
                        crate::types::collect_params(&self.cx.ty, f, &mut in_fields);
                    }
                    let mut named = vec![];
                    for &t in &targs {
                        crate::types::collect_params(&self.cx.ty, t, &mut named);
                    }
                    open.fix
                        .extend(named.into_iter().filter(|s| !in_fields.contains(s)));
                }
                // An interface's method that an arrow member declares fewer parameters for
                // (`handler: async () => …` for `handler(args: HandlerArgs<S>): R`): a slot only
                // the left-out parameters name has no other source (#5216).
                self.left_out_method_slots(core, props, open);
                // From the last: a later field replaces an earlier one of that name
                // (`{ ...base, v: 1 }`), so it is the candidate.
                for prop in props.iter().rev() {
                    match prop {
                        ast::ObjectProp::KeyValue(key, value) if context_sensitive(value) => {
                            if let Some((_, t)) = self.field_of(core, &key.name) {
                                self.open_slots(value, t, known, open);
                            }
                        }
                        // An annotated arrow that declares fewer parameters than its field's
                        // function type (`{ app: (url: string) => … }` for `app: (url: string,
                        // platform: P) => string`): its annotations are candidates, and a slot
                        // only the positions it leaves out name gets no other (#5215: sigx's
                        // `createFetchHandler<TPlatform = unknown>`), as in `open_slots`.
                        ast::ObjectProp::KeyValue(key, value)
                            if self.leaves_out(core, key, value) =>
                        {
                            if let Some((_, t)) = self.field_of(core, &key.name) {
                                if let Some(found) = self.remembered_type(value) {
                                    self.cx.match_ty(t, found, known);
                                }
                                self.open_slots(value, t, known, open);
                            }
                        }
                        // A sibling is a candidate first (`{ cb: (x) => …, v: 1 }`), and without
                        // a type of its own it is checked with the literal.
                        ast::ObjectProp::KeyValue(key, value) => {
                            self.sibling_candidate(core, &key.name, value, known, open);
                        }
                        ast::ObjectProp::Shorthand(name) => {
                            let value = synth(ast::ExprKind::Ident(name.clone()), name.span);
                            self.sibling_candidate(core, &name.name, &value, known, open);
                        }
                        ast::ObjectProp::Spread(value) => {
                            let Some(found) = self.remembered_type(value) else {
                                continue;
                            };
                            let found = self.cx.ty.core(found).unwrap_or(found);
                            let Some((d, targs)) = self.adt_of(found) else {
                                continue;
                            };
                            let names: Vec<(String, TyId)> = match self.cx.adt(d) {
                                Some(a) => {
                                    a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect()
                                }
                                None => continue,
                            };
                            for (name, from) in names {
                                if let Some((_, t)) = self.field_of(core, &name) {
                                    if open.keep_named(self.cx, t) {
                                        let from = self.cx.subst(from, &targs);
                                        self.cx.match_ty(t, from, known);
                                    }
                                }
                            }
                        }
                        ast::ObjectProp::Method(_) => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// The slots of `pty` that the object literal `arg` offers nothing (`open_slots`): one no
    /// field of its type names (`Pair<A, B>` with no `B` field), one only the parameters an
    /// annotated arrow field leaves out name. `arg_order` checks such a literal after the
    /// arguments that may give them (#5215).
    pub(super) fn unoffered_slots(&mut self, c: &Callable, arg: &ast::Expr, pty: TyId) -> Vec<u32> {
        if !matches!(strip_parens(arg).kind, ast::ExprKind::Object(_)) {
            return vec![];
        }
        let mut known = vec![None; c.slot_names.len()];
        let mut open = OpenSlots::default();
        let before = self.cx.diags.len();
        self.open_slots(arg, pty, &mut known, &mut open);
        self.cx.diags.truncate(before);
        open.fix
    }

    /// The slots only the parameters that arrow members of `props` leave out of the methods of
    /// interface `core` name (not those of the parameters they declare or of the result).
    fn left_out_method_slots(
        &mut self,
        core: TyId,
        props: &[ast::ObjectProp],
        open: &mut OpenSlots,
    ) {
        let TyKind::Dyn(d, args) = self.cx.ty.kind(core).clone() else {
            return;
        };
        if self.cx.dynamic(core).is_some() {
            return;
        }
        let Some(info) = self.cx.iface(d) else {
            return;
        };
        let methods: Vec<(String, Vec<TyId>, TyId)> = (info.methods.iter())
            .filter(|m| m.generics.names.is_empty() && !m.is_getter)
            .map(|m| {
                (
                    m.name.clone(),
                    m.params.iter().map(|p| p.ty).collect(),
                    m.ret,
                )
            })
            .collect();
        for prop in props {
            let ast::ObjectProp::KeyValue(key, value) = prop else {
                continue;
            };
            let ast::ExprKind::Arrow { params, .. } = &strip_parens(value).kind else {
                continue;
            };
            if params.iter().any(|p| p.rest) {
                continue;
            }
            let Some((_, ps, ret)) = methods.iter().find(|(n, ..)| *n == key.name) else {
                continue;
            };
            if params.len() >= ps.len() {
                continue;
            }
            let mut kept = vec![];
            for t in ps[..params.len()].iter().chain([ret]) {
                let t = self.cx.subst(*t, &args);
                crate::types::collect_params(&self.cx.ty, t, &mut kept);
            }
            let mut left = vec![];
            for t in &ps[params.len()..] {
                let t = self.cx.subst(*t, &args);
                crate::types::collect_params(&self.cx.ty, t, &mut left);
            }
            open.fix
                .extend(left.into_iter().filter(|s| !kept.contains(s)));
        }
    }

    /// Is `value` an arrow (without a rest parameter) that declares fewer parameters than the
    /// function type of `core`'s field `key`?
    fn leaves_out(&mut self, core: TyId, key: &ast::Ident, value: &ast::Expr) -> bool {
        let ast::ExprKind::Arrow { params, .. } = &strip_parens(value).kind else {
            return false;
        };
        if params.iter().any(|p| p.rest) {
            return false;
        }
        let Some((_, t)) = self.field_of(core, &key.name) else {
            return false;
        };
        let t = self.cx.ty.core(t).unwrap_or(t);
        match self.cx.ty.kind(t) {
            TyKind::FnPtr {
                params: ptys, rest, ..
            } => !rest && params.len() < ptys.len(),
            _ => false,
        }
    }

    /// Field `name` of the object type `core` given `value`, next to a context-sensitive arrow:
    /// the type parameters its type names are inferred from `value`.
    fn sibling_candidate(
        &mut self,
        core: TyId,
        name: &str,
        value: &ast::Expr,
        known: &mut [Option<TyId>],
        open: &mut OpenSlots,
    ) {
        let Some((_, t)) = self.field_of(core, name) else {
            return;
        };
        // A literal for a tuple with a spread (`{ t: ["a", 1] }` for `{ t: [string, ...A] }`):
        // on its own it is an array, which a spread can't take; the argument's check types it as
        // the tuple (`args`, `type_level.open_rest`) and infers the spread from that.
        if self.cx.has_tuple_rest(t) && super::tuple_rest_lit::holds_literal(value) {
            return;
        }
        // A literal that is a member of its own of the field's union (`{ v: false }` for `{ v: T |
        // false }`): the member takes it, so it is a candidate for no type parameter
        // (member_fields.rs), where on its own it widens (`boolean`) and would fix `T`.
        // So is a nothing the field's type holds (`{ v: null }` for `{ v: T | null }`).
        if self.literal_member(t, value).is_some() || self.nothing_lit_held(value, t) {
            return;
        }
        // A nested literal (`{ in: { v: "none" } }`): each of its fields is a candidate or not on
        // its own, as these are; typed as a whole, its literals would widen.
        if let ast::ExprKind::Object(props) = &strip_parens(value).kind {
            let inner = self.cx.ty.core(t).unwrap_or(t);
            let plain = (props.iter()).all(|p| matches!(p, ast::ObjectProp::KeyValue(..)));
            if plain && self.adt_of(inner).is_some() {
                for p in props {
                    if let ast::ObjectProp::KeyValue(key, v) = p {
                        self.sibling_candidate(inner, &key.name, v, known, open);
                    }
                }
                return;
            }
        }
        if open.keep_named(self.cx, t) {
            if let Some(found) = self.remembered_type(value) {
                self.cx.match_ty(t, found, known);
            }
        }
    }
}

/// The slots [`FnCx::fix_for_context_sensitive`] looks at.
#[derive(Default)]
struct OpenSlots {
    /// In the parameter types of a context-sensitive arrow.
    fix: Vec<u32>,
    /// Also in a sibling of that arrow in an object literal, which infers them.
    keep: Vec<u32>,
}

impl OpenSlots {
    /// Adds the type parameters `t` names to `keep`: are there any?
    fn keep_named(&mut self, cx: &crate::ctx::Ctx<'_>, t: TyId) -> bool {
        let before = self.keep.len();
        crate::types::collect_params(&cx.ty, t, &mut self.keep);
        self.keep.len() > before
    }
}

/// Is `e` a literal, which takes its type from what it is passed for when it can?
fn literal_arg(e: &ast::Expr) -> bool {
    match &strip_parens(e).kind {
        ast::ExprKind::Lit(_)
        | ast::ExprKind::Array(_)
        | ast::ExprKind::NumArray(_)
        | ast::ExprKind::Object(_) => true,
        ast::ExprKind::New { class, .. } => {
            matches!(&class.kind, ast::TypeExprKind::Named { args, .. } if args.is_empty())
        }
        _ => untyped(e),
    }
}

/// Does `e` need its type from the parameter it is passed for: an arrow with a parameter neither
/// annotated nor defaulted, or an array or object literal or arrow result holding one? TypeScript
/// checks these after every other argument.
pub(super) fn context_sensitive(e: &ast::Expr) -> bool {
    match &strip_parens(e).kind {
        ast::ExprKind::Arrow { params, body, .. } => {
            params.iter().any(|p| p.ty.is_none() && p.default.is_none())
                || matches!(body, ast::ArrowBody::Expr(b) if context_sensitive(b))
        }
        ast::ExprKind::Array(xs) => xs.iter().any(context_sensitive),
        ast::ExprKind::Object(props) => props
            .iter()
            .any(|p| matches!(p, ast::ObjectProp::KeyValue(_, v) if context_sensitive(v))),
        _ => false,
    }
}
