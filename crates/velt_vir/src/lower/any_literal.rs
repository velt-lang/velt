//! Values of literal types (`"on" | "off"`, `1 | 2`, `true`) in an `any`: held as the string,
//! number or boolean the type names, which has no storage as a value of the type itself.

mod written;

use rustc_hash::FxHashSet;
use velt_sema::hir::{LitValue, TyId, TyKind};

use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

/// How many types [`FnLower::checks_members`] looks at for one answer.
const ROUNDS: usize = 10_000;

impl FnLower<'_, '_> {
    /// [`Self::any_holds_literal`] for the member `l` of a union (`1 | 2`): no for a number in a
    /// member of an object that is copied (`FnLower::copied_members`).
    pub(super) fn any_holds_literal_member(&mut self, p: &Place, l: &LitValue) -> Operand {
        let number = matches!(l, LitValue::Int(..) | LitValue::Float(..));
        match number && self.copied_members {
            true => Operand::Const(Const::Bool(false), Ty::Bool),
            false => self.any_holds_literal(p, l),
        }
    }

    /// Does the `any` at `p` (kept) hold the value `l`?
    pub(super) fn any_holds_literal(&mut self, p: &Place, l: &LitValue) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        let (yes, done) = (self.new_block(), self.new_block());
        self.when_literal(p, l, yes);
        let no = Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool));
        self.assign(out.clone(), no);
        self.goto(done);
        self.switch_to(yes);
        self.assign(out.clone(), Rvalue::Use(Self::ctrue()));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// The `any` at `p` (of type `from`, owned, consumed here) as the literal type `ty` of the
    /// value `l`: nothing, or a `TypeError` where it holds another value.
    pub(super) fn any_unbox_literal(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        l: &LitValue,
    ) -> Operand {
        let ok = self.any_holds_literal(p, l);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(ok, yes, no);
        self.switch_to(no);
        self.any_type_error_owning(p, from, ty);
        self.switch_to(yes);
        self.drop_glue(p.clone(), from);
        super::unit()
    }
    /// Does each member of the object the `any` at `p` (kept) holds, one of a type of `sources`,
    /// fit the object type `ty` where that is of literals and the object's is not
    /// (`{ mode: string }` seen as a `{ mode: "on" | "off" }`)? `None` where there is no such
    /// member. Asked before a view is made: a value that doesn't fit is the conversion's
    /// `TypeError`, where a `catch` around it takes it, not that of a later read. So is a number that an
    /// integer field doesn't hold, in what a write or an argument passes (any_literal/written.rs), but in the
    /// objects of the fields `seen`, which the conversion looks through by itself.
    pub(super) fn literal_members_fit(
        &mut self,
        p: &Place,
        sources: &[TyId],
        ty: TyId,
        seen: &[String],
    ) -> Option<Operand> {
        let numbers = self.keeps_members && self.checks_members(sources, ty, true);
        let kept = std::mem::take(&mut self.keeps_members);
        let literals = self.checks_members(sources, ty, false);
        let fits = (literals || numbers).then(|| {
            let fits = Place::local(self.temp(Ty::Bool));
            self.assign(fits.clone(), Rvalue::Use(Self::ctrue()));
            fits
        });
        if let Some(fits) = fits.as_ref().filter(|_| literals) {
            self.and_literal_members(p, sources, ty, fits, &mut vec![]);
        }
        self.keeps_members = kept;
        if let Some(fits) = fits.as_ref().filter(|_| numbers) {
            self.and_written_members(p, sources, (ty, fits), seen);
        }
        fits.map(Operand::Copy)
    }

    /// `fits` made false where a member of the object the `any` at `p` holds doesn't fit
    /// ([`Self::literal_members_fit`]). `seen`: the types on the way, each checked once.
    fn and_literal_members(
        &mut self,
        p: &Place,
        sources: &[TyId],
        ty: TyId,
        fits: &Place,
        seen: &mut Vec<TyId>,
    ) {
        seen.push(ty);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        for (name, from, to) in self.shared_members(sources, ty) {
            let core = self.option_core(to);
            // (Also of a union of literals that has it: `"a" | "b"` seen as an `"a"`.)
            let literal =
                self.only_literals(core) && from.iter().any(|&f| self.option_core(f) != core);
            let inner =
                !literal && !seen.contains(&core) && self.checks_members(&from, core, false);
            if !literal && !inner {
                continue;
            }
            let tmp = Place::local(self.temp(avt));
            let ta = self.addr(tmp.clone());
            let key = self.str_lit(&name);
            let ka = self.operand_addr(key, Ty::Agg(STR_AGG));
            let data = Operand::Copy(proj(p, Proj::Field(0)));
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            self.any_get_name(&data, &desc, &name, (ka, ta));
            if literal {
                let ok = self.value_accepts(&tmp, to);
                let both = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(fits.clone()), ok);
                self.assign(fits.clone(), both);
            } else {
                // An absent or `null` one has no members.
                let tag = self.any_tag_of(Operand::Copy(proj(&tmp, Proj::Field(1))));
                let want = cint(super::any::TAG_OBJECT as i128, Ty::U64);
                let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, want));
                let (object, done) = (self.new_block(), self.new_block());
                self.branch(is, object, done);
                self.switch_to(object);
                self.and_literal_members(&tmp, &from, core, fits, seen);
                self.goto(done);
                self.switch_to(done);
            }
            self.drop_glue(tmp, any);
        }
        seen.pop();
    }

    /// Has `ty`, or an object type it holds, a member [`Self::literal_members_fit`] checks? With `numbers`,
    /// one of an integer type alone. Each type is looked at once for the same types of the object's members,
    /// each named once ([`once_each`]): a type that holds itself comes back with the same ones. After
    /// [`ROUNDS`] of them the answer is yes: the program looks, where it might not have to.
    pub(super) fn checks_members(&mut self, sources: &[TyId], ty: TyId, numbers: bool) -> bool {
        let mut work = vec![(sources.to_vec(), ty)];
        let mut seen = FxHashSet::from_iter(work.clone());
        let mut rounds = 0;
        while let Some((sources, ty)) = work.pop() {
            rounds += 1;
            if rounds > ROUNDS {
                return true;
            }
            for (_, from, to) in self.shared_members(&sources, ty) {
                let core = self.option_core(to);
                let from = self.member_sources(from, core);
                if self.checks_number(&from, to) {
                    return true;
                }
                if self.only_literals(core) {
                    if !numbers && !from.iter().all(|&f| self.only_literals(f)) {
                        return true;
                    }
                } else if seen.insert((from.clone(), core)) {
                    work.push((from, core));
                }
            }
        }
        false
    }

    /// The fields of object type `ty` that types of `sources` have, or may have, too: the name,
    /// the types of theirs (out of their options) and its own.
    pub(super) fn shared_members(
        &mut self,
        sources: &[TyId],
        ty: TyId,
    ) -> Vec<(String, Vec<TyId>, TyId)> {
        let Some((d, _)) = self.plain_adt(ty) else {
            return vec![];
        };
        let names: Vec<String> = (self.cx.adt_def(d).fields.iter())
            .map(|f| f.name.clone())
            .collect();
        let tys = self.cx.adt_field_tys(ty);
        let mut out = vec![];
        for (name, to) in names.into_iter().zip(tys) {
            let mut from = vec![];
            for &s in sources {
                // A record may have each of them: of its values' type, or of any type, which an
                // object within it is a record of too.
                if let Some((_, v)) = self.prelude_record(s) {
                    from.push(match self.cx.is_dynamic(v) {
                        true => s,
                        false => self.option_core(v),
                    });
                    continue;
                }
                if self.plain_adt(s).is_none() {
                    continue;
                }
                if let Some(i) = self.field_named(s, &name) {
                    let t = self.cx.member_ty(s, i);
                    from.push(self.option_core(t));
                }
            }
            once_each(&mut from);
            if !from.is_empty() {
                out.push((name, from, to));
            }
        }
        out
    }

    /// `t` out of its option.
    pub(super) fn option_core(&self, t: TyId) -> TyId {
        match self.cx.kind(t) {
            TyKind::Option(inner, _) => inner,
            _ => t,
        }
    }

    /// Is `t` a literal type or a union of them?
    pub(super) fn only_literals(&mut self, t: TyId) -> bool {
        match self.cx.is_union(t) {
            true => (self.union_members(t).into_iter()).all(|m| self.only_literals(m)),
            false => matches!(self.cx.kind(t), TyKind::Literal(_)),
        }
    }
}

/// `types` without repeats, in the order they came in.
fn once_each(types: &mut Vec<TyId>) {
    let mut seen = FxHashSet::default();
    types.retain(|&t| seen.insert(t));
}
