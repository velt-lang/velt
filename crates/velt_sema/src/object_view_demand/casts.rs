//! The places of the program where a dynamic value is converted to an object type: a cast, or a value
//! given where such a type is expected ([`Views::casts`](super::Views::casts)).

use velt_common::Span;

use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::record_cast_views::made_dynamic;

/// How a dynamic value gets to an object type (`FnCx::note_view_cast`).
#[derive(Clone, Copy)]
enum Target {
    /// `x as Holder` ([`Views::targets`]).
    Cast,
    /// As a member of the union it is cast to ([`Views::members`]).
    Member,
    /// Without a cast ([`Views::given`]).
    Given,
}

impl FnCx<'_, '_> {
    /// `h`, what a cast in the program's source made of its value: where that is a dynamic value
    /// converted to an object type (or a type parameter, which may be one), a place a view may
    /// be made ([`Views::casts`]).
    pub(crate) fn note_view_cast(&mut self, h: &hir::Expr) {
        self.note_view_cast_in(h, Target::Cast);
    }

    /// [`Self::note_view_cast`] of a dynamic value given where an object type is expected, without a
    /// cast (`const r: Row = o`, an argument, a result, a field): one of [`Views::given`].
    pub(crate) fn note_given_view(&mut self, h: &hir::Expr) {
        self.note_view_cast_in(h, Target::Given);
    }

    /// Is the dynamic value `v` a `new Proxy(..)` written there?
    fn makes_proxy(&self, v: &hir::Expr) -> bool {
        match &v.kind {
            H::Block(b) => b.value.as_ref().is_some_and(|v| self.makes_proxy(v)),
            H::ToDyn { expr, .. } => match self.cx.ty.kind(expr.ty) {
                TyKind::Adt(d, _) => self.cx.prelude_adt("Proxy") == Some(*d),
                _ => false,
            },
            H::Call {
                callee: Callee::Def(d, _),
                ..
            } => self.cx.prelude_fn(velt_common::std_hook!(proxy_new_any)) == Some(*d),
            _ => false,
        }
    }

    /// [`Self::note_view_cast`], `to`: a member of the union the cast is to, each converted where
    /// its test holds (`dynamic_to_members`), is noted as one.
    fn note_view_cast_in(&mut self, h: &hir::Expr, to: Target) {
        let member = match to {
            Target::Given => Target::Given,
            _ => Target::Member,
        };
        match &h.kind {
            H::Block(b) => {
                (b.value.iter()).for_each(|v| self.note_view_cast_in(v, member));
                return;
            }
            H::If { then, els, .. } => {
                self.note_view_cast_in(then, member);
                self.note_view_cast_in(els, member);
                return;
            }
            H::Variant { args, .. } => {
                (args.iter()).for_each(|a| self.note_view_cast_in(a, member));
                return;
            }
            H::WrapSome(v) => return self.note_view_cast_in(v, to),
            _ => {}
        }
        let H::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } = &h.kind
        else {
            return;
        };
        let [value] = args.as_slice() else {
            return;
        };
        if self.cx.scopes[self.module].is_std || value.span == Span::DUMMY {
            return;
        }
        let made = self.makes_proxy(value);
        self.cx.object_impls.views.unboxed |= !made && crate::extra_keys::may_keep(self.cx, h.ty);
        // The elements of an array, a tuple or a record converted (`xs as Row[]`, #5879), which its
        // view converts one at a time (std/lang/hooks/array_view.velt): a view of each object, as
        // one converted by itself.
        let mut rows = vec![];
        self.element_types(h.ty, &mut rows);
        if !rows.is_empty() {
            for row in rows {
                // A union's object members, which the glue tells apart by their literal fields
                // (velt_vir `any_unbox_slow/union_literal_fields.rs`).
                let members = self.cx.union_members(row).unwrap_or_else(|| vec![row]);
                for m in members {
                    self.cx.note_element_target(m);
                }
            }
            return;
        }
        let core = self.cx.present(h.ty);
        let param = self.cx.deferred_object(core);
        if !param && !self.cx.is_object_type(core) {
            return;
        }
        match to {
            Target::Cast => self.cx.note_view_target(h.ty),
            Target::Member => self.cx.note_member_target(core),
            Target::Given => return self.cx.note_given_target(core, value.span),
        }
        let from = match &value.kind {
            H::ToDyn { expr, .. } => self.cx.cast_source(expr.ty),
            _ => None,
        };
        let casts = &mut self.cx.object_impls.views.casts_from;
        if !casts.contains(&(from, core)) {
            casts.push((from, core));
        }
        let record = made_dynamic(value).is_some_and(|from| {
            let from = self.cx.present(from);
            self.cx.view_record(from).is_some()
        });
        // A copy of a record is built from the entries, which lowering reads through the member
        // slots (`Ctx::build_records`).
        if self.cx.object_impls.views.built {
            self.cx.note_dyn_members(self.body_def);
        }
        if record && !self.cx.object_impls.views.records.contains(&core) {
            self.cx.object_impls.views.records.push(core);
        }
        // `v as { n: number; tag?: string }` of a `v: T`: the objects it converts are those `T`
        // is where the function is instantiated (`Ctx::generic_cast_views`, #4984).
        if let H::ToDyn { expr, .. } = &value.kind {
            if self.cx.has_type_params(expr.ty) {
                self.cx.object_impls.views.generic = true;
            }
        }
        if !self.cx.object_impls.views.casts.contains(&value.span) {
            self.cx.object_impls.views.casts.push(value.span);
        }
    }

    /// `h`, what `(x as Record<K, V>)[k]` of an `any` makes of the value `x[k]`: an element of
    /// that record.
    pub(crate) fn note_element_cast(&mut self, h: &hir::Expr) {
        let H::Call { args, .. } = &h.kind else {
            return;
        };
        let [value] = args.as_slice() else {
            return;
        };
        if self.cx.scopes[self.module].is_std || value.span == Span::DUMMY {
            return;
        }
        let core = self.cx.present(h.ty);
        for m in self.cx.union_members(core).unwrap_or_else(|| vec![core]) {
            self.cx.note_element_target(m);
        }
        let views = &mut self.cx.object_impls.views;
        views.casts.push(value.span);
        views.element_casts.push(value.span);
    }

    /// The types of the elements of `t`, an array, a tuple or a record (or an optional one), and
    /// of those of its elements that are one themselves; none for another type.
    fn element_types(&self, t: TyId, out: &mut Vec<TyId>) {
        let core = |t: TyId| self.cx.present(t);
        let mut work = vec![core(t)];
        // A type may hold itself (`interface Tree { [k: string]: Tree }`).
        let mut seen: Vec<TyId> = vec![];
        while let Some(t) = work.pop() {
            if seen.contains(&t) {
                continue;
            }
            seen.push(t);
            match self.cx.ty.kind(t) {
                TyKind::Array(e) => work.push(core(*e)),
                TyKind::Tuple(es) => work.extend(es.iter().map(|&e| core(e))),
                _ => match self.record_args(t) {
                    Some((_, v)) => work.push(core(v)),
                    None if seen.len() > 1 => out.push(t),
                    None => {}
                },
            }
        }
    }
}
