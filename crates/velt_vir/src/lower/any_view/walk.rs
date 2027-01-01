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

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{TyId, TyKind};

use crate::lower::any::{TAG_FUNCTION, TAG_UNDEFINED};
use crate::lower::glue::Glue;
use crate::lower::hook_calls::{self as hooks, ty as hty, Construct, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cint, record, Cx, FnLower, ScopeKind};
use crate::vir::{self, BinOp, BlockId, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The glue of a conversion that a part of it stands in for: how it fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Walk {
    Stops,
    StopsKept,
    Try,
    TryKept,
    TryWritten,
    TryLazy,
}

/// The part of a conversion that has a glue of its own: a view that looks through its object, or the
/// object built from another's members (any_object_fill.rs), of each member of a wide union.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConvertedBy {
    Walk,
    Fill,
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
            Walk::Stops => "",
            Walk::StopsKept => "kept",
            Walk::Try => "try",
            Walk::TryKept => "trykept",
            Walk::TryWritten => "trywritten",
            Walk::TryLazy => "trylazy",
        }
    }
}

impl Cx<'_> {
    /// The object types whose views at `ty` look through the object, each with those fields, and the
    /// kinds of values that pass there (`ObjectViews::walked`).
    fn walked_fields(&mut self, ty: TyId) -> Vec<(TyId, Vec<(String, u32)>)> {
        if self.hir.object_views().walked().is_empty() {
            return vec![];
        }
        record::answer("walked_fields", ty, |o| {
            let at = self.canon(ty);
            self.note_reader(crate::lower::kept::About::Views(at));
            if self.walked.is_none() {
                let mut of = WalkedFields::default();
                for (s, t, field) in self.hir.object_views().walked().all(o) {
                    let (s, t) = (self.canon(*s), self.canon(*t));
                    let fields = of.entry(t).or_default().entry(s).or_default();
                    if !fields.contains(field) {
                        fields.push(field.clone());
                    }
                }
                self.walked = Some(of);
            }
            let (ty, walked) = (self.canon(ty), self.walked.as_ref());
            let of = walked.and_then(|w| w.get(&ty)).into_iter().flatten();
            let mut of: Vec<(TyId, Vec<(String, u32)>)> =
                of.map(|(s, f)| (*s, f.clone())).collect();
            // (In an order that no check's numbers change, as `view_sources`.)
            if self.jit {
                of.iter_mut().for_each(|(_, fields)| fields.sort_unstable());
                of.sort_by_cached_key(|(s, _)| self.type_key(*s));
            }
            of
        })
    }

    fn walked_sources(&mut self, ty: TyId) -> Vec<TyId> {
        self.walked_fields(ty).into_iter().map(|f| f.0).collect()
    }
}

/// By the view's type and the object's, the fields ([`Cx::walked_fields`]).
pub(in crate::lower) type WalkedFields =
    FxHashMap<TyId, std::collections::BTreeMap<TyId, Vec<(String, u32)>>>;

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
        // (Sorted. An instance held as a base class is one of that: the others come first.)
        let walked = self.cx.walked_sources(core);
        let (walked, plain): (Vec<TyId>, Vec<TyId>) = sources
            .iter()
            .partition(|s| walked.binary_search(s).is_ok());
        for (of, walks) in [(plain, false), (walked, true)] {
            self.for_view_sources(p, &of, |lw| {
                // The walk converts what these fields hold, one after another, and refuses it there.
                let seen = match walks {
                    true => lw.fields_walked(&of, core),
                    false => vec![],
                };
                let fits = lw.literal_members_fit(p, &sources, core, &seen);
                let not = fits.map(|fits| {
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
    pub(in crate::lower) fn for_view_sources(
        &mut self,
        p: &Place,
        sources: &[TyId],
        yes: impl Fn(&mut Self),
    ) {
        if sources.is_empty() || self.cx.hir.any_impl().is_none() {
            return;
        }
        let (hit, no) = (self.new_block(), self.new_block());
        // One function type stands for every function (velt_sema `function_pairs`).
        let function = |s: &&TyId| matches!(self.cx.kind(**s), TyKind::FnPtr { .. });
        let (functions, sources): (Vec<TyId>, Vec<TyId>) = sources.iter().partition(function);
        if !functions.is_empty() {
            let tag = self.any_tag_of(Operand::Copy(proj(p, Proj::Field(1))));
            let fun = cint(TAG_FUNCTION as i128, Ty::U64);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, fun));
            let next = self.new_block();
            self.branch(is, hit, next);
            self.switch_to(next);
        }
        for &s in &sources {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let want = self.table_mark_addr(s);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want));
            let next = self.new_block();
            self.branch(is, hit, next);
            self.switch_to(next);
        }
        for &s in &sources {
            self.view_source_as_base(p, s, hit);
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
    fn view_source_as_base(&mut self, p: &Place, s: TyId, hit: BlockId) {
        let d = match self.cx.kind(s) {
            TyKind::Adt(d, _) if self.cx.is_class(s) && self.cx.has_header(d) => d,
            _ => return,
        };
        let id = self.cx.class_id(d);
        for base in self.cx.self_and_bases(s).into_iter().skip(1) {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let want = self.table_mark_addr(base);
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

    /// The fields that a view at `ty` looks at in an object of whichever of `sources`.
    fn fields_walked(&mut self, sources: &[TyId], ty: TyId) -> Vec<String> {
        let mut of = self.cx.walked_fields(ty);
        of.retain(|(s, _)| sources.contains(s));
        let Some((_, first)) = of.first() else {
            return vec![];
        };
        let in_all = |name: &String| {
            of.iter()
                .all(|(_, fields)| fields.iter().any(|f| f.0 == *name))
        };
        let names = first.iter().map(|f| f.0.clone());
        names.filter(in_all).collect()
    }

    /// [`Self::any_view`] by the glue that looks through the object.
    fn walked_view(&mut self, p: &Place, core: TyId, val: &Place, made: BlockId) {
        self.converted_by(ConvertedBy::Walk, p, core, val, made);
    }

    /// The object the `any` at `p` (owned) holds as a `ty` into `out` and on to `done`, by the glue of
    /// `part`.
    pub(in crate::lower) fn converted_by(
        &mut self,
        part: ConvertedBy,
        p: &Place,
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        self.cast_fail.part_call = Some(part);
        self.any_unbox_rest_glue(p, ty, out, done);
        self.cast_fail.part_call = None;
    }

    /// The glue `of`, or what it is for the part of it that is asked for.
    pub(in crate::lower) fn unbox_glue(&mut self, of: Glue) -> Glue {
        let walk = Walk::ALL.into_iter().find(|w| w.glue() == of);
        match (self.cast_fail.part_call.take(), walk) {
            (Some(ConvertedBy::Walk), Some(w)) => Glue::AnyWalk(w),
            (Some(ConvertedBy::Fill), Some(w)) => Glue::AnyFill(w),
            _ => of,
        }
    }

    /// The body of `Glue::AnyWalk` and `AnyFill`: that of the glue it stands in for, with its part
    /// for the conversion.
    pub(in crate::lower) fn any_part_body(
        &mut self,
        args: &[vir::Local],
        (glue, of): (Glue, Walk),
        ty: TyId,
    ) {
        self.keeps_members = matches!(of, Walk::StopsKept | Walk::TryKept | Walk::TryWritten);
        self.cast_fail.written = matches!(of, Walk::TryWritten | Walk::TryLazy);
        self.cast_fail.part = Some(match glue {
            Glue::AnyFill(_) => ConvertedBy::Fill,
            _ => ConvertedBy::Walk,
        });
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
        for (of, fields) in self.cx.walked_fields(ty) {
            self.for_view_sources(&object, &[of], |lw| {
                for (name, passes) in &fields {
                    lw.look_at_field(&object, ty, (name, *passes));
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
        let sources = self.view_sources(core);
        if self.checks_members(&sources, core, false) {
            return;
        }
        let walked = self.cx.walked_sources(core);
        let mut plain = sources;
        plain.retain(|s| walked.binary_search(s).is_err());
        let any = self.cx.any_ty();
        self.for_view_sources(p, &plain, |lw| {
            lw.drop_glue(p.clone(), any);
            lw.goto(next);
            let after = lw.new_block();
            lw.switch_to(after);
        });
    }

    /// Does a look through an object at `ty` look through others, which several may hold, or itself?
    fn walks_within(&mut self, ty: TyId) -> bool {
        let fields: Vec<_> = self
            .cx
            .walked_fields(ty)
            .into_iter()
            .flat_map(|f| f.1)
            .collect();
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        let all = &self.cx.adt_def(d).fields;
        let at = |f: &(String, u32)| all.iter().position(|a| a.name == f.0);
        let at: Vec<usize> = fields.iter().filter_map(at).collect();
        let mut work: Vec<TyId> = at
            .into_iter()
            .map(|i| self.cx.member_ty(ty, i as u32))
            .collect();
        // A type may hold itself (`type List = string | List[]`).
        let mut seen = FxHashSet::default();
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.cx.kind(t) {
                TyKind::Option(t, _) | TyKind::Array(t) => work.push(t),
                TyKind::Adt(d, _) if self.cx.is_union(t) => {
                    let n = self.cx.enum_def(d).variants.len() as u32;
                    (0..n).for_each(|v| work.extend(self.cx.variant_tys(t, v)));
                }
                _ if !self.cx.walked_sources(t).is_empty() => return true,
                _ => {}
            }
        }
        false
    }

    /// On to `done` where the object at `object` was looked through as a `ty` in this conversion.
    fn when_walked(&mut self, object: &Place, ty: TyId, done: BlockId) {
        let Some(memo) = self.any_memo.filter(|_| self.walks_within(ty)) else {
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
    /// converts it, and dropped; not one of the
    /// kinds `passes` (a bit each, by its `TAG_*`).
    fn look_at_field(&mut self, object: &Place, ty: TyId, (name, passes): (&str, u32)) {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let fields = &self.cx.adt_def(d).fields;
        let Some(i) = fields.iter().position(|f| f.name == name) else {
            return;
        };
        let optional = fields[i].optional || fields[i].cell;
        let passes = passes | (u32::from(optional) << TAG_UNDEFINED);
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
        if passes != 0 {
            let tag = self.any_tag_of(Operand::Copy(proj(&tmp, Proj::Field(1))));
            let (pass, look) = (self.new_block(), self.new_block());
            for k in (0..8).filter(|k| passes & (1 << k) != 0) {
                let kind = Rvalue::Binary(BinOp::Eq, tag.clone(), cint(k, Ty::U64));
                let is = self.rvalue_temp(Ty::Bool, kind);
                let other = self.new_block();
                self.branch(is, pass, other);
                self.switch_to(other);
            }
            self.goto(look);
            self.switch_to(pass);
            self.drop_glue(tmp.clone(), any);
            self.goto(next);
            self.switch_to(look);
        }
        self.unless_viewed(&tmp, fty, next);
        self.converted_and_dropped(fty, |lw| match lw.keeps_members {
            true => lw.any_unbox_view_kept(&tmp, fty),
            false => lw.any_unbox_view(&tmp, any, fty),
        });
        if !self.dead() {
            self.goto(next);
        }
        self.switch_to(next);
    }
}
