//! A tuple where an array is expected (`[string, number]` as `readonly (string | number)[]`,
//! #4885). In JavaScript the tuple is an array, and TypeScript passes that one array on:
//!
//! - where a read-only array is expected, an existing tuple is a view of that tuple (velt_vir
//!   lower/array_view.rs), so a later write to the tuple shows through the array, as in Node,
//!   and nothing writes through the view. A call's result is viewed too: whether its callee
//!   returns a new tuple or one it keeps makes no difference to a view. A literal is rebuilt.
//!   A tuple whose elements a view could read as another type is refused (`unread_elements`);
//! - where a mutable array is expected, a fresh tuple (a literal, or the result of a function
//!   that returns new ones, `crate::fresh_returns`) is rebuilt as an array, which nothing else
//!   holds. An existing one is refused: a `push` through the array would have to lengthen the
//!   tuple, whose length is fixed. TypeScript allows it.
//!
//! A `T[]` parameter given a tuple infers `T` as the union of its elements' types
//! ([`FnCx::match_arg`]).
//!
//! `[...t]` copies a tuple into a new array ([`FnCx::spread_tuple`]), which is what the error
//! for a refused one says to write.
//!
//! A tuple inside the tuple may be one other code holds, so where an array is expected for it,
//! only a read-only one will do, also in a fresh tuple.

use velt_common::{Diagnostic, Span};

use crate::any::Dynamic;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::fresh_returns::fresh_callees;
use crate::hir::{self, DefId, ExprKind as H, LitValue, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is `from` a tuple type each of whose elements converts to the element type of the array
    /// type `to`?
    pub(super) fn tuple_fits_array(&mut self, from: TyId, to: TyId) -> bool {
        let (TyKind::Tuple(xs), &TyKind::Array(u)) =
            (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to))
        else {
            return false;
        };
        xs.into_iter().all(|x| self.tuple_element_fits(x, u))
    }

    pub(super) fn tuple_element_fits(&mut self, x: TyId, u: TyId) -> bool {
        let dynamic = matches!(self.cx.dynamic(u), Some(Dynamic::Any | Dynamic::Unknown));
        let branded = self.cx.brand_base(x).is_some_and(|b| b == u);
        if dynamic || branded || self.converts_to(x, u) {
            return true;
        }
        let core = self.cx.ty.core(u).unwrap_or(u);
        if self.cx.ty.is_readonly_array(core) && self.tuple_fits_array(x, core) {
            return true;
        }
        if self.cx.erased_alike(x, u) {
            return self.cx.readonly_widens(x, u, true, 0);
        }
        // Function types equal but for their error-set variables, as in `try_coerce_typed`.
        self.cx.fn_sites.use_vars && self.cx.unify_err_vars(x, u)
    }

    /// The tuple `h` where a read-only array is expected, as the array type `wide` (its mutable
    /// twin, module docs). `Err(h)` when an element doesn't convert.
    pub(super) fn tuple_as_readonly(
        &mut self,
        h: hir::Expr,
        wide: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.tuple_fits_array(h.ty, wide) || self.cx.holds_lock(h.ty) {
            return Err(h);
        }
        // A value made up to ask whether one type converts to another (an object's field, an
        // array's element, read through `any`): there the `any` would hold a copy of the tuple,
        // not the tuple, so the types don't convert.
        if matches!(h.kind, H::Lit(hir::Lit::Unit)) {
            return Err(h);
        }
        // A tuple of a type parameter's values converts per instantiation: not a view.
        let generic = self.cx.has_type_params(h.ty) || self.cx.has_type_params(wide);
        let rebuild = match fresh_callees(&h) {
            Some(callees) => generic || callees.is_empty(),
            None => false,
        };
        if rebuild {
            return self.widen_fresh(h, wide);
        }
        if generic {
            return Err(h);
        }
        if self.unread_elements(h.ty, wide).is_some() {
            return Err(h);
        }
        self.viewed_tuple(h, wide)
    }

    /// Has a tuple of type `t` a view as the read-only array type `u`, as an element of a
    /// read-only array of such ones (`readonly (readonly (string | number)[])[]`)?
    pub(super) fn tuples_viewed(&mut self, t: TyId, u: TyId) -> bool {
        let core = self.cx.ty.core(u).unwrap_or(u);
        matches!(self.cx.ty.kind(t), TyKind::Tuple(_))
            && self.cx.ty.is_readonly_array(core)
            && self.tuple_element_fits(t, u)
            && !self.cx.holds_lock(t)
            && !self.cx.has_type_params(t)
            && !self.cx.has_type_params(u)
            && self.unread_elements(t, core).is_none()
    }

    /// A view of the tuple (or array) `h` as the array type `wide`. `Err(h)` in generic code,
    /// or for a made-up value (above).
    pub(super) fn viewed_tuple(
        &mut self,
        h: hir::Expr,
        wide: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let generic = self.cx.has_type_params(h.ty) || self.cx.has_type_params(wide);
        if generic || matches!(h.kind, H::Lit(hir::Lit::Unit)) {
            return Err(h);
        }
        self.keep_viewed(&h);
        self.through_any(h, wide)
    }

    /// Why the tuple type `from` has no view as the array type `to`: an element, also of a
    /// tuple inside it, whose value can't be read out of an `any` as its type yet (an enum, a
    /// number or boolean literal), or can be read as two members of the union it becomes
    /// ([`Self::taken_twice`]). `None` when it has one.
    fn unread_elements(&mut self, from: TyId, to: TyId) -> Option<&'static str> {
        let (TyKind::Tuple(xs), &TyKind::Array(u)) =
            (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to))
        else {
            return None;
        };
        self.unread_in(&xs, u)
    }

    /// [`Self::unread_elements`] for a tuple of `xs` as an array of `u`s.
    pub(super) fn unread_in(&mut self, xs: &[TyId], u: TyId) -> Option<&'static str> {
        let members = self.members_or_self(u);
        let parts: Vec<TyId> = (xs.iter()).flat_map(|&x| self.members_or_self(x)).collect();
        let number = |cx: &Ctx, t: TyId| {
            let value = cx.lit_value(t);
            matches!(value, Some(LitValue::Int(..) | LitValue::Float(..)))
        };
        // The `any` of a number literal has the literal's number type, which `number` alone
        // takes, and a union with `number` in it does not.
        if members.iter().any(|&m| number(self.cx, m))
            || (members.len() > 1 && parts.iter().any(|&p| number(self.cx, p)))
        {
            return Some("with elements of a number literal type");
        }
        let boolean = |&m: &TyId| matches!(self.cx.lit_value(m), Some(LitValue::Bool(_)));
        if members.iter().any(boolean) {
            return Some("with elements of a boolean literal type");
        }
        if self.cx.enum_in(u) || xs.iter().any(|&x| self.cx.enum_in(x)) {
            return Some("with elements of an enum type");
        }
        // Read back out of an `any`, whose values have no types by position.
        if self.cx.holds_array_rest(u, 0) {
            return Some("with elements that have a tuple type with an array rest");
        }
        if parts.iter().any(|&p| self.taken_twice(p, &members)) {
            return Some("with elements that fit two members of the union");
        }
        // Read as its generic base class, whose test takes no subclass (`own_test_takes`).
        let untaken = parts.iter().any(|&p| {
            self.cx.class_of(p).is_some() && !members.iter().any(|&m| self.own_test_takes(p, m))
        });
        if untaken {
            return Some("with elements of a subclass of a generic class");
        }
        let core = self.cx.ty.core(u).unwrap_or(u);
        // Inside a union (`readonly (readonly Level[] | string)[]`) too, where the tuple is not
        // a member itself.
        let arrays = self.readonly_members(core);
        let members = self.cx.union_members(core).unwrap_or_default();
        (xs.iter().filter(|x| !members.contains(x)))
            .flat_map(|&x| arrays.iter().map(move |&a| (x, a)))
            .find_map(|(x, a)| self.unread_elements(x, a))
    }

    /// May the read of an element of type `x` take it as two of the union's `members`? A view
    /// tests the value, not its type in the tuple, so the element would become whichever member
    /// comes first (`v[i] as X` fails, `v.indexOf(t[i])` finds nothing). These are the tests of
    /// velt_vir: the members' own (lower/any_set.rs `any_unbox_union`), then, for a value that
    /// is none of them, the later ones (lower/any_unbox_slow.rs).
    fn taken_twice(&mut self, x: TyId, members: &[TyId]) -> bool {
        // An interface value is in the `any` as the object it holds, whose type is no member. Any
        // other value is there as its type, so only one converted to a member comes to them.
        let later = matches!(self.cx.ty.kind(x), TyKind::Dyn(..)) || !members.contains(&x);
        let taking = members
            .iter()
            .filter(|&&m| self.own_test_takes(x, m) || (later && self.later_test_takes(x, m)));
        taking.count() > 1
    }

    /// May a value of type `x` be one of the type `m` itself: an instance of the class or of a
    /// subclass (`x` may be its base class, or an interface one of them implements), or the
    /// string of a string literal type? A generic class (`Box<number>`) takes only its own type,
    /// not a subclass.
    fn own_test_takes(&mut self, x: TyId, m: TyId) -> bool {
        if m == x {
            return true;
        }
        let iface = match *self.cx.ty.kind(x) {
            TyKind::Dyn(iface, _) => Some(iface),
            TyKind::Adt(..) | TyKind::Literal(LitValue::Str(_)) => None,
            _ => return false,
        };
        let class = self.cx.class_of(m);
        if iface.is_none() && class.as_ref().is_some_and(|(_, args)| !args.is_empty()) {
            return false;
        }
        if self.converts_to(x, m) || self.converts_to(m, x) {
            return true;
        }
        match (iface, class) {
            (Some(iface), Some((class, _))) => self.holds_class(class, iface),
            _ => false,
        }
    }

    /// May a value of type `x` that is of none of the members' own types be taken as `m`: any
    /// array as an array, any other object as a record, and one implementing an interface as that
    /// interface (an object type or a class may implement any two)? The test by literal fields
    /// takes none wrongly: it runs only where each object and interface member has its own.
    fn later_test_takes(&mut self, x: TyId, m: TyId) -> bool {
        let iface = match *self.cx.ty.kind(x) {
            TyKind::Dyn(iface, _) => Some(iface),
            _ => None,
        };
        let array = matches!(self.cx.ty.kind(x), TyKind::Array(_) | TyKind::Tuple(_));
        match *self.cx.ty.kind(m) {
            TyKind::Array(elem) => match iface {
                Some(iface) => {
                    let any_array = self.cx.ty.array(elem);
                    self.cx.find_impl(any_array, iface).is_some()
                }
                None => array,
            },
            TyKind::Dyn(..) => iface.is_some(),
            _ => !array && self.cx.is_object_ty(x) && self.record_args(m).is_some(),
        }
    }

    /// The members of the union `t` (or of its payload), or the type itself.
    fn members_or_self(&mut self, t: TyId) -> Vec<TyId> {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.cx.union_members(core).unwrap_or_else(|| vec![core])
    }

    /// The read-only array types among `t`'s members (`t` itself when it is no union).
    fn readonly_members(&mut self, t: TyId) -> Vec<TyId> {
        let mut members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        members.retain(|&m| self.cx.ty.is_readonly_array(m));
        members
    }

    /// [`Self::tuple_fits_array`], or it would if a tuple inside `from` converted to a read-only
    /// array that is a member of a union, as TypeScript has it: what the report calls a limit.
    fn tuple_fits_in_union(&mut self, from: TyId, to: TyId) -> bool {
        let (TyKind::Tuple(xs), &TyKind::Array(u)) =
            (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to))
        else {
            return false;
        };
        let core = self.cx.ty.core(u).unwrap_or(u);
        let arrays = self.readonly_members(core);
        xs.into_iter().all(|x| {
            self.tuple_element_fits(x, u) || arrays.iter().any(|&a| self.tuple_fits_in_union(x, a))
        })
    }

    /// A view is of the one tuple Node evaluates: the module constants in `h` are kept in the
    /// module state (`crate::kept_consts`), not evaluated at each use.
    fn keep_viewed(&mut self, h: &hir::Expr) {
        let mut consts = Constants::default();
        crate::visit_ref::expr(h, &mut consts);
        for (d, ty) in consts.0 {
            let whole = matches!(
                self.cx.ty.kind(ty),
                TyKind::Tuple(_) | TyKind::Adt(..) | TyKind::Array(_) | TyKind::Option(..)
            );
            if whole {
                crate::kept_consts::keep(self.cx, d);
            }
        }
    }

    /// `{ let src = h; [<src[0]>, <src[1]>, …] }` as the array type `arr`: each element shared
    /// out of the fresh tuple and converted.
    pub(super) fn tuple_rebuilt(&mut self, h: hir::Expr, arr: TyId) -> hir::Expr {
        let span = h.span;
        let (TyKind::Tuple(xs), &TyKind::Array(u)) =
            (self.cx.ty.kind(h.ty).clone(), self.cx.ty.kind(arr))
        else {
            panic!("ICE: tuple_rebuilt of a non-tuple or as a non-array");
        };
        let mut lets = vec![];
        let values = self.converted_elements(h, vec![u; xs.len()], &mut lets);
        let lit = self.mk(H::ArrayLit(values), arr, span);
        self.with_lets(lets, lit)
    }

    /// The first of the elements `xs` that doesn't fit its position's type in `want` only for
    /// being a function with properties that a member of that type sees as one whose call
    /// can't be made (`never_call_view`): `(k, x, member)`. An assignment converts it, the same
    /// function; a view doesn't read it back as that member yet (#5373).
    pub(super) fn never_call_element(
        &mut self,
        xs: &[TyId],
        want: &[TyId],
    ) -> Option<(usize, TyId, TyId)> {
        for (k, (&x, &w)) in xs.iter().zip(want).enumerate() {
            if self.tuple_element_fits(x, w) {
                continue;
            }
            let core = self.cx.ty.core(w).unwrap_or(w);
            let members = self.cx.union_members(core).unwrap_or_else(|| vec![core]);
            if let Some(&m) = members.iter().find(|&&m| self.cx.never_call_view(x, m)) {
                return Some((k, x, m));
            }
        }
        None
    }

    /// Reports the tuple `found` as the view `expected` with element `k` of type `x` a
    /// function with properties that `m` sees as one whose call can't be made (#5373). A new
    /// array written in a literal converts the elements one by one.
    pub(super) fn never_call_element_error(
        &mut self,
        expected: TyId,
        found: &hir::Expr,
        (k, x, m): (usize, TyId, TyId),
    ) {
        let what = self.value_name(found);
        let (f, e) = (self.cx.display(found.ty), self.cx.display(expected));
        let (x, m) = (self.cx.display(x), self.cx.display(m));
        self.cx.error(
            Diagnostic::error(
                format!("using {what} (the tuple `{f}`) as `{e}` is not supported yet with a function with properties at other type arguments (#5373)"),
                found.span,
            )
            .with_note(format!("element {k} is `{x}`, which converts to `{m}` as the same function, whose call can't be made; a read through the view doesn't give it back as one yet"))
            .with_note("write its elements in a literal (`[t[0], t[1]]`), which converts each one"),
        );
    }

    /// Reports an existing tuple where a mutable array is expected (module docs), or a
    /// read-only one there is no view for (in generic code, [`Self::unread_elements`]), when its
    /// elements convert: `false` for any other mismatch.
    pub(super) fn tuple_shared_error(&mut self, expected: TyId, found: &hir::Expr) -> bool {
        let Some(arr) = self.array_member(expected) else {
            return false;
        };
        if let (TyKind::Tuple(xs), TyKind::Array(elem)) = (
            self.cx.ty.kind(found.ty).clone(),
            self.cx.ty.kind(arr).clone(),
        ) {
            let want = vec![elem; xs.len()];
            if let Some(off) = self.never_call_element(&xs, &want) {
                self.never_call_element_error(expected, found, off);
                return true;
            }
        }
        // Its type was reported already.
        if matches!(self.cx.ty.kind(found.ty), TyKind::Tuple(_)) && self.cx.ty.has_error(found.ty) {
            return true;
        }
        let in_union = !self.tuple_fits_array(found.ty, arr);
        if in_union && !self.tuple_fits_in_union(found.ty, arr) {
            return false;
        }
        let TyKind::Array(elem) = *self.cx.ty.kind(arr) else {
            return false;
        };
        let generic = self.cx.has_type_params(found.ty) || self.cx.has_type_params(arr);
        let to_readonly = self.cx.ty.is_readonly_array(arr);
        let why = match generic {
            true => "in generic code",
            false => match self.unread_elements(found.ty, arr) {
                Some(why) => why,
                None if in_union => "with a tuple inside it where a union is expected",
                None if to_readonly => return false,
                None => "",
            },
        };
        let readonly = self.cx.ty.readonly_array(elem);
        let what = self.value_name(found);
        let (f, a, r) = (
            self.cx.display(found.ty),
            self.cx.display(arr),
            self.cx.display(readonly),
        );
        let core = self.cx.ty.core(elem).unwrap_or(elem);
        let copy = match self.place_text(found) {
            _ if in_union
                || (!why.is_empty() && matches!(self.cx.ty.kind(core), TyKind::Array(_))) =>
            {
                "copy it, and the tuples inside it, into new arrays".into()
            }
            Some(name) => format!("copy it: `[...{name}]`"),
            None => "copy its elements into a new array (`[...(…)]`)".into(),
        };
        let d = match to_readonly {
            true => Diagnostic::error(
                format!("using {what} (the tuple `{f}`) as `{a}` is not supported yet {why}"),
                found.span,
            )
            .with_note(copy),
            false => Diagnostic::error(
                format!("cannot use {what} (the tuple `{f}`) as the mutable array `{a}`"),
                found.span,
            )
            .with_note("the array would be the same value as the tuple, as in JavaScript, and a tuple's length is fixed: a `push` or `pop` through the array could not change it")
            .with_note(match why {
                "" => format!("{copy}, or take a `{r}`, which the tuple converts to"),
                _ => copy,
            }),
        };
        self.cx.error(d);
        true
    }

    /// Infers from an argument of type `actual` for a parameter of type `pat`, as `match_ty`
    /// does, and for a `T[]` parameter (or one or nothing) given a tuple: `T` is the union of
    /// its elements' types, as in TypeScript. Only for an argument: elsewhere a type that
    /// matches is taken as it is, and a tuple is no array without a conversion.
    pub(super) fn match_arg(&mut self, pat: TyId, actual: TyId, slots: &mut [Option<TyId>]) {
        let core = self.cx.ty.core(pat).unwrap_or(pat);
        let (&TyKind::Array(elem), TyKind::Tuple(xs)) =
            (self.cx.ty.kind(core), self.cx.ty.kind(actual).clone())
        else {
            self.cx.match_ty(pat, actual, slots);
            return;
        };
        let union = self.cx.elements_union(&xs, Span::DUMMY);
        self.cx.match_ty(elem, union, slots);
    }

    /// The one type of the promises `xs` (`promise_array`), `None` for other elements.
    fn promises_union(&mut self, xs: &[TyId]) -> Option<TyId> {
        let (&first, rest) = xs.split_first()?;
        if !matches!(self.cx.ty.kind(first), TyKind::Promise(..)) {
            return None;
        }
        (rest.iter()).try_fold(first, |t, &x| self.join_promises(t, x))
    }

    /// The spread source `h` of an array literal of `exp_elem` elements (`[...t]`), where it
    /// is a tuple: a new array of its elements, shared out of it. Anything else as it is.
    pub(super) fn spread_tuple(&mut self, h: hir::Expr, exp_elem: Option<TyId>) -> hir::Expr {
        let TyKind::Tuple(xs) = self.cx.ty.kind(h.ty).clone() else {
            return h;
        };
        if self.open_tuple_rest(h.ty).is_some()
            || self.cx.ty.has_error(h.ty)
            || self.cx.holds_lock(h.ty)
        {
            return h;
        }
        let wanted = exp_elem.filter(|&u| {
            (xs.iter()).all(|&x| self.tuple_element_fits(x, u) || self.spread_fits(x, u))
        });
        let elem = match wanted.or_else(|| self.promises_union(&xs)) {
            Some(u) => u,
            None => self.cx.elements_union(&xs, Span::DUMMY),
        };
        let arr = self.cx.ty.array(elem);
        let h = self.share_if_place(h);
        self.tuple_rebuilt(h, arr)
    }
}

/// The globals an expression reads, with their types.
#[derive(Default)]
struct Constants(Vec<(DefId, TyId)>);

impl crate::visit_ref::Visit for Constants {
    fn expr(&mut self, e: &hir::Expr) {
        if let H::Global(d) = e.kind {
            self.0.push((d, e.ty));
        }
    }
}

impl Ctx<'_> {
    /// Does a freshness check recorded after the first `from` rebuild a tuple as an array?
    pub(crate) fn rebuilds_tuple(&self, from: usize) -> bool {
        (self.fresh_checks.iter().skip(from)).any(|c| {
            matches!(self.ty.kind(c.from), TyKind::Tuple(_))
                && matches!(self.ty.kind(c.to), TyKind::Array(_))
        })
    }
}
