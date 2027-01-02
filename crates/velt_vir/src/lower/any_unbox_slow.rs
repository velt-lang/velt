//! The slow path of `AnyTo` (any.rs `any_unbox`): what runs when the `any`'s descriptor is not
//! the target type's own. It tries every other way the value converts (a record built by `{}`,
//! a function of another type, an interface, a proxy or a view, a record of an object's
//! entries, an array view, a copy of an object's members, a number of another numeric type)
//! and stops with the `TypeError` when none applies. For a union target it is what follows the
//! comparisons with its members' descriptors (any_set.rs `any_unbox_union`): an object
//! implementing an interface member, a function of another type as a function member, a view of an object or array of another type as a member,
//! or the `TypeError`. velt_sema refuses the view of a tuple whose elements two of those
//! tests could take (body/expr/tuple_to_array.rs `taken_twice`): a test added here, or another
//! order of them, goes there too.
//!
//! Each of those is a sequence of tests, and a conversion to an object type converts each of
//! its members the same way, so written out at every site the slow path made one `as VNode`
//! of a nine-member object type about 1,400 blocks. A function with a few dozen such sites (a
//! renderer walking JSX trees through `any`) became tens of thousands of blocks, and every
//! analysis and code generator after lowering paid for them. So a site keeps only the
//! comparison with the target's descriptor and the move of the value out of its box (the fast
//! path) and calls the glue `AnyUnbox` of the target for the rest: one function per target
//! type, whose member conversions call their own targets' glue in turn.
//!
//! A site stays written out when its `TypeError` names what it converts (`any_context`: the
//! glue's message has no such words), when the value is not an `any` (the glue takes one), and
//! for numeric targets, whose slow path is already one call (`Glue::AnyNumericOrError`). Where a
//! `catch` of its function takes that `TypeError` (#4712), the site calls `Glue::AnyUnboxTry`
//! instead, which gives back the message rather than stopping, and throws it there.

mod never_call;
mod union_fn_view;
mod union_literal_fields;
mod union_number;
mod union_promise;
mod union_record_view;

use velt_sema::hir::{TyId, TyKind};

use super::any_view::walk::ConvertedBy;
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{FnLower, ScopeKind, Work};
use crate::vir::{self, BinOp, BlockId, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl Glue {
    /// What a glue for a part of a conversion has in its name for how it fails.
    pub(super) fn kind(self) -> &'static str {
        match self {
            Glue::AnyWalk(of) | Glue::AnyFill(of) => of.name(),
            _ => "",
        }
    }

    /// Does a failure of this conversion return to the caller, rather than stop?
    pub(super) fn fails_to_caller(self) -> bool {
        matches!(
            self,
            Glue::AnyUnboxTry
                | Glue::AnyUnboxTryKept
                | Glue::AnyUnboxTryWritten
                | Glue::AnyUnboxTryLazy
                | Glue::AnyWalk(_)
                | Glue::AnyFill(_)
                | Glue::AnyElements
        )
    }
}

impl FnLower<'_, '_> {
    /// Where `any_unbox` found that the `any` at `p` (of type `from`) does not hold a `ty` of
    /// the target's own descriptor: every other conversion, writing `out` and going on to
    /// `done`, or the `TypeError` (module docs). The current block is the one to start in.
    pub(super) fn any_unbox_rest(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        if self.unbox_outlined(from, ty) {
            return self.any_unbox_rest_glue(p, ty, out, done);
        }
        self.any_unbox_rest_here(p, from, ty, out, done);
    }

    /// [`Self::any_unbox_rest`] by the glue, for whoever takes its `TypeError`.
    pub(super) fn any_unbox_rest_glue(&mut self, p: &Place, ty: TyId, out: &Place, done: BlockId) {
        if self.cast_fail.miss.is_some() {
            return self.any_unbox_try_miss(p, ty, out, done);
        }
        if self.routes_type_error() && self.throws_type_error_text() {
            return self.any_unbox_try_call(p, ty, out, done);
        }
        if let Some(to) = self.cast_fail.msg.clone() {
            return self.any_unbox_try_pass(p, ty, &to, out, done);
        }
        self.any_unbox_rest_call(p, ty, out, done);
    }

    /// Does the slow path of converting an `any` of type `from` to `ty` go through
    /// `Glue::AnyUnbox` (module docs)?
    fn unbox_outlined(&mut self, from: TyId, ty: TyId) -> bool {
        if self.any_context.is_some() || self.dead() {
            return false;
        }
        // A `catch` of this function takes its `TypeError`: thrown from the message
        // `Glue::AnyUnboxTry` gives back, where std can throw it.
        if self.routes_type_error() && !self.throws_type_error_text() {
            return false;
        }
        if matches!(self.cx.kind(ty), TyKind::Int(_) | TyKind::Float(_)) {
            return false;
        }
        from == self.cx.any_ty()
    }

    /// The call of `Glue::AnyUnbox` of `ty` for the `any` at `p`, which it takes: the value is
    /// written to `out`, then on to `done`. The glue returns only with a value.
    fn any_unbox_rest_call(&mut self, p: &Place, ty: TyId, out: &Place, done: BlockId) {
        let glue = match self.keeps_members && self.builds_integers(ty) {
            true => Glue::AnyUnboxKept,
            false => Glue::AnyUnbox,
        };
        let glue = self.unbox_glue(glue);
        let f = self.cx.func_direct(Work::Glue(glue, ty), self.mode);
        let vt = self.cx.ty(ty);
        let slot = Place::local(self.temp(vt));
        let memo = match self.any_memo {
            Some(m) => Operand::Copy(Place::local(m)),
            None => super::cint(0, Ty::Ptr),
        };
        let args = vec![
            Operand::Copy(proj(p, Proj::Field(0))),
            Operand::Copy(proj(p, Proj::Field(1))),
            self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(slot.clone())),
            memo,
        ];
        self.call(Callee::Func(f), args, None, false);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(slot)));
        self.goto(done);
    }

    /// The call of `Glue::AnyUnboxTry` of `ty` for the `any` at `p`, which it takes: the value is
    /// written to `out`, then on to `done`, or its `TypeError` thrown to this function's `catch`.
    fn any_unbox_try_call(&mut self, p: &Place, ty: TyId, out: &Place, done: BlockId) {
        let shared = self.cast_error_slot();
        let msg = match &shared {
            Some((slot, _)) => slot.clone(),
            None => {
                let any = self.cx.any_ty();
                let avt = self.cx.ty(any);
                Place::local(self.temp(avt))
            }
        };
        self.any_unbox_try_glue(p, ty, &msg, out, done);
        match shared {
            Some((slot, at)) => self.cast_failed_boxed(slot, at),
            None => {
                self.throw_type_error_text(msg);
            }
        }
    }

    /// In `Glue::AnyUnboxTry`, where its message goes to `to` (`cast_fail.msg`): the call of
    /// `Glue::AnyUnboxTry` of `ty` for the `any` at `p` (a member's, which it takes), its message
    /// handed on to this glue's caller with `false` (#5283, #5267). Calling `Glue::AnyUnbox`, a
    /// member of a union or interface type stopped the program past the `catch`. What the
    /// conversion owes goes as in any_errors.rs `cast_failed`, but for `p`: the call took it.
    fn any_unbox_try_pass(&mut self, p: &Place, ty: TyId, to: &Place, out: &Place, done: BlockId) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let msg = Place::local(self.temp(avt));
        self.any_unbox_try_glue(p, ty, &msg, out, done);
        self.assign(to.clone(), Rvalue::Use(Operand::Copy(msg)));
        if let Some((q, t)) = self.cast_fail.drop.clone() {
            if q != *p {
                self.drop_glue(q, t);
            }
        }
        self.cast_returned();
    }

    /// As [`Self::any_unbox_try_pass`] for a lookup's key (any_errors.rs `cast_missed`): one that
    /// doesn't convert is not there, and its message is dropped.
    fn any_unbox_try_miss(&mut self, p: &Place, ty: TyId, out: &Place, done: BlockId) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let msg = Place::local(self.temp(avt));
        self.any_unbox_try_glue(p, ty, &msg, out, done);
        let held = self.cast_fail.drop.take_if(|(q, _)| q == p);
        self.cast_failed_with(msg);
        self.cast_fail.drop = held.or(self.cast_fail.drop.take());
    }

    /// The call of `Glue::AnyUnboxTry` of `ty` for the `any` at `p`, its message to `msg`: the
    /// value written to `out`, then on to `done`; the current block is then the one it failed in.
    pub(super) fn any_unbox_try_glue(
        &mut self,
        p: &Place,
        ty: TyId,
        msg: &Place,
        out: &Place,
        done: BlockId,
    ) {
        let taken = self.cast_error_taken();
        // Of a type that builds no integer there is one glue, whether or not a write keeps its
        // members' numbers: each made for both was 420 pairs of 1.6 kB in a page of components.
        let keeps = self.keeps_members && self.builds_integers(ty);
        let glue = match (keeps, self.cast_fail.written || !taken) {
            (true, true) => Glue::AnyUnboxTryWritten,
            (true, false) => Glue::AnyUnboxTryKept,
            (false, true) => Glue::AnyUnboxTryLazy,
            (false, false) => Glue::AnyUnboxTry,
        };
        let glue = self.unbox_glue(glue);
        let f = self.cx.func_direct(Work::Glue(glue, ty), self.mode);
        let vt = self.cx.ty(ty);
        let slot = Place::local(self.temp(vt));
        let memo = match self.any_memo {
            Some(m) => Operand::Copy(Place::local(m)),
            None => super::cint(0, Ty::Ptr),
        };
        let args = vec![
            Operand::Copy(proj(p, Proj::Field(0))),
            Operand::Copy(proj(p, Proj::Field(1))),
            self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(slot.clone())),
            memo,
            self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(msg.clone())),
        ];
        let ok = Place::local(self.temp(Ty::Bool));
        self.call(Callee::Func(f), args, Some(ok.clone()), false);
        let failed = self.new_block();
        let yes = self.new_block();
        self.branch(Operand::Copy(ok), yes, failed);
        self.switch_to(yes);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(slot)));
        self.goto(done);
        self.switch_to(failed);
    }

    /// `Glue::AnyUnboxTry` of `ty`: `Glue::AnyUnbox`'s body, which gives back `false` and the
    /// message at `msg` where that stops with the `TypeError` (any_errors.rs `cast_failed`; its
    /// return runs the scope's cleanup, which gives an outermost conversion's memo back).
    pub(super) fn any_unbox_try_body(&mut self, args: &[vir::Local], ty: TyId) {
        let any = self.cx.any_ty();
        let msg = self.deref_param(args[4], any);
        self.cast_fail.msg = Some(msg.clone());
        let runs = self.cx.conversions_run_code();
        let Some(e) = self.cx.hir.types().one_error.filter(|_| runs) else {
            return self.any_unbox_body(args[0], args[1], (args[2], args[3]), ty);
        };
        // What the program's code throws meanwhile (a proxy's trap, an accessor) goes back in the
        // message's place: std's `anyThrownError` throws it as it is.
        let vt = self.cx.ty(e);
        let slot = self.new_local(vt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler,
            slot,
            ty: e,
        });
        self.any_unbox_body(args[0], args[1], (args[2], args[3]), ty);
        self.scopes.pop();
        self.switch_to(handler);
        self.any_into(Operand::Copy(Place::local(slot)), e, any, &msg);
        self.terminate(Terminator::Return(Operand::Const(
            vir::Const::Bool(false),
            Ty::Bool,
        )));
    }

    /// `Glue::AnyUnbox` of `ty`: the slow path (module docs) for the `any` of data `data` and
    /// descriptor `desc`, which it takes, writing the `ty` to `out` or stopping with the
    /// `TypeError`. `memo`: the address of the word holding the memo of the conversion that
    /// called it, or null in the outermost one, which keeps the word and gives the memo back.
    pub(super) fn any_unbox_body(
        &mut self,
        data: vir::Local,
        desc: vir::Local,
        (out, memo): (vir::Local, vir::Local),
        ty: TyId,
    ) {
        // The memo's word (any_memo.velt): no table yet.
        let word = Place::local(self.temp(Ty::U64));
        self.assign(word.clone(), Rvalue::Use(super::cint(0, Ty::U64)));
        let outer = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(memo)),
                super::cint(0, Ty::Ptr),
            ),
        );
        let (own, given) = (self.new_block(), self.new_block());
        self.branch(outer.clone(), own, given);
        self.switch_to(own);
        self.assign(Place::local(memo), Rvalue::AddrOf(word.clone()));
        self.goto(given);
        self.switch_to(given);
        self.any_memo = Some(memo);
        let any = self.cx.any_ty();
        let av = self.cx.ty(any);
        let p = Place::local(self.temp(av));
        let Ty::Agg(a) = av else {
            super::ice("`any` is not an aggregate")
        };
        let parts = vec![
            Operand::Copy(Place::local(data)),
            Operand::Copy(Place::local(desc)),
        ];
        self.assign(p.clone(), Rvalue::Aggregate(a, parts));
        let dest = self.deref_param(out, ty);
        let done = self.new_block();
        self.push_scope(ScopeKind::Temps);
        // A panic the program catches (a `TypeError` of a member, the `RangeError` of a deep
        // value) gives the outermost conversion's memo back on its way out.
        let (m, first) = (memo, outer.clone());
        let free: super::cleanup::Awaited = std::rc::Rc::new(move |lw| lw.memo_free_if(m, &first));
        self.own_run(memo, free.clone(), free);
        self.any_unbox_rest_here(&p, any, ty, &dest, done);
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(done);
        self.take_run(memo);
        // Every way through ends here, so a temporary left to this scope was written on one of
        // them only: its drop would read an unwritten place on the others.
        debug_assert!(
            self.scopes.last().is_none_or(|s| s.drops.is_empty()),
            "ICE: a conversion from `any` left a temporary to the scope of its glue"
        );
        self.pop_scope();
        self.memo_free_if(memo, &outer);
        let r = match self.cast_fail.msg {
            Some(_) => Operand::Const(vir::Const::Bool(true), Ty::Bool),
            None => super::unit(),
        };
        self.terminate(Terminator::Return(r));
    }

    /// Where `outer` (the outermost conversion): give back the table of the memo whose word is
    /// at `memo`.
    fn memo_free_if(&mut self, memo: vir::Local, outer: &Operand) {
        let end = self.new_block();
        self.when(outer.clone(), end);
        let at = self.as_usize(Operand::Copy(Place::local(memo)));
        hooks::any_memo_free(self, Construct::Dynamic, ty::USize::arg(at)).emit(self);
        self.goto(end);
        self.switch_to(end);
    }

    /// `convert`, a conversion to `ty` that is made only for what it refuses, and its value dropped. The memo
    /// forgets what it built: another part of the value may hold the same object, and finds none of them.
    pub(super) fn converted_and_dropped(
        &mut self,
        ty: TyId,
        convert: impl FnOnce(&mut Self) -> Operand,
    ) {
        let memo = self.any_memo.filter(|_| self.builds_objects(ty));
        let memo = memo.map(|m| self.as_usize(Operand::Copy(Place::local(m))));
        let built = memo.clone().map(|m| {
            hooks::any_memo_built(self, Construct::Dynamic, ty::USize::arg(m))
                .emit(self)
                .op()
        });
        let v = convert(self);
        if self.dead() {
            return;
        }
        if !self.cx.is_unit(ty) {
            let vt = self.cx.ty(ty);
            let v = Place::local(self.copy_to_temp(v, vt));
            self.drop_glue(v, ty);
        }
        if let (Some(m), Some(built)) = (memo, built) {
            let (m, built) = (ty::USize::arg(m), ty::USize::arg(built));
            hooks::any_memo_forget(self, Construct::Dynamic, m, built).emit(self);
        }
    }

    /// May a conversion to `ty` build an object: is it no type of plain values?
    fn builds_objects(&mut self, ty: TyId) -> bool {
        let mut core = ty;
        while let TyKind::Option(inner, _) = self.cx.kind(core) {
            core = inner;
        }
        !matches!(
            self.cx.kind(core),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Literal(_)
        )
    }

    /// Stop the program where the conversion to `ty` nears the end of the stack. A conversion
    /// that builds an object from another's members converts each member the same way, a call
    /// per level, so a value nested deep enough (a list of a million objects held as `any`)
    /// overflowed the stack (#2422). A cycle no longer nests without end (the memo,
    /// any_object_fill.rs `fill_memo_or_box`); this stops what is only deep. Node keeps the
    /// object, so it has no limit. A type that holds nothing converted from members (a number, a
    /// string) has no check. Called where the object is built (any_object_fill.rs), once per
    /// level.
    pub(super) fn stop_if_stack_out(&mut self, ty: TyId) {
        if matches!(
            self.cx.kind(ty),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
        ) {
            return;
        }
        let out = hooks::any_stack_out(self, Construct::Dynamic)
            .emit(self)
            .op();
        let (deep, ok) = (self.new_block(), self.new_block());
        self.branch(out, deep, ok);
        self.switch_to(deep);
        let want = self.any_target_name(ty);
        self.panic_msg(&format!(
            "RangeError: the value is nested too deep to convert to {} {want}",
            super::any_errors::article_of(&want)
        ));
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
    }

    /// Where the conversion's site takes a string as an object with its `length`
    /// (`ObjectViews::strings`), and the `any` at `p` holds one: that object, into `out`, and on to
    /// `done`. Any other value goes on in the current block.
    pub(super) fn any_string_fill(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        if !std::mem::take(&mut self.string_site) {
            return;
        }
        let outer = self.cast_fail.drop.replace((p.clone(), from));
        let site = self.cast_fail.site.replace((self.scopes.len(), None, None));
        self.string_fill = true;
        self.any_object_fill(p, (from, None), ty, out, done);
        self.string_fill = false;
        self.cast_fail.drop = outer;
        self.cast_fail.site = site;
    }

    /// The slow path written out here (module docs).
    fn any_unbox_rest_here(&mut self, p: &Place, from: TyId, ty: TyId, out: &Place, done: BlockId) {
        let outer = self.cast_fail.drop.replace((p.clone(), from));
        let site = self.cast_fail.site.replace((self.scopes.len(), None, None));
        self.any_unbox_rest_inner(p, from, ty, out, done);
        self.cast_fail.drop = outer;
        self.cast_fail.site = site;
    }

    fn any_unbox_rest_inner(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        match self.cast_fail.part.take() {
            Some(ConvertedBy::Walk) => return self.any_view_walked(p, from, ty, out, done),
            Some(ConvertedBy::Fill) => {
                self.any_object_fill(p, (from, None), ty, out, done);
                // (Called for an object alone.)
                return self.terminate(Terminator::Unreachable);
            }
            None => {}
        }
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        if self.cx.is_union(ty) {
            // No member's own descriptor (any_set.rs `any_unbox_union`): an object or array of
            // another type, as a view of it as a member.
            let n = match self.cx.kind(ty) {
                TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len() as u32,
                _ => 0,
            };
            // A function with properties as one whose call can't be made (never_call.rs).
            self.union_never_call(p, ty, n, out, done);
            self.union_array_view(p, desc.clone(), ty, n, out, done);
            // An object of another type whose literal fields name a member
            // (union_literal_fields.rs), before one taken as a record member, which any object is.
            // A proxy so named converts to the member as the tagged proxy.
            self.union_literal_fields(p, from, ty, n, out, done);
            // Another proxy as a member its target fits, the same object (proxy_union.rs).
            self.union_proxy(p, desc.clone(), ty, n, out, done);
            // A promise of another type as the promise member (union_promise.rs), before one taken
            // as a record member.
            self.union_promise((p, from), ty, n, out, done);
            // An object as a record member (union_record_view.rs).
            self.union_record_view(p, desc.clone(), ty, n, out, done);
            // An object implementing an interface member (`s as Named | Sided`, #3073).
            self.union_iface(p, ty, n, out, done);
            // A function of another type as the function member (union_fn_view.rs).
            self.union_fn_view(p, desc.clone(), ty, n, out, done);
            // A number of another numeric type as the number member (union_number.rs).
            self.union_number(p, ty, n, out, done);
            if self.cx.boxing.proxies_anywhere.get() {
                self.union_object_view(p, desc.clone(), ty, n, out, done);
            } else {
                // An object of another type as an object member, built from its members.
                self.union_object_fill(p, from, ty, n, out, done);
            }
            self.any_nothing_part(p, ty, out, done);
            self.drop_refused(p, from);
            self.any_type_error(desc, ty);
            return;
        }
        // A function with properties as one whose call can't be made (never_call.rs).
        self.any_to_never_call(p, ty, out, done);
        // A primitive as the `JsonValue` that holds it (any_json_value.rs).
        self.any_to_json_value(p, from, ty, out, done);
        // A promise of another type, converted when it settles (any_promise_cast.rs).
        self.any_to_promise(p, from, ty, out, done);
        // A record built by `{} as D` (sema's `empty_as_deferred`) where `D` is an object type.
        self.any_record_fill(p, from, ty, out, done);
        // A generic function value held as `unknown` (glue/vtable.rs `ClosureAny`).
        self.any_to_generic_fn(p, ty, desc.clone(), out, done);
        // A function of another type (`Program::any_fn_views`, any_generic_fn.rs).
        self.any_to_fn_view(p, ty, desc.clone(), out, done);
        // An object implementing the interface, or the interface at other type arguments.
        self.any_to_iface(p, ty, out, done);
        self.any_nothing_part(p, ty, out, done);
        let views = self.cx.proxiable(ty) && self.cx.boxing.proxies_anywhere.get();
        if views {
            self.note_viewed(from);
            // A proxy converted to a type that may hold one: the tagged `Proxy` object.
            let err = self.new_block();
            let data = Operand::Copy(proj(p, Proj::Field(0)));
            self.proxy_unbox(data, desc.clone(), out, done, err);
            self.switch_to(err);
            // `null` or `undefined`: a view of the nothing (any_view.rs).
            self.any_nothing_view(p, out, done);
            // An object of another type: a view of it (any_view.rs).
            self.any_view(p, ty, out, done);
        }
        // An object read as a `Record<string, V>`: a record of its entries (any_to_record.rs).
        self.any_to_record(p, from, ty, out, done);
        if self.cx.array_view(ty) {
            // An array of another element type: a view of it (array_view.rs).
            self.array_view_make(p, desc.clone(), ty, out, done);
        }
        if self.cx.tuple_view(ty) {
            // An array, or a tuple of other element types: a view of it (tuple_view.rs).
            self.tuple_view_make(p, desc.clone(), ty, out, done);
        }
        if !views {
            // An object that has a view now (any_view.rs): that view.
            self.any_live_view(p, ty, out, done);
            // An object of another object type, where no view can be made: a copy of its
            // members (any_object_fill.rs).
            self.any_object_fill(p, (from, None), ty, out, done);
        }
        // A number of another numeric type (any_number.rs).
        if !self.any_number_convert(p, ty, desc.clone(), out, done) {
            if !views {
                self.refuse_other_proxy(p, (from, ty));
            }
            self.drop_refused(p, from);
            self.any_type_error(desc, ty);
        }
    }

    /// In a conversion's glue, where nothing converts the `any` at `p` (of type `from`, which the
    /// glue took): dropped before the `TypeError`, so a program that catches it keeps nothing of
    /// it (#5086's review: a class target). The message reads only the descriptor, a table that
    /// lives as long as the program. Written out at a site, the value stays its caller's, whose
    /// scope may drop it on the panic's way out. Gone, it is not the value a failure drops
    /// (`cast_fail.drop`, any_errors.rs `cast_failed`) any more, and the failures from here on have
    /// an end of their own (`CastFail::site`), as one made before lets go of the value:
    /// `any_unbox_rest_here` sets both back after the conversion.
    pub(super) fn drop_refused(&mut self, p: &Place, from: TyId) {
        if self.any_memo.is_some() {
            self.drop_glue(p.clone(), from);
            (self.cast_fail.drop).take_if(|(q, t)| q == p && *t == from);
            self.cast_fail.site = Some((self.scopes.len(), None, None));
        }
    }
}
