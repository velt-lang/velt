//! What a key kept in a converted object's source is (#5360, extra_keys.rs). The converted object
//! and its source are two objects where Node has one, so a member that uses `this` can run on
//! neither: on the source it would not see, nor write, the fields of the converted object. It
//! stops with a `TypeError` that says so, unless it only reads and writes kept keys, which are in
//! the source, and none was written or deleted through the converted object; and so does a write
//! to a key the source has an accessor for. A member that doesn't use `this` runs on the source,
//! and a function the key holds as a value is called with the converted object as `this`, as in
//! Node.
//!
//! Slot 20 of a type's `any` table answers it: `AnyMember (data, key: *string) -> u8`, the bits
//! below, 0 for a key that is none of the type's own. The tables have it in a program with
//! converted objects that keep extra keys and either calls through `any` or a type of its own
//! with a member that matters here (`Program::source_members`).

use velt_sema::hir::{DefId, DynMemberKind, ThisUse, TyId};

use super::any_glue::OBJECT_PROTO;
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, Cx, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

pub(super) const SLOT_MEMBER: i128 = 20;

/// The status of the `AnyGet` and `AnyCall` slots for a member of the source's that uses `this`.
pub(super) const ST_USES_THIS: i128 = 9;

/// A getter that uses `this`.
pub(super) const READ_USES_THIS: i128 = 1;
/// A method that uses `this`.
pub(super) const CALL_USES_THIS: i128 = 2;
/// An accessor.
pub(super) const ACCESSOR: i128 = 4;
/// A method.
pub(super) const METHOD: i128 = 8;
/// A value: a field, a record's entry.
pub(super) const VALUE: i128 = 16;
/// With one of the first two: it only uses keys that no converted object has as fields. They are
/// in the source, where the converted object reads them, so it does what it does on Node's one
/// object while none was written through the converted one.
const KEPT_KEYS: i128 = 32;

impl Cx<'_> {
    /// Does the program call a member through `any`?
    pub(super) fn calls_members(&self) -> bool {
        // The names under U+0001 are std's notes, no calls (`Cx::std_used`).
        super::record::answer("calls_members", (), |o| {
            (self.boxing.any_call_keys.all(o)).any(|k| !k.starts_with('\u{1}'))
        })
    }

    /// How a member of the program uses `this` (`Program::source_members`).
    pub(super) fn this_use(&self, member: DefId) -> ThisUse {
        super::record::answer("this_use", member, |o| {
            (self.hir.source_members().all(o).iter())
                .find(|(f, _)| *f == member)
                .map_or(ThisUse::No, |(_, u)| *u)
        })
    }

    /// Do the `any` tables have the slot (module docs)?
    pub(super) fn member_slot(&self) -> bool {
        !self.hir.extra_keys().is_empty()
            && (!self.hir.source_members().is_empty() || self.calls_members())
    }
}

impl FnLower<'_, '_> {
    /// The body of the slot (module docs) for `ty`.
    pub(super) fn any_kept_member_glue(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        self.push_scope(ScopeKind::Block);
        self.any_member_body(data, key, ty);
        self.scopes.pop();
    }

    fn any_member_body(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        if self.prelude_record(ty).is_some() {
            return self.ret_status(VALUE);
        }
        let Some((d, _)) = self.plain_adt(ty).filter(|_| !self.is_proxy(ty)) else {
            return self.builtin_member(data, key, ty);
        };
        if self.std_class(d) {
            return self.builtin_member(data, key, ty);
        }
        let any_way = READ_USES_THIS | CALL_USES_THIS | ACCESSOR;
        self.any_subclass_dispatch_as(Glue::AnyMember, ty, d, &[data, key], (Ty::U8, any_way));
        let members = self.dyn_members_of(d);
        let fields = self.member_fields(d);
        // A literal's method that uses `this` is a field too (literal_method.rs).
        let this_methods = self.this_methods(d, &fields);
        for name in fields {
            if name.starts_with('#') || this_methods.contains(&name) {
                continue;
            }
            let next = self.on_key(key, &name);
            self.ret_status(VALUE);
            self.switch_to(next);
        }
        let mut names: Vec<(String, i128)> = vec![];
        for m in members {
            let uses = self.cx.this_use(m.def);
            let reads = match uses {
                ThisUse::KeptKeys => KEPT_KEYS,
                _ => 0,
            };
            let uses = uses != ThisUse::No;
            let bits = match m.kind {
                DynMemberKind::Getter if uses => ACCESSOR | READ_USES_THIS | reads,
                DynMemberKind::Getter | DynMemberKind::Setter => ACCESSOR,
                DynMemberKind::Method if uses || this_methods.contains(&m.name) => {
                    METHOD | CALL_USES_THIS | reads
                }
                DynMemberKind::Method => METHOD,
                DynMemberKind::ReadonlyField => continue,
                DynMemberKind::Unsafe | DynMemberKind::UnsafeSetter => METHOD | ACCESSOR,
            };
            match names.iter_mut().find(|(n, _)| *n == m.name) {
                Some((_, b)) => *b |= bits,
                None => names.push((m.name, bits)),
            }
        }
        for (name, bits) in names {
            let next = self.on_key(key, &name);
            self.ret_status(bits);
            self.switch_to(next);
        }
        // One it keeps of its own source.
        if self.cx.extras_slot(ty).is_some() {
            let bits = self.extras_member((data, key), ty);
            return self.terminate(Terminator::Return(bits));
        }
        self.ret_status(0);
    }

    /// The slot of a type of the language's or std's: its methods all use `this`, but for those
    /// every object has. That is the same for each of them: made once, for the type `any`.
    fn builtin_member(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        let any = self.cx.any_ty();
        if ty != any {
            let args = [data, key].map(|l| Operand::Copy(Place::local(l)));
            let bits = self.call_glue(Glue::AnyMember, any, args.into());
            return self.terminate(Terminator::Return(bits));
        }
        for name in OBJECT_PROTO {
            let next = self.on_key(key, name);
            self.ret_status(0);
            self.switch_to(next);
        }
        self.ret_status(METHOD | CALL_USES_THIS);
    }

    /// What the key `key` of the object at `data` of type `ty`, which is none of its type's, is
    /// in its source: the slot's bits, 0 where it has no source, or the key was written or
    /// deleted through it.
    pub(super) fn extras_member(
        &mut self,
        (data, key): (vir::Local, vir::Local),
        ty: TyId,
    ) -> Operand {
        /// `ExtraKeys`' fields: the source, the keys written, the keys deleted.
        const SRC: u32 = 0;
        const NAMES: u32 = 1;
        const GONE: u32 = 3;
        /// `extraIndex` of a key of the source's.
        const IN_SOURCE: i128 = -2;
        let out = Place::local(self.temp(Ty::U8));
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::U8)));
        let vp = self.any_value_place(data, ty);
        let (Some(ep), Some(cls)) = (self.extras_place(&vp, ty), self.cx.extras_class()) else {
            return Operand::Copy(out);
        };
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        let done = self.new_block();
        let name = || Operand::Copy(Place::local(key));
        let ask = |lw: &mut Self, src: &Place| {
            let part = |i| Operand::Copy(proj(src, Proj::Field(i)));
            let st = lw.any_slot(
                part(1),
                SLOT_MEMBER,
                vec![part(0), name()],
                vec![Ty::Ptr; 2],
            );
            lw.assign(out.clone(), Rvalue::Use(st));
        };
        self.extras_source(e.clone(), done, |lw, held, _| ask(lw, &held));
        let some = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        let (keys, held) = (self.new_block(), self.new_block());
        self.branch(some, keys, done);
        self.switch_to(keys);
        self.push_scope(ScopeKind::Block);
        let i = hooks::extra_index(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e.clone()),
            ty::Str::arg(name()),
        )
        .emit(self)
        .op();
        self.pop_scope();
        let there = Rvalue::Binary(BinOp::Eq, i, cint(IN_SOURCE, Ty::I64));
        let there = self.rvalue_temp(Ty::Bool, there);
        self.branch(there, held, done);
        self.switch_to(held);
        let ep = Place::local(self.copy_to_temp(e, Ty::Ptr));
        let src = self.field_place(&ep, cls, SRC);
        ask(self, &src);
        // With a key written or deleted through this object, what uses kept keys may use it.
        for list in [NAMES, GONE] {
            let sa = self.cx.adt_field_tys(cls)[list as usize];
            let at = self.field_place(&ep, cls, list);
            let arr = self.content(&at, sa);
            let len = Operand::Copy(proj(&arr, Proj::Field(1)));
            let any = Rvalue::Binary(BinOp::Ne, len, cint(0, Ty::U64));
            let any = self.rvalue_temp(Ty::Bool, any);
            let (some, none) = (self.new_block(), self.new_block());
            self.branch(any, some, none);
            self.switch_to(some);
            let mask = cint(0xff ^ KEPT_KEYS, Ty::U8);
            let bits = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(out.clone()), mask);
            self.assign(out.clone(), bits);
            self.goto(none);
            self.switch_to(none);
        }
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Where `bits` has any of `which` (and, for a use of `this`, not [`KEPT_KEYS`]): `refuse`, which ends the block. On in a new block
    /// otherwise.
    pub(super) fn refuse_member(
        &mut self,
        (bits, which): (&Operand, i128),
        refuse: impl FnOnce(&mut Self),
    ) {
        let has = Rvalue::Binary(BinOp::BitAnd, bits.clone(), cint(which, Ty::U8));
        let has = self.rvalue_temp(Ty::U8, has);
        let has = Rvalue::Binary(BinOp::Ne, has, cint(0, Ty::U8));
        let has = self.rvalue_temp(Ty::Bool, has);
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(has, bad, ok);
        self.switch_to(bad);
        if which & ACCESSOR == 0 {
            let kept = Rvalue::Binary(BinOp::BitAnd, bits.clone(), cint(KEPT_KEYS, Ty::U8));
            let kept = self.rvalue_temp(Ty::U8, kept);
            let kept = Rvalue::Binary(BinOp::Ne, kept, cint(0, Ty::U8));
            let kept = self.rvalue_temp(Ty::Bool, kept);
            let stop = self.new_block();
            self.branch(kept, ok, stop);
            self.switch_to(stop);
        }
        refuse(self);
        self.switch_to(ok);
    }

    /// After a read (`text` `None`) or a call (of `text`) through `any` whose status is `st`:
    /// `ST_USES_THIS` is the `TypeError` of a member that would run on another object (module
    /// docs), thrown where a `catch` of this function takes one, as `not_fn_error`'s; anywhere
    /// else it stops the process. `thrown`: may it be thrown here?
    pub(super) fn uses_this_check(&mut self, st: &Operand, text: Option<&str>, thrown: bool) {
        if self.dead() || !self.cx.member_slot() {
            return;
        }
        let is = Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_USES_THIS, Ty::U8));
        let is = self.rvalue_temp(Ty::Bool, is);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let what = match text {
            Some(t) => format!("cannot call {t}: it"),
            None => "cannot read this property: its getter".to_string(),
        };
        let msg = format!(
            "{what} uses `this`, and an object converted from `any` is not the object it was \
             converted from"
        );
        if !(thrown && self.throw_type_error(&msg)) {
            self.panic_msg(&format!("TypeError: {msg}"));
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(no);
    }
}
