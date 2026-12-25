//! The `undefined` of a union field a constructor leaves unset (#4191). Where a constructor lets
//! `this` escape before it assigns a field of a union with an object member (`Box | string`),
//! JavaScript reads `undefined` there, passes it on and throws a `TypeError` where it is used as
//! an object. Such a field starts with a tag after the union's members' ([`FnLower::undefined_tag`]),
//! which no value has: a test of a member is false for it, and copies and drops find nothing to
//! count. `typeof`, truthiness, `??` and `=== undefined` ask for it first (velt_sema
//! maybe_undefined.rs, `Intrinsic::MayBeUndefined`). A use that needs a member and finds none
//! ([`FnLower::no_member`]) stops with the `TypeError`. A program without such a field, and a union
//! type no such field has, gets none of this.

use std::rc::Rc;

use velt_sema::hir::{self, TyId, TyKind};

use super::{cint, Cx, FnLower};
use crate::vir::{BlockId, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// Where Node reads a member of `undefined`; which one isn't known where no member is found.
const NO_MEMBER: &str = "TypeError: Cannot read properties of undefined";

/// The unions a program's values may be `undefined` in, by the fields a constructor may leave unset.
#[derive(Default)]
pub(super) struct UndefinedUnions {
    /// The members of each such field's union.
    fields: Vec<Vec<TyId>>,
    /// Such a field's type has type parameters, which may stand for any union.
    generic: bool,
}

impl Cx<'_> {
    fn undefined_unions(&mut self) -> Rc<UndefinedUnions> {
        if let Some(u) = &self.undefined_unions {
            return u.clone();
        }
        let hir = self.hir;
        let mut out = UndefinedUnions::default();
        for &(d, i) in hir.unset_fields().all() {
            let hir::Def::Adt(a) = hir.def(d) else {
                continue;
            };
            let Some(f) = a.fields.get(i as usize) else {
                continue;
            };
            if self.mentions_params(f.ty) {
                out.generic = true;
            } else if self.is_union(f.ty) {
                let members = self.members_of(f.ty);
                out.fields.push(members);
            }
        }
        let out = Rc::new(out);
        self.undefined_unions = Some(out.clone());
        out
    }

    fn members_of(&mut self, t: TyId) -> Vec<TyId> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return vec![];
        };
        let n = self.enum_def(d).variants.len() as u32;
        (0..n).flat_map(|v| self.variant_tys(t, v)).collect()
    }

    /// Is `t` a union whose values may be `undefined`: one a field a constructor may leave unset
    /// has as its type, or a wider one its value is converted to?
    fn may_be_undefined_union(&mut self, t: TyId) -> bool {
        if self.hir.unset_fields().is_empty() || !self.is_union(t) {
            return false;
        }
        let unions = self.undefined_unions();
        if unions.generic || unions.fields.is_empty() {
            return unions.generic;
        }
        let members = self.members_of(t);
        (unions.fields.iter()).any(|f| f.iter().all(|m| members.contains(m)))
    }
}

impl FnLower<'_, '_> {
    /// The tag a field of the union type `t` starts with where a constructor may leave it unset:
    /// the one after the members'. `None` for a union without a member of a slot type
    /// (`unset_slot_ty`), whose zero is a value (`""` of `string | number`), and any other type.
    pub(super) fn undefined_tag(&mut self, t: TyId) -> Option<Operand> {
        if !self.cx.is_union(t) {
            return None;
        }
        let n = self.union_len(t);
        let object = (0..n).any(|v| match self.cx.variant_tys(t, v)[..] {
            [p] => self.unset_slot_ty(p),
            _ => false,
        });
        object.then(|| cint(i128::from(n), Ty::U32))
    }

    /// May a value of type `t` be `undefined` that no type says: a union, or an array
    /// (undefined_array.rs)?
    pub(super) fn may_be_undefined(&mut self, t: TyId) -> bool {
        self.cx.may_be_undefined_array(t)
            || self.cx.may_be_undefined_union(t) && self.undefined_tag(t).is_some()
    }

    /// The arms of a match over a value of type `t` that a value can take: without the one for
    /// `undefined` where `t` never holds it.
    pub(super) fn live_arms<'a>(&mut self, arms: &'a [hir::Arm], t: TyId) -> Vec<&'a hir::Arm> {
        let u = self.present_ty(t);
        let keep = arms.iter().any(|a| self.takes_undefined(&a.pat, t)) && self.may_be_undefined(u);
        (arms.iter())
            .filter(|a| keep || !self.takes_undefined(&a.pat, t))
            .collect()
    }

    /// Is `p` the pattern of the arm only `undefined` takes (velt_sema maybe_undefined.rs
    /// `undefined_arm`), in a match over a value of type `t`?
    pub(super) fn takes_undefined(&mut self, p: &hir::Pat, t: TyId) -> bool {
        matches!(p.kind, hir::PatKind::Wildcard) && self.cx.is_never(p.ty) && {
            let u = self.present_ty(t);
            self.cx.is_union(u)
        }
    }

    /// Goes on where the value of type `t` at `p` is `undefined`, else at `fail`.
    pub(super) fn test_undefined(&mut self, p: &Place, t: TyId, fail: BlockId) {
        let u = self.present_ty(t);
        let mut p = p.clone();
        if u != t {
            let some = self.option_is_some(&p, t);
            let next = self.new_block();
            self.branch(some, next, fail);
            self.switch_to(next);
            p = self.some_payload(&p, t);
        }
        let is = self.slot_empty(p, u);
        let next = self.new_block();
        self.branch(is, next, fail);
        self.switch_to(next);
    }

    fn present_ty(&mut self, t: TyId) -> TyId {
        match self.cx.kind(t) {
            TyKind::Option(p, _) => p,
            _ => t,
        }
    }

    /// `undefined` as a value of the union type `t`.
    pub(super) fn undefined_of(&mut self, t: TyId) -> Operand {
        let Some(tag) = self.undefined_tag(t) else {
            super::ice("null of a type without one")
        };
        let vt = self.cx.ty(t);
        let v = Place::local(self.temp(vt));
        let at = super::operand::proj(&v, Proj::Field(0));
        self.assign(at, Rvalue::Use(tag));
        Operand::Copy(v)
    }

    /// Runs `undefined` instead of what follows where the value of type `t` at `p` is
    /// `undefined`: the block that goes on after it (for `unset_join`), or `None`, with nothing
    /// emitted, where `t` never holds it.
    pub(super) fn when_undefined(
        &mut self,
        p: &Place,
        t: TyId,
        undefined: impl FnOnce(&mut Self),
    ) -> Option<BlockId> {
        (self.may_be_undefined(t)).then(|| self.when_slot_empty(p, t, undefined))
    }

    /// Ends the block a union of type `t` reaches when it holds no member: the `TypeError` where
    /// it may be `undefined`, else nothing gets here.
    pub(super) fn no_member(&mut self, t: TyId) {
        let t = self.present_ty(t);
        if self.may_be_undefined(t) {
            let a = self.panic_text(NO_MEMBER);
            self.panic_call(a);
        }
        self.terminate(Terminator::Unreachable);
    }

    /// Stops where the union of type `t` at `p`, whose member is read without a test (a variable
    /// that flow narrowed), is `undefined`.
    pub(super) fn test_member(&mut self, p: &Place, t: TyId) {
        if self.dead() || !self.may_be_undefined(t) {
            return;
        }
        self.test_unset(p.clone(), t, NO_MEMBER);
    }
}
