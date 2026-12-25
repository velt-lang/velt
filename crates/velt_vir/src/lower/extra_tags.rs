//! The extra keys of an object whose source is an object of a type known here (#5360,
//! extra_keys.rs): the hidden field holds the source object itself, with no allocation of its
//! own. The field is a pointer whose low three bits say what it points to: 0 is std's
//! `ExtraKeys` (or `null`), `n` is the data of an `any` holding an object of the source type
//! numbered `n` ([`Cx::extra_tags`]), whose table is therefore known. The field's type stays
//! `ExtraKeys | null`, so every question about what an object can reach is answered as before
//! (`ExtraKeys` holds an `any`); the glue that follows the pointer (drop, clone, share,
//! transfer, the walk before a value goes to many threads, trace) asks
//! [`FnLower::extras_split`] first and treats a source as the `any` it is. A write or a delete
//! through `any` makes the `ExtraKeys` first ([`FnLower::extras_boxed`]).

use velt_sema::hir::{self, TyId, TyKind};

use super::glue::VtableKey;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, ice, Cx, FnLower, ScopeKind};
use crate::lower::record::Overview;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The bits of the field saying what it points to: an object's data is at a multiple of 8.
const TAG: i128 = 7;

impl Cx<'_> {
    /// The class `ExtraKeys`, when `t` is it.
    pub(super) fn is_extra_keys(&mut self, t: TyId) -> bool {
        // Most programs have no such type: nothing to look up.
        if self.hir.extra_keys().is_empty() || self.is_ph(t) {
            return false;
        }
        let Some(d) = self.std_hook_if_loaded(super::extra_keys::EXTRA_KEYS) else {
            return false;
        };
        matches!(self.kind(t), TyKind::Adt(c, _) if c == d)
    }

    /// The source types an object's hidden field can point to directly, each with its tag. None
    /// in a program where a lock's readers hold such objects uncounted (boxing/locks.rs): there
    /// each has an `ExtraKeys`, which those counts know.
    pub(super) fn extra_tags(&mut self) -> Vec<(i128, TyId)> {
        // No question more where no object keeps other keys: that there is none is one.
        if self.hir.extra_sources().is_empty() {
            return vec![];
        }
        super::record::answer("extra_tags", (), |o| self.find_extra_tags(o))
    }

    fn find_extra_tags(&mut self, o: Overview<'_>) -> Vec<(i128, TyId)> {
        if !self.boxing.lock_roots.is_empty() || !self.boxing.lock_boxes.is_empty() {
            return vec![];
        }
        let hir = self.hir;
        let mut out: Vec<(i128, TyId)> = vec![];
        for &s in hir.extra_sources().all(o) {
            let s = self.canon(s);
            if out.len() as i128 == TAG {
                break;
            }
            if out.iter().any(|(_, o)| *o == s)
                || !self.gives_extras(s, o)
                || !self.extra_data_aligned(s)
            {
                continue;
            }
            out.push((out.len() as i128 + 1, s));
        }
        out
    }

    /// Has an object of type `s` a key that some type whose objects keep extra keys lacks? A
    /// record may; an object type whose fields they all have needs no tag.
    fn gives_extras(&mut self, s: TyId, o: Overview<'_>) -> bool {
        let TyKind::Adt(d, _) = self.kind(s) else {
            return false;
        };
        let hir = self.hir;
        let fields = |d| match hir.def(d) {
            hir::Def::Adt(a) => a.fields.as_slice(),
            _ => &[],
        };
        self.is_class(s)
            || self.keeps_extras(d)
            || (hir.extra_keys().all(o).iter())
                .any(|&to| (fields(d).iter()).any(|f| !fields(to).iter().any(|g| g.name == f.name)))
    }

    /// Is the data of an `any` holding an object of type `s` at a multiple of 8? A counted
    /// object's is (its count is in front of it); a box holding only the value starts with it.
    fn extra_data_aligned(&mut self, s: TyId) -> bool {
        if !matches!(self.kind(s), TyKind::Adt(..)) {
            return false;
        }
        // The only classes among the sources are records.
        if self.is_class(s) || self.boxed(s) || self.shared_dyn_box(s) {
            return true;
        }
        let vt = self.ty(s);
        let (size, align) = self.size_align(vt);
        size > 0 && align >= 8
    }
}

impl FnLower<'_, '_> {
    /// The `any` table of the objects of type `s`.
    pub(super) fn extra_table(&mut self, s: TyId) -> Operand {
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        self.vtable_addr(VtableKey::Impl(imp, s))
    }

    /// The field of an object whose source is the object of the type with tag `tag` that the
    /// `any` data `data` points to.
    pub(super) fn extras_tagged(&mut self, data: Operand, tag: Operand) -> Operand {
        let w = self.rvalue_temp(Ty::U64, Rvalue::Cast(data, Ty::U64));
        let w = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, w, tag));
        self.rvalue_temp(Ty::Ptr, Rvalue::Cast(w, Ty::Ptr))
    }

    /// Where the pointer `p`, an object's hidden field, points to a source object: `cold` runs
    /// with the `any` holding it (in a temporary nothing drops) and its tag, then goes on to
    /// `done`. Anything else (`ExtraKeys`, `null`) goes on in the current block.
    pub(super) fn extras_source(
        &mut self,
        p: Operand,
        done: vir::BlockId,
        cold: impl FnOnce(&mut Self, Place, Operand),
    ) {
        let tags = self.cx.extra_tags();
        let Some(&(_, first)) = tags.first() else {
            return;
        };
        let w = self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64));
        let tag = Rvalue::Binary(BinOp::BitAnd, w.clone(), cint(TAG, Ty::U64));
        let tag = self.rvalue_temp(Ty::U64, tag);
        let some = Rvalue::Binary(BinOp::Ne, tag.clone(), cint(0, Ty::U64));
        let some = self.rvalue_temp(Ty::Bool, some);
        let (src, other) = (self.new_block(), self.new_block());
        self.branch(some, src, other);
        self.switch_to(src);
        let data = Rvalue::Binary(BinOp::BitAnd, w, cint(!TAG, Ty::U64));
        let data = self.rvalue_temp(Ty::U64, data);
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(data, Ty::Ptr));
        let table = match tags.len() {
            1 => self.extra_table(first),
            _ => self.extra_table_of(tag.clone(), &tags),
        };
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let Ty::Agg(a) = vt else {
            ice("an `any` is an aggregate")
        };
        let held = Place::local(self.temp(vt));
        self.assign(held.clone(), Rvalue::Aggregate(a, vec![data, table]));
        cold(self, held, tag);
        if !self.dead() {
            self.goto(done);
        }
        self.switch_to(other);
    }

    /// The table of the source type whose tag is `tag`, one of `tags`.
    fn extra_table_of(&mut self, tag: Operand, tags: &[(i128, TyId)]) -> Operand {
        let out = Place::local(self.temp(Ty::Ptr));
        let (join, none) = (self.new_block(), self.new_block());
        let cases: Vec<(i128, vir::BlockId)> =
            tags.iter().map(|&(n, _)| (n, self.new_block())).collect();
        self.terminate(Terminator::Switch {
            value: tag,
            cases: cases.clone(),
            default: none,
        });
        self.switch_to(none);
        self.terminate(Terminator::Unreachable);
        for ((_, b), &(_, s)) in cases.into_iter().zip(tags) {
            self.switch_to(b);
            let t = self.extra_table(s);
            self.assign(out.clone(), Rvalue::Use(t));
            self.goto(join);
        }
        self.switch_to(join);
        Operand::Copy(out)
    }

    /// In glue of type `t` for the value at `place`: when that is the class `ExtraKeys` and the
    /// pointer there is a source object, `cold` as for [`Self::extras_source`], then on to
    /// `done`.
    pub(super) fn extras_split(
        &mut self,
        (place, t): (&Place, TyId),
        done: vir::BlockId,
        cold: impl FnOnce(&mut Self, Place, Operand, TyId),
    ) {
        if !self.cx.is_extra_keys(t) {
            return;
        }
        let any = self.cx.any_ty();
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        self.extras_source(p, done, |lw, held, tag| cold(lw, held, tag, any));
    }

    /// The source object the glue left in the `any` at `held`, as the field `at` holds it.
    pub(super) fn extras_put_back(&mut self, at: &Place, held: Place, tag: Operand) {
        let data = Operand::Copy(proj(&held, Proj::Field(0)));
        let p = self.extras_tagged(data, tag);
        self.assign(at.clone(), Rvalue::Use(p));
    }

    /// Before a write or a delete of an extra key: the field at `ep` made an `ExtraKeys` that
    /// takes over the source object, where it points to one.
    pub(super) fn extras_boxed(&mut self, ep: &Place) {
        let done = self.new_block();
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(ep.clone())));
        self.extras_source(p, done, |lw, held, _| {
            let src = ty::Any::moved(lw.addr(held));
            lw.push_scope(ScopeKind::Block);
            let e = hooks::extra_from(lw, Construct::ExtraKeys, src)
                .emit(lw)
                .op();
            lw.pop_scope();
            lw.assign(ep.clone(), Rvalue::Use(e));
        });
        self.goto(done);
        self.switch_to(done);
    }
}
