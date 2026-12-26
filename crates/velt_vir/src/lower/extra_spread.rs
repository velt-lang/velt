//! The keys of the objects a spread literal is made of (`{ ...t, k: v }`, `const { k, ...rest } =
//! t`) that their types lack (#5360, extra_keys.rs): the new object has them too, as Node's does,
//! in the order the literal adds them. Its type keeps such keys where a source's does (velt_sema
//! `extra_keys::with_spreads`), so nothing is asked of any other spread, and one of objects that
//! have none only tests their fields. The sources are read before the literal's fields move them.
//!
//! A key the new type declares that comes from such an object (`{ x: 0, ...t }`, `t` with an `x`
//! its type lacks) gives the field its value, converted as `v as X` converts an `any`: one that
//! doesn't fit is that conversion's `TypeError`.

use velt_sema::hir::{self, spread_lit::SpreadLit, TyId, TyKind};
use velt_sema::key_order::{claimable, plan_parts, PlanPart, STEP_INDEX, STEP_SOME};

use super::any::{TAG_NULL, TAG_UNDEFINED};
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, FnLower, ScopeKind, Work};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

#[path = "whole_copies.rs"]
mod whole_copies;

/// A part of a spread literal, and its source's place and type.
pub(super) type Part<'s> = (PlanPart<'s>, Option<(hir::Expr, TyId)>);

/// The fields, of the `n` of the literal with `s`, that a kept key may be the value of: none of an
/// object made of another one, whose type has no other fields.
fn claims(s: &SpreadLit, n: usize) -> Vec<u32> {
    match s.copied {
        Some(_) => vec![],
        None => claimable(&s.kept, n as u32),
    }
}

/// A spread literal whose kept keys are taken later: its span, itself, and its sources' hidden
/// fields or-ed where those were read before (`FnLower::spreads_late`).
pub(super) type LateSpread = (
    velt_common::Span,
    velt_sema::hir::spread_lit::SpreadLit,
    Option<Operand>,
);

impl FnLower<'_, '_> {
    /// The parts of the literal with `s`, each with its source's place and type (`None` for a key);
    /// `None` when no source's type keeps keys.
    fn kept_parts<'s>(&mut self, s: &'s SpreadLit) -> Option<Vec<Part<'s>>> {
        let mut parts: Vec<Part> = vec![];
        for p in plan_parts(&s.kept) {
            let source = match &p {
                PlanPart::Source { local, path, .. } => {
                    let e = self.source_local(&s.sources, *local, path)?;
                    let t = self.sub(e.ty);
                    // A class instance, whose hidden keys no copy shows (whole_copies.rs).
                    if self.cx.is_class(t)
                        && self.kept_now(&s.sources, *local).is_none()
                        && self.cx.extras_slot(t).is_none()
                    {
                        continue;
                    }
                    Some((e, t))
                }
                _ => None,
            };
            parts.push((p, source));
        }
        let keeps = |t: &(hir::Expr, TyId), lw: &mut Self| {
            lw.cx.is_class(t.1) || lw.cx.extras_slot(t.1).is_some()
        };
        (parts.iter())
            .any(|p| p.1.as_ref().is_some_and(|t| keeps(t, self)))
            .then_some(parts)
    }

    /// The hidden fields of the sources of the quiet literal with `s` or-ed, read before its fields'
    /// values: where one is an element, found once for all its reads. `None` where they are read
    /// last ([`Self::spread_tests`]).
    pub(super) fn spread_kept_word(&mut self, s: &SpreadLit, ty: TyId) -> Option<Operand> {
        self.cx.extras_slot(ty)?;
        let parts = self.kept_parts(s)?;
        let mut elements = false;
        for (p, source) in &parts {
            let (PlanPart::Source { path, .. }, Some((_, t))) = (p, source) else {
                continue;
            };
            let missing = path.iter().any(|s| s[0] == STEP_SOME);
            if missing || self.cx.proxiable(*t) && self.cx.ty(*t) == Ty::Ptr {
                return None;
            }
            elements |= path.iter().any(|s| s[0] == STEP_INDEX);
        }
        if !elements {
            return None;
        }
        let mut any: Option<Operand> = None;
        for (p, source) in &parts {
            let (PlanPart::Source { local, .. }, Some((e, t))) = (p, source) else {
                continue;
            };
            if let Some(copy) = self.kept_now(&s.sources, *local) {
                any = Some(self.or_word(any, Operand::Copy(copy)));
                continue;
            }
            let at = self.place_expr(e);
            if self.dead() {
                return None;
            }
            any = self.or_extras(any, &at, *t);
        }
        any
    }

    /// `any` or-ed with the hidden field of the object of type `t` at `at`, where it has one.
    fn or_extras(&mut self, any: Option<Operand>, at: &Place, t: TyId) -> Option<Operand> {
        let Some(slot) = self.extras_place(at, t) else {
            return any;
        };
        Some(self.or_word(any, Operand::Copy(slot)))
    }

    /// `any` or-ed with the pointer `v`.
    fn or_word(&mut self, any: Option<Operand>, v: Operand) -> Operand {
        let w = self.rvalue_temp(Ty::U64, Rvalue::Cast(v, Ty::U64));
        match any {
            Some(a) => self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, a, w)),
            None => w,
        }
    }

    /// On to `take` where a source of `parts` has kept keys: one test for those that are always
    /// there. Goes on in the current block where none has.
    fn spread_tests(&mut self, s: &SpreadLit, parts: &[Part], take: vir::BlockId) {
        let mut any: Option<Operand> = None;
        for (p, source) in parts {
            let (PlanPart::Source { local, path, .. }, Some((e, t))) = (p, source) else {
                continue;
            };
            if let Some(copy) = self.kept_now(&s.sources, *local) {
                any = Some(self.or_word(any, Operand::Copy(copy)));
                continue;
            }
            if self.cx.extras_slot(*t).is_none() {
                continue;
            }
            let missing = self.source_missing(&s.sources, *local, path);
            let at = self.place_expr(e);
            if self.dead() {
                return;
            }
            if missing.is_none() && !(self.cx.proxiable(*t) && self.cx.ty(*t) == Ty::Ptr) {
                any = self.or_extras(any, &at, *t);
                continue;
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
        if let Some(a) = any {
            self.when_kept(a, take);
        }
    }

    /// On to `take` where `word`, hidden fields or-ed, is not 0, else in the current block.
    fn when_kept(&mut self, word: Operand, take: vir::BlockId) {
        let has = Rvalue::Binary(BinOp::Ne, word, cint(0, Ty::U64));
        let has = self.rvalue_temp(Ty::Bool, has);
        let next = self.new_block();
        self.branch(has, take, next);
        self.switch_to(next);
    }

    /// The `ExtraKeys` of the new object of type `ty` made of `parts`.
    fn spread_made(&mut self, s: &SpreadLit, parts: &[Part], ty: TyId) -> Place {
        if let Some(keys) = self.whole_alone(s, parts, ty) {
            return keys;
        }
        let out = Place::local(self.temp(Ty::Ptr));
        let same = self.spread_same(s, parts, &out, ty);
        let e = self.spread_new(s, parts, ty);
        let Some(done) = same else {
            return e;
        };
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(e)));
        self.goto(done);
        self.switch_to(done);
        out
    }

    /// `{ ...x, k: v }` of an `x` of the type `ty` the literal makes, whose keys `k` are always there:
    /// the `ExtraKeys` of `x` shared into `out`, where std says it may be (`extraSpreads`), on to the
    /// block returned; else on in the current one. `None` (nothing done) for any other literal.
    fn spread_same(
        &mut self,
        s: &SpreadLit,
        parts: &[Part],
        out: &Place,
        ty: TyId,
    ) -> Option<vir::BlockId> {
        let ((PlanPart::Source { local, path, .. }, Some((x, t))), rest) = parts.split_first()?
        else {
            return None;
        };
        let plain = path.is_empty() && self.cx.canon(*t) == self.cx.canon(ty);
        let always = plain
            && rest.iter().all(|k| match k.0 {
                PlanPart::Key(i) => self.cx.presence_slot(ty, i).is_none(),
                _ => false,
            });
        if !always {
            return None;
        }
        // The keys as they were where the spread stands, in a copy (the only source has some).
        let copy = self.kept_now(&s.sources, *local);
        let at = match &copy {
            Some(copy) => copy.clone(),
            None => self.place_expr(x),
        };
        let (no, done) = (self.new_block(), self.new_block());
        // A view of another object has that one's keys (any_view.rs).
        if let Some(view) = self.stands_for(&at, *t) {
            let plain = self.new_block();
            self.branch(view, no, plain);
            self.switch_to(plain);
        }
        self.share_extras(&at, *t, out, no)?;
        if let Some(copy) = copy {
            // The other way drops it too, once it took its keys (`spread_new`).
            self.drop_glue(copy, *t);
        }
        self.goto(done);
        self.switch_to(no);
        Some(done)
    }

    /// The `ExtraKeys` of the object of type `t` at `at`, which has some, shared into `out` where a
    /// spread of the object may keep it as it is (`extraSpreads`); else on to `no`. `None` (nothing
    /// done) for a type that keeps no keys.
    pub(super) fn share_extras(
        &mut self,
        at: &Place,
        t: TyId,
        out: &Place,
        no: vir::BlockId,
    ) -> Option<()> {
        let cls = self.cx.extras_class()?;
        let slot = self.extras_place(at, t)?;
        let from = Operand::Copy(Place::local(
            self.copy_to_temp(Operand::Copy(slot), Ty::Ptr),
        ));
        let (keys, yes) = (self.new_block(), self.new_block());
        // A source object converted from `any` stands there itself (extra_tags.rs).
        let word = self.rvalue_temp(Ty::U64, Rvalue::Cast(from.clone(), Ty::U64));
        let tag = Rvalue::Binary(BinOp::BitAnd, word, cint(7, Ty::U64));
        let tag = self.rvalue_temp(Ty::U64, tag);
        let tagged = Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U64));
        let tagged = self.rvalue_temp(Ty::Bool, tagged);
        self.branch(tagged, no, keys);
        self.switch_to(keys);
        let e = ty::ExtraKeys::arg(from.clone());
        let have = match self.cx.kind(t) {
            TyKind::Adt(d, _) => self.field_key_count(at, t, d),
            _ => cint(0, Ty::U64),
        };
        let may = hooks::extra_spreads(self, Construct::ExtraKeys, e, ty::U64::arg(have))
            .emit(self)
            .op();
        self.branch(may, yes, no);
        self.switch_to(yes);
        let shared = self.share_value(from, cls);
        self.assign(out.clone(), Rvalue::Use(shared));
        Some(())
    }

    /// [`Self::spread_made`] made anew, key by key.
    fn spread_new(&mut self, s: &SpreadLit, parts: &[Part], ty: TyId) -> Place {
        // As in glue: what is made here is dropped here.
        self.push_scope(ScopeKind::Block);
        let e = hooks::extra_spread(self, Construct::ExtraKeys)
            .emit(self)
            .op();
        let e = Place::local(self.copy_to_temp(e, Ty::Ptr));
        let mut keys: Vec<u32> = vec![];
        for (p, source) in parts {
            match (p, source) {
                (PlanPart::Key(i), _) => keys.push(*i),
                (PlanPart::Source { local, path, .. }, Some((x, t))) => {
                    self.spread_fields(&e, &std::mem::take(&mut keys), ty);
                    let now = self.kept_now(&s.sources, *local);
                    // Its other keys are the parts after it.
                    if let (Some(keys), true) = (&now, self.whole_source(&s.sources, *local)) {
                        self.whole_taken(&e, keys, (&s.sources, *local), ty);
                        continue;
                    }
                    let after = now.map(|copy| {
                        let (none, after) = (self.new_block(), self.new_block());
                        let some = self.non_null(Operand::Copy(copy.clone()));
                        self.when(some, none);
                        self.spread_taken(&e, (&copy, *t), ty);
                        // Nothing to drop later: elsewhere there is no copy.
                        if self.take_temp(&copy) {
                            self.drop_glue(copy, *t);
                        }
                        self.goto(after);
                        self.switch_to(none);
                        after
                    });
                    let missing = self.source_missing(&s.sources, *local, path);
                    let at = self.place_expr(x);
                    match after {
                        // The literal's only source: here, it has some.
                        Some(_) if self.held_order(&at).is_some() => {
                            self.terminate(vir::Terminator::Unreachable);
                            self.switch_to(after.expect("ICE: matched"));
                            continue;
                        }
                        Some(_) => self.spread_own(&e, &at, *t),
                        None => self.spread_taken(&e, (&at, *t), ty),
                    }
                    for next in missing.into_iter().chain(after) {
                        self.goto(next);
                        self.switch_to(next);
                    }
                }
                _ => {}
            }
        }
        self.spread_fields(&e, &keys, ty);
        self.scopes.pop();
        e
    }

    /// The hidden field (extra_keys.rs) of the object of `ty` the literal with `spread` makes, or
    /// `None` when it keeps no keys, or none of its sources does. Made before the fields' values,
    /// which may write to a source (`SpreadLit::quiet`).
    pub(super) fn spread_extras(
        &mut self,
        spread: Option<&SpreadLit>,
        ty: TyId,
    ) -> Option<Operand> {
        self.cx.extras_slot(ty)?;
        let s = spread?;
        let parts = self.kept_parts(s)?;
        let out = Place::local(self.temp(Ty::Ptr));
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::Ptr)));
        let (take, done) = (self.new_block(), self.new_block());
        self.spread_tests(s, &parts, take);
        self.goto(done);
        self.switch_to(take);
        let e = self.spread_made(s, &parts, ty);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(e)));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(out))
    }

    /// The object of type `ty` at `at`, made by the literal with `s` as one without kept keys, given
    /// those its sources have, and each field of `claimed` that one is the value of: one test in all
    /// for an object that gets none.
    fn spread_late(
        &mut self,
        at: &Place,
        (s, word): (&SpreadLit, Option<Operand>),
        claimed: Vec<u32>,
        ty: TyId,
    ) {
        if self.dead() || self.cx.extras_slot(ty).is_none() {
            return;
        }
        let Some(parts) = self.kept_parts(s) else {
            return;
        };
        let (take, done) = (self.new_block(), self.new_block());
        match word {
            Some(w) => self.when_kept(w, take),
            None => self.spread_tests(s, &parts, take),
        }
        self.goto(done);
        self.switch_to(take);
        let e = self.spread_made(s, &parts, ty);
        if let Some(slot) = self.extras_place(at, ty) {
            self.assign(slot, Rvalue::Use(Operand::Copy(e)));
        }
        self.claim_fields(at, ty, claimed);
        if !self.dead() {
            self.goto(done);
        }
        self.switch_to(done);
    }

    /// [`Self::spread_late`] of the new object `v`, no field of which is set after it. `n`: its
    /// fields.
    pub(super) fn spread_finish(
        &mut self,
        v: &Operand,
        (s, word): (&SpreadLit, Option<Operand>),
        n: usize,
        ty: TyId,
    ) {
        if !self.dead() {
            let at = self.place_of(v.clone(), ty);
            self.spread_late(&at, (s, word), claims(s, n), ty);
        }
    }

    /// The fields of the new object `v` of type `ty`, which [`Self::spread_extras`] gave kept keys,
    /// that one of those is the value of (module docs). `n`: its fields.
    pub(super) fn spread_claims(&mut self, v: &Operand, s: &SpreadLit, n: usize, ty: TyId) {
        if !self.dead() {
            let at = self.place_of(v.clone(), ty);
            self.claim_fields(&at, ty, claims(s, n));
        }
    }

    /// `SpreadExtra(r, x)`: the record `r` gets the keys of the object `x`, whose fields it is given
    /// next, where `x` has some its type lacks. No code for a type whose objects never do.
    pub(super) fn spread_into_record(&mut self, r: &hir::Expr, x: &hir::Expr) -> Operand {
        let t = self.sub(x.ty);
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return super::unit();
        };
        if self.cx.extras_slot(t).is_none() {
            return super::unit();
        }
        let record = self.expr(r);
        let at = self.place_expr(x);
        if self.dead() {
            return super::unit();
        }
        let done = self.new_block();
        // A proxy or a view has no hidden field.
        if let Some(tagged) = self.stands_for(&at, t) {
            let plain = self.new_block();
            self.branch(tagged, done, plain);
            self.switch_to(plain);
        }
        if let Some(slot) = self.extras_place(&at, t) {
            self.extras_boxed(&slot);
            let from = Operand::Copy(Place::local(
                self.copy_to_temp(Operand::Copy(slot), Ty::Ptr),
            ));
            let some = Rvalue::Binary(BinOp::Ne, from.clone(), cint(0, Ty::Ptr));
            let some = self.rvalue_temp(Ty::Bool, some);
            let take = self.new_block();
            self.branch(some, take, done);
            self.switch_to(take);
            // As in glue: what is made here is dropped here.
            self.push_scope(ScopeKind::Block);
            let str_ = self.cx.str_ty();
            let sa = self.cx.intern(TyKind::Array(str_));
            let have = self.field_keys(None, &at, t, d, 0);
            let own = self.own_names(t);
            let [o, h] = [&own, &have].map(|p| self.array_arg(p, sa));
            self.push_scope(ScopeKind::Block);
            hooks::extra_into(
                self,
                Construct::SpreadRecord,
                ty::Record::arg(record),
                ty::ExtraKeys::arg(from),
                ty::Array::<ty::Str>::arg(o),
                ty::Array::<ty::Str>::arg(h),
            )
            .emit(self);
            self.pop_scope();
            for p in [own, have] {
                self.drop_glue(p, sa);
            }
            self.scopes.pop();
        }
        self.goto(done);
        self.switch_to(done);
        super::unit()
    }

    /// `SpreadClaims(x, fields...)`.
    pub(super) fn spread_claims_after(&mut self, x: &hir::Expr, fields: &[hir::Expr]) -> Operand {
        let ty = self.sub(x.ty);
        let late = self.spreads_late.iter().rposition(|(at, ..)| *at == x.span);
        let late = late.map(|i| self.spreads_late.swap_remove(i));
        let at = self.place_expr(x);
        let claimed: Vec<u32> = (fields.iter())
            .filter_map(|f| match f.kind {
                hir::ExprKind::Lit(hir::Lit::Int(i)) => u32::try_from(i).ok(),
                _ => None,
            })
            .collect();
        match late {
            Some((_, s, word)) => self.spread_late(&at, (&s, word), claimed, ty),
            None if !self.dead() => self.claim_fields(&at, ty, claimed),
            None => {}
        }
        super::unit()
    }

    /// Each field of `claimed` of the object of type `ty` at `at` that a kept key gives its value.
    fn claim_fields(&mut self, at: &Place, ty: TyId, claimed: Vec<u32>) {
        if claimed.is_empty() {
            return;
        }
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let names: Vec<String> = (self.cx.adt_def(d).fields.iter())
            .map(|f| f.name.clone())
            .collect();
        let Some(slot) = self.extras_place(at, ty) else {
            return;
        };
        let e = Operand::Copy(Place::local(
            self.copy_to_temp(Operand::Copy(slot), Ty::Ptr),
        ));
        let (ask, done) = (self.new_block(), self.new_block());
        // One that keeps the only source itself took none of them (whole_copies.rs).
        self.extras_source(e.clone(), done, |_, _, _| {});
        let some = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        self.branch(some, ask, done);
        self.switch_to(ask);
        for i in claimed {
            let Some(name) = names.get(i as usize) else {
                continue;
            };
            let k = self.str_lit(name);
            let k = ty::Str::arg(self.operand_addr(k, Ty::Agg(STR_AGG)));
            let claims =
                hooks::extra_claims(self, Construct::ExtraKeys, ty::ExtraKeys::arg(e.clone()), k)
                    .emit(self)
                    .op();
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(claims, yes, no);
            self.switch_to(yes);
            self.spread_claim(&e, name, (at, ty), i);
            if !self.dead() {
                self.goto(no);
            }
            self.switch_to(no);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// Field `i` of the object at `at` of type `ty` given the value of the kept key `key`.
    fn spread_claim(&mut self, e: &Operand, key: &str, (at, ty): (&Place, TyId), i: u32) {
        let any = self.cx.any_ty();
        let k = self.str_lit(key);
        let k = ty::Str::moved(self.operand_addr(k, Ty::Agg(STR_AGG)));
        self.push_scope(ScopeKind::Block);
        let v = hooks::extra_claim(self, Construct::ExtraKeys, ty::ExtraKeys::arg(e.clone()), k)
            .emit_std(self);
        self.pop_scope();
        let avt = self.cx.ty(any);
        let held = Place::local(self.copy_to_temp(v, avt));
        let field = self.cx.member_ty(ty, i);
        self.claim_is_nothing(&held, any, field);
        let new = self.any_unbox(&held, any, field);
        if self.dead() {
            return;
        }
        let vt = self.cx.ty(field);
        let p = self.field_place(at, ty, i);
        // A type of one value (`"button"`) has nothing to store: it is that one, or refused above.
        if vt != Ty::Unit {
            let new = Operand::Copy(Place::local(self.copy_to_temp(new, vt)));
            self.drop_glue(p.clone(), field);
            self.store(p.clone(), new);
        }
        if let Some(flag) = self.cx.presence_slot(ty, i) {
            let mut present = p;
            if let Some(Proj::Field(f)) = present.proj.last_mut() {
                *f = flag;
            }
            let yes = Operand::Const(Const::Bool(true), Ty::Bool);
            self.assign(present, Rvalue::Use(yes));
        }
    }

    /// A `TypeError` for the value at `p`, an `any`, that a field of type `null`, `undefined` or both
    /// gets and that is another: the conversion to such a type tests nothing.
    fn claim_is_nothing(&mut self, p: &Place, any: TyId, field: TyId) {
        let (mut null, mut undefined, mut t) = (false, false, field);
        loop {
            match self.cx.kind(t) {
                TyKind::Option(p, n) => {
                    null |= n.has_null();
                    undefined |= n.has_undefined();
                    t = p;
                }
                TyKind::Unit => {
                    undefined = true;
                    break;
                }
                TyKind::Never if null || undefined => break,
                _ => return,
            }
        }
        let tag = self.any_tag_of(Operand::Copy(proj(p, Proj::Field(1))));
        // `undefined` is the tag below that of `null`.
        let (op, last) = match (null, undefined) {
            (true, true) => (BinOp::Le, TAG_NULL),
            (true, false) => (BinOp::Eq, TAG_NULL),
            _ => (BinOp::Eq, TAG_UNDEFINED),
        };
        let ok = Rvalue::Binary(op, tag, cint(last as i128, Ty::U64));
        let ok = self.rvalue_temp(Ty::Bool, ok);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(ok, yes, no);
        self.switch_to(no);
        self.any_type_error_owning(p, any, field);
        self.switch_to(yes);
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
        let list = self.str_list(&names);
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        self.spread_placed(e, &list, sa);
    }

    /// A new array of the strings `names`, which the caller drops.
    pub(super) fn str_list(&mut self, names: &[String]) -> Place {
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let list = self.with_capacity(cint(names.len() as i128, Ty::U64), sa);
        let vt = self.cx.ty(sa);
        let list = Place::local(self.copy_to_temp(list, vt));
        let arr = self.content(&list, sa);
        for n in names {
            let n = self.str_lit(n);
            self.push_value(&arr, str_, n);
        }
        list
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
    pub(super) fn array_arg(&mut self, p: &Place, sa: TyId) -> Operand {
        match self.cx.ty(sa) {
            Ty::Ptr => Operand::Copy(p.clone()),
            _ => self.addr(p.clone()),
        }
    }

    /// Is the pointer at `at`, of type `t`, a typed proxy or a view of another object, which has no
    /// hidden field? `None` for a type that has neither.
    pub(super) fn stands_for(&mut self, at: &Place, t: TyId) -> Option<Operand> {
        if !self.cx.proxiable(t) || self.cx.ty(t) != Ty::Ptr {
            return None;
        }
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(at.clone())));
        Some(self.proxy_tagged(p))
    }

    /// The object at `at` of type `t` is spread next, the keys of its type alone.
    fn spread_own(&mut self, e: &Place, at: &Place, t: TyId) {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return;
        };
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let keys = self.field_keys(None, at, t, d, 0);
        self.spread_placed(e, &keys, sa);
    }

    /// The object at `at` of type `t` is spread next into the one of type `into`: by
    /// `Glue::SpreadTaken`, as its code grows with the fields of `t` (#6744).
    pub(super) fn spread_taken(&mut self, e: &Place, (at, t): (&Place, TyId), into: TyId) {
        if !matches!(self.cx.kind(t), TyKind::Adt(..)) {
            return;
        }
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let vt = self.cx.ty(t);
        let from = self.read_addr(at.clone(), vt);
        let other = self.cx.canon(t) != self.cx.canon(into);
        let names = other.then(|| self.own_names(into));
        let fields = match &names {
            Some(names) => self.array_arg(names, sa),
            None => cint(0, Ty::Ptr),
        };
        let f = self.cx.func(Work::Glue(Glue::SpreadTaken, t));
        let args = vec![Operand::Copy(e.clone()), from, fields];
        self.call(vir::Callee::Func(f), args, None, false);
        if let Some(names) = names {
            self.drop_glue(names, sa);
        }
    }

    /// `Glue::SpreadTaken` of the object type `t`: `(e, at, fields)`, the object at `at` is spread next
    /// into the one with the `ExtraKeys` `e`, whose type's names are the `string[]` `fields`, or null
    /// for the names of `t`.
    pub(super) fn spread_taken_glue(&mut self, [e, at, fields]: [vir::Local; 3], t: TyId) {
        self.push_scope(ScopeKind::Block);
        let e = Place::local(e);
        let at = self.deref_param(at, t);
        self.take_keys(&e, &at, t, fields);
        // It drops what it makes itself.
        self.scopes.pop();
        self.terminate(vir::Terminator::Return(super::unit()));
    }

    fn take_keys(&mut self, e: &Place, at: &Place, t: TyId, fields: vir::Local) {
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
            let own = self.own_names(t);
            self.spread_placed(e, &own, sa);
            self.goto(done);
            self.switch_to(plain);
        }
        let keys = self.field_keys(None, at, t, d, 0);
        let Some(slot) = self.extras_place(at, t) else {
            self.spread_placed(e, &keys, sa);
            self.goto(done);
            return self.switch_to(done);
        };
        self.extras_list(at, t, &keys, true);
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
        let own = self.own_names(t);
        let [k, o] = [&keys, &own].map(|p| self.array_arg(p, sa));
        let names = Operand::Copy(Place::local(fields));
        let f = Place::local(self.copy_to_temp(names.clone(), Ty::Ptr));
        let (same, go) = (self.new_block(), self.new_block());
        let null = Rvalue::Binary(BinOp::Eq, names, cint(0, Ty::Ptr));
        let null = self.rvalue_temp(Ty::Bool, null);
        self.branch(null, same, go);
        self.switch_to(same);
        self.assign(f.clone(), Rvalue::Use(o.clone()));
        self.goto(go);
        self.switch_to(go);
        let f = Operand::Copy(f);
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
        for p in [keys, own] {
            self.drop_glue(p, sa);
        }
        self.goto(done);
        self.switch_to(done);
    }
}
