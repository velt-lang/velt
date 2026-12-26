//! Patterns: `test_pat` emits the checks (continuing in the current block on a match, jumping to
//! `fail` otherwise), `bind_pat` binds the pattern's locals (by-value copies/moves, or pointers
//! for by-reference bindings), and `drop_rest` drops whatever a pattern did not move out of an
//! owned value.

use std::rc::Rc;

use velt_sema::hir::{self, Lit, Pat, PatKind, TyId, TyKind, UseMode};

use super::callee_stores::Stores;
use super::instance_unions::VariantAt;
use super::operand::proj;
use super::{cint, ice, FnLower};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

/// Does the pattern move anything out of the matched value?
pub(super) fn has_moves(p: &Pat) -> bool {
    match &p.kind {
        PatKind::Binding(_, m) => *m == UseMode::Move,
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().any(has_moves)
        }
        PatKind::Adt { fields } => fields.iter().any(|(_, q)| has_moves(q)),
        PatKind::Array { elems, .. } => elems.iter().any(has_moves),
        PatKind::Some(q) => has_moves(q),
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => false,
    }
}

/// Does `pat` bind a part of the value by reference?
pub(super) fn binds_by_ref(pat: &Pat) -> bool {
    use PatKind as P;
    match &pat.kind {
        P::Binding(_, mode) => matches!(mode, UseMode::Borrow | UseMode::BorrowMut),
        P::Variant { args: ps, .. } | P::Tuple(ps) => ps.iter().any(binds_by_ref),
        P::Adt { fields } => fields.iter().any(|(_, p)| binds_by_ref(p)),
        P::Array { elems, .. } => elems.iter().any(binds_by_ref),
        P::Some(p) => binds_by_ref(p),
        _ => false,
    }
}

/// Which bindings by reference of a pattern take owned shares, as others may replace what they
/// refer to while they live. A `match` arm's never do: it matches a share (matching.rs).
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum RefBinds {
    #[default]
    Stay,
    /// All: the value may be replaced or released itself.
    Share,
    /// All but those proven to stay: nothing that runs while the name lives writes a step on the
    /// way to the part (`step_written`), or it does nothing but what sema lists (`cursor_lets`).
    /// What holds the value (the variable, the slot, the loop's array) lives on.
    Proven,
}

impl FnLower<'_, '_> {
    /// Place + concrete type of payload `k` of variant `v` of the enum/result value at `place`.
    pub(super) fn variant_part(
        &mut self,
        place: &Place,
        ty: TyId,
        v: u32,
        k: usize,
    ) -> (Place, TyId) {
        let tys = self.cx.variant_tys(ty, v);
        let view = self.cx.view(ty, v);
        // Unit payloads have no field.
        let mut field = 1;
        for t in &tys[..k] {
            if !self.cx.is_unit(*t) {
                field += 1;
            }
        }
        let p = proj(&proj(place, Proj::Cast(view)), Proj::Field(field));
        (p, tys[k])
    }

    /// The place of field `index` of the `ty` value at `place` for an object pattern: on a
    /// proxiable type a typed proxy or a view (any_view.rs) reads it through `[RECORD_GET]`, as
    /// `place.f` does (`proxy_read_at`; the value is borrowed from a slot of the scope).
    fn pat_field(&mut self, place: &Place, ty: TyId, index: u32) -> Place {
        self.cx.note_proxy_read(ty, index);
        if !self.cx.trapped_field(ty, index) || self.is_unit_field(ty, index) {
            return self.field_place(place, ty, index);
        }
        let hop = self.retained_hop(place, ty);
        let ptr = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(hop)));
        // One of no size, a literal type's (`{ kind: "a" }`) or a `void`: nothing to load.
        if self.is_unit_field(ty, index) {
            let (name, _) = self.proxy_field(ty, index);
            if !name.starts_with('#') {
                self.proxy_unit_read_at(&ptr, &name);
            }
            return self.unguarded_field_place(place, ty, index);
        }
        self.proxy_read_at(&ptr, ty, index)
    }

    fn cond_jump(&mut self, ok: Operand, fail: BlockId) {
        let next = self.new_block();
        self.branch(ok, next, fail);
        self.switch_to(next);
    }

    fn cmp(&mut self, op: BinOp, a: Operand, b: Operand) -> Operand {
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(op, a, b))
    }

    pub(super) fn test_pat(&mut self, pat: &Pat, place: &Place, ty: TyId, fail: BlockId) {
        if self.dead() {
            return;
        }
        match &pat.kind {
            PatKind::Wildcard | PatKind::Binding(..) => {}
            PatKind::Lit(l) => {
                let ok = self.lit_eq(l, place, ty);
                self.cond_jump(ok, fail);
            }
            PatKind::Variant { variant, args, .. } => {
                let at = self.variant_at(pat.ty, *variant, ty);
                self.test_variant_at(at, args, place, ty, fail)
            }
            PatKind::Adt { fields } => {
                for (i, p) in fields {
                    let fty = self.cx.adt_field_tys(ty)[*i as usize];
                    let fp = self.pat_field(place, ty, *i);
                    self.test_pat(p, &fp, fty, fail);
                }
            }
            PatKind::Tuple(ps) => {
                let TyKind::Tuple(tys) = self.cx.kind(ty) else {
                    ice("tuple pattern")
                };
                for (i, p) in ps.iter().enumerate() {
                    if matches!(p.kind, PatKind::Wildcard | PatKind::Binding(..)) {
                        continue;
                    }
                    let fp = self.field_place(place, ty, i as u32);
                    self.test_pat(p, &fp, tys[i], fail);
                }
            }
            PatKind::Array { elems, rest } => {
                let len = Operand::Copy(proj(place, Proj::Field(1)));
                let op = if rest.is_some() { BinOp::Ge } else { BinOp::Eq };
                let ok = self.cmp(op, len, cint(elems.len() as i128, Ty::U64));
                self.cond_jump(ok, fail);
                let elem = self.elem_ty(ty);
                for (i, p) in elems.iter().enumerate() {
                    let ep = self.elem_place(place, cint(i as i128, Ty::U64), elem);
                    self.test_pat(p, &ep, elem, fail);
                }
            }
            PatKind::Or(alts) => self.test_or(alts, place, ty, fail),
            PatKind::InstanceOf(class) => {
                let ok = self.any_instance_test(place, ty, *class);
                self.cond_jump(ok, fail);
            }
            PatKind::None => {
                let some = self.option_present(place, ty);
                let next = self.new_block();
                self.branch(some, fail, next);
                self.switch_to(next);
            }
            PatKind::Some(p) => {
                let some = self.option_present(place, ty);
                self.cond_jump(some, fail);
                let (payload, inner) = self.some_part(p, place, ty);
                self.test_pat(p, &payload, inner, fail);
            }
        }
    }

    /// Tests that the union at `place` holds the variant at `at`, and its payload against `args`.
    pub(super) fn test_variant_at(
        &mut self,
        at: VariantAt,
        args: &[Pat],
        place: &Place,
        ty: TyId,
        fail: BlockId,
    ) {
        match at {
            VariantAt::Index(v) => self.test_variant(v, args, place, ty, fail),
            VariantAt::Whole => {
                if let [p] = args {
                    self.test_pat(p, place, ty, fail)
                }
            }
            VariantAt::Nothing => {
                let some = self.option_present(place, ty);
                let next = self.new_block();
                self.branch(some, fail, next);
                self.switch_to(next);
            }
            VariantAt::Present(i) => {
                let some = self.option_present(place, ty);
                self.cond_jump(some, fail);
                let (payload, inner) = self.present_part(place, ty);
                self.test_variant_at(VariantAt::in_payload(i), args, &payload, inner, fail);
            }
            VariantAt::Never => {
                self.goto(fail);
                let never = self.new_block();
                self.switch_to(never);
            }
        }
    }

    /// The payload of the option `ty` at `place`, and its type.
    pub(super) fn present_part(&mut self, place: &Place, ty: TyId) -> (Place, TyId) {
        let TyKind::Option(inner, _) = self.cx.kind(ty) else {
            ice("the payload of a non-option type")
        };
        (self.some_payload(place, ty), inner)
    }

    fn test_or(&mut self, alts: &[Pat], place: &Place, ty: TyId, fail: BlockId) {
        let ok = self.new_block();
        for (i, alt) in alts.iter().enumerate() {
            let next = if i + 1 == alts.len() {
                fail
            } else {
                self.new_block()
            };
            self.test_pat(alt, place, ty, next);
            self.goto(ok);
            if next != fail {
                self.switch_to(next);
            }
        }
        self.switch_to(ok);
    }

    pub(super) fn test_variant(
        &mut self,
        v: u32,
        args: &[Pat],
        place: &Place,
        ty: TyId,
        fail: BlockId,
    ) {
        let tag = match self.cx.kind(ty) {
            TyKind::Adt(d, _) if self.cx.is_c_like_enum(d) => {
                let disc = self.cx.enum_def(d).variants[v as usize].discriminant;
                let ok = self.cmp(
                    BinOp::Eq,
                    Operand::Copy(place.clone()),
                    cint(disc as i128, Ty::I64),
                );
                self.cond_jump(ok, fail);
                return;
            }
            TyKind::Adt(..) => Ty::U32,
            k => ice(format_args!("variant pattern on {k:?}")),
        };
        let t = self.union_tag(place);
        let ok = self.cmp(BinOp::Eq, t, cint(v as i128, tag));
        self.cond_jump(ok, fail);
        for (k, p) in args.iter().enumerate() {
            let (sp, st) = self.variant_part(place, ty, v, k);
            self.test_pat(p, &sp, st, fail);
        }
    }

    /// `value == literal` for a literal pattern (strings: std's `strEquals`).
    fn lit_eq(&mut self, l: &Lit, place: &Place, ty: TyId) -> Operand {
        if let Lit::Null = l {
            let some = self.option_present(place, ty);
            return self.rvalue_temp(Ty::Bool, Rvalue::Unary(crate::vir::UnOp::Not, some));
        }
        // An `f16`/`bf16` by value, as the f64 it is, never by its bits (#2049): `-0` is `0`.
        if self.half_of(ty).is_some() {
            let f = match l {
                Lit::Float(f) => *f,
                Lit::Int(n) => *n as f64,
                _ => super::ice("a non-number literal pattern on a storage float"),
            };
            let v = self.float_as_f64(Operand::Copy(place.clone()), ty);
            let c = Operand::Const(crate::vir::Const::Float(f), Ty::F64);
            return self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, v, c));
        }
        let v = Operand::Copy(place.clone());
        let c = self.lit(l, ty);
        if let TyKind::Str = self.cx.kind(ty) {
            let (a, b) = (
                self.addr(place.clone()),
                self.operand_addr(c, Ty::Agg(crate::vir::STR_AGG)),
            );
            return self.str_eq(a, b);
        }
        self.cmp(BinOp::Eq, v, c)
    }

    /// Bind the pattern's locals to the parts of the (already matched) value at `place`.
    /// Moved-out bindings become owned by the current scope.
    pub(super) fn bind_pat(&mut self, pat: &Pat, place: &Place, ty: TyId, register: bool) {
        if self.dead() {
            return;
        }
        // Parts of a counted value have other owners: moving bindings inside it take shares of
        // them (a binding of the whole value just takes it over).
        let outer = self.share_binds;
        let private = self.part_private;
        self.share_binds |=
            !self.frozen_binds && self.cx.counted(ty) && !matches!(pat.kind, PatKind::Binding(..));
        if matches!(pat.kind, PatKind::Adt { .. } | PatKind::Tuple(_)) {
            self.part_private = private.saturating_sub(1);
        }
        self.bind_parts(pat, place, ty, register);
        self.share_binds = outer;
        self.part_private = private;
    }

    fn bind_parts(&mut self, pat: &Pat, place: &Place, ty: TyId, register: bool) {
        match &pat.kind {
            PatKind::Binding(id, mode) => {
                if self.init_local(*id) {
                    let by_ref = matches!(mode, UseMode::Borrow | UseMode::BorrowMut);
                    self.declare_init_binding(*id, pat.ty, by_ref);
                }
                let moving = *mode == UseMode::Move;
                if self.info[id.0 as usize].cell {
                    return self.bind_cell(*id, moving, register, place);
                }
                let shares = match mode {
                    UseMode::BorrowMut => true,
                    UseMode::Borrow => self.may_lose_part(*id),
                    _ => false,
                };
                // Text of a copy only this pattern has: the copy keeps it, and one text is as good
                // as another (an object would have to be the one it was read from).
                let kept = self.part_private == 1
                    && *mode == UseMode::Borrow
                    && self.cx.is_str_or_null(self.info[id.0 as usize].ty);
                if shares && !kept && !self.frozen_binds {
                    return self.bind_share(*id, place);
                }
                // A tuple taken as plain bits (sema's `Copy`) that is a counted object here: a
                // second name for it, which holds a share (boxing/tuples.rs).
                if *mode == UseMode::Copy && self.owns_copy(*id) {
                    return self.bind_copy(*id, place);
                }
                self.bind_local(*id, moving && register, moving, place)
            }
            PatKind::Variant { variant, args, .. } => {
                let at = self.variant_at(pat.ty, *variant, ty);
                self.bind_variant(at, args, place, ty, register)
            }
            PatKind::Adt { fields } => {
                for (i, p) in fields {
                    let fty = self.cx.adt_field_tys(ty)[*i as usize];
                    if self.cx.is_never(fty) && !matches!(p.kind, PatKind::Wildcard) {
                        // A `never` member of an object converted from `any` holds nothing
                        // (any_object_fill.rs, #3121): binding it stops, as reading it does.
                        return self.never_member_bound(ty, *i);
                    }
                    let fp = self.pat_field(place, ty, *i);
                    if !matches!(p.kind, PatKind::Wildcard)
                        && self.unset_tested(ty, *i)
                        && self.unset_stops(fty)
                    {
                        let msg = self.unset_bound_message(ty, *i);
                        self.test_unset(fp.clone(), fty, &msg);
                    }
                    if matches!(p.kind, PatKind::Binding(..)) {
                        self.cx.note_part_out(ty, fty);
                    }
                    let outer = self.part_written;
                    self.part_written |= self.step_written(ty, *i);
                    self.bind_pat(p, &fp, fty, register);
                    self.part_written = outer;
                }
            }
            PatKind::Tuple(ps) => {
                let TyKind::Tuple(tys) = self.cx.kind(ty) else {
                    ice("tuple pattern")
                };
                let outer = self.part_written;
                self.part_written |= self.step_written(ty, 0);
                for (i, p) in ps.iter().enumerate() {
                    // A part no name takes is not read.
                    if matches!(p.kind, PatKind::Wildcard)
                        || self.bind_lazy_part(p, (place, ty, i), register)
                    {
                        continue;
                    }
                    let fp = self.field_place(place, ty, i as u32);
                    self.bind_pat(p, &fp, tys[i], register);
                }
                self.part_written = outer;
            }
            PatKind::Array { elems, rest } => {
                let elem = self.elem_ty(ty);
                let place = &self.content(place, ty);
                // A destructuring `let` is not tested first: an array shorter than the pattern
                // panics like indexing its first missing element (`xs[2]`), or gives an
                // `undefined` as that does.
                let undefined = rest.is_none() && self.undefined_past_end(ty);
                if let Some(last) = elems.len().checked_sub(1).filter(|_| !undefined) {
                    self.elem_place_checked(place, ty, cint(last as i128, Ty::U64), Ty::U64);
                }
                // An element may always be replaced or removed.
                let outer = std::mem::replace(&mut self.part_written, true);
                for (i, p) in elems.iter().enumerate() {
                    let i = cint(i as i128, Ty::U64);
                    let ep = match undefined {
                        true => self.elem_or_undefined(place, ty, i, Ty::U64),
                        false => self.elem_place(place, i, elem),
                    };
                    self.bind_pat(p, &ep, elem, register);
                }
                self.part_written = outer;
                if let Some(r) = rest {
                    self.bind_rest(*r, place, ty, elems.len());
                }
            }
            PatKind::Some(p) => {
                let (payload, inner) = self.some_part(p, place, ty);
                self.bind_pat(p, &payload, inner, register);
            }
            PatKind::Or(alts) => {
                if alts.iter().any(binds_anything) {
                    ice("bindings inside or-patterns are not supported");
                }
            }
            PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
        }
    }

    /// Bind the pattern of a declaration or a loop variable ([`bind_pat`](Self::bind_pat)), whose
    /// bindings by reference take shares as `how` says; `written`: some code writes the place;
    /// `stores`: [`stores_while_bound`](Self::stores_while_bound).
    pub(super) fn bind_declared(
        &mut self,
        (pat, how, written): (&Pat, RefBinds, bool),
        stores: Option<Rc<Stores>>,
        place: &Place,
        ty: TyId,
        register: bool,
    ) {
        let how = std::mem::replace(&mut self.ref_binds, how);
        let written = std::mem::replace(&mut self.part_written, written);
        let stores = std::mem::replace(&mut self.part_stores, stores);
        self.bind_pat(pat, place, ty, register);
        self.part_stores = stores;
        self.ref_binds = how;
        self.part_written = written;
    }

    /// May field `index` of a `ty` on the way to a part be written while its name lives?
    fn step_written(&mut self, ty: TyId, index: u32) -> bool {
        if self.ref_binds != RefBinds::Proven || self.part_written {
            return false;
        }
        let stores = self.part_stores.clone();
        self.cx.field_rewritten(ty, index) && self.cx.stores_may_write(stores.as_deref(), ty, index)
    }

    /// For a pattern that binds parts by reference: what `body`, where its names live, writes
    /// (`None`: the rest of the function).
    pub(super) fn stores_while_bound(
        &mut self,
        pat: &Pat,
        body: Option<&hir::Block>,
    ) -> Option<Rc<Stores>> {
        if matches!(pat.kind, PatKind::Binding(..)) || !binds_by_ref(pat) {
            return None;
        }
        match body {
            Some(b) => {
                let targs = self.targs.clone();
                self.cx.stores_of_block(b, &targs)
            }
            None => self.instance.and_then(|f| self.cx.stores_of(f)),
        }
    }

    /// May the part a binding by reference `id` refers to be replaced or released while it lives?
    fn may_lose_part(&mut self, id: hir::LocalId) -> bool {
        // Nothing replaces what a cursor name refers to (sema `cursor_lets`); a module variable
        // outlives the block that says so.
        let stays = self.info[id.0 as usize].cursor.is_some()
            && !self.init_local(id)
            && self.scope_runs_no_trap(id);
        match self.ref_binds {
            RefBinds::Stay => false,
            RefBinds::Share => true,
            RefBinds::Proven => self.part_written && !stays,
        }
    }

    /// `owns`: the binding becomes owned by the current scope now; `moving`: it takes the part
    /// out of the matched value (a share inside a counted value, `bind_pat`).
    fn bind_local(&mut self, id: hir::LocalId, owns: bool, moving: bool, place: &Place) {
        let info = &self.info[id.0 as usize];
        let Some(l) = info.vir else { return };
        // A second name for the part (`const [p] = pairs`): a tuple in it is one tuple. A binding
        // by reference names the part itself, unless the part is in a copy of the value
        // destructured (matching.rs `let_pat`, which records nothing for the copy).
        let ty = info.ty;
        if !info.indirect || self.binds_copy {
            self.cx.note_tuple_copy(ty);
        }
        if self.info[id.0 as usize].indirect {
            let a = self.addr(place.clone());
            self.assign(Place::local(l), Rvalue::Use(a));
            return;
        }
        let v = match moving && self.share_binds {
            true => self.share_value(Operand::Copy(place.clone()), ty),
            false => Operand::Copy(place.clone()),
        };
        self.assign(Place::local(l), Rvalue::Use(v));
        if owns && self.info[id.0 as usize].droppable {
            self.mark_init(id);
            self.register_local_drop(id);
        }
    }

    /// A binding that is a shared cell (`LocalDef::boxed`: a closure assigns it): a new cell,
    /// every time the pattern binds (each iteration of a loop has its own variable, as in JS),
    /// holding the matched part. A moving binding moves the part into the cell (a share inside a
    /// counted value); any other takes a share of it. The current scope owns the cell, except
    /// for a moving binding that is not owned yet (a `match` arm owns its moved bindings later,
    /// `own_bindings`).
    fn bind_cell(&mut self, id: hir::LocalId, moving: bool, register: bool, place: &Place) {
        let ty = self.info[id.0 as usize].ty;
        if self.info[id.0 as usize].vir.is_none() {
            return;
        }
        let v = match moving && !self.share_binds {
            true => Operand::Copy(place.clone()),
            false => self.share_value(Operand::Copy(place.clone()), ty),
        };
        let vt = self.cx.ty(ty);
        let v = Operand::Copy(Place::local(self.copy_to_temp(v, vt)));
        self.new_cell(id);
        let p = self.local_place(id);
        self.store(p, v);
        if register || !moving {
            self.mark_init(id);
            self.register_local_drop(id);
        }
    }

    /// Does local `id`, a copy as sema has it, own a reference: is there a counted tuple in it?
    fn owns_copy(&self, id: hir::LocalId) -> bool {
        let info = &self.info[id.0 as usize];
        info.vir.is_some() && !info.indirect && info.droppable
    }

    /// The variable of a `for…of` that is a whole element, a tuple, which stays where it is or
    /// which the loop holds for the iteration: the variable holds no share of its own, unless it
    /// is given another value, which it releases. One of a loop in an initializer outside every
    /// body (`[...xs, ...ys]` at the top level of an imported module) is declared only when it is
    /// bound (`bind_parts`), and holds a share.
    pub(super) fn lend_element(&mut self, binding: &Pat) {
        if let PatKind::Binding(id, UseMode::Copy) = binding.kind {
            if self.init_local(id) {
                return;
            }
            let info = &mut self.info[id.0 as usize];
            info.droppable &= info.cell || info.assigned;
        }
    }

    /// A binding that copies a part with a counted tuple in it: a share of the part, owned by the
    /// current scope.
    fn bind_copy(&mut self, id: hir::LocalId, place: &Place) {
        let info = &self.info[id.0 as usize];
        let (Some(l), ty) = (info.vir, info.ty) else {
            return;
        };
        let v = self.share_value(Operand::Copy(place.clone()), ty);
        self.assign(Place::local(l), Rvalue::Use(v));
        self.mark_init(id);
        self.register_local_drop(id);
    }

    /// A binding by reference into a place others may replace while it lives (`ref_binds`):
    /// it refers to a share of the value, owned by the current scope (semantics stage 2). An
    /// indirect binding (a value stored inline, bound by reference) points to that share. A
    /// share copies the parts that can be changed in place, so those types are counted first
    /// (`Cx::note_identity_borrow`, as `stable_borrow` does): the share is then the same
    /// object, and writes through the binding reach the original.
    fn bind_share(&mut self, id: hir::LocalId, place: &Place) {
        let info = &self.info[id.0 as usize];
        let (Some(l), ty) = (info.vir, info.ty) else {
            return;
        };
        let indirect = info.indirect;
        for p in self.cx.in_place_parts(ty) {
            self.cx.note_identity_borrow(p);
        }
        let s = self.share_value(Operand::Copy(place.clone()), ty);
        let vt = self.cx.ty(ty);
        let t = Place::local(self.copy_to_temp(s, vt));
        self.own_place(t.clone(), ty);
        if indirect {
            return self.bind_local(id, false, false, &t);
        }
        self.assign(Place::local(l), Rvalue::Use(Operand::Copy(t)));
    }

    /// `[a, b, ...rest]`: `rest` gets a new array of the remaining elements (shared, like JS).
    fn bind_rest(&mut self, r: hir::LocalId, place: &Place, ty: TyId, skip: usize) {
        if self.init_local(r) {
            self.declare_init_binding(r, ty, false);
        }
        let Some(l) = self.info[r.0 as usize].vir else {
            return;
        };
        let elem = self.elem_ty(ty);
        // The rest array holds copies of the elements (`const [...rest] = pairs`).
        self.cx.note_tuple_copy(elem);
        let len = Operand::Copy(proj(place, Proj::Field(1)));
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, len.clone(), cint(skip as i128, Ty::U64)),
        );
        let fresh = self.inline_array_with_len(n.clone(), elem);
        let fp = Place::local(fresh);
        self.copy_elems(place, cint(skip as i128, Ty::U64), &fp, n, elem, true);
        let v = self.box_value(Operand::Copy(fp), ty);
        if self.info[r.0 as usize].cell {
            self.new_cell(r);
            let p = self.local_place(r);
            self.store(p, v);
        } else {
            self.assign(Place::local(l), Rvalue::Use(v));
        }
        if self.info[r.0 as usize].droppable {
            self.mark_init(r);
            self.register_local_drop(r);
        }
    }

    /// Bind the payload of the union at `place`, which holds the variant at `at`.
    fn bind_variant(
        &mut self,
        at: VariantAt,
        args: &[Pat],
        place: &Place,
        ty: TyId,
        register: bool,
    ) {
        match at {
            VariantAt::Index(v) => {
                for (k, p) in args.iter().enumerate() {
                    let (sp, st) = self.variant_part(place, ty, v, k);
                    self.bind_pat(p, &sp, st, register);
                }
            }
            VariantAt::Whole => self.bind_pat(&args[0], place, ty, register),
            VariantAt::Nothing | VariantAt::Never => {
                // A `void` has no place to read, and no value is a `never`.
                let nothing = self.sub(args[0].ty);
                self.bind_pat(&args[0], place, nothing, register)
            }
            VariantAt::Present(i) => {
                let (payload, inner) = self.present_part(place, ty);
                self.bind_variant(VariantAt::in_payload(i), args, &payload, inner, register)
            }
        }
    }

    /// Drop the parts of the owned value at `place` that `pat` did not move out.
    pub(super) fn drop_rest(&mut self, place: Place, ty: TyId, pat: &Pat) {
        // Bindings out of a counted value are shares (`bind_pat`): it is released whole.
        let inside = self.cx.counted(ty) && !matches!(pat.kind, PatKind::Binding(..));
        if !has_moves(pat) || inside {
            self.drop_glue(place, ty);
            return;
        }
        match &pat.kind {
            PatKind::Binding(..) => {}
            PatKind::Variant { variant, args, .. } => match self.variant_at(pat.ty, *variant, ty) {
                VariantAt::Index(v) => {
                    for (k, p) in args.iter().enumerate() {
                        let (sp, st) = self.variant_part(&place, ty, v, k);
                        self.drop_rest(sp, st, p);
                    }
                }
                VariantAt::Whole => self.drop_rest(place, ty, &args[0]),
                VariantAt::Nothing | VariantAt::Never => {}
                VariantAt::Present(i) => {
                    let (payload, inner) = self.present_part(&place, ty);
                    match i {
                        Some(v) => {
                            let (sp, st) = self.variant_part(&payload, inner, v, 0);
                            self.drop_rest(sp, st, &args[0]);
                        }
                        None => self.drop_rest(payload, inner, &args[0]),
                    }
                }
            },
            PatKind::Adt { fields } => self.drop_rest_fields(place, ty, fields),
            PatKind::Tuple(ps) => {
                let TyKind::Tuple(tys) = self.cx.kind(ty) else {
                    ice("tuple pattern")
                };
                for (i, p) in ps.iter().enumerate() {
                    let fp = self.field_place(&place, ty, i as u32);
                    self.drop_rest(fp, tys[i], p);
                }
            }
            PatKind::Some(p) => {
                let (payload, inner) = self.some_part(p, &place, ty);
                self.drop_rest(payload, inner, p);
            }
            PatKind::Array { elems, .. } => self.drop_rest_array(place, ty, elems),
            _ => ice("moves inside or-patterns are not supported"),
        }
    }

    /// [`Self::drop_rest`] of an object pattern, or of a field moved out of a struct, class or
    /// tuple (`moved_field_pat`: a tuple's elements are its fields).
    fn drop_rest_fields(&mut self, place: Place, ty: TyId, fields: &[(u32, Pat)]) {
        let tys = match self.cx.kind(ty) {
            TyKind::Tuple(tys) => tys,
            _ => self.cx.adt_field_tys(ty),
        };
        for (i, fty) in tys.into_iter().enumerate() {
            let fp = self.field_place(&place, ty, i as u32);
            match fields.iter().find(|(j, _)| *j as usize == i) {
                Some((_, p)) => self.drop_rest(fp, fty, p),
                None => self.drop_glue(fp, fty),
            }
        }
        self.drop_extras(&place, ty);
        if self.cx.is_class(ty) {
            self.object_free(Operand::Copy(place), ty);
        }
    }

    fn drop_rest_array(&mut self, place: Place, ty: TyId, elems: &[Pat]) {
        let elem = self.elem_ty(ty);
        for (i, p) in elems.iter().enumerate() {
            let ep = self.elem_place(&place, cint(i as i128, Ty::U64), elem);
            self.drop_rest(ep, elem, p);
        }
        if self.cx.needs_drop(elem) {
            let k = self.temp(Ty::U64);
            self.assign(
                Place::local(k),
                Rvalue::Use(cint(elems.len() as i128, Ty::U64)),
            );
            let len = Operand::Copy(proj(&place, Proj::Field(1)));
            self.count_loop(k, len, |lw, k| {
                let ep = lw.elem_place(&place, k, elem);
                lw.drop_glue(ep, elem);
            });
        }
        self.free_buffer(&place, elem);
    }
}

fn binds_anything(p: &Pat) -> bool {
    match &p.kind {
        PatKind::Binding(..) => true,
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().any(binds_anything)
        }
        PatKind::Adt { fields } => fields.iter().any(|(_, q)| binds_anything(q)),
        PatKind::Array { elems, rest } => rest.is_some() || elems.iter().any(binds_anything),
        PatKind::Some(q) => binds_anything(q),
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => false,
    }
}

impl FnLower<'_, '_> {
    /// Where variant `variant` of the HIR union type `hir_ty` lives in its canonical type `ty`
    /// in this instance (`Cx::union_variant`).
    pub(super) fn variant_at(&mut self, hir_ty: TyId, variant: u32, ty: TyId) -> VariantAt {
        let targs = std::mem::take(&mut self.targs);
        let at = self.cx.union_variant(hir_ty, &targs, variant, ty);
        self.targs = targs;
        at
    }

    /// The payload place and type a `Some(p)` pattern matches in the option at `place` (of
    /// type `ty`). When `p`'s type is the option itself (a generic `U | null` at a nullable `U`,
    /// `TyTable::intern`), that is the whole value.
    fn some_part(&mut self, p: &Pat, place: &Place, ty: TyId) -> (Place, TyId) {
        if self.sub(p.ty) == ty {
            return (place.clone(), ty);
        }
        let TyKind::Option(inner, _) = self.cx.kind(ty) else {
            ice("Some pattern")
        };
        (self.some_payload(place, ty), inner)
    }
}
