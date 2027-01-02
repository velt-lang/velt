//! The keys of an object spread into a component element that the props' type doesn't name
//! (`<K {...t} />` with `t: { id: string; z: number }` and `K(p: { id: string })`), and those of a
//! `Record`, which no type names (#6973). In JavaScript the props have them all.
//!
//! The props' type has no room for them, so they are left out where nothing shows it. Where the
//! program could tell (`crate::object_copies::left_out`: it lists, prints or serializes the props, or
//! spreads what is left of them), it is checked again and the element takes them as keys its props'
//! type lacks (`crate::extra_keys`): the object is spread twice, first as an `{}` that keeps every
//! key, `t as any as {}`, and then its fields as before. So a key that both give has its typed value,
//! in the place the object lists it at.

use velt_common::Span;

use super::super::key_order_sites::PlanItem;
use super::key::KEY;
use super::props::{is_constant, Filled};
use crate::body::FnCx;
use crate::hir::{self, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// Whether a spread's source has a field, when that is asked, and the field's value.
pub(super) type Two = (Option<hir::Expr>, hir::Expr);

impl FnCx<'_, '_> {
    /// The plan's parts for all keys of the spread source `base` (where `there`, of one that may be
    /// missing, says it is), which the props are given before its fields; `None` in a program without `any`. The names in `taken` go to the JSX provider, not to the props.
    pub(super) fn whole_spread(
        &mut self,
        (base, there): (hir::Expr, Option<hir::Expr>),
        taken: &[String],
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<Vec<PlanItem>> {
        let any = self.any_ty()?;
        let span = base.span;
        let record = self.record_args(base.ty).is_some();
        let named = self.field_names(base.ty).unwrap_or_default();
        let shared = self.share_if_place(base);
        let held = self.coerce(shared, any);
        let empty = self.cx.anon_type(&[], self.module);
        let mut whole = self.cast_dynamic(held, empty);
        if let Some(there) = there {
            // Nothing is spread of a source that is missing.
            let (d, _) = self.cx.anon_def(&[], self.module);
            let none = self.finish_struct(d, vec![], vec![], None, span);
            whole = self.spread_if(there, whole, none, span);
        }
        let whole = self.temp(crate::spread_sources::WHOLE, whole, lets);
        for name in std::iter::once(KEY).chain(taken.iter().map(String::as_str)) {
            if !record && !named.iter().any(|n| n == name) {
                continue;
            }
            let object = self.share_if_place(whole.clone());
            let object = self.coerce(object, any);
            let name = self.str_lit(name, span);
            let name = self.coerce(name, any);
            let gone = hooks::any_delete_fault(ty::Any::of(object), ty::Any::of(name));
            let gone = gone.emit(self, self.cx.ty.bool_, span);
            lets.push(hir::Stmt {
                kind: hir::StmtKind::Expr(gone),
                span,
            });
        }
        let own = self.spread_read.fieldless.replace(whole);
        let items = self.plan_sources(&[]);
        self.spread_read.fieldless = own;
        Some(items)
    }

    /// Notes for each of `lost`, a spread and what it gives, that an element's props are made without
    /// those names. `types`: the props' type as the component declares it, which a generic one's body
    /// shows, and at the element's type arguments.
    pub(super) fn note_lost_props(&mut self, types: [TyId; 2], lost: Vec<(Span, Vec<String>)>) {
        let kept = self.field_names(types[1]).unwrap_or_default();
        let types = &types[usize::from(types[0] == types[1])..];
        for (at, gone) in lost {
            let left = &mut self.cx.object_copies.left_out;
            // Only what the program shows asks for them, as for a variable with a written type: no
            // error is mended by them.
            if left.note_written(at) {
                for &t in types {
                    left.note(t, (kept.clone(), gone.clone()), at);
                }
            }
        }
    }

    /// A spread's value `h` of field `i`, where the source has it (`there`, when that is asked); the
    /// earlier attribute's stays where it doesn't, as in `{ ...a, ...b }`. `optional`: the source may
    /// lack it.
    pub(super) fn over_earlier(
        &mut self,
        filled: &mut Filled,
        (i, optional): (usize, bool),
        (there, h): Two,
    ) -> hir::Expr {
        let ty = self.cx.subst_known(filled.fields[i].1, &filled.slots);
        let (Some(prev), Some(at)) = (filled.values[i].take(), filled.seq[i]) else {
            return h;
        };
        // `n={1} {...partial}`: a field that can't hold `undefined` keeps the earlier value.
        let lacks = optional
            && self.cx.ty.nothing_of(ty).is_none()
            && self.present_payload(h.ty) == Some(ty)
            && self.cx.ty.nothing_of(h.ty) == Some(hir::Nothing::Undefined);
        let fits = lacks || there.is_some() && self.would_convert(h.clone(), ty);
        if !fits || !self.would_convert(prev.clone(), ty) {
            return h;
        }
        let (span, mut stmts) = (h.span, vec![]);
        let prev = match is_constant(&prev) {
            true => prev,
            false => self.moved_temp(prev, &mut stmts),
        };
        filled.staged.push((at, stmts));
        let prev = self.coerce(prev, ty);
        match there.filter(|_| !lacks) {
            Some(there) => {
                let h = self.coerce(h, ty);
                self.spread_if(there, h, prev, span)
            }
            None => self.nullish_exprs(h, prev, span),
        }
    }

    /// Field `i` was given an arrow function, which is checked after the spreads that come after
    /// it: what they give takes its place here.
    pub(super) fn spreads_over_arrow(&mut self, filled: &mut Filled, i: usize) {
        for (at, seq, two) in std::mem::take(&mut filled.over_arrow) {
            if at.0 != i {
                filled.over_arrow.push((at, seq, two));
                continue;
            }
            let h = self.over_earlier(filled, at, two);
            filled.values[i] = Some(h);
            filled.seq[i] = Some(seq);
        }
    }
}

impl Filled {
    /// Whether attribute `seq` comes after an arrow function for `name`.
    pub(super) fn after_arrow(&self, seq: usize, name: &str) -> bool {
        (self.arrows.iter()).any(|(at, n)| *at < seq && n == name)
    }
}
