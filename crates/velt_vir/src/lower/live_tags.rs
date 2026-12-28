//! The tag of a union value that is a view (any_view.rs), read from the object it views.
//!
//! A union of object types told apart by literal fields (`{ st: "on"; n: number } | { st: "off"; n:
//! number }`) is an enum: which member a value is was decided when it was made. A view is made of an
//! object whose own field may hold another (`st: string`, `st: "on" | "off"`), and the program may write another tag to it
//! through another name (`s.st = "off"` of an `s: any`), as a reducer does. In Node the value read
//! again is that object, so it is the other member then (#7010).
//!
//! So a `match` on such a union asks the object: where the value is a view, or a proxy the program made
//! (its `get`, once for each tag), the member whose literals its fields have now, among those an object can be viewed at. An object with none of them (`st =
//! "x"`, or `kind = "a"` of one that lacks what that member needs) is no member: `u.st === "on"` is
//! false, a `switch` takes its `default`, and what needs a member (`u.st` as a value) is a
//! `TypeError`, as the read of any other field of a view that isn't what its type says. A program that
//! doesn't look goes on. A `match` only chooses by it: the payload is the same view for each of those
//! members.
//!
//! Only a union with a member the program may write such a tag of asks (`ObjectViews::tested`,
//! velt_sema view_refusal/tested.rs); any other is matched by its own tag.

use velt_sema::hir::{TyId, TyKind};

use super::operand::proj;
use super::record;
use super::{cint, FnLower};
use crate::vir::{
    BinOp, BlockId, Const, Local, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG,
};

/// Which member a viewed object is, in the `match` being lowered.
pub(super) struct LiveTag {
    /// The union's place: its own tag is not the one to test.
    place: Place,
    /// The member, or one that no pattern is for.
    tag: Local,
    /// The error where none of them is.
    none: String,
}

impl FnLower<'_, '_> {
    /// The tag of the union value at `place` that a pattern tests: the object's, in a `match` that
    /// asked it, else the value's own.
    pub(super) fn union_tag(&self, place: &Place) -> Operand {
        match &self.live_tag {
            Some(live) if live.place == *place => Operand::Copy(Place::local(live.tag)),
            _ => Operand::Copy(proj(place, Proj::Field(0))),
        }
    }

    /// For the `match` on the value at `place`, a union or a `T | null` of one: the union's place and
    /// the member it is now. `None` for a type whose values keep theirs.
    pub(super) fn live_tag_of(&mut self, place: &Place, ty: TyId) -> Option<LiveTag> {
        if self.dead() || self.cx.hir.object_views().tested().is_empty() || !self.views_on() {
            return None;
        }
        let (union, option) = match self.cx.kind(ty) {
            TyKind::Option(inner, _) => (inner, true),
            _ => (ty, false),
        };
        let TyKind::Adt(d, _) = self.cx.kind(union) else {
            return None;
        };
        if !self.cx.is_union(union) {
            return None;
        }
        let n = self.cx.enum_def(d).variants.len() as u32;
        let mut members = self.union_literal_members(union, n)?;
        members.retain(|(_, t, _)| self.cx.proxiable(*t) && self.cx.ty(*t) == Ty::Ptr);
        let mut names = self.written_tags(members.iter().map(|m| m.1).collect());
        // (Asked in the order the type names them, whatever wrote them.)
        names.sort_by_key(|n| {
            let mut fields = members.iter().flat_map(|(_, _, fs)| fs);
            fields.position(|(f, _)| f == n)
        });
        let (first, name) = (members.first()?.0, names.first()?.clone());
        let tag = self.temp(Ty::U32);
        let out = Place::local(tag);
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::U32)));
        let done = self.new_block();
        let at = match option {
            true => {
                let some = self.option_is_some(place, ty);
                self.when(some, done);
                self.some_payload(place, ty)
            }
            false => place.clone(),
        };
        let own = Operand::Copy(proj(&at, Proj::Field(0)));
        self.assign(out.clone(), Rvalue::Use(own.clone()));
        if members.len() < n as usize {
            let mut viewed = Operand::Const(Const::Bool(false), Ty::Bool);
            for (v, ..) in &members {
                let is = Rvalue::Binary(BinOp::Eq, own.clone(), cint(i128::from(*v), Ty::U32));
                let is = self.rvalue_temp(Ty::Bool, is);
                viewed = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, viewed, is));
            }
            self.when(viewed, done);
        }
        // Each of them is a pointer: the payload lies in one place.
        let (payload, _) = self.variant_part(&at, union, first, 0);
        let ptr = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(payload)));
        let ask = |lw: &mut Self, u: Operand| {
            let (data, desc) = lw.tag_asked_of(u);
            let any = lw.cx.any_ty();
            let avt = lw.cx.ty(any);
            let mut is: Vec<Operand> =
                vec![Operand::Const(Const::Bool(true), Ty::Bool); members.len()];
            for f in &names {
                let held = Place::local(lw.temp(avt));
                let key = lw.str_lit(f);
                let key = lw.operand_addr(key, Ty::Agg(STR_AGG));
                let kept = lw.tag_value((&data, &desc), f, key, &held);
                for ((_, _, fields), is) in members.iter().zip(&mut is) {
                    let Some((_, lit)) = fields.iter().find(|(g, _)| g == f) else {
                        continue;
                    };
                    let has = lw.any_is_lit(&held, lit);
                    *is = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, is.clone(), has));
                }
                let done = lw.new_block();
                if let Some(kept) = kept {
                    let own = lw.new_block();
                    lw.branch(kept, done, own);
                    lw.switch_to(own);
                }
                lw.drop_glue(held, any);
                lw.goto(done);
                lw.switch_to(done);
            }
            for ((v, ..), is) in members.iter().zip(is) {
                let next = lw.new_block();
                lw.when(is, next);
                lw.assign(out.clone(), Rvalue::Use(cint(i128::from(*v), Ty::U32)));
                lw.goto(done);
                lw.switch_to(next);
            }
            lw.assign(
                out.clone(),
                Rvalue::Use(cint(i128::from(u32::MAX), Ty::U32)),
            );
        };
        self.proxy_split(&ptr, ask, |_| {});
        if !self.dead() {
            self.goto(done);
        }
        self.switch_to(done);
        let text = self.any_target_name(union);
        Some(LiveTag {
            place: at,
            tag,
            none: format!("the object is no `{text}` any more: its `{name}` was written"),
        })
    }

    /// The value of field `name` (its text at `key`) of the object an `any` holds, into `held`, and
    /// whether the object keeps it: a value found among a record's first keys is only looked at.
    fn tag_value(
        &mut self,
        (data, desc): (&Operand, &Operand),
        name: &str,
        key: Operand,
        held: &Place,
    ) -> Option<Operand> {
        let near = self.record_near((data, desc), key.clone());
        let ask = |lw: &mut Self| {
            let to = lw.addr(held.clone());
            lw.any_get_name(data, desc, name, (key, to));
        };
        let Some(at) = near else {
            ask(self);
            return None;
        };
        let any = self.cx.any_ty();
        let kept = self.non_null(Operand::Copy(Place::local(at)));
        let (yes, no, both) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(kept.clone(), yes, no);
        self.switch_to(yes);
        let v = self.deref_param(at, any);
        self.assign(held.clone(), Rvalue::Use(Operand::Copy(v)));
        self.goto(both);
        self.switch_to(no);
        ask(self);
        self.goto(both);
        self.switch_to(both);
        Some(kept)
    }

    /// The `(data, table)` of the `any` that the untagged `Proxy` object `u` stands for (borrowed):
    /// the object a view is of, or a proxy the program made, whose `get` is asked.
    fn tag_asked_of(&mut self, u: Operand) -> (Operand, Operand) {
        let (d, t) = (self.temp(Ty::Ptr), self.temp(Ty::Ptr));
        let table = self.proxy_table();
        self.assign(Place::local(d), Rvalue::Use(u.clone()));
        self.assign(Place::local(t), Rvalue::Use(table));
        let join = self.new_block();
        let (pd, pty) = self.proxy_def();
        let view = self.proxy_hot_place(&u, pty, self.proxy_field_index(pd, "#view"));
        self.when(Operand::Copy(view), join);
        let target = self.proxy_hot_place(&u, pty, self.proxy_field_index(pd, "#target"));
        for (i, to) in [d, t].into_iter().enumerate() {
            let part = Operand::Copy(proj(&target, Proj::Field(i as u32)));
            self.assign(Place::local(to), Rvalue::Use(part));
        }
        self.goto(join);
        self.switch_to(join);
        (
            Operand::Copy(Place::local(d)),
            Operand::Copy(Place::local(t)),
        )
    }

    /// Ends the block that a `match` for `live` reaches when no arm takes the value. An object without
    /// a member's tag is none of them: a `switch` without a `default` does nothing (`skip`: on to that
    /// block), and where a value is needed there is none.
    pub(super) fn no_live_member(&mut self, live: &LiveTag, skip: Option<BlockId>) {
        match skip {
            Some(join) => self.goto(join),
            // (Counted: can_throw/ `asks_tag`.)
            None if self.throw_type_error(&live.none) => {}
            None => {
                self.panic_msg(&format!("TypeError: {}", live.none));
                self.terminate(Terminator::Unreachable);
            }
        }
    }

    /// May one object be a view at `a` and at `b`, made of it while its tag was another? The values
    /// are that object then, whatever member each was made as.
    pub(super) fn viewed_as_both(&mut self, a: TyId, b: TyId) -> bool {
        let tested = self.cx.hir.object_views().tested();
        if a == b || tested.is_empty() {
            return false;
        }
        record::answer("viewed_as_both", (a, b), |o| {
            let mut sources = |t: TyId| -> Vec<TyId> {
                (tested.all(o).iter())
                    .filter(|(_, on, _)| self.cx.canon(*on) == t)
                    .map(|(s, ..)| *s)
                    .collect()
            };
            let (of_a, of_b) = (sources(a), sources(b));
            of_a.iter().any(|s| of_b.contains(s))
        })
    }

    /// The names of the literal fields of one of `types` that the program writes to an object viewed
    /// at it.
    pub(super) fn written_tags(&mut self, types: Vec<TyId>) -> Vec<String> {
        let tested = self.cx.hir.object_views().tested();
        record::answer("written_tags", types.clone(), |o| {
            let mut out: Vec<String> = vec![];
            for (_, t, name) in tested.all(o) {
                let t = self.cx.canon(*t);
                if types.contains(&t) && !out.contains(name) {
                    out.push(name.clone());
                }
            }
            out
        })
    }
}
