//! The member slots of the `any` descriptor, per concrete type (any_member.rs has the slot
//! table and the statuses): fields, getters and methods of struct / class / object types by
//! name (`Program::dyn_members`), `length` and elements of arrays, `length` of strings, and
//! calls of function values. A class object seen through a base class's table is handed to
//! its own class's glue (its class id), so subclass members are found too. An unsafe member
//! (`DynMemberKind::Unsafe`) is never called: its name is a `TypeError` naming it.

use velt_sema::hir::{self, DefId, DynMember, DynMemberKind, Nothing, TyId, TyKind};

use super::any_member::{SLOT_APPLY, ST_CLASS_CALL, ST_NOT_FN, ST_OK, ST_UNSUPPORTED};
use super::any_proxy::ProxyKey;
use super::glue::Glue;
use super::operand::proj;
use super::{cint, FnLower, Work};
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

pub(super) use velt_sema::js_protos::OBJECT_PROTO;

impl FnLower<'_, '_> {
    pub(super) fn ret_status(&mut self, s: i128) {
        self.terminate(Terminator::Return(cint(s, Ty::U8)));
    }

    /// Does the string at address `key` equal `name`?
    pub(super) fn key_is(&mut self, key: vir::Local, name: &str) -> Operand {
        let lit = self.str_lit(name);
        let la = self.operand_addr(lit, Ty::Agg(STR_AGG));
        self.str_eq(Operand::Copy(Place::local(key)), la)
    }

    /// Branch on `key == name`: the current block becomes the matching one; returns the block
    /// to continue in when it does not match.
    pub(super) fn on_key(&mut self, key: vir::Local, name: &str) -> vir::BlockId {
        let m = self.key_is(key, name);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(m, yes, no);
        self.switch_to(yes);
        no
    }

    /// A struct / class / object type (not an enum or union).
    pub(super) fn plain_adt(&self, ty: TyId) -> Option<(DefId, Vec<TyId>)> {
        match self.cx.kind(ty) {
            TyKind::Adt(d, args) if matches!(self.cx.hir.def(d), hir::Def::Adt(_)) => {
                Some((d, args))
            }
            _ => None,
        }
    }

    /// For a class whose objects may be of a subclass: return the result of glue `g` of the
    /// object's own class (a generic subclass: `ST_UNSUPPORTED`). Continues in the block for
    /// an object of `d` itself.
    pub(super) fn any_subclass_dispatch(
        &mut self,
        g: Glue,
        ty: TyId,
        d: DefId,
        params: &[vir::Local],
    ) {
        self.any_subclass_dispatch_as(g, ty, d, params, (Ty::U8, ST_UNSUPPORTED));
    }

    /// [`any_subclass_dispatch`](Self::any_subclass_dispatch) of a glue whose result has VIR
    /// type `ret`, answering `unsupported` for an object of a generic subclass.
    pub(super) fn any_subclass_dispatch_as(
        &mut self,
        g: Glue,
        ty: TyId,
        d: DefId,
        params: &[vir::Local],
        (ret, unsupported): (Ty, i128),
    ) {
        if !self.cx.is_class(ty) || !self.cx.has_header(d) {
            return;
        }
        if !self.cx.has_subclasses(d) {
            return;
        }
        let mut subs = vec![];
        for i in 0..self.cx.hir.defs.len() {
            let s = DefId(i as u32);
            if let hir::Def::Adt(a) = self.cx.hir.def(s) {
                // A `declare c type` has no class id and no subclasses (#4125).
                if a.kind == hir::AdtKind::Class && !a.c_type && self.cx.extends(s, d) {
                    let generics = a.generics;
                    subs.push((self.cx.class_id(s), s, generics));
                }
            }
        }
        let vt = self.obj_vtable(Operand::Copy(Place::local(params[0])), ty);
        let id = self.vtable_class_id(vt);
        let own = self.new_block();
        let blocks: Vec<_> = subs.iter().map(|_| self.new_block()).collect();
        let cases = subs
            .iter()
            .zip(&blocks)
            .map(|((cid, _, _), b)| (*cid as i128, *b))
            .collect();
        // `own` is reached by the class id of `d` itself (the cases list the subclasses only).
        self.terminate(Terminator::Switch {
            value: id,
            cases,
            default: own,
        });
        for ((_, s, generics), b) in subs.into_iter().zip(blocks) {
            self.switch_to(b);
            if generics != 0 {
                self.terminate(Terminator::Return(cint(unsupported, ret)));
                continue;
            }
            let sty = self.cx.intern(TyKind::Adt(s, vec![]));
            let f = self.cx.func(Work::Glue(g, sty));
            let out = Place::local(self.temp(ret));
            let args = params
                .iter()
                .map(|&p| Operand::Copy(Place::local(p)))
                .collect();
            self.call(Callee::Func(f), args, Some(out.clone()), false);
            self.terminate(Terminator::Return(Operand::Copy(out)));
        }
        self.switch_to(own);
    }

    /// Stop on the unsafe member `name` (`DynMemberKind::Unsafe`): no `unsafe` block can be around
    /// a dynamic access.
    pub(super) fn any_unsafe_member(&mut self, name: &str) {
        self.panic_msg(&format!(
            "TypeError: '{name}' is unsafe, so it can't be reached through `any`: use it on its class, in an `unsafe` block"
        ));
        self.terminate(Terminator::Unreachable);
    }

    /// The members of `d` by name (`Program::dyn_members`).
    pub(super) fn dyn_members_of(&self, d: DefId) -> Vec<DynMember> {
        self.cx
            .hir
            .dyn_members
            .as_ref()
            .and_then(|m| m.get(&d).cloned())
            .unwrap_or_default()
    }

    /// The members of `d` a call through `any` may reach: `dyn_members_of`, or, in a program
    /// that has no members by name (`Program::dyn_members` is `None`: only std's hook modules
    /// use members of an `any`), std class `d`'s methods under std's own symbol keys that such a
    /// call names (`std/lang/hooks/any_walk.velt`'s `[MAP_CURSOR]()` of a `Map`'s iterator). No
    /// program can name those keys (std-layout.md §10b), and the methods are live with their class.
    fn call_members_of(&mut self, d: DefId) -> Vec<DynMember> {
        if self.cx.hir.dyn_members.is_some() {
            return self.dyn_members_of(d);
        }
        let (class, generics) = {
            let a = self.cx.adt_def(d);
            (a.name.clone(), a.generics)
        };
        if !velt_common::std_modules::is_std(&class) {
            return vec![];
        }
        let keys: Vec<String> = (self.cx.boxing.any_call_keys.iter())
            .filter(|k| k.starts_with('\u{FFFF}'))
            .cloned()
            .collect();
        let args: Vec<TyId> = (0..generics)
            .map(|k| self.cx.intern(TyKind::Param(k)))
            .collect();
        let owner = self.cx.intern(TyKind::Adt(d, args));
        let mut out = vec![];
        for key in keys {
            let full = format!("{class}.{key}");
            let found = self.cx.hir.defs.iter().position(|f| match f {
                hir::Def::Fn(f) => f.name == full && f.self_ty.is_some(),
                _ => false,
            });
            if let Some(i) = found {
                out.push(DynMember {
                    name: key,
                    kind: DynMemberKind::Method,
                    def: DefId(i as u32),
                    owner,
                    rest: false,
                });
            }
        }
        out
    }

    /// Call the function value at `fp` (type `fty`) with the arguments; box the result into
    /// `out` and return the status. `field`: `fp` is a field, which the function may replace
    /// while it runs (`this.f = …`): it runs on a share of the value, dropped after the call.
    pub(super) fn any_apply_value(
        &mut self,
        fp: &Place,
        fty: TyId,
        field: bool,
        argv: vir::Local,
        argc: vir::Local,
        out: &Place,
    ) {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.kind(fty)
        else {
            self.any_drop_args(argv, 0, argc);
            return self.ret_status(ST_UNSUPPORTED);
        };
        // A function returning a promise is called from its apply slot only in a program that
        // calls a value held as `any` (`Boxing::any_applies`); a field's is called by name.
        let promise = matches!(self.cx.kind(ret), TyKind::Promise(..));
        // A function that never returns (`() => { throw e; }`) has no result to box.
        let never = matches!(self.cx.kind(ret), TyKind::Never);
        let unboxable = !never && !self.cx.any_boxable(ret);
        if unboxable || (promise && !field && !self.cx.boxing.any_applies) {
            self.any_drop_args(argv, 0, argc);
            return self.ret_status(ST_UNSUPPORTED);
        }
        // A class's object (velt/lang/hooks/class_object): called without `new`, Node's
        // `TypeError`, whose message it keeps (any_not_fn.rs `class_call_check`).
        if self.class_call_body(fp, fty, (argv, argc), out) {
            return;
        }
        // What the function throws leaves the slot with `ST_THREW` in a program whose calls
        // through `any` throw, and as uncaught in another (any_threw.rs).
        let throws = self.cx.error_ty(Some(throws));
        let slots = match (rest, params.split_last()) {
            // A rest parameter gets the arguments past the fixed ones, packed (`any_rest`).
            (true, Some((&last, fixed))) => {
                let mut slots = self.any_fixed_params(argv, argc, fixed);
                slots.push(self.any_rest_arg(argv, argc, fixed.len() as u64, last));
                slots
            }
            _ => self.any_params(argv, argc, &params),
        };
        let held = field.then(|| {
            let v = self.share_value(Operand::Copy(fp.clone()), fty);
            let vt = self.cx.ty(fty);
            Place::local(self.copy_to_temp(v, vt))
        });
        let fp = held.as_ref().unwrap_or(fp);
        let code = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(fp, Proj::Field(0)))),
        );
        let env = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(fp, Proj::Field(1)))),
        );
        let (mut av, mut pt) = (vec![env], vec![Ty::Ptr]);
        for (p, t) in &slots {
            match self.cx.ty(*t) {
                Ty::Unit => {}
                Ty::Agg(_) => {
                    av.push(self.addr(p.clone()));
                    pt.push(Ty::Ptr);
                }
                s => {
                    av.push(Operand::Copy(p.clone()));
                    pt.push(s);
                }
            }
        }
        let abi = self.cx.ret_abi(ret, throws);
        if abi.out.is_some() {
            pt.push(Ty::Ptr);
        }
        let callee = Callee::Ptr {
            target: code,
            params: pt,
            ret: abi.ret,
        };
        let v = match self.slot_catches(throws) {
            Some(e) => {
                let mut borrowed = slots;
                borrowed.extend(held.map(|h| (h, fty)));
                self.call_catching(e, out, borrowed, |s| s.finish_call(callee, av, ret, throws))
            }
            None => {
                self.push_scope(super::ScopeKind::Uncaught);
                let v = self.finish_call(callee, av, ret, throws);
                self.scopes.pop();
                for (p, t) in slots {
                    self.drop_glue(p, t);
                }
                if let Some(h) = held {
                    self.drop_glue(h, fty);
                }
                if let Operand::Copy(p) = &v {
                    self.take_temp(&p.clone());
                }
                v
            }
        };
        if never {
            if !self.dead() {
                self.terminate(Terminator::Unreachable);
            }
            return;
        }
        self.any_box_into(v, ret, out);
        self.ret_status(ST_OK);
    }

    /// The body of member glue `g` (module docs) for `ty`. The calls it makes register their
    /// results in a scope of their own; every one is moved into a box before returning.
    pub(super) fn any_member_glue(&mut self, g: Glue, args: &[vir::Local], ty: TyId) {
        self.push_scope(super::ScopeKind::Block);
        match (g, args) {
            (Glue::AnyGet, &[d, k, o]) => self.any_get_body(d, k, o, ty),
            (Glue::AnyIndex, &[d, i, o]) => self.any_index_body(d, i, o, ty),
            (Glue::AnyCall, &[d, k, v, c, o]) => self.any_call_body((d, k, v, c, o), ty),
            (Glue::AnyApply, &[d, v, c, o]) => self.any_apply_body((d, v, c, o), ty),
            _ => super::ice("member glue with the wrong parameters"),
        }
        self.scopes.pop();
    }

    fn any_get_body(&mut self, data: vir::Local, key: vir::Local, out: vir::Local, ty: TyId) {
        let outp = self.any_out(out);
        if self.is_proxy(ty) {
            return self.proxy_get_body(data, ProxyKey::Str(key), &outp, ty);
        }
        if self.prelude_record(ty).is_some() {
            return self.any_get_record(data, key, &outp, ty);
        }
        if self.fn_props(ty) {
            return self.fn_prop_get(data, key, &outp, ty);
        }
        if matches!(self.cx.kind(ty), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
            self.fn_own_get(data, key, &outp, ty);
        }
        if let Some((d, _)) = self.plain_adt(ty) {
            self.any_subclass_dispatch(Glue::AnyGet, ty, d, &[data, key, out]);
            if self.reflect_typed_array(d) {
                // `t["0"]`: an element (any_reflect_typed.rs).
                let max = super::any_get_builtin::TYPED_INDEX_MAX;
                self.index_key(key, &outp, max, |lw, idx, undef| {
                    lw.typed_element_into((data, ty, d), idx, &outp, undef)
                });
            }
            let vp = self.any_value_place(data, ty);
            let fields = self.member_fields(d);
            // An object literal's method using `this` (literal_method.rs).
            let this_methods = self.this_methods(d, &fields);
            for (i, name) in fields.iter().enumerate() {
                if name.starts_with('#') {
                    continue;
                }
                let next = self.on_key(key, name);
                let fty = self.cx.member_ty(ty, i as u32);
                if this_methods.contains(name)
                    && self.literal_method_into((data, ty), (i as u32, fty), &outp)
                {
                    self.ret_status(ST_OK);
                    self.switch_to(next);
                    continue;
                }
                if name == "message" && self.error_message_hooked(ty) {
                    self.any_get_error_message(&vp, &outp);
                    self.ret_status(ST_OK);
                    self.switch_to(next);
                    continue;
                }
                let f = &self.cx.adt_def(d).fields[i];
                // A left-out optional field `q?: T` is JavaScript's `undefined` (its type's own
                // nothing, whether absent or present).
                let optional = f.optional;
                let anon = self.cx.adt_def(d).kind == hir::AdtKind::Anon;
                if let Some((cell, value)) = self.cx.cell_field(ty, i as u32) {
                    let fp = self.field_place(&vp, ty, i as u32);
                    self.any_get_cell(&fp, (fty, cell, value), &outp);
                } else if anon && matches!(self.cx.kind(fty), TyKind::Unit) {
                    self.void_field_panic(name);
                    self.ret_status(ST_UNSUPPORTED);
                } else if self.cx.any_boxable(fty) {
                    let fp = self.field_place(&vp, ty, i as u32);
                    // A field a constructor let escape unset reads `undefined` (unset_reads.rs).
                    self.when_unset(&fp, ty, i as u32, |lw| {
                        lw.any_nothing_into(velt_sema::hir::Nothing::Undefined, &outp);
                        lw.ret_status(ST_OK);
                    });
                    let v = match self.cx.weak_field(ty, i as u32) {
                        Some(_) => self.weak_value(fp, fty), // the target (weak_fields.rs)
                        None => self.share_value(Operand::Copy(fp), fty),
                    };
                    self.any_box_with(v, fty, &outp, optional);
                    self.ret_status(ST_OK);
                } else if self.union_like(fty) {
                    // A literal, union or interface field (`kind: "ok"`): the value it holds.
                    let fp = self.field_place(&vp, ty, i as u32);
                    // An interface field a constructor let escape unset reads `undefined`.
                    self.when_unset(&fp, ty, i as u32, |lw| {
                        lw.any_nothing_into(velt_sema::hir::Nothing::Undefined, &outp);
                        lw.ret_status(ST_OK);
                    });
                    let v = self.share_value(Operand::Copy(fp), fty);
                    let any = self.cx.any_ty();
                    self.any_into(v, fty, any, &outp);
                    self.ret_status(ST_OK);
                } else {
                    self.ret_status(ST_UNSUPPORTED);
                }
                self.switch_to(next);
            }
            for m in self.dyn_members_of(d) {
                if m.kind.is_setter() || fields.contains(&m.name) {
                    continue;
                }
                let next = self.on_key(key, &m.name);
                if m.kind == DynMemberKind::Unsafe {
                    self.any_unsafe_member(&m.name);
                    self.switch_to(next);
                    continue;
                }
                let throwing = m.kind == DynMemberKind::Getter;
                match (m.kind, self.ready_with(ty, &m, throwing)) {
                    (DynMemberKind::Getter, Some(r)) => {
                        let this = self.any_this(data, ty);
                        self.any_invoke(&r, this, vec![], &outp);
                        self.ret_status(ST_OK);
                    }
                    // A method read as a value: in a program with proxies, the unbound method
                    // (proxy_method.rs); a bound function comes later.
                    (DynMemberKind::Method, Some(r)) if self.method_value_into(&r, &outp) => {
                        self.ret_status(ST_OK);
                    }
                    _ => self.ret_status(ST_UNSUPPORTED),
                }
                self.switch_to(next);
            }
            // `Array.prototype`'s methods (any_array_proto.rs).
            self.array_prototype_member(data, key, &outp, ty);
            // A key the object has that its type lacks (extra_keys.rs).
            self.extras_get((data, key), &outp, ty);
            // A property `defineProperty` added (any_added_props.rs).
            if self.added_props() {
                self.added_get(data, key, &outp);
            }
            return self.any_get_fallback(key, &outp);
        }
        match self.cx.kind(ty) {
            TyKind::Tuple(es) => self.any_tuple_get(key, &outp, es.len()),
            TyKind::Array(_) | TyKind::Str => {
                self.array_index_key(data, key, &outp, ty);
                let next = self.on_key(key, "length");
                let vp = self.any_value_place(data, ty);
                let n = match self.cx.kind(ty) {
                    TyKind::Str => self.str_len(Operand::Copy(vp)),
                    _ => {
                        let arr = self.content(&vp, ty);
                        Operand::Copy(proj(&arr, Proj::Field(1)))
                    }
                };
                let f = self.rvalue_temp(Ty::F64, Rvalue::Cast(n, Ty::F64));
                let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
                self.any_box_into(f, f64_, &outp);
                self.ret_status(ST_OK);
                self.switch_to(next);
                self.builtin_get_rest(key, &outp, ty);
            }
            _ if self.builtin_get_rest(key, &outp, ty) => {}
            _ => {
                self.program_symbol_undefined(key, &outp);
                self.ret_status(ST_UNSUPPORTED);
            }
        }
    }

    /// A key naming a symbol the program made (U+FFFF first, `symbols.rs` in sema) on a value
    /// without fields (a string, number, boolean, array, function, ...): no such property, so
    /// `undefined`, as Node reads a brand from a primitive. Continues in the block for another
    /// key.
    pub(super) fn program_symbol_undefined(&mut self, key: vir::Local, out: &Place) {
        // U+FFFF is `EF BF BF`.
        let lead = self.str_lead_bytes(&Operand::Copy(Place::local(key)), 3);
        let m = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, lead, cint(0xef_bf_bf, Ty::I64)),
        );
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(m, yes, no);
        self.switch_to(yes);
        self.any_nothing_into(Nothing::Undefined, out);
        self.ret_status(ST_OK);
        self.switch_to(no);
    }

    /// A key the fixed shape does not have: `undefined`, unless every object has it.
    fn any_get_fallback(&mut self, key: vir::Local, out: &Place) {
        for name in OBJECT_PROTO {
            let next = self.on_key(key, name);
            self.ret_status(ST_UNSUPPORTED);
            self.switch_to(next);
        }
        self.any_nothing_into(Nothing::Undefined, out);
        self.ret_status(ST_OK);
    }

    fn any_index_body(&mut self, data: vir::Local, i: vir::Local, out: vir::Local, ty: TyId) {
        let outp = self.any_out(out);
        if self.is_proxy(ty) {
            return self.proxy_get_body(data, ProxyKey::Num(i), &outp, ty);
        }
        match self.cx.kind(ty) {
            TyKind::Array(elem) => {
                let vp = self.any_value_place(data, ty);
                let arr = self.content(&vp, ty);
                let iv = Operand::Copy(Place::local(i));
                let idx = self.rvalue_temp(Ty::U64, Rvalue::Cast(iv.clone(), Ty::U64));
                let back = self.rvalue_temp(Ty::F64, Rvalue::Cast(idx.clone(), Ty::F64));
                let whole = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, back, iv));
                let len = Operand::Copy(proj(&arr, Proj::Field(1)));
                let inside =
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, idx.clone(), len));
                let (w, yes, no) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(whole, w, no);
                self.switch_to(w);
                self.branch(inside, yes, no);
                self.switch_to(yes);
                if self.cx.any_boxable(elem) {
                    let ep = self.elem_place(&arr, idx, elem);
                    let v = self.share_value(Operand::Copy(ep), elem);
                    self.any_box_into(v, elem, &outp);
                    self.ret_status(ST_OK);
                } else if self.union_like(elem) {
                    // A union element (`[1, "two"]` as `any`): the member it holds.
                    let ep = self.elem_place(&arr, idx, elem);
                    let v = self.share_value(Operand::Copy(ep), elem);
                    let any = self.cx.any_ty();
                    self.any_into(v, elem, any, &outp);
                    self.ret_status(ST_OK);
                } else {
                    self.ret_status(ST_UNSUPPORTED);
                }
                self.switch_to(no);
                self.any_nothing_into(Nothing::Undefined, &outp);
                self.ret_status(ST_OK);
            }
            TyKind::Tuple(es) => self.any_tuple_index(data, i, &outp, ty, &es),
            TyKind::Adt(..) if self.is_regexp_match(ty) => self.any_index_match(data, i, &outp, ty),
            TyKind::Adt(d, _) if self.reflect_typed_array(d) => {
                self.any_index_typed((data, i), &outp, ty, d)
            }
            // An `ArrayBufferView` (`BufferView`): read by the object's own class's glue.
            TyKind::Adt(d, _) if self.typed_array_base(d) => {
                self.any_subclass_dispatch(Glue::AnyIndex, ty, d, &[data, i, out]);
                self.any_nothing_into(Nothing::Undefined, &outp);
                self.ret_status(ST_OK);
            }
            // A record's key "0" (later); no field of a fixed shape is named by a number.
            TyKind::Adt(..) if self.prelude_record(ty).is_some() => self.ret_status(ST_UNSUPPORTED),
            TyKind::Adt(..) if self.plain_adt(ty).is_some() => {
                self.any_nothing_into(Nothing::Undefined, &outp);
                self.ret_status(ST_OK);
            }
            _ => self.ret_status(ST_UNSUPPORTED),
        }
    }

    fn any_call_body(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        if self.is_proxy(ty) {
            return self.proxy_call_body((data, key, argv, argc, out), ty);
        }
        if self.fn_props(ty) {
            self.fn_prop_call((data, key, argv, argc, out), ty);
        }
        if let Some(r) = self.builtin_receiver(ty) {
            return self.any_builtin_call(r, (data, key, argv, argc, out), ty);
        }
        self.this_fn_call_keys((data, key, argv, argc, out), ty);
        if self.prelude_record(ty).is_some() {
            // std's methods of a record (std/lang/record/reflect.velt: what
            // `Reflect` does to a record's symbol keys); a record's function values come later.
            return self.any_record_call((data, key, argv, argc, out), ty);
        }
        let outp = self.any_out(out);
        // A record's function values (later).
        let adt = self
            .plain_adt(ty)
            .filter(|_| self.prelude_record(ty).is_none());
        let Some((d, _)) = adt else {
            self.any_drop_args(argv, 0, argc);
            return self.ret_status(ST_UNSUPPORTED);
        };
        self.any_subclass_dispatch(Glue::AnyCall, ty, d, &[data, key, argv, argc, out]);
        self.any_class_call((data, key, argv, argc), (ty, d), &outp);
        let vp = self.any_value_place(data, ty);
        let fields = self.member_fields(d);
        // An object literal's method using `this` is a function in its field that takes the
        // object first: called through the slot method below, which passes it (#3773).
        let this_methods = self.this_methods(d, &fields);
        // A name the program never calls through `any` can't be the key here, and a member that
        // has no such call brings no code in (`Cx::any_called`).
        for (i, name) in fields.iter().enumerate() {
            if name.starts_with('#') || !self.cx.any_called(name) || this_methods.contains(name) {
                continue;
            }
            let next = self.on_key(key, name);
            let fty = self.cx.member_ty(ty, i as u32);
            if matches!(self.cx.kind(fty), TyKind::FnPtr { .. }) {
                let fp = self.field_place(&vp, ty, i as u32);
                // A function field a constructor let escape unset is `undefined`: not a
                // function, as Node says (unset_reads.rs).
                self.when_unset(&fp, ty, i as u32, |lw| {
                    lw.any_drop_args(argv, 0, argc);
                    lw.ret_status(ST_NOT_FN);
                });
                // A hidden arrow or wrapper in the field takes every argument, as through the
                // apply slot (`any_apply_rest`, #4681).
                self.any_apply_rest(&fp, fty, true, (argv, argc), &outp);
                self.any_apply_value(&fp, fty, true, argv, argc, &outp);
            } else if self.cx.is_dynamic(fty) {
                // An `any` field (`f: any`, holding a function or not): called through its own
                // apply slot, on a share that keeps it alive while it runs (it may replace the
                // field). The slot owns the arguments and writes `*out`.
                let fp = self.field_place(&vp, ty, i as u32);
                // An `object` / `Function` field a constructor let escape unset is `undefined`.
                self.when_unset(&fp, ty, i as u32, |lw| {
                    lw.any_drop_args(argv, 0, argc);
                    lw.ret_status(ST_NOT_FN);
                });
                let v = self.share_value(Operand::Copy(fp), fty);
                let vt = self.cx.ty(fty);
                let held = Place::local(self.copy_to_temp(v, vt));
                let (fd, fdesc) = self.any_parts(Operand::Copy(held.clone()), fty);
                self.this_fn_method_call((&held, fty, &fd, &fdesc), (data, argv, argc, out), ty);
                let a = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
                let a = vec![fd, a[0].clone(), a[1].clone(), a[2].clone()];
                let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
                let st = self.any_slot(fdesc, SLOT_APPLY, a, p);
                self.drop_glue(held, fty);
                self.terminate(Terminator::Return(st));
            } else {
                self.any_drop_args(argv, 0, argc);
                let st = if self.cx.any_boxable(fty) {
                    ST_NOT_FN
                } else {
                    ST_UNSUPPORTED
                };
                self.ret_status(st);
            }
            self.switch_to(next);
        }
        for m in self.call_members_of(d) {
            let field = fields.contains(&m.name) && !this_methods.contains(&m.name);
            if m.kind.is_setter() || field || !self.cx.any_called(&m.name) {
                continue;
            }
            let next = self.on_key(key, &m.name);
            if m.kind == DynMemberKind::Unsafe {
                self.any_unsafe_member(&m.name);
                self.switch_to(next);
                continue;
            }
            self.generator_return_value(&m.name, (ty, d), (data, argv, argc), &outp);
            self.generator_next_value(&m.name, (ty, d), (data, argv, argc), &outp);
            let throwing = m.kind == DynMemberKind::Method;
            match (m.kind, self.ready_with(ty, &m, throwing)) {
                (DynMemberKind::Method, Some(r)) => {
                    let f = self.cx.fn_def(r.def);
                    let params: Vec<TyId> = f.params[1..]
                        .iter()
                        .map(|p| p.ty)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .map(|t| self.cx.subst(t, &r.targs))
                        .collect();
                    let args = match (m.rest, params.split_last()) {
                        // A rest parameter gets the arguments past the fixed ones, packed
                        // (`any_rest`), as a function value's does.
                        (true, Some((&last, fixed))) => {
                            let mut args = self.any_fixed_params(argv, argc, fixed);
                            args.push(self.any_rest_arg(argv, argc, fixed.len() as u64, last));
                            args
                        }
                        _ => self.any_params(argv, argc, &params),
                    };
                    let this = self.any_this(data, ty);
                    match self.slot_catches(r.throws) {
                        Some(e) => {
                            let v = self.call_catching(e, &outp, vec![], |s| {
                                s.invoke_ready(&r, this, args)
                            });
                            self.any_box_result(v, &r, &outp);
                        }
                        None => self.any_invoke(&r, this, args, &outp),
                    }
                    self.ret_status(ST_OK);
                }
                _ => {
                    self.any_drop_args(argv, 0, argc);
                    self.ret_status(ST_UNSUPPORTED);
                }
            }
            self.switch_to(next);
        }
        // A key the object has that its type lacks (extra_keys.rs).
        self.extras_call((data, key, argv, argc, out), ty);
        // A property `defineProperty` added, before `Object.prototype`'s (any_added_props.rs).
        self.added_call((data, key, argv, argc, out), ty);
        for name in OBJECT_PROTO {
            if !self.cx.any_called(name) {
                continue;
            }
            let next = self.on_key(key, name);
            self.any_drop_args(argv, 0, argc);
            self.ret_status(ST_UNSUPPORTED);
            self.switch_to(next);
        }
        self.any_drop_args(argv, 0, argc);
        self.ret_status(ST_NOT_FN);
    }

    fn any_apply_body(
        &mut self,
        (data, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let outp = self.any_out(out);
        match self.cx.kind(ty) {
            TyKind::FnPtr { .. } => {
                let fp = self.any_value_place(data, ty);
                self.any_apply_rest(&fp, ty, false, (argv, argc), &outp);
                self.any_apply_value(&fp, ty, false, argv, argc, &outp);
            }
            TyKind::Closure(_) => {
                self.any_drop_args(argv, 0, argc);
                self.ret_status(ST_UNSUPPORTED);
            }
            // A proxy: of a function, its `apply` trap or its target (proxy_apply.rs).
            TyKind::Adt(..) if self.is_proxy(ty) => {
                let call = (argv, argc, out);
                self.proxy_apply_call(
                    (data, ty),
                    super::proxy_apply::ProxyThis::Undefined,
                    call,
                    None,
                )
            }
            // An array method (`Reflect.get(array, "push")`, `Array.prototype[k]`) called plainly
            // runs as a `ThisFn` does, with `undefined` as `this` (std/lang/proxy/array.velt).
            TyKind::Adt(..) if self.cx.is_this_fn(ty) || self.cx.is_array_method(ty) => {
                self.this_fn_apply_body((data, argv, argc, out), ty)
            }
            // A function with properties (sigx's `component(…)`, hir_encodings.md "Functions with
            // properties") calls the function in its first field, the hidden `#call`.
            TyKind::Adt(d, _)
                if self.cx.adt_def(d).kind != hir::AdtKind::Class
                    && self.member_fields(d).first().is_some_and(|f| f == "#call") =>
            {
                let fty = self.cx.member_ty(ty, 0);
                let vp = self.any_value_place(data, ty);
                let fp = self.field_place(&vp, ty, 0);
                self.any_apply_rest(&fp, fty, true, (argv, argc), &outp);
                self.any_apply_value(&fp, fty, true, argv, argc, &outp);
            }
            _ => {
                self.any_drop_args(argv, 0, argc);
                self.ret_status(ST_NOT_FN);
            }
        }
    }

    /// In the apply slot of the function value at `fp` (of type `fty`): when it is a class's
    /// object (`classObject` / `classObjectStatics`; not the `Number` kind's, which converts),
    /// the arguments dropped, its message (the closure's second capture) into `*out` and
    /// `ST_CLASS_CALL`. `false` for any other function.
    fn class_call_body(
        &mut self,
        fp: &Place,
        fty: TyId,
        (argv, argc): (vir::Local, vir::Local),
        out: &Place,
    ) -> bool {
        let Some(tag) = self.class_object_tag(fty) else {
            return false;
        };
        let hook = match self.cx.kind(tag) {
            TyKind::Bool => velt_common::std_hook!(class_object_statics),
            TyKind::Str => velt_common::std_hook!(class_object),
            _ => return false,
        };
        let Some(def) = self.prelude_closure(hook) else {
            return false;
        };
        self.any_drop_args(argv, 0, argc);
        let ea = self.cx.env_agg(def, &[]);
        let env = proj(fp, Proj::Field(1));
        let second = self.cx.env_header(def) + 1;
        let msg = proj(&proj(&env, Proj::Deref(Ty::Agg(ea))), Proj::Field(second));
        let str_ty = self.cx.intern(TyKind::Str);
        let v = self.share_value(Operand::Copy(msg), str_ty);
        self.any_box_into(v, str_ty, out);
        self.ret_status(ST_CLASS_CALL);
        true
    }
}
