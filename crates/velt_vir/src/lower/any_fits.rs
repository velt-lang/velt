//! Does a field take the value of an `any`? What the write through a record view asks before it
//! writes to the source (any_try_set.rs): a value that fits must not be lost in a copy (#5655), and
//! one that doesn't must not stop a later read. By the kind of the field's type:
//!
//! - `any`, `unknown`: every value;
//! - `boolean`, `string`, `symbol`: a value of that type;
//! - a number type: a number. An integer type that is a union's member takes only a number it holds
//!   exactly; a field of one is asked by its write (`any_set_value`), which stops with the
//!   `TypeError`, and an array's element or a record's entry by the read that reaches it
//!   (any_kept.rs), which does the same;
//! - a literal type: that value; an enum: the string or number of one of its members;
//! - `T | null`, `T | undefined`: that nothing, or what `T` takes;
//! - a union: what one of its members takes; a number its integer member doesn't hold stops the
//!   write, as for a field of the integer type;
//! - an array, a `Record<string, V>`: an array, an object, each element or entry of which its type
//!   takes. Their conversion looks at an element only when it is read (array_view.rs), so they are
//!   looked at here (std's `recordViewItems`), unless the value is of the field's own type. A type
//!   may hold itself this way (`type Json = string | Json[]`), so the test of an element type is a
//!   function of its own (`Glue::AnyItemsFit`);
//! - anything else (an object type, a class, an interface, a tuple, a function): what `AnyTo` of
//!   the type converts (`Glue::AnyUnboxTry`, which checks an object's members).
//!
//! [`FnLower::fit_value`] takes the value out for the types `any_unbox` has no conversion to: a
//! literal type that is no string's, an enum, and a union or option of them.

use velt_sema::hir::{LitValue, TyId, TyKind};

use super::any::{
    SLOT_NUMBER, TAG_ARRAY_BIT, TAG_BOOLEAN, TAG_FUNCTION, TAG_MASK, TAG_NULL, TAG_NUMBER,
    TAG_OBJECT, TAG_STRING, TAG_UNDEFINED,
};
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower, Work};
use crate::vir::{
    self, BinOp, BlockId, Const, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG,
};

/// What [`FnLower::when_fits`] is asked about.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Fits {
    /// A field's or parameter's own type, whose write converts the number.
    Field,
    /// A type inside another one.
    Inner,
    /// An array's element, a record's entry: as `Inner`, any number for an integer type.
    Item,
    /// A value of the type itself, its number type aside: no conversion of an object, an array or
    /// a function (the value sent into a generator).
    Own,
}

impl FnLower<'_, '_> {
    /// Is the `any` at `vp` one a `yield` of type `t` takes ([`Fits::Own`])?
    pub(super) fn value_accepts(&mut self, vp: &Place, t: TyId) -> Operand {
        self.accepts(vp, t, Fits::Own)
    }

    /// Does a `t`, asked as `ask` says, take the `any` at `vp`, which is only read?
    pub(super) fn accepts(&mut self, vp: &Place, t: TyId, ask: Fits) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        let (yes, done) = (self.new_block(), self.new_block());
        self.when_fits(vp, t, ask, yes);
        let no = Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool));
        self.assign(out.clone(), no);
        self.goto(done);
        self.switch_to(yes);
        self.assign(out.clone(), Rvalue::Use(Self::ctrue()));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Goes to `yes` when a field of type `t` takes the `any` at `vp` (module docs), which is only
    /// read; on in the current block when not.
    pub(super) fn when_fits(&mut self, vp: &Place, t: TyId, ask: Fits, yes: BlockId) {
        if self.cx.is_dynamic(t) {
            self.goto(yes);
            let next = self.new_block();
            return self.switch_to(next);
        }
        let any = self.cx.any_ty();
        if self.any_unboxes_enum(t).is_some() {
            return self.when_enum_member(vp, t, yes);
        }
        if self.cx.is_union(t) {
            let member = match ask {
                Fits::Own | Fits::Item => ask,
                _ => Fits::Inner,
            };
            for (_, pt) in self.fit_order(t) {
                self.when_fits(vp, pt, member, yes);
            }
            // A number none of them holds goes to the write too, which stops with the `TypeError`.
            if ask == Fits::Field && !self.union_integers(t).is_empty() {
                let desc = Operand::Copy(proj(vp, Proj::Field(1)));
                self.when_tag(&desc, TAG_NUMBER, yes);
            }
            return;
        }
        let desc = Operand::Copy(proj(vp, Proj::Field(1)));
        match self.cx.kind(t) {
            TyKind::Never => {}
            TyKind::Literal(l) => self.when_literal(vp, &l, yes),
            TyKind::Option(inner, n) => {
                for (has, tag) in [(n.has_null(), TAG_NULL), (n.has_undefined(), TAG_UNDEFINED)] {
                    if has {
                        self.when_tag(&desc, tag, yes);
                    }
                }
                self.when_fits(vp, inner, ask, yes);
            }
            TyKind::Int(_) if ask == Fits::Inner => self.when_integer_holds(vp, t, yes),
            TyKind::Int(_) | TyKind::Float(_) => self.when_tag(&desc, TAG_NUMBER, yes),
            TyKind::Unit => self.when_tag(&desc, TAG_UNDEFINED, yes),
            _ => {
                let own = self.any_holds_own(vp, any, t);
                let other = self.new_block();
                self.branch(own, yes, other);
                self.switch_to(other);
                if ask != Fits::Own && !self.when_members_fit(vp, t, yes) {
                    self.when_converts(vp, t, yes);
                }
            }
        }
    }

    /// [`Self::when_fits`] of a value that is not of the type `t`'s own descriptor.
    fn when_converts(&mut self, vp: &Place, t: TyId, yes: BlockId) {
        let kind = self.cx.kind(t);
        if matches!(kind, TyKind::Bool | TyKind::Str | TyKind::Symbol) {
            return;
        }
        // Only an object, an array or a function converts to one of these.
        let desc = Operand::Copy(proj(vp, Proj::Field(1)));
        let tag = self.any_tag_of(desc.clone());
        let least = cint(TAG_FUNCTION as i128, Ty::U64);
        let made = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ge, tag, least));
        let (test, no) = (self.new_block(), self.new_block());
        self.branch(made, test, no);
        self.switch_to(test);
        let items = match kind {
            TyKind::Array(e) => Some((e, TAG_OBJECT | TAG_ARRAY_BIT)),
            _ => self.prelude_record(t).map(|(_, v)| (v, TAG_OBJECT)),
        };
        match items {
            Some((e, want)) => {
                if self.converts_when_read(e) {
                    // Without the bits of the symbol keys (any_symbol_fields.rs).
                    let word = self.any_tag_word(desc);
                    let kind = cint((TAG_MASK | TAG_ARRAY_BIT) as i128, Ty::U64);
                    let word = Rvalue::Binary(BinOp::BitAnd, word, kind);
                    let word = self.rvalue_temp(Ty::U64, word);
                    let want = cint(want as i128, Ty::U64);
                    let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, word, want));
                    let look = self.new_block();
                    self.branch(is, look, no);
                    self.switch_to(look);
                    if self.first_items > 0 {
                        self.when_first_fits(vp, e, yes);
                        self.goto(no);
                    } else {
                        let ok = self.items_fit(vp, e);
                        self.branch(ok, yes, no);
                    }
                } else {
                    self.goto(no);
                }
            }
            None => {
                let any = self.cx.any_ty();
                let avt = self.cx.ty(any);
                let share = self.share_value(Operand::Copy(vp.clone()), any);
                let p = Place::local(self.copy_to_temp(share, avt));
                let msg = Place::local(self.temp(avt));
                let vt = self.cx.ty(t);
                let out = Place::local(self.temp(vt));
                let done = self.new_block();
                self.any_unbox_try_glue(&p, t, &msg, &out, done);
                self.drop_glue(msg, any);
                self.goto(no);
                self.switch_to(done);
                self.drop_glue(out, t);
                self.goto(yes);
            }
        }
        self.switch_to(no);
    }

    /// Does an element of type `t`, converted when it is read, take what [`Self::when_fits`]
    /// says it does?
    fn converts_when_read(&mut self, t: TyId) -> bool {
        self.cx.any_unboxable(t) || self.str_literals(t).is_some()
    }

    /// Goes to `yes` when type `e` takes the first element of the array the `any` at `vp` holds, or it
    /// has none there (an empty array, a record); on in the current block when not.
    fn when_first_fits(&mut self, vp: &Place, e: TyId, yes: BlockId) {
        if self.first_items == 1 {
            self.goto(yes);
            let next = self.new_block();
            return self.switch_to(next);
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let at = Place::local(self.temp(avt));
        let ta = self.addr(at.clone());
        let key = self.str_lit("0");
        let key = self.operand_addr(key, Ty::Agg(STR_AGG));
        let part = |i| Operand::Copy(proj(vp, Proj::Field(i)));
        self.any_get_str(&part(0), &part(1), key, ta);
        let (fits, misfit) = (self.new_block(), self.new_block());
        let desc = Operand::Copy(proj(&at, Proj::Field(1)));
        self.when_tag(&desc, TAG_UNDEFINED, fits);
        self.first_items -= 1;
        self.when_fits(&at, e, Fits::Inner, fits);
        self.first_items += 1;
        self.goto(misfit);
        self.switch_to(fits);
        self.drop_glue(at.clone(), any);
        self.goto(yes);
        self.switch_to(misfit);
        self.drop_glue(at, any);
    }

    /// Does type `e` take each element of the array, or entry of the object, the `any` at `vp`
    /// holds (`Glue::AnyItemsFit`)?
    fn items_fit(&mut self, vp: &Place, e: TyId) -> Operand {
        let up = match self.items_up {
            Some(l) => Operand::Copy(Place::local(l)),
            None => cint(0, Ty::Ptr),
        };
        let v = self.addr(vp.clone());
        self.call_glue(Glue::AnyItemsFit, e, vec![v, up])
    }

    /// `Glue::AnyItemsFit` of the element type `e`, for the `any` at `v`. Each call notes the value
    /// it looks into, this function and the note of the call it was made from (`up`; null in the
    /// outermost): a value that holds itself (`a.push(a)`) meets its own note, and fits there if
    /// everything else in it does.
    pub(super) fn items_fit_body(&mut self, v: vir::Local, up: vir::Local, e: TyId) {
        let any = self.cx.any_ty();
        let vp = self.deref_param(v, any);
        self.items_up = Some(self.note_looked_into(&vp, (Glue::AnyItemsFit, e), up));
        let ok = self.each_item_fits(&vp, e);
        self.terminate(Terminator::Return(ok));
    }

    /// Notes the value of the `any` at `vp` as looked into by the function `me`, below the notes at `up`, and
    /// gives the note's address: returns `true` from this one where it is noted there already.
    pub(super) fn note_looked_into(
        &mut self,
        vp: &Place,
        me: (Glue, TyId),
        up: vir::Local,
    ) -> vir::Local {
        // Three words, as a string's: the value, the function, the note above.
        let note = Ty::Agg(STR_AGG);
        let held = Operand::Copy(proj(vp, Proj::Field(0)));
        let held = self.rvalue_temp(Ty::U64, Rvalue::Cast(held, Ty::U64));
        let me = (self.cx).func_direct(Work::Glue(me.0, me.1), self.mode);
        let me = Operand::Const(Const::Func(me), Ty::Ptr);
        let me = self.rvalue_temp(Ty::U64, Rvalue::Cast(me, Ty::U64));
        let at = self.temp(Ty::Ptr);
        let first = Rvalue::Use(Operand::Copy(Place::local(up)));
        self.assign(Place::local(at), first);
        let (head, look, same_value, above, found, test) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.goto(head);
        self.switch_to(head);
        let none = Rvalue::Binary(BinOp::Eq, Operand::Copy(Place::local(at)), cint(0, Ty::Ptr));
        let none = self.rvalue_temp(Ty::Bool, none);
        self.branch(none, test, look);
        let word = |i: u32| {
            Operand::Copy(Place {
                local: at,
                proj: [Proj::Deref(note), Proj::Field(i)].into(),
            })
        };
        self.switch_to(look);
        let same = Rvalue::Binary(BinOp::Eq, word(0), held.clone());
        let same = self.rvalue_temp(Ty::Bool, same);
        self.branch(same, same_value, above);
        self.switch_to(same_value);
        let same = Rvalue::Binary(BinOp::Eq, word(1), me.clone());
        let same = self.rvalue_temp(Ty::Bool, same);
        self.branch(same, found, above);
        self.switch_to(above);
        self.assign(Place::local(at), Rvalue::Cast(word(2), Ty::Ptr));
        self.goto(head);
        self.switch_to(found);
        self.terminate(Terminator::Return(Self::ctrue()));
        self.switch_to(test);
        let mine = Place::local(self.temp(note));
        let up = Operand::Copy(Place::local(up));
        let up = self.rvalue_temp(Ty::U64, Rvalue::Cast(up, Ty::U64));
        for (i, w) in [held, me, up].into_iter().enumerate() {
            self.assign(proj(&mine, Proj::Field(i as u32)), Rvalue::Use(w));
        }
        let mine_at = self.temp(Ty::Ptr);
        self.assign(Place::local(mine_at), Rvalue::AddrOf(mine));
        mine_at
    }

    /// The body of [`Self::items_fit_body`] once the value is noted.
    fn each_item_fits(&mut self, vp: &Place, e: TyId) -> Operand {
        let any = self.cx.any_ty();
        let list = self.cx.intern(TyKind::Array(any));
        let lvt = self.cx.ty(list);
        let lp = Place::local(self.temp(lvt));
        let v = ty::Any::arg(self.addr(vp.clone()));
        hooks::record_view_items(self, v).emit_to(self, lp.clone());
        let arr = self.content(&lp, list);
        let ok = Place::local(self.temp(Ty::Bool));
        self.assign(ok.clone(), Rvalue::Use(Self::ctrue()));
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        self.count_loop(k, len, |lw, k| {
            let p = lw.elem_place(&arr, k, any);
            let next = lw.new_block();
            lw.when_fits(&p, e, Fits::Item, next);
            lw.assign(
                ok.clone(),
                Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
            );
            lw.goto(next);
            lw.switch_to(next);
        });
        self.drop_glue(lp, list);
        Operand::Copy(ok)
    }

    /// Goes to `yes` when the descriptor `desc` is of a value of the `typeof` tag `tag`.
    fn when_tag(&mut self, desc: &Operand, tag: u64, yes: BlockId) {
        let held = self.any_tag_of(desc.clone());
        let is = Rvalue::Binary(BinOp::Eq, held, cint(tag as i128, Ty::U64));
        let is = self.rvalue_temp(Ty::Bool, is);
        let next = self.new_block();
        self.branch(is, yes, next);
        self.switch_to(next);
    }

    /// The number the `any` at `vp` holds, of whatever number type.
    fn held_number(&mut self, vp: &Place) -> Operand {
        let data = Operand::Copy(proj(vp, Proj::Field(0)));
        let desc = Operand::Copy(proj(vp, Proj::Field(1)));
        self.any_slot_call(desc, SLOT_NUMBER, vec![data], Ty::F64)
    }

    /// Goes to `yes` when the `any` at `vp` holds the value of the literal `l`.
    pub(super) fn when_literal(&mut self, vp: &Place, l: &LitValue, yes: BlockId) {
        let desc = Operand::Copy(proj(vp, Proj::Field(1)));
        let data = Operand::Copy(proj(vp, Proj::Field(0)));
        let (test, no) = (self.new_block(), self.new_block());
        let tag = match l {
            LitValue::Str(_) => TAG_STRING,
            LitValue::Bool(_) => TAG_BOOLEAN,
            LitValue::Int(..) | LitValue::Float(..) => TAG_NUMBER,
        };
        self.when_tag(&desc, tag, test);
        self.goto(no);
        self.switch_to(test);
        let ok = match l {
            LitValue::Str(s) => self.held_string_is(data, s),
            LitValue::Bool(b) => {
                let dp = self.operand_place(data, Ty::Ptr);
                let held = Operand::Copy(proj(&dp, Proj::Deref(Ty::Bool)));
                let want = Operand::Const(Const::Bool(*b), Ty::Bool);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, held, want))
            }
            LitValue::Int(_, i) => self.held_number_is(vp, *i as f64),
            LitValue::Float(_, bits) => self.held_number_is(vp, f64::from_bits(*bits)),
        };
        self.branch(ok, yes, no);
        self.switch_to(no);
    }

    /// Is the string of the `any` data `data` the text `s`?
    fn held_string_is(&mut self, data: Operand, s: &str) -> Operand {
        let lit = self.str_lit(s);
        let la = self.operand_addr(lit, Ty::Agg(STR_AGG));
        self.str_eq(data, la)
    }

    /// Is the number the `any` at `vp` holds `n`?
    fn held_number_is(&mut self, vp: &Place, n: f64) -> Operand {
        let f = self.held_number(vp);
        let want = Operand::Const(Const::Float(n), Ty::F64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, f, want))
    }

    /// Goes to `yes` when the `any` at `vp` holds the string or number of a member of enum `t`.
    fn when_enum_member(&mut self, vp: &Place, t: TyId, yes: BlockId) {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return;
        };
        let members: Vec<LitValue> = (self.cx.enum_def(d).variants.iter())
            .map(|m| match &m.str_value {
                Some(s) => LitValue::Str(s.clone()),
                None => LitValue::Float(
                    velt_sema::hir::FloatTy::F64,
                    (m.discriminant as f64).to_bits(),
                ),
            })
            .collect();
        for m in &members {
            self.when_literal(vp, m, yes);
        }
    }

    /// The members of the union `t` in the order they are tried, each with its number: the literal
    /// ones first (`true` is the `true` of `true | string`).
    fn fit_order(&mut self, t: TyId) -> Vec<(u32, TyId)> {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return vec![];
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let mut out: Vec<(u32, TyId)> = (0..n)
            .filter_map(|k| match self.cx.variant_tys(t, k)[..] {
                [pt] => Some((k, pt)),
                _ => None,
            })
            .collect();
        out.sort_by_key(|&(_, pt)| !matches!(self.cx.kind(pt), TyKind::Literal(_)));
        out
    }

    /// Does [`Self::fit_value`] take a `t` out of an `any`, where `any_unbox` has no conversion?
    pub(super) fn fit_only(&mut self, t: TyId) -> bool {
        if self.cx.is_dynamic(t) || self.cx.any_unboxable(t) {
            return false;
        }
        if self.any_unboxes_enum(t).is_some() {
            return true;
        }
        if self.cx.is_union(t) {
            let TyKind::Adt(d, _) = self.cx.kind(t) else {
                return false;
            };
            let members = self.fit_order(t);
            return members.len() == self.cx.enum_def(d).variants.len()
                && (members.into_iter())
                    .all(|(_, pt)| self.cx.any_unboxable(pt) || self.fit_only(pt));
        }
        match self.cx.kind(t) {
            TyKind::Literal(_) => true,
            TyKind::Option(inner, _) => self.fit_only(inner),
            _ => false,
        }
    }

    /// The `t` the `any` at `p` (owned, consumed here) holds, which [`Self::when_fits`] found it
    /// does.
    pub(super) fn fit_value(&mut self, p: &Place, t: TyId) -> Operand {
        let any = self.cx.any_ty();
        if !self.fit_only(t) {
            return self.any_unbox_written(p, t);
        }
        let vt = self.cx.ty(t);
        let done = self.new_block();
        if self.cx.is_union(t) {
            let out = Place::local(self.temp(vt));
            for (k, pt) in self.fit_order(t) {
                let (yes, next) = (self.new_block(), self.new_block());
                self.when_fits(p, pt, Fits::Inner, yes);
                self.goto(next);
                self.switch_to(yes);
                let val = self.fit_value(p, pt);
                let view = self.cx.view(t, k);
                let vp = proj(&out, Proj::Cast(view));
                let tag = Rvalue::Use(cint(k as i128, Ty::U32));
                self.assign(proj(&vp, Proj::Field(0)), tag);
                if !self.cx.is_unit(pt) {
                    self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(val));
                }
                self.goto(done);
                self.switch_to(next);
            }
            self.union_number_exact(p, any, t, &out, done);
            self.terminate(Terminator::Unreachable);
            self.switch_to(done);
            return Operand::Copy(out);
        }
        let TyKind::Option(inner, n) = self.cx.kind(t) else {
            if self.any_unboxes_enum(t).is_some() {
                return self.any_unbox(p, any, t);
            }
            // A literal type has no storage.
            self.drop_glue(p.clone(), any);
            return super::unit();
        };
        let out = Place::local(self.temp(vt));
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let nothing = self.new_block();
        for (has, tag) in [(n.has_null(), TAG_NULL), (n.has_undefined(), TAG_UNDEFINED)] {
            if has {
                self.when_tag(&desc, tag, nothing);
            }
        }
        let v = self.fit_value(p, inner);
        let some = match vt {
            Ty::Ptr => v,
            Ty::Bool => Self::ctrue(),
            Ty::Agg(a) => self.rvalue_temp(vt, Rvalue::Aggregate(a, vec![Self::ctrue(), v])),
            _ => super::ice(format_args!("option of type {vt:?}")),
        };
        self.assign(out.clone(), Rvalue::Use(some));
        self.goto(done);
        self.switch_to(nothing);
        self.drop_glue(p.clone(), any);
        let none = self.none_value(t);
        self.assign(out.clone(), Rvalue::Use(none));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }
}
