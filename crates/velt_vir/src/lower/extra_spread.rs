//! The keys of the objects a spread literal is made of (`{ ...t, k: v }`, `const { k, ...rest } =
//! t`) that their types lack (#5360, extra_keys.rs): the new object has them too, as Node's does,
//! in the order the literal adds them. Its type keeps such keys where a source's does (velt_sema
//! `extra_keys::with_spreads`), so nothing is asked of any other spread, and one of objects that
//! have none only tests their fields. The sources are read before the literal's fields move them.
//!
//! A key the new type declares that comes from such an object (`{ x: 0, ...t }`, `t` with an `x`
//! its type lacks) would be a value of any type in a field of another: that spread stops with a
//! `TypeError`, unless a later part gives the field its value.

use velt_sema::hir::{self, spread_lit::SpreadLit, TyId, TyKind};
use velt_sema::key_order::{plan_parts, PlanPart};

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::{cint, FnLower, ScopeKind};
use crate::vir::{BinOp, Operand, Place, Rvalue, Terminator, Ty};

/// What a spread that would give a declared field such a key's value stops with.
const CLASH: &str = "TypeError: an object spread here has a key that the new object's type declares, but its own type doesn't, so its value may not fit the field; give the object's type the key, or write the field after the spread (#5360)";

impl FnLower<'_, '_> {
    /// The hidden field (extra_keys.rs) of the object of `ty` the literal with `spread` makes, or
    /// `None` when it keeps no keys, or none of its sources does.
    pub(super) fn spread_extras(
        &mut self,
        spread: Option<&SpreadLit>,
        ty: TyId,
    ) -> Option<Operand> {
        self.cx.extras_slot(ty)?;
        let s = spread.filter(|s| !s.kept.is_empty())?;
        // Each part's source, `None` for a key.
        let mut parts: Vec<(PlanPart, Option<(hir::Expr, TyId)>)> = vec![];
        for p in plan_parts(&s.kept) {
            let source = match &p {
                PlanPart::Source { local, path, .. } => {
                    let e = self.source_local(&s.sources, *local, path)?;
                    let t = self.sub(e.ty);
                    Some((e, t))
                }
                _ => None,
            };
            parts.push((p, source));
        }
        let keeps = |t: &(hir::Expr, TyId), lw: &mut Self| lw.cx.extras_slot(t.1).is_some();
        if !(parts.iter()).any(|p| p.1.as_ref().is_some_and(|t| keeps(t, self))) {
            return None;
        }
        let out = Place::local(self.temp(Ty::Ptr));
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::Ptr)));
        let (take, done) = (self.new_block(), self.new_block());
        for (p, source) in &parts {
            let (PlanPart::Source { local, path, .. }, Some((e, t))) = (p, source) else {
                continue;
            };
            if self.cx.extras_slot(*t).is_none() {
                continue;
            }
            let missing = self.source_missing(&s.sources, *local, path);
            let at = self.place_expr(e);
            if self.dead() {
                return None;
            }
            let next = missing.unwrap_or_else(|| self.new_block());
            if let Some(tagged) = self.stands_for(&at, *t) {
                let plain = self.new_block();
                self.branch(tagged, next, plain);
                self.switch_to(plain);
            }
            match self.has_extras(&at, *t) {
                Some(has) => self.branch(has, take, next),
                None => self.goto(next),
            }
            self.switch_to(next);
        }
        self.goto(done);
        self.switch_to(take);
        // As in glue: what is made here is dropped here.
        self.push_scope(ScopeKind::Block);
        let e = hooks::extra_spread(self, Construct::ExtraKeys)
            .emit(self)
            .op();
        let e = Place::local(self.copy_to_temp(e, Ty::Ptr));
        let mut keys: Vec<u32> = vec![];
        for (p, source) in &parts {
            match (p, source) {
                (PlanPart::Key(i), _) => keys.push(*i),
                (PlanPart::Source { local, path, .. }, Some((x, t))) => {
                    self.spread_fields(&e, &std::mem::take(&mut keys), ty);
                    let missing = self.source_missing(&s.sources, *local, path);
                    let at = self.place_expr(x);
                    self.spread_taken(&e, (&at, *t), ty);
                    if let Some(next) = missing {
                        self.goto(next);
                        self.switch_to(next);
                    }
                }
                _ => {}
            }
        }
        self.spread_fields(&e, &keys, ty);
        let arg = ty::ExtraKeys::arg(Operand::Copy(e.clone()));
        let clash = hooks::extra_clash(self, Construct::ExtraKeys, arg)
            .emit(self)
            .op();
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(clash, bad, ok);
        self.switch_to(bad);
        self.panic_msg(CLASH);
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
        self.scopes.pop();
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(e)));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(out))
    }

    /// The fields `keys` of the new object's type `ty`, given values next.
    fn spread_fields(&mut self, e: &Place, keys: &[u32], ty: TyId) {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let fields = &self.cx.adt_def(d).fields;
        let names: Vec<String> = (keys.iter())
            .filter_map(|&i| fields.get(i as usize).map(|f| f.name.clone()))
            .collect();
        if names.is_empty() {
            return;
        }
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let list = self.with_capacity(cint(names.len() as i128, Ty::U64), sa);
        let vt = self.cx.ty(sa);
        let list = Place::local(self.copy_to_temp(list, vt));
        let arr = self.content(&list, sa);
        for n in names {
            let n = self.str_lit(&n);
            self.push_value(&arr, str_, n);
        }
        self.spread_placed(e, &list, sa);
    }

    /// `extraPlaced(e, list)`; the array at `list`, of type `sa`, is dropped.
    fn spread_placed(&mut self, e: &Place, list: &Place, sa: TyId) {
        let keys = self.array_arg(list, sa);
        self.push_scope(ScopeKind::Block);
        let e = ty::ExtraKeys::arg(Operand::Copy(e.clone()));
        let keys = ty::Array::<ty::Str>::arg(keys);
        hooks::extra_placed(self, Construct::ExtraKeys, e, keys).emit(self);
        self.pop_scope();
        self.drop_glue(list.clone(), sa);
    }

    /// The array at `p`, of type `sa`, as a hook's argument.
    fn array_arg(&mut self, p: &Place, sa: TyId) -> Operand {
        match self.cx.ty(sa) {
            Ty::Ptr => Operand::Copy(p.clone()),
            _ => self.addr(p.clone()),
        }
    }

    /// Is the pointer at `at`, of type `t`, a typed proxy or a view of another object, which has no
    /// hidden field? `None` for a type that has neither.
    fn stands_for(&mut self, at: &Place, t: TyId) -> Option<Operand> {
        if !self.cx.proxiable(t) || self.cx.ty(t) != Ty::Ptr {
            return None;
        }
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(at.clone())));
        Some(self.proxy_tagged(p))
    }

    /// The object at `at` of type `t` is spread next into the one of type `into`.
    fn spread_taken(&mut self, e: &Place, (at, t): (&Place, TyId), into: TyId) {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return;
        };
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let done = self.new_block();
        if let Some(tagged) = self.stands_for(at, t) {
            let (proxy, plain) = (self.new_block(), self.new_block());
            self.branch(tagged, proxy, plain);
            self.switch_to(proxy);
            let fields = self.own_names(t);
            self.spread_placed(e, &fields, sa);
            self.goto(done);
            self.switch_to(plain);
        }
        let keys = self.field_keys(None, at, t, d, 0);
        let Some(slot) = self.extras_place(at, t) else {
            self.spread_placed(e, &keys, sa);
            self.goto(done);
            return self.switch_to(done);
        };
        self.extras_list(at, t, &keys);
        self.extras_boxed(&slot);
        let from = Operand::Copy(Place::local(
            self.copy_to_temp(Operand::Copy(slot), Ty::Ptr),
        ));
        let some = Rvalue::Binary(BinOp::Ne, from.clone(), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        let (take, none) = (self.new_block(), self.new_block());
        self.branch(some, take, none);
        self.switch_to(none);
        self.spread_placed(e, &keys, sa);
        self.goto(done);
        self.switch_to(take);
        let (own, fields) = (self.own_names(t), self.own_names(into));
        let [k, o, f] = [&keys, &own, &fields].map(|p| self.array_arg(p, sa));
        self.push_scope(ScopeKind::Block);
        hooks::extra_taken(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(Operand::Copy(e.clone())),
            ty::Array::<ty::Str>::arg(k),
            ty::Array::<ty::Str>::arg(o),
            ty::Array::<ty::Str>::arg(f),
            ty::ExtraKeys::arg(from),
        )
        .emit(self);
        self.pop_scope();
        for p in [keys, own, fields] {
            self.drop_glue(p, sa);
        }
        self.goto(done);
        self.switch_to(done);
    }
}
