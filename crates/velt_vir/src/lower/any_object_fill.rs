//! `AnyTo` an object type from an `any` holding an object of another object type (#1675):
//! `const e: G = { name: "e" } as any` with `interface G { name: string; tag?: string }`. Node
//! keeps the object and reads `e.tag` as `undefined`; Velt's object types have fixed layouts,
//! so in a program without proxies (with them it is a view, any_view.rs) the target is built
//! from the object's members, each read as through `any` and converted as `AnyTo` converts it:
//! an optional member it lacks is absent, a required one a `TypeError` (the conversion of
//! `undefined`). The result is a new object: a later write to one is not seen through the other.
//! A `struct` (a value, never a view) is filled the same way in a program with proxies too:
//! `{ key: "k", value: 1 }` reaching a `set` trap as `unknown`, then `v as Entry` (#4383).
//! A function is an object too: an object type (not a function with properties) is filled from
//! a function's properties (any_fn_props.rs), also in a program with proxies, since a function
//! is never a view: sigx's `(dispose as { __sigxDisposed?: boolean }).__sigxDisposed`.

use velt_sema::hir::{self, TyId};

use super::any::{TAG_FUNCTION, TAG_OBJECT};
use super::any_cast_lacks::Getter;
use super::glue::Glue;
use super::operand::proj;
use super::{cint, FnLower, Work};
use crate::vir::{BinOp, BlockId, Callee, Const, Operand, Place, Proj, Rvalue, Ty};

/// Where a cast boxed a value of a known type ([`FnLower::any_object_fill`]): that type, and the
/// target's members that are getters of its class.
type FillSource<'a> = Option<(TyId, &'a [(String, Getter)])>;

impl FnLower<'_, '_> {
    /// Where the `any` at `p` (of type `from`, owned) holds an object and `ty` is an object type
    /// (not a class): `ty` built from its members (module docs), then on to `done` with it in
    /// `out`. Any other value goes on in the current block. `src`: the type of the object the
    /// `any` holds, where the cast boxed a value of that type (any_cast_lacks.rs): its members
    /// are read through its own glue, and those that are getters of its class by calling them,
    /// so the program needs no member slots in its `any` tables.
    pub(super) fn any_object_fill(
        &mut self,
        p: &Place,
        (from, src): (TyId, FillSource),
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        let Some((d, _)) = self.plain_adt(ty) else {
            return;
        };
        let objects = self.object_fills(ty, src.is_some());
        let callable = (self.cx.adt_def(d).fields.first()).is_some_and(|f| f.name == "#call");
        let functions = !callable && self.fills_with(ty, src.is_some(), true);
        if !(objects || functions) {
            return;
        }
        let a = self.cx.adt_def(d);
        let fields: Vec<(String, bool)> = a
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.optional || f.cell))
            .collect();
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        let tag = self.any_tag_of(desc.clone());
        // A function with properties (`#call` first, hir_encodings.md) comes from a function.
        let want = if callable { TAG_FUNCTION } else { TAG_OBJECT };
        let is = |lw: &mut Self, t: u64| {
            let c = cint(t as i128, Ty::U64);
            lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag.clone(), c))
        };
        let is_obj = match (objects, functions) {
            (true, false) => is(self, want),
            (false, _) => is(self, TAG_FUNCTION),
            (true, true) => {
                let (o, f) = (is(self, want), is(self, TAG_FUNCTION));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, o, f))
            }
        };
        let (fill, no) = (self.new_block(), self.new_block());
        self.branch(is_obj, fill, no);
        self.switch_to(fill);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let tys = self.cx.adt_field_tys(ty);
        let filling = self.record_fill;
        self.record_fill += 1;
        // No route for a trap's error out of the conversion: in a program with proxies (known
        // from the second pass of lowering on) the fill is not made.
        let routes = std::mem::replace(&mut self.proxy_routes, false);
        let mut ops = vec![];
        let mut flags = vec![];
        for (i, ((name, optional), fty)) in fields.iter().zip(tys).enumerate() {
            let tmp = Place::local(self.temp(avt));
            if i == 0 && callable {
                // The function itself, checked as the call signature's type.
                let f = self.share_value(Operand::Copy(p.clone()), any);
                self.assign(tmp.clone(), Rvalue::Use(f));
                ops.push(self.any_unbox(&tmp, any, fty));
                continue;
            }
            let ta = self.addr(tmp.clone());
            let key = self.str_lit(name);
            let ka = self.operand_addr(key, Ty::Agg(crate::vir::STR_AGG));
            match src {
                Some((s, getters)) => {
                    // What the glue doesn't answer (`unsupported`) reads `undefined`.
                    self.any_nothing_into(hir::Nothing::Undefined, &tmp);
                    match getters.iter().find(|(n, _)| n == name) {
                        Some(&(_, g)) => self.fill_getter(&data, s, (name, g), &tmp),
                        None => {
                            self.direct_glue(Glue::AnyGet, s, vec![data.clone(), ka, ta]);
                        }
                    }
                }
                None => self.any_get_str(&data, &desc, ka, ta),
            }
            if !optional {
                let v = self.any_unbox(&tmp, any, fty);
                if !self.cx.is_unit(fty) {
                    ops.push(v);
                }
                continue;
            }
            // An optional member: absent while the object's reads as `undefined`.
            let vt = self.cx.ty(fty);
            let (val, flag) = (
                Place::local(self.temp(vt)),
                Place::local(self.temp(Ty::Bool)),
            );
            let t = self.any_tag_of(Operand::Copy(proj(&tmp, Proj::Field(1))));
            let undef = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
            let missing = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, t, undef));
            let (absent, present, join) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(missing, absent, present);
            self.switch_to(absent);
            self.drop_glue(tmp.clone(), any);
            let none = match self.cx.hir.any_impl.filter(|_| self.cx.is_dynamic(fty)) {
                Some(imp) => self.dynamic_undefined_moved(imp, fty),
                None => self.none_value(fty),
            };
            self.assign(val.clone(), Rvalue::Use(none));
            self.assign(
                flag.clone(),
                Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
            );
            self.goto(join);
            self.switch_to(present);
            let v = match self.cx.cell_field(ty, i as u32) {
                // Held out of line: a new cell holding the value.
                Some((cell, value)) => {
                    let inner = self.any_unbox(&tmp, any, value);
                    let obj = self.alloc_object_raw(cell);
                    let fp = self.field_place(&obj, cell, 0);
                    self.store(fp, inner);
                    Operand::Copy(obj)
                }
                None => self.any_unbox(&tmp, any, fty),
            };
            self.assign(val.clone(), Rvalue::Use(v));
            self.assign(
                flag.clone(),
                Rvalue::Use(Operand::Const(Const::Bool(true), Ty::Bool)),
            );
            self.goto(join);
            self.switch_to(join);
            if !self.cx.is_unit(fty) {
                ops.push(Operand::Copy(val));
            }
            if self.cx.presence_slot(ty, i as u32).is_some() {
                flags.push(Operand::Copy(flag));
            }
        }
        self.record_fill = filling;
        self.proxy_routes = routes;
        ops.extend(flags);
        // The object's key order, when `ty`'s objects carry one (key_order_word.rs).
        let names: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
        let keys_of = src.map(|(s, _)| s);
        ops.extend(self.fill_order_word((&data, &desc, keys_of), ty, &names));
        self.drop_glue(p.clone(), from);
        let v = self.filled_object(ty, ops);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(no);
    }
}

impl FnLower<'_, '_> {
    /// Can an object of the object type `ty` be built from another object's members
    /// ([`Self::any_object_fill`])? `direct`: read through the source type's own glue, so the
    /// program's `any` tables need no member slots.
    pub(super) fn object_fills(&mut self, ty: TyId, direct: bool) -> bool {
        self.fills_with(ty, direct, false)
    }

    /// `object_fills`, from a function's properties where `function` says so: a function is
    /// never a view, so in a program with proxies too.
    fn fills_with(&mut self, ty: TyId, direct: bool, function: bool) -> bool {
        let Some((d, _)) = self.plain_adt(ty) else {
            return false;
        };
        let a = self.cx.adt_def(d);
        // A `struct` is a value: never a proxy's target nor a view, so it is filled in a
        // program with proxies too (#4383).
        let value =
            a.kind == hir::AdtKind::Struct && self.cx.value_struct(ty) && !self.cx.c_struct(ty);
        // With proxies an object of another type becomes a view instead (any_view.rs), and a
        // trap's error would need a route out of the conversion. A function with properties
        // has no view (`add_proxiable`): it is filled from the function.
        let viewless = value || function || self.cx.is_function_object(ty);
        !((self.cx.hir.dyn_members.is_none() && !direct)
            || (self.cx.boxing.proxies_anywhere && !viewless)
            || self.record_fill >= super::any_record::FILL_DEPTH
            || !(a.kind == hir::AdtKind::Anon || value)
            || a.fields.is_empty()
            || (a.fields.iter().enumerate())
                .any(|(i, f)| f.name.starts_with('#') && (i, f.name.as_str()) != (0, "#call"))
            || self.prelude_record(ty).is_some())
    }

    /// Read member `name`, the getter `def` of the class `src`, of the object at `data` into the
    /// `any` at `out` by calling the getter (any_cast_lacks.rs `plain_getter`), through the
    /// object's vtable at `slot` when a class overrides it; `out` keeps what it holds when the
    /// getter can't be called from here.
    fn fill_getter(
        &mut self,
        data: &Operand,
        src: TyId,
        (name, (def, slot)): (&str, Getter),
        out: &Place,
    ) {
        let Some(owner) = self.cx.fn_def(def).self_ty else {
            return;
        };
        let m = hir::DynMember {
            name: name.to_string(),
            kind: hir::DynMemberKind::Getter,
            def,
            owner,
            rest: false,
        };
        let Some(r) = self.ready_with(src, &m, false) else {
            return;
        };
        let obj = self.temp(Ty::Ptr);
        self.assign(Place::local(obj), Rvalue::Use(data.clone()));
        let Some(slot) = slot else {
            let this = self.any_this(obj, src);
            return self.any_invoke(&r, this, vec![], out);
        };
        let modes: Vec<hir::PassMode> = (self.cx.fn_def(def).params.iter())
            .map(|p| p.mode)
            .collect();
        let o = Operand::Copy(Place::local(obj));
        let vt = self.obj_vtable(o.clone(), src);
        let entry = self.dispatch(vt, i128::from(slot));
        let v = self.call_ptr(entry, o, &[], Some(&modes), (r.ret, None, false));
        self.any_box_result(v, &r, out);
    }

    /// Call the glue `g` of the type `src` directly, not through an `any`'s descriptor; its
    /// status.
    pub(super) fn direct_glue(&mut self, g: Glue, src: TyId, args: Vec<Operand>) -> Operand {
        let f = self.cx.func(Work::Glue(g, src));
        let st = Place::local(self.temp(Ty::U8));
        self.call(Callee::Func(f), args, Some(st.clone()), false);
        Operand::Copy(st)
    }

    /// A pattern binds member `i` of the object type `ty`, a `never` (#3121): no value is one,
    /// so the program stops with sema's `TypeError` for a read of it (`never_field_read`).
    pub(super) fn never_member_bound(&mut self, ty: TyId, i: u32) {
        let name = match self.plain_adt(ty) {
            Some((d, _)) => self.cx.adt_def(d).fields[i as usize].name.clone(),
            None => format!("{i}"),
        };
        let on = self.any_target_name(ty);
        self.panic_msg(&format!(
            "TypeError: `{name}` of a `{on}` is `never`: no value is one to read"
        ));
    }
}
