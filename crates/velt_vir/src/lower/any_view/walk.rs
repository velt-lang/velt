//! The object a view is made of, by the type the `any` holds (any_view.rs), and the views that look
//! through it as they are made (`ObjectViews::walked`, velt_sema view_refusal/walked.rs): a value in
//! one of the listed fields that the view's type doesn't allow is the `TypeError` of the conversion, as
//! where it built a copy (any_object_fill.rs), so a `catch` around it takes it. What a read converts
//! each such field to is converted here, and dropped.
//!
//! The conversion is a glue of its own (`Glue::AnyWalk`), called where `Glue::AnyUnbox` is for a copy
//! and with its ways out (any_unbox_slow.rs): a type may hold itself. So may an object, which is looked
//! through once in a conversion, by the memo that a copy has. One with a live view is too: what its
//! fields hold may be another value since.

use velt_sema::hir::{TyId, TyKind};

use crate::lower::any::TAG_UNDEFINED;
use crate::lower::glue::{Glue, VtableKey};
use crate::lower::hook_calls::{self as hooks, ty as hty, Construct, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cint, record, Cx, FnLower, ScopeKind};
use crate::vir::{self, BinOp, BlockId, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The glue of a conversion that such a view stands in for: how it fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Walk {
    Stops,
    StopsKept,
    Try,
    TryKept,
    TryWritten,
    TryLazy,
}

impl Walk {
    pub(in crate::lower) const ALL: [Walk; 6] = [
        Walk::Stops,
        Walk::StopsKept,
        Walk::Try,
        Walk::TryKept,
        Walk::TryWritten,
        Walk::TryLazy,
    ];

    pub(in crate::lower) fn glue(self) -> Glue {
        match self {
            Walk::Stops => Glue::AnyUnbox,
            Walk::StopsKept => Glue::AnyUnboxKept,
            Walk::Try => Glue::AnyUnboxTry,
            Walk::TryKept => Glue::AnyUnboxTryKept,
            Walk::TryWritten => Glue::AnyUnboxTryWritten,
            Walk::TryLazy => Glue::AnyUnboxTryLazy,
        }
    }

    pub(in crate::lower) fn name(self) -> &'static str {
        match self {
            Walk::Stops => "anywalk",
            Walk::StopsKept => "anywalkkept",
            Walk::Try => "anywalktry",
            Walk::TryKept => "anywalktrykept",
            Walk::TryWritten => "anywalktrywritten",
            Walk::TryLazy => "anywalktrylazy",
        }
    }
}

impl Cx<'_> {
    /// The object types whose views at `ty` look through the object (`ObjectViews::walked`).
    fn walked_sources(&mut self, ty: TyId) -> Vec<TyId> {
        let mut of: Vec<TyId> = self.walked_fields(ty).into_iter().map(|f| f.0).collect();
        of.dedup();
        of
    }

    /// May an object of type `ty` hold one of its type, by the types of its fields?
    fn holds_itself(&mut self, ty: TyId) -> bool {
        record::answer("holds_itself", ty, |_| {
            let mut seen: Vec<TyId> = vec![];
            let mut work = self.part_types(ty);
            while let Some(t) = work.pop() {
                if t == ty {
                    return true;
                }
                if !seen.contains(&t) {
                    seen.push(t);
                    match self.kind(t) {
                        TyKind::Array(e) | TyKind::Shared(e) => work.push(e),
                        TyKind::Map(k, v) => work.extend([k, v]),
                        _ => work.extend(self.part_types(t)),
                    }
                }
            }
            false
        })
    }

    /// Those types, each with a field that is looked at, in order.
    fn walked_fields(&mut self, ty: TyId) -> Vec<(TyId, String)> {
        let walked = self.hir.object_views().walked();
        if walked.is_empty() {
            return vec![];
        }
        record::answer("walked_fields", ty, |o| {
            let ty = self.canon(ty);
            let mut out: Vec<(TyId, String)> = (walked.all(o).iter())
                .map(|(s, t, name)| (self.canon(*s), self.canon(*t), name))
                .filter(|w| w.1 == ty)
                .map(|w| (w.0, w.2.clone()))
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        })
    }
}

impl FnLower<'_, '_> {
    /// An object the `any` at `p` (owned) holds, of a type with a pair of `core`, as a view of it
    /// into `val`, and on to `made`, unless a member of it is no value of `core`'s literal type for
    /// it; anything else goes on in the current block.
    pub(in crate::lower) fn any_view_of_sources(
        &mut self,
        p: &Place,
        core: TyId,
        val: &Place,
        made: BlockId,
    ) {
        let sources = self.view_sources(core);
        let walked = self.cx.walked_sources(core);
        let (walked, plain): (Vec<TyId>, Vec<TyId>) =
            sources.iter().partition(|&s| walked.contains(s));
        for (of, walks) in [(plain, false), (walked, true)] {
            self.for_view_sources(p, &of, |lw| {
                let not = lw.literal_members_fit(p, &sources, core).map(|fits| {
                    let (view, not) = (lw.new_block(), lw.new_block());
                    lw.branch(fits, view, not);
                    lw.switch_to(view);
                    not
                });
                match walks {
                    true => lw.walked_view(p, core, val, made),
                    false => lw.any_view(p, core, val, made),
                }
                if let Some(not) = not {
                    if !lw.dead() {
                        lw.goto(not);
                    }
                    lw.switch_to(not);
                }
            });
        }
    }

    /// Where the `any` at `p` holds an object of one of `sources`: `yes`, whose current block
    /// then goes on with the others.
    pub(super) fn for_view_sources(
        &mut self,
        p: &Place,
        sources: &[TyId],
        yes: impl Fn(&mut Self),
    ) {
        let Some(imp) = self.cx.hir.any_impl().filter(|_| !sources.is_empty()) else {
            return;
        };
        let (hit, no) = (self.new_block(), self.new_block());
        for &s in sources {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let want = self.vtable_addr(VtableKey::Impl(imp, s));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want));
            let next = self.new_block();
            self.branch(is, hit, next);
            self.switch_to(next);
        }
        for &s in sources {
            self.view_source_as_base(p, imp, s, hit);
        }
        self.goto(no);
        self.switch_to(hit);
        yes(self);
        self.goto(no);
        self.switch_to(no);
    }

    /// Where the `any` at `p` was made of an object of class `s` held as one of its base classes
    /// (#5492): on to `hit`. Its descriptor is the base class's, so the object's own class id
    /// tells; the glue of that descriptor goes by it too (`any_subclass_dispatch`).
    fn view_source_as_base(&mut self, p: &Place, imp: u32, s: TyId, hit: BlockId) {
        let d = match self.cx.kind(s) {
            TyKind::Adt(d, _) if self.cx.is_class(s) && self.cx.has_header(d) => d,
            _ => return,
        };
        let id = self.cx.class_id(d);
        for base in self.cx.self_and_bases(s).into_iter().skip(1) {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let want = self.vtable_addr(VtableKey::Impl(imp, base));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want));
            let (held, next) = (self.new_block(), self.new_block());
            self.branch(is, held, next);
            self.switch_to(held);
            let vt = self.obj_vtable(Operand::Copy(proj(p, Proj::Field(0))), base);
            let own = self.vtable_class_id(vt);
            let id = cint(id as i128, Ty::U64);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, own, id));
            self.branch(is, hit, next);
            self.switch_to(next);
        }
    }

    /// [`Self::any_view`] by the glue that looks through the object.
    fn walked_view(&mut self, p: &Place, core: TyId, val: &Place, made: BlockId) {
        self.cast_fail.walk_call = true;
        self.any_unbox_rest_glue(p, core, val, made);
        self.cast_fail.walk_call = false;
    }

    /// The glue `of`, or what it is for such a view where that is what is converted.
    pub(in crate::lower) fn unbox_glue(&mut self, of: Glue) -> Glue {
        match std::mem::take(&mut self.cast_fail.walk_call) {
            true => (Walk::ALL.into_iter().find(|w| w.glue() == of)).map_or(of, Glue::AnyWalk),
            false => of,
        }
    }

    /// The body of `Glue::AnyWalk`: that of the glue it stands in for, with
    /// [`Self::any_view_walked`] for the conversion.
    pub(in crate::lower) fn any_walk_body(&mut self, args: &[vir::Local], of: Walk, ty: TyId) {
        self.keeps_members = matches!(of, Walk::StopsKept | Walk::TryKept | Walk::TryWritten);
        self.cast_fail.written = matches!(of, Walk::TryWritten | Walk::TryLazy);
        self.cast_fail.walks = true;
        match of {
            Walk::Stops | Walk::StopsKept => {
                self.any_unbox_body(args[0], args[1], (args[2], args[3]), ty);
            }
            _ => self.any_unbox_try_body(args, ty),
        }
    }

    /// The object the `any` at `p` (of type `from`, owned) holds, one of [`Cx::walked_sources`], as its
    /// view at `ty` into `out` and on to `done`, each listed field looked at.
    pub(in crate::lower) fn any_view_walked(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        // The object, which the view holds.
        let object = Place::local(self.copy_to_temp(Operand::Copy(p.clone()), avt));
        let new = self.new_block();
        self.any_view_made(p, ty, out, (new, new), true);
        // No view of it: not one of those types.
        self.terminate(Terminator::Unreachable);
        self.switch_to(new);
        self.when_walked(&object, ty, done);
        self.push_scope(ScopeKind::Block);
        let site = (self.cast_fail.site).replace((self.scopes.len() - 1, None, None));
        // The view goes where a field doesn't convert, and the object with it.
        let held = (self.cast_fail.drop).take_if(|(q, t)| q == p && *t == from);
        let owed = self.owe_drop(out.clone(), ty);
        self.stop_if_stack_out(ty);
        let routes = std::mem::replace(&mut self.proxy_routes, false);
        let fields = self.cx.walked_fields(ty);
        for of in self.cx.walked_sources(ty) {
            let names: Vec<&String> = (fields.iter().filter(|f| f.0 == of))
                .map(|f| &f.1)
                .collect();
            self.for_view_sources(&object, &[of], |lw| {
                for name in &names {
                    lw.look_at_field(&object, ty, name);
                }
            });
        }
        self.proxy_routes = routes;
        self.take_run(owed);
        self.cast_fail.drop = held.or(self.cast_fail.drop.take());
        self.pop_scope();
        self.cast_fail.site = site;
        self.goto(done);
    }

    /// On to `next`, the `any` at `p` dropped, where it holds an object or an array whose view at `fty`
    /// (or its payload) looks at nothing: a read makes it.
    fn unless_viewed(&mut self, p: &Place, fty: TyId, next: BlockId) {
        let mut core = fty;
        while let TyKind::Option(inner, _) = self.cx.kind(core) {
            core = inner;
        }
        if self.cx.is_union(core) {
            return;
        }
        // An array is a view that reads each element later, but where a `catch` takes the `TypeError`
        // of one (`checks_views`).
        let later = self.cx.array_view(core)
            && !self.checks_views()
            && !self.items_unkept(core, &mut vec![])
            && !(self.keeps_members && self.holds_integers(core));
        if later {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let is = self.holds_array(p, desc);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let any = self.cx.any_ty();
            self.drop_glue(p.clone(), any);
            self.goto(next);
            self.switch_to(no);
            return;
        }
        let walked = self.cx.walked_sources(core);
        let mut sources = self.view_sources(core);
        if self.checks_literals(&sources, core, &mut vec![]) {
            return;
        }
        sources.retain(|s| !walked.contains(s));
        let any = self.cx.any_ty();
        self.for_view_sources(p, &sources, |lw| {
            lw.drop_glue(p.clone(), any);
            lw.goto(next);
            let after = lw.new_block();
            lw.switch_to(after);
        });
    }

    /// On to `done` where the object at `object` was looked through as a `ty` in this conversion.
    fn when_walked(&mut self, object: &Place, ty: TyId, done: BlockId) {
        let Some(memo) = self.any_memo.filter(|_| self.cx.holds_itself(ty)) else {
            return;
        };
        let at = self.as_usize(Operand::Copy(Place::local(memo)));
        let src = self.as_usize(Operand::Copy(proj(object, Proj::Field(0))));
        // (Not the type's own, which a copy of the object as one goes by: any_object_fill.rs.)
        let id = crate::tls::stable_id(&format!("walk {}", self.cx.type_key(ty)));
        let id = hty::U64::arg(cint(i128::from(id), Ty::U64));
        let (at, of) = (hty::USize::arg(at), hty::USize::arg(src.clone()));
        let seen = hooks::any_memo_take(self, Construct::Dynamic, at, of, id, hty::USize::arg(src))
            .emit(self)
            .op();
        let seen = Rvalue::Binary(BinOp::Ne, seen, cint(0, Ty::U64));
        let seen = self.rvalue_temp(Ty::Bool, seen);
        let next = self.new_block();
        self.branch(seen, done, next);
        self.switch_to(next);
    }

    /// The value of field `name` of the object at `object`, converted as a read of a view at `ty`
    /// converts it, and dropped.
    fn look_at_field(&mut self, object: &Place, ty: TyId, name: &str) {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let fields = &self.cx.adt_def(d).fields;
        let Some(i) = fields.iter().position(|f| f.name == name) else {
            return;
        };
        let optional = fields[i].optional || fields[i].cell;
        let fty = match self.cx.cell_field(ty, i as u32) {
            Some((_, value)) => value,
            None => self.cx.member_ty(ty, i as u32),
        };
        if self.cx.is_dynamic(fty) {
            return;
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let tmp = Place::local(self.temp(avt));
        let ta = self.addr(tmp.clone());
        let key = self.str_lit(name);
        let ka = self.operand_addr(key, Ty::Agg(vir::STR_AGG));
        let (data, desc) = (proj(object, Proj::Field(0)), proj(object, Proj::Field(1)));
        self.any_get_name(&Operand::Copy(data), &Operand::Copy(desc), name, (ka, ta));
        let next = self.new_block();
        if optional {
            let t = self.any_tag_of(Operand::Copy(proj(&tmp, Proj::Field(1))));
            let undef = cint(TAG_UNDEFINED as i128, Ty::U64);
            let missing = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, t, undef));
            let (absent, there) = (self.new_block(), self.new_block());
            self.branch(missing, absent, there);
            self.switch_to(absent);
            self.drop_glue(tmp.clone(), any);
            self.goto(next);
            self.switch_to(there);
        }
        self.unless_viewed(&tmp, fty, next);
        let v = match self.keeps_members {
            true => self.any_unbox_view_kept(&tmp, fty),
            false => self.any_unbox_view(&tmp, any, fty),
        };
        if !self.dead() {
            if !self.cx.is_unit(fty) {
                let vt = self.cx.ty(fty);
                let v = Place::local(self.copy_to_temp(v, vt));
                self.drop_glue(v, fty);
            }
            self.goto(next);
        }
        self.switch_to(next);
    }
}
