//! The members of an object a write or an argument passes through `any` where a view of it is made
//! (any_view.rs): a number that the field of an integer type doesn't hold is refused at the write, as
//! `o.n = 2.5` is (any_kept.rs), and in an object with such a field a value that is no member of a
//! literal type is too. (A cast truncates the number where it is read.)
//!
//! An object within the object is looked into by a function of its type (`Glue::AnyWrittenIn`): types that
//! name each other, as those of a database's tables do, have more ways from one to the next than code
//! could be made for. An object may hold itself, so each call notes the one it looks into, and a write
//! looks into [`LOOKS`] of them: what is beyond fits, and the read that reaches it stops. The notes lie
//! side by side in the frame of `Glue::AnyWritten`, which starts the look and calls no other start: a long
//! list compares each object with all above it, and following them from one to the next took most of
//! the time. (Not in the frame of the write: a view that looks through its object is a call per object.)

use velt_sema::hir::{Nothing, TyId};

use super::super::any_fits::Fits;
use super::super::any_member::{SLOT_GET, ST_OK};
use super::super::glue::Glue;
use super::super::operand::proj;
use super::super::{cint, FnLower, Work};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

/// How many objects within the object a write looks into.
const LOOKS: i128 = 100;

/// The most members to look at of an object that holds no other where it is written, without a call.
const IN_PLACE: usize = 4;

/// A member's name, the types the objects have there, and its own (`FnLower::shared_members`).
type Shared = (String, Vec<TyId>, TyId);

/// The bytes of a note: the object, and the function that looks into it.
const NOTE: i128 = 16;

/// Where a walk notes what it did, by address: the object it is in (none: nothing is noted yet), and how
/// many more it looks into.
#[derive(Clone, Copy)]
pub(super) struct Looks {
    note: Option<vir::Local>,
    left: vir::Local,
}

impl FnLower<'_, '_> {
    /// `fits` made false where a member of the object the `any` at `p` (kept) holds, one of a type of
    /// `sources`, doesn't fit the object type `ty` (module docs).
    pub(super) fn and_written_members(
        &mut self,
        p: &Place,
        sources: &[TyId],
        (ty, fits): (TyId, &Place),
        seen: &[String],
    ) {
        let left = Place::local(self.temp(Ty::U64));
        self.assign(left.clone(), Rvalue::Use(cint(LOOKS, Ty::U64)));
        let at = self.temp(Ty::Ptr);
        self.assign(Place::local(at), Rvalue::AddrOf(left));
        let looks = Looks {
            note: None,
            left: at,
        };
        let calls = seen.is_empty()
            && sources == self.view_sources(ty)
            && !self.looks_in_place(sources, ty);
        match calls {
            true => self.written_call(p, (ty, fits), looks),
            false => {
                let members = self.members_but(sources, ty, seen);
                self.written_members(p, (members, ty, fits), looks, &mut vec![]);
            }
        }
    }

    /// The members of a `ty` that types of `sources` have too, but the objects in the fields `seen`.
    fn members_but(&mut self, sources: &[TyId], ty: TyId, seen: &[String]) -> Vec<Shared> {
        let mut members = self.shared_members(sources, ty);
        members.retain(|(name, _, to)| {
            let core = self.option_core(*to);
            !seen.contains(name) || self.integer_number(*to) || self.only_literals(core)
        });
        members
    }

    /// Is what a write looks at in a `ty` little enough to be laid out at each write?
    fn looks_in_place(&mut self, sources: &[TyId], ty: TyId) -> bool {
        let mut n = 0;
        for (_, from, to) in self.shared_members(sources, ty) {
            let core = self.option_core(to);
            let from = self.member_sources(from, core);
            if self.checks_number(&from, to) || self.only_literals(core) {
                n += 1;
            } else if self.checks_members(&from, core, false) {
                return false;
            }
        }
        n <= IN_PLACE
    }

    /// The call that looks into the object the `any` at `p` holds.
    fn written_call(&mut self, p: &Place, (ty, fits): (TyId, &Place), looks: Looks) {
        let (any, left) = (
            self.addr(p.clone()),
            Operand::Copy(Place::local(looks.left)),
        );
        let ok = match looks.note {
            None => self.call_glue(Glue::AnyWritten, ty, vec![any, left]),
            Some(note) => {
                let next = self.note_at(note, NOTE);
                self.call_glue(Glue::AnyWrittenIn, ty, vec![any, next, left])
            }
        };
        self.and_fits(fits, ok);
    }

    /// The address `by` bytes from the note at `note`.
    fn note_at(&mut self, note: vir::Local, by: i128) -> Operand {
        let note = Operand::Copy(Place::local(note));
        self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, note, cint(by, Ty::I64)),
        )
    }

    /// `Glue::AnyWritten` of the object type `ty`: room for the notes, below them one of no object.
    pub(in crate::lower) fn written_start_body(
        &mut self,
        v: vir::Local,
        left: vir::Local,
        ty: TyId,
    ) {
        let words = vec![Ty::U64; 2 * (LOOKS as usize + 1)];
        let notes = Ty::Agg(self.words_agg(&words));
        let notes = Place::local(self.temp(notes));
        self.assign(proj(&notes, Proj::Field(0)), Rvalue::Use(cint(0, Ty::U64)));
        let at = self.temp(Ty::Ptr);
        self.assign(Place::local(at), Rvalue::AddrOf(notes));
        let first = self.note_at(at, NOTE);
        let args = [v, left].map(|l| Operand::Copy(Place::local(l)));
        let [v, left] = args;
        let ok = self.call_glue(Glue::AnyWrittenIn, ty, vec![v, first, left]);
        self.terminate(Terminator::Return(ok));
    }

    /// Notes the object of the `any` at `p` at `note`, looked into by the function of `ty`: returns `true`
    /// from this one where it is in a note below.
    fn note_object(&mut self, p: &Place, note: vir::Local, ty: TyId) {
        let word = |at: vir::Local, i: i128| Place {
            local: at,
            proj: [Proj::Deref(Ty::Agg(STR_AGG)), Proj::Field(i as u32)].into(),
        };
        let held = Operand::Copy(proj(p, Proj::Field(0)));
        let held = self.rvalue_temp(Ty::U64, Rvalue::Cast(held, Ty::U64));
        let me = (self.cx).func_direct(Work::Glue(Glue::AnyWrittenIn, ty), self.mode);
        let me = Rvalue::Cast(Operand::Const(Const::Func(me), Ty::Ptr), Ty::U64);
        let me = self.rvalue_temp(Ty::U64, me);
        let at = self.temp(Ty::Ptr);
        self.assign(
            Place::local(at),
            Rvalue::Use(Operand::Copy(Place::local(note))),
        );
        let blocks = [0; 5].map(|_| self.new_block());
        let [head, look, same_object, found, new] = blocks;
        self.goto(head);
        self.switch_to(head);
        let below = self.note_at(at, -NOTE);
        self.assign(Place::local(at), Rvalue::Use(below));
        let noted = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(word(at, 0))));
        let same = Rvalue::Binary(BinOp::Eq, noted.clone(), held.clone());
        let same = self.rvalue_temp(Ty::Bool, same);
        self.branch(same, same_object, look);
        self.switch_to(look);
        let none = Rvalue::Binary(BinOp::Eq, noted, cint(0, Ty::U64));
        let none = self.rvalue_temp(Ty::Bool, none);
        self.branch(none, new, head);
        self.switch_to(same_object);
        let same = Rvalue::Binary(BinOp::Eq, Operand::Copy(word(at, 1)), me.clone());
        let same = self.rvalue_temp(Ty::Bool, same);
        self.branch(same, found, head);
        self.switch_to(found);
        self.terminate(Terminator::Return(Self::ctrue()));
        self.switch_to(new);
        self.assign(word(note, 0), Rvalue::Use(held));
        self.assign(word(note, 1), Rvalue::Use(me));
    }

    /// `Glue::AnyWrittenIn` of the object type `ty`: do the members of the object the `any` at `v` holds
    /// fit, where it is one a view is made of?
    pub(in crate::lower) fn written_body(&mut self, [v, note, left]: [vir::Local; 3], ty: TyId) {
        let any = self.cx.any_ty();
        let p = self.deref_param(v, any);
        let count = Place {
            local: left,
            proj: vec![Proj::Deref(Ty::U64)].into(),
        };
        let none = Rvalue::Binary(BinOp::Eq, Operand::Copy(count.clone()), cint(0, Ty::U64));
        let none = self.rvalue_temp(Ty::Bool, none);
        let (stop, on) = (self.new_block(), self.new_block());
        self.branch(none, stop, on);
        self.switch_to(stop);
        self.terminate(Terminator::Return(Self::ctrue()));
        self.switch_to(on);
        let fewer = Rvalue::Binary(BinOp::Sub, Operand::Copy(count.clone()), cint(1, Ty::U64));
        self.assign(count, fewer);
        self.note_object(&p, note, ty);
        let fits = Place::local(self.temp(Ty::Bool));
        self.assign(fits.clone(), Rvalue::Use(Self::ctrue()));
        let sources = self.view_sources(ty);
        self.for_view_sources(&p, &sources, |lw| {
            let members = lw.shared_members(&sources, ty);
            let looks = Looks {
                note: Some(note),
                left,
            };
            lw.written_members(&p, (members, ty, &fits), looks, &mut vec![]);
        });
        self.terminate(Terminator::Return(Operand::Copy(fits)));
    }

    /// The members of the object at `p`. `seen`: the types on the way that have no function.
    fn written_members(
        &mut self,
        p: &Place,
        (members, ty, fits): (Vec<Shared>, TyId, &Place),
        looks: Looks,
        seen: &mut Vec<TyId>,
    ) {
        seen.push(ty);
        for (name, from, to) in members {
            let core = self.option_core(to);
            let from = self.member_sources(from, core);
            let ask = if self.checks_number(&from, to) {
                Some(Fits::Inner)
            } else if self.only_literals(core) {
                match from.iter().any(|&f| self.option_core(f) != core) {
                    true => Some(Fits::Own),
                    false => continue,
                }
            } else {
                None
            };
            if ask.is_none() && !self.checks_members(&from, core, false) {
                continue;
            }
            self.with_plain_member(p, &name, |lw, member| {
                let ok = match ask {
                    Some(ask) => lw.accepts(member, to, ask),
                    None => return lw.written_inner(member, &from, (core, fits), looks, seen),
                };
                lw.and_fits(fits, ok);
            });
        }
        seen.pop();
    }

    /// The object in the member at `p`, of one of the types `from`, seen as a `core`.
    fn written_inner(
        &mut self,
        p: &Place,
        from: &[TyId],
        (core, fits): (TyId, &Place),
        looks: Looks,
        seen: &mut Vec<TyId>,
    ) {
        let views = self.view_sources(core);
        let mut others = from.to_vec();
        others.retain(|&f| f != core && !self.cx.is_dynamic(f) && !views.contains(&f));
        if views.iter().any(|v| from.contains(v)) {
            self.written_call(p, (core, fits), looks);
        }
        if !others.is_empty() && !seen.contains(&core) {
            let seen = std::cell::RefCell::new(seen);
            self.for_view_sources(p, &others, |lw| {
                let members = lw.shared_members(&others, core);
                lw.written_members(p, (members, core, fits), looks, &mut seen.borrow_mut());
            });
        }
    }

    fn and_fits(&mut self, fits: &Place, ok: Operand) {
        let both = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(fits.clone()), ok);
        self.assign(fits.clone(), both);
    }

    /// `then` with the member `name` of the object the `any` at `p` holds. It is a field of an object of a
    /// known type: read without running code of the program, so that no error leaves here. One that can't
    /// be read so fits.
    fn with_plain_member(&mut self, p: &Place, name: &str, then: impl FnOnce(&mut Self, &Place)) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let tmp = Place::local(self.temp(avt));
        self.any_nothing_into(Nothing::Undefined, &tmp);
        let key = self.str_lit(name);
        let ka = self.operand_addr(key, Ty::Agg(STR_AGG));
        let args = vec![
            Operand::Copy(proj(p, Proj::Field(0))),
            ka,
            self.addr(tmp.clone()),
        ];
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let st = self.any_slot(desc, SLOT_GET, args, vec![Ty::Ptr; 3]);
        let st = self.any_get_status(st);
        let ok = Rvalue::Binary(BinOp::Eq, st, cint(ST_OK, Ty::U8));
        let ok = self.rvalue_temp(Ty::Bool, ok);
        let (read, done) = (self.new_block(), self.new_block());
        self.branch(ok, read, done);
        self.switch_to(read);
        then(self, &tmp);
        self.goto(done);
        self.switch_to(done);
        self.drop_glue(tmp, any);
    }

    /// Is `to` a type of an integer, and what a write passes for it one of `from`, another?
    pub(super) fn checks_number(&mut self, from: &[TyId], to: TyId) -> bool {
        let core = self.option_core(to);
        self.keeps_members && self.integer_number(to) && from.iter().any(|f| *f != core)
    }

    /// The types `from` of a member seen as a `core`: of a dynamic one that a write passes, those of the
    /// objects that are a view there too.
    pub(super) fn member_sources(&mut self, from: Vec<TyId>, core: TyId) -> Vec<TyId> {
        match self.keeps_members && from.iter().any(|&f| self.cx.is_dynamic(f)) {
            true => {
                let mut all = self.view_sources(core);
                all.extend(from);
                super::once_each(&mut all);
                all
            }
            false => from,
        }
    }
}
