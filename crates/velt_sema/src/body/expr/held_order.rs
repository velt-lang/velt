//! The source of a spread that a later part of its literal may replace (#5808):
//! `{ ...arr[0], n: arr.splice(0, 1).length }`, `{ ...x, n: ((x = next()), 1) }`. The fields are
//! read before the later part runs (`written_order.rs`), but the literal's key order and which
//! optional keys it has are looked up in the source when the object is built, after it. So the
//! object is held in a variable of its own where the spread stands, and the plan
//! (`key_order::SPREAD_PLAN`) names that. Lowering reads what the plan needs of the object there and
//! then, and doesn't keep the object (velt_vir `held_order.rs`). An object that has keys its type
//! lacks (#5360) is held as it is there: a later part may add, change or delete some
//! (`{ ...t, n: add(t) }`, #6319), so that goes for a source that stays where it is, too.

use velt_syntax::ast;

use super::key_order_sites::{source_base, PlanItem, SourceAt};
use super::written_order::Part;
use crate::body::assigned::{assigned_in_expr, Assigned};
use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, LocalId, TyId, TyKind, UseMode};
use crate::key_order::{HELD_SOURCE, KEPT_SOURCE, NO_LOCAL, ONLY_SOURCE, STEP_SOME};

/// A spread's source in a literal's plan: the part and the property it is, its item in the plan,
/// and the place it is read from.
pub(super) struct Held {
    pub part: usize,
    pub prop: usize,
    pub item: usize,
    pub base: hir::Expr,
}

impl FnCx<'_, '_> {
    /// The sources among the plan's `items` for a spread's `fields`: of part `part`, the property
    /// `prop`, the plan having `before` items.
    pub(super) fn held_sources<T>(
        &mut self,
        fields: &[(String, hir::Expr, T)],
        items: &[PlanItem],
        (part, prop, before): (usize, usize, usize),
    ) -> Vec<Held> {
        let mut out = vec![];
        for (i, item) in items.iter().enumerate() {
            let PlanItem::Source(_, at, _) = item else {
                continue;
            };
            let base = fields.iter().find_map(|(_, h, _)| {
                (self.source_field(h).is_some_and(|f| f.2 == *at)).then(|| source_base(h))?
            });
            if let Some(base) = base {
                let item = before + i;
                out.push(Held {
                    part,
                    prop,
                    item,
                    base: base.clone(),
                });
            }
        }
        out
    }

    /// Hold each of `sources` that a later part may replace (module docs).
    pub(super) fn hold_orders(
        &mut self,
        sources: Vec<Held>,
        props: &[ast::ObjectProp],
        parts: &mut [Part],
        plan: &mut [PlanItem],
        lets: &mut Vec<hir::Stmt>,
    ) {
        let Some(last) = parts.iter().rposition(|p| p.changes) else {
            return;
        };
        let spreads = (props.iter()).filter(|p| matches!(p, ast::ObjectProp::Spread(_)));
        let alone = spreads.count() == 1;
        for s in sources.into_iter().filter(|s| s.part < last) {
            let Some(PlanItem::Source(_, at, _)) = plan.get_mut(s.item) else {
                continue;
            };
            let replaced =
                !self.keys_alike(s.base.ty) && self.may_be_replaced(at, &props[s.prop + 1..]);
            let name = match replaced {
                true if alone => ONLY_SOURCE,
                true => HELD_SOURCE,
                false
                    if self.may_keep_keys(s.base.ty)
                        && props[s.prop + 1..].iter().any(|p| self.prop_changes(p)) =>
                {
                    KEPT_SOURCE
                }
                false => continue,
            };
            // A source that may be missing: the option it is read from.
            let (mut place, path) = match s.base.kind {
                H::UnwrapSome(option, _) if name == KEPT_SOURCE => (*option, vec![[STEP_SOME, 0]]),
                _ => (s.base, vec![]),
            };
            set_place_mode(&mut place, UseMode::Borrow);
            let held = self.share_if_place(place);
            let mut stmts = vec![];
            let held = self.temp(name, held, &mut stmts);
            let H::Local(l, _) = held.kind else {
                continue;
            };
            *at = SourceAt { local: l.0, path };
            let here = parts[s.part].at;
            super::written_order::insert_at(lets, vec![(here, stmts)]);
            for p in &mut parts[s.part..] {
                p.at += 1;
            }
        }
    }

    /// Do all values of type `t` list the same keys in the same order: is it one declared with
    /// `struct`, without optional fields?
    fn keys_alike(&self, t: TyId) -> bool {
        self.cx.declared_struct(t)
            && matches!(self.cx.ty.kind(t), TyKind::Adt(d, _)
                if self.cx.adt(*d).is_some_and(|a| a.fields.iter().all(|f| !f.optional)))
    }

    /// May the code of `later` put another object where the source `at` is read from?
    fn may_be_replaced(&self, at: &SourceAt, later: &[ast::ObjectProp]) -> bool {
        if at.local == NO_LOCAL {
            return false;
        }
        if at.path.iter().any(|s| s[0] != STEP_SOME) {
            return true;
        }
        use LocalKind as K;
        let l = LocalId(at.local);
        if let Some(K::Const | K::Using | K::This | K::Temp | K::Elem) =
            self.f.kinds.get(at.local as usize)
        {
            return false;
        }
        let Some(name) = self.f.locals.get(at.local as usize).map(|d| &d.name) else {
            return false;
        };
        let mut assigned = Assigned::default();
        for p in later {
            if let ast::ObjectProp::KeyValue(_, v) | ast::ObjectProp::Spread(v) = p {
                assigned_in_expr(v, &mut assigned);
            }
        }
        assigned.contains_key(name.as_str()) || self.closure_assignment(l).is_some()
    }
}
