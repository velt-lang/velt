//! `match` expressions (arms tested in order: pattern checks, bindings, guard — or entered through
//! one jump table when they only select by tag / integer, match_switch.rs) and destructuring
//! `let`. An owned scrutinee is dropped per arm, minus the parts the arm's pattern moved into
//! bindings (pattern.rs `drop_rest`).

use std::rc::Rc;

use velt_sema::hir::{self, Pat, TyId, UseMode};

use super::live_tags::picks_member;
use super::pattern::{binds_by_ref, RefBinds};
use super::stabilize::shared_place;
use super::{FnLower, ScopeKind};
use crate::vir::{BlockId, Local, Operand, Place, Ty};

/// What every arm of one `match` shares.
struct ArmCx<'p> {
    /// The scrutinee.
    place: &'p Place,
    ty: TyId,
    /// The scrutinee is owned by the match (dropped per arm, minus what the arm moved out).
    owned: bool,
    res: Option<Local>,
    /// The type of the match's value.
    to: TyId,
    join: BlockId,
}

/// Does arm `a` read the scrutinee only to choose itself: no guard, and a pattern that binds
/// nothing and tests only for a nothing, a literal or a union member (no code of the program
/// runs in such a test)?
fn only_tests(a: &hir::Arm) -> bool {
    fn tests(p: &Pat) -> bool {
        use hir::PatKind as P;
        match &p.kind {
            P::Wildcard | P::None | P::Lit(_) => true,
            P::Some(p) => tests(p),
            P::Variant { args: ps, .. } | P::Or(ps) => ps.iter().all(tests),
            _ => false,
        }
    }
    a.guard.is_none() && tests(&a.pat)
}

impl FnLower<'_, '_> {
    pub(super) fn match_expr(
        &mut self,
        scrutinee: &hir::Expr,
        arms: &[hir::Arm],
        ty: TyId,
    ) -> Operand {
        if let Some(v) = self.checked_place(scrutinee, arms) {
            return v;
        }
        let sty = self.sub(scrutinee.ty);
        let live = self.live_arms(arms, sty);
        self.push_scope(ScopeKind::Temps);
        // Through a counted object (or a shared cell) other owners may replace the scrutinee
        // while an arm runs: match on a share of it (semantics stage 2, stabilize.rs).
        // A frozen one is replaced by nothing, and must not be counted (frozen.rs): its arms'
        // bindings by reference are frozen too. A match that only tests its scrutinee (`a.f !=
        // null`) has read it before an arm runs, so it needs no share either.
        let frozen = self.frozen_root(scrutinee);
        if frozen {
            live.iter().for_each(|a| self.freeze_bindings(&a.pat));
        }
        // `await f()` of a sync-or-async result: the call's promise is awaited right away
        // (async_fn/lazy_union.rs).
        if self.awaits_union_call(scrutinee, arms) {
            self.lazy_call = true;
        }
        let outer_lent = std::mem::take(&mut self.checked_lent);
        let v = match !frozen
            && !live.iter().all(|a| only_tests(a))
            && (self.through_counted(scrutinee, sty) || self.in_shared_cell(scrutinee))
        {
            true => {
                let v = self.expr(scrutinee);
                let s = self.share_value(v, sty);
                self.own_value(s, sty)
            }
            false if frozen => self.frozen_read(scrutinee),
            false => self.expr(scrutinee),
        };
        let lent = std::mem::replace(&mut self.checked_lent, outer_lent);
        let svt = self.cx.ty(sty);
        let sp = self.place_of(v, sty);
        // What the scrutinee reads: a variable seen as another type (`T[] | undefined` as
        // `readonly T[] | undefined`) is the same value (#6150).
        let mut read = scrutinee;
        while let hir::ExprKind::Upcast(x) = &read.kind {
            let (from, to) = (self.sub(x.ty), self.sub(read.ty));
            if self.part_copy_upcast(read) || self.upcast_slot(from, to).is_some() {
                break;
            }
            read = x;
        }
        let moved_local = matches!(&read.kind,
            hir::ExprKind::Local(id, UseMode::Move) if self.info[id.0 as usize].droppable);
        // A part moved out of a variable that owns it (`v!` of a narrowed `T[] | U[] |
        // undefined` parameter on its last use) is the match's, as `consume` takes it: its
        // bindings own what they bind, else a share of them would never be released (#5046).
        let payload_of = |x: &hir::Expr| match x.kind {
            hir::ExprKind::Local(id, _) => self.info[id.0 as usize].droppable,
            _ => false,
        };
        let moved_part = match &read.kind {
            hir::ExprKind::UnwrapSome(x, UseMode::Move) => payload_of(x),
            hir::ExprKind::UnwrapVariant {
                expr,
                mode: UseMode::Move,
                ..
            } => payload_of(expr),
            _ => false,
        };
        let owned =
            moved_local || moved_part || self.take_temp(&sp) || self.moves_field_out(read, sty);
        // A reference `Atomic`'s `load` is borrowed (atomic_ref.rs): what an arm binds by move
        // (`a.load()!`, `a.load() ?? d`) refers to it without owning it, and a consumer that
        // keeps it counts it (`consume`).
        // Nor does it own what lies in a frozen value, which stays where it is: what an arm binds
        // by move (a `string | undefined` converted to `string | null | undefined` at its last
        // use) is frozen as well, so a consumer copies it (frozen.rs).
        // Nor what a checked read lends (`v?.m()`, checked_place.rs): the variable owns it. So what
        // is bound from such a binding in turn (the member of a union), which owns nothing.
        let lent = lent || self.borrowed_root(read);
        if !owned && (frozen || lent || self.is_ref_load(scrutinee)) {
            live.iter()
                .for_each(|a| self.borrow_bindings(&a.pat, frozen));
        }
        // A moved-from local may be reassigned inside an arm: match on a private copy.
        let sp = if moved_local && svt != Ty::Unit {
            Place::local(self.copy_to_temp(Operand::Copy(sp), svt))
        } else {
            sp
        };
        let rt = self.vty(ty);
        let res = (rt != Ty::Unit).then(|| self.temp(rt));
        let arm = ArmCx {
            place: &sp,
            ty: sty,
            owned,
            res,
            to: self.sub(ty),
            join: self.new_block(),
        };
        let picks = live.iter().any(|a| picks_member(&a.pat));
        let tag = picks.then(|| self.live_tag_of(&sp, sty)).flatten();
        let outer_tag = std::mem::replace(&mut self.live_tag, tag);
        let pats: Vec<&Pat> = live.iter().map(|a| &a.pat).collect();
        let plan = live
            .iter()
            .all(|a| a.guard.is_none())
            .then(|| self.switch_plan(&sp, sty, &pats))
            .flatten();
        match plan {
            Some(plan) => {
                let blocks: Vec<_> = live.iter().map(|_| self.new_block()).collect();
                let unreachable = self.new_block();
                self.emit_switch(plan, &blocks, unreachable);
                for (a, b) in live.iter().zip(blocks) {
                    self.switch_to(b);
                    self.push_scope(ScopeKind::Block);
                    self.bind_frozen(frozen, &a.pat, &sp, sty);
                    self.arm_body(a, &arm);
                }
                self.switch_to(unreachable);
            }
            None => {
                for a in live {
                    let next = self.new_block();
                    self.push_scope(ScopeKind::Block);
                    match self.takes_undefined(&a.pat, sty) {
                        true => self.test_undefined(&sp, sty, next),
                        false => self.test_pat(&a.pat, &sp, sty, next),
                    }
                    self.bind_frozen(frozen, &a.pat, &sp, sty);
                    if let Some(g) = &a.guard {
                        self.push_scope(ScopeKind::Temps);
                        let c = self.expr(g);
                        let c = self.pop_temps(c, Ty::Bool);
                        let ok = self.new_block();
                        self.branch(c, ok, next);
                        self.switch_to(ok);
                    }
                    self.arm_body(a, &arm);
                    self.switch_to(next);
                }
            }
        }
        if let Some(live) = std::mem::replace(&mut self.live_tag, outer_tag) {
            let nothing = rt == Ty::Unit && !self.cx.is_never(arm.to) && !owned;
            self.no_live_member(&live, nothing.then_some(arm.join));
        }
        // Sema guarantees exhaustiveness, except for a union view's variant (velt_sema
        // `union_views.rs`), which a match without an arm for it must never read as a member.
        if self.holds_union_view(sty) {
            self.view_panic();
        }
        self.no_member(sty);
        self.switch_to(arm.join);
        self.pop_scope();
        let ty = self.sub(ty);
        self.owned_result(res, ty)
    }

    /// Does `x`, of type `ty`, move a field out of a variable that owns it (`"k" in o.f`, or
    /// `o.f!`, as the last use of `o`, whose arm converts the function to an `any`)? Then it is the match's, as a part
    /// is (#5046). What lies in a counted object, a shared cell or a frozen value stays there.
    fn moves_field_out(&mut self, x: &hir::Expr, ty: TyId) -> bool {
        use hir::ExprKind as K;
        let (K::Field { mode, .. } | K::UnwrapSome(_, mode) | K::UnwrapVariant { mode, .. }) =
            &x.kind
        else {
            return false;
        };
        if *mode != UseMode::Move {
            return false;
        }
        let mut base = x;
        while let K::Field { base: b, .. }
        | K::UnwrapSome(b, _)
        | K::UnwrapVariant { expr: b, .. } = &base.kind
        {
            base = b;
        }
        let K::Local(id, _) = base.kind else {
            return false;
        };
        self.info[id.0 as usize].droppable
            && !self.frozen_root(x)
            && !self.through_counted(x, ty)
            && !self.in_shared_cell(x)
    }

    /// The rest of a matched arm (its bindings are bound, in the arm's scope): take ownership
    /// of what it moved out, evaluate the body into the result, close the scope, go to `join`.
    fn arm_body(&mut self, a: &hir::Arm, cx: &ArmCx) {
        if cx.owned {
            self.own_bindings(&a.pat);
            self.own_rest(cx.place.clone(), cx.ty, Rc::new(a.pat.clone()));
        }
        self.push_scope(ScopeKind::Temps);
        let undefined = self.takes_undefined(&a.pat, cx.ty) && self.cx.is_never(a.body.ty);
        let v = match undefined {
            true => self.converted_undefined(cx.to),
            false => self.consume(&a.body),
        };
        if let Some(r) = cx.res {
            self.store(Place::local(r), v);
        }
        self.pop_scope();
        self.pop_scope();
        self.goto(cx.join);
    }

    /// The bindings by move of `pat`, which matches a value nothing owns: they borrow it, and are
    /// frozen when it is.
    fn borrow_bindings(&mut self, pat: &Pat, frozen: bool) {
        use hir::PatKind as P;
        match &pat.kind {
            P::Binding(id, UseMode::Move) => {
                // One of a global's or a field's initializer is declared when it is bound.
                match self.init_local(*id) {
                    true => _ = self.init_lent.insert(*id),
                    false => self.info[id.0 as usize].droppable = false,
                }
                if frozen {
                    self.frozen.insert(*id);
                }
            }
            P::Variant { args: ps, .. } | P::Tuple(ps) | P::Or(ps) => {
                ps.iter().for_each(|p| self.borrow_bindings(p, frozen))
            }
            P::Adt { fields } => fields
                .iter()
                .for_each(|(_, p)| self.borrow_bindings(p, frozen)),
            P::Array { elems, .. } => elems.iter().for_each(|p| self.borrow_bindings(p, frozen)),
            P::Some(p) => self.borrow_bindings(p, frozen),
            _ => {}
        }
    }

    /// Moved-out bindings of a matched arm become owned by the current scope.
    fn own_bindings(&mut self, pat: &Pat) {
        use hir::PatKind as P;
        match &pat.kind {
            P::Binding(id, UseMode::Move) => {
                if self.info[id.0 as usize].droppable && !self.dead() {
                    self.mark_init(*id);
                    self.register_local_drop(*id);
                }
            }
            P::Variant { args: ps, .. } | P::Tuple(ps) => {
                ps.iter().for_each(|p| self.own_bindings(p))
            }
            P::Adt { fields } => fields.iter().for_each(|(_, p)| self.own_bindings(p)),
            P::Array { elems, .. } => elems.iter().for_each(|p| self.own_bindings(p)),
            P::Some(p) => self.own_bindings(p),
            _ => {}
        }
    }

    /// `let <pattern> = init;` (irrefutable): the value is owned by a hidden local.
    pub(super) fn let_pat(&mut self, pat: &Pat, init: &hir::Expr) {
        if let hir::PatKind::Binding(l, _) = pat.kind {
            self.note_let_deref(l, init);
        }
        if let hir::PatKind::Array { .. } | hir::PatKind::Tuple(_) = pat.kind {
            self.note_unset_use(init, super::unset_reads::UnsetUse::Destructure);
            // Node names a variable (`l is not iterable`), and nothing else.
            let local = matches!(init.kind, hir::ExprKind::Local(..));
            self.check_undefined_path(init, |name| match local {
                true => format!("TypeError: {name} is not iterable"),
                false => super::undefined_array::NOT_ITERABLE.to_string(),
            });
        }
        if let hir::PatKind::Adt { fields } = &pat.kind {
            self.test_destructured(init, fields);
        }
        if self.frozen_map_entry(pat, init) {
            return;
        }
        let ty = self.sub(init.ty);
        if self.literal_apart(pat, init, ty) {
            return;
        }
        if let Some((pat, call)) = self.apart_call(pat, init, ty) {
            return self.let_pat(&pat, &call);
        }
        // `const c = a.load()` of a reference `Atomic`, bound by reference (sema
        // `borrowed_load`): the loaded reference, uncounted and never released (atomic_ref.rs).
        if matches!(pat.kind, hir::PatKind::Binding(_, UseMode::Borrow)) && self.is_ref_load(init) {
            let v = self.expr(init);
            if !self.dead() {
                let p = self.place_of(v, ty);
                self.bind_frozen(false, pat, &p, ty);
            }
            return;
        }
        // A by-reference `const` only a function value could leave dangling (sema `let_borrow`).
        let hazard = match pat.kind {
            hir::PatKind::Binding(_, UseMode::Borrow) => {
                shared_place(init).filter(|p| local_place(p))
            }
            _ => None,
        };
        let init = hazard.unwrap_or(init);
        if matches!(pat.kind, hir::PatKind::Binding(_, UseMode::Borrow)) && local_place(init) {
            // `const x = node.left` bound by reference (sema `const_borrow`): no copy, and the
            // place keeps ownership.
            // Through a counted object, other owners may replace the place while `x` lives:
            // `x` refers to a share of its own instead (semantics stage 2). So may a closure
            // when the place is rooted in a variable held in a shared cell (stabilize.rs).
            // A frozen place changes for nobody, and is not counted: `x` is frozen as well.
            let frozen = self.frozen_root(init);
            if frozen {
                self.freeze_bindings(pat);
            }
            // Unless nothing in the function can (sema `LocalDef::cursor`, cursor_locals.rs).
            let cursor = matches!(pat.kind, hir::PatKind::Binding(l, _)
                if self.info[l.0 as usize].cursor == Some(true));
            let shared =
                !frozen && !cursor && (self.through_counted(init, ty) || self.in_shared_cell(init));
            // Nor where what the place starts from holds the object as long as `x` lives
            // (lent_read.rs).
            let held = shared && self.held_binding(pat, init);
            let shared = shared && !held || !frozen && hazard.is_some() && !self.stays_put(init);
            if let (true, hir::PatKind::Binding(l, _)) = (shared || held, &pat.kind) {
                self.info[l.0 as usize].held = true;
                if held && !shared {
                    self.mark_lent(*l);
                }
            }
            let v = self.expr(init);
            if !self.dead() {
                let p = match shared {
                    true => {
                        let s = self.share_value(v, ty);
                        let vt = self.cx.ty(ty);
                        let t = Place::local(self.copy_to_temp(s, vt));
                        self.own_place(t.clone(), ty);
                        t
                    }
                    false => self.place_of(v, ty),
                };
                if !frozen {
                    self.refers_to_place(pat, (!shared).then_some(init));
                }
                self.bind_frozen(frozen, pat, &p, ty);
            }
            return;
        }
        // What the pattern doesn't name of an object stored in place is left alone.
        if self.let_pat_in_place(pat, init, ty) {
            return;
        }
        // A destructuring `const` of a place (`const { a } = o`) binds by reference into it.
        // When other owners or a closure may replace parts of it while the bindings live (it is,
        // or is reached through, a counted object, or lies in a shared cell), they take shares.
        // A place in a module state slot is one every function reaches, but keeps its value.
        // A share of the place (another name of the pattern is given away) is the same object.
        let at = shared_place(init).unwrap_or(init);
        let by_ref = binds_by_ref(pat);
        let apart = !matches!(pat.kind, hir::PatKind::Binding(..)) && self.let_go_apart(at, ty);
        let (how, written) = if apart {
            (RefBinds::Share, true)
        } else if by_ref && local_place(at) {
            // A counted object is held to the end of the scope (`own_rest`), whatever happens to
            // the place: a part stays unless something writes a field on the way to it.
            let held = self.cx.counted(ty) && self.init_locals.is_none();
            let others = !held
                && (self.cx.counted(ty) || self.through_counted(at, ty) || self.in_shared_cell(at));
            match others {
                true => (RefBinds::Share, true),
                false => (RefBinds::Proven, false),
            }
        } else if by_ref && self.rooted_in_slot(at) {
            (RefBinds::Proven, !self.slot_place_stays(at))
        } else {
            (RefBinds::Proven, false)
        };
        // A value with nothing to release comes as it lies in the place (`consume`), so a name
        // for an object in it (`const { a } = x`, `a: { z: number }`) refers to the place: in a
        // copy, `a.z = 5` would not reach `x.a` (#5638). A name that loses its part takes a share
        // (`how`).
        let in_place = by_ref
            && how == RefBinds::Proven
            && (local_place(init) || self.rooted_in_slot(init))
            && !self.needs_drop(init.ty);
        self.push_scope(ScopeKind::Temps);
        // Each binding records whether it names a tuple (pattern.rs `bind_local`).
        let v = match (apart, &init.kind) {
            // A parameter that is only this pattern: nothing else names it.
            (true, hir::ExprKind::Local(l, _)) if self.hidden_as(*l, "#param") => {
                let kind = hir::ExprKind::Local(*l, UseMode::Move);
                self.consume(&hir::Expr {
                    kind,
                    ..init.clone()
                })
            }
            _ => self.consume_read(init),
        };
        let vt = self.cx.ty(ty);
        let v = match in_place {
            true => {
                self.pop_scope();
                v
            }
            false => self.pop_temps(v, vt),
        };
        if self.dead() {
            return;
        }
        if vt == Ty::Unit {
            return;
        }
        let sp = match in_place {
            true => self.place_of(v, ty),
            false => Place::local(self.copy_to_temp(v, vt)),
        };
        if !in_place {
            self.note_plain_tuple(sp.local, init, ty);
        }
        // A counted value is released whole (bindings out of it are shares, `drop_rest`): owned
        // while the pattern binds too, so that an error leaving it (a typed proxy's `get` trap
        // throwing, #4396) releases it.
        let whole = self.cx.counted(ty);
        if whole {
            self.own_place(sp.clone(), ty);
        }
        let outer_copy = std::mem::replace(&mut self.binds_copy, !in_place);
        let stores = self.stores_while_bound(pat, None);
        // (One let go of below stays for no name: each text takes its share.)
        self.part_private = if in_place || whole || apart { 0 } else { 2 };
        self.bind_declared((pat, how, written), stores, &sp, ty, true);
        self.part_private = 0;
        self.binds_copy = outer_copy;
        if whole {
            self.take_temp(&sp);
        }
        if apart && !self.dead() {
            return self.drop_rest(sp, ty, pat);
        }
        self.own_rest(sp, ty, Rc::new(pat.clone()));
    }

    /// Is `l` a variable the compiler made, whose name starts with `prefix`, that owns its value?
    fn hidden_as(&self, l: hir::LocalId, prefix: &str) -> bool {
        let info = &self.info[l.0 as usize];
        let name = info.vir.and_then(|v| self.locals[v.0 as usize].name());
        info.droppable && name.is_some_and(|n| n.starts_with(prefix))
    }

    /// Is the value `init`, of type `ty`, let go of once a pattern has taken its parts, and not at the
    /// end of the block? One no name holds, in a program where a closure in it may go to another task
    /// and is reported if this one still holds it (closure_left.rs): `const { inc } = counter()`.
    fn let_go_apart(&mut self, init: &hir::Expr, ty: TyId) -> bool {
        let named = match &init.kind {
            hir::ExprKind::Local(l, _) => !self.hidden_as(*l, "#"),
            _ => local_place(init) || self.rooted_in_slot(init),
        };
        !named
            && self.has_xfer()
            && !self.cx.hir.closure_changes().is_empty()
            && self.cx.reaches_fn(ty)
    }
}

impl FnLower<'_, '_> {
    /// Bind `pat` (not registering moved bindings) to the value at `place`; `frozen`: a frozen
    /// value, whose bindings take no shares (frozen.rs).
    pub(super) fn bind_frozen(&mut self, frozen: bool, pat: &Pat, place: &Place, ty: TyId) {
        let outer = self.frozen_binds;
        self.frozen_binds |= frozen;
        self.bind_pat(pat, place, ty, false);
        self.frozen_binds = outer;
    }
}

impl FnLower<'_, '_> {
    /// Does the place `e`, rooted in a module state slot, stay for good: no code reassigns the
    /// slot, nor writes a field on the way? An element of an array may always be replaced.
    fn slot_place_stays(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Global(d) => !self.slot_reassigned(*d),
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                !self.cx.field_rewritten(bty, *index) && self.slot_place_stays(base)
            }
            K::UnwrapSome(base, _) | K::UnwrapVariant { expr: base, .. } | K::Downcast(base) => {
                self.slot_place_stays(base)
            }
            _ => false,
        }
    }
}

/// Is `e` a place rooted at a local (fields, elements and payloads of it)?
fn local_place(e: &hir::Expr) -> bool {
    use hir::ExprKind as K;
    match &e.kind {
        K::Local(..) => true,
        K::Field { base, .. }
        | K::Index { base, .. }
        | K::UnwrapSome(base, _)
        | K::UnwrapVariant { expr: base, .. }
        | K::Downcast(base) => local_place(base),
        _ => false,
    }
}

impl FnLower<'_, '_> {
    /// Is `t` (or its payload) a union with a view variant?
    fn holds_union_view(&mut self, t: TyId) -> bool {
        let t = match self.kind(t) {
            hir::TyKind::Option(p, _) => p,
            _ => t,
        };
        let hir::TyKind::Adt(d, _) = self.kind(t) else {
            return false;
        };
        match self.cx.hir.def(d) {
            hir::Def::Enum(e) => {
                e.is_union
                    && (e.variants.iter()).any(|v| v.name == super::types::UNION_VIEW_VARIANT)
            }
            _ => false,
        }
    }

    /// A panic for a union view that reached a match with no arm for it.
    fn view_panic(&mut self) {
        let a = self.panic_text("TypeError: a union view reached a use that needs its member");
        self.panic_call(a);
    }
}
