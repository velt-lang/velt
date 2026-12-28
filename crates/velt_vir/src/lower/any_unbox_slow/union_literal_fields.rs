//! In `AnyTo` a union of object types told apart by literal fields (`X | Y` with `t: "x"` and
//! `t: "y"`, sigx's `AsyncState<T>`), of an `any` holding an object of another type: the member
//! its literal fields name, converted to it, as velt_sema `dynamic_discriminants.rs` converts
//! the union where the program writes the conversion. This is the glue's conversion of the
//! union, which a field, an element or a member of another conversion converts through
//! (`{ inner: X | Y }` of an object through `any`). Each field a member is told apart by is
//! read once through the `any` (a getter runs once), compared with the string, boolean or number
//! literals of the members, and released. Only where every object member has such fields and
//! the tests are exclusive: every other object member has one of those fields with another
//! literal, so a value passes at most one of them; or one such member next to a record member,
//! which takes the objects the test doesn't. Anything else goes on as before (an interface
//! member, a view, the `TypeError`).

use velt_sema::hir::{Def, LitValue, TyId, TyKind};

use crate::lower::any::{SLOT_NUMBER, TAG_NUMBER, TAG_OBJECT, TAG_UNDEFINED};
use crate::lower::glue::VtableKey;
use crate::lower::operand::proj;
use crate::lower::record;
use crate::lower::types::UNION_VIEW_VARIANT;
use crate::lower::{cint, Cx, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

/// The literal fields of a member, by name.
pub(in crate::lower) type Fields = Vec<(String, Lit)>;

/// A literal a member's field has: a string, a boolean or a number.
#[derive(Clone, PartialEq)]
pub(in crate::lower) enum Lit {
    Str(String),
    Bool(bool),
    Num(f64),
}

impl FnLower<'_, '_> {
    /// In `AnyTo` the union `ty` (`n` variants) of the `any` at `p` (of type `from`, owned) that
    /// holds none of its members: when its literal fields name one object member (module docs),
    /// that member, converted, into `out`, and on to `done`. Anything else goes on in the
    /// current block, with the `any` untouched.
    pub(in crate::lower) fn union_literal_fields(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        let Some(members) = self.union_literal_members(ty, n) else {
            return;
        };
        let told = members.len() > 1;
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        let after = self.new_block();
        // An object that is no array (an array stays one: `union_array_view`).
        let tag = self.any_tag_of(desc.clone());
        let obj = cint(TAG_OBJECT as i128, Ty::U64);
        let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, obj));
        let object = self.new_block();
        self.branch(is_obj, object, after);
        self.switch_to(object);
        let id = self.vtable_class_id(desc.clone());
        let want = cint(crate::lower::any_set_site::ARRAY_ID as i128, Ty::U64);
        let array = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, want));
        let record = self.new_block();
        self.branch(array, after, record);
        self.switch_to(record);
        // Each field once, compared with each literal a member tests it against.
        let mut tests: Vec<(String, Lit, Operand)> = vec![];
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        for (_, _, fs) in &members {
            for (f, _) in fs {
                if tests.iter().any(|(g, ..)| g == f) {
                    continue;
                }
                let fp = Place::local(self.temp(avt));
                let s = self.str_lit(f);
                let key = self.operand_addr(s, Ty::Agg(STR_AGG));
                let at = self.addr(fp.clone());
                self.any_get_name(&data, &desc, f, (key, at));
                let lits: Vec<Lit> = (members.iter())
                    .flat_map(|(_, _, gs)| gs.iter().filter(|(g, _)| g == f))
                    .map(|(_, l)| l.clone())
                    .collect();
                for l in lits {
                    if tests.iter().any(|(g, k, _)| g == f && *k == l) {
                        continue;
                    }
                    let eq = self.any_is_lit(&fp, &l);
                    tests.push((f.clone(), l, eq));
                }
                self.drop_glue(fp, any);
            }
        }
        for (v, pt, fs) in members {
            let mut cond = Operand::Const(Const::Bool(true), Ty::Bool);
            for (f, l) in &fs {
                let Some((.., t)) = tests.iter().find(|(g, k, _)| g == f && k == l) else {
                    continue;
                };
                cond = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, cond, t.clone()));
            }
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(cond, yes, no);
            self.switch_to(yes);
            if told && self.method_iface(pt) {
                self.told_iface(p, (ty, v, n), out, done);
                self.goto(no);
                self.switch_to(no);
                continue;
            }
            let val = self.any_unbox(p, from, pt);
            let view = self.cx.view(ty, v);
            let vp = proj(out, Proj::Cast(view));
            self.assign(
                proj(&vp, Proj::Field(0)),
                Rvalue::Use(cint(v as i128, Ty::U32)),
            );
            self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(val));
            self.goto(done);
            self.switch_to(no);
        }
        self.goto(after);
        self.switch_to(after);
    }

    /// The members of the union `ty` (`n` variants) told apart by literal fields (module docs):
    /// the variant, its type and those fields; `None` where the tests don't tell them apart.
    pub(in crate::lower) fn union_literal_members(
        &mut self,
        ty: TyId,
        n: u32,
    ) -> Option<Vec<(u32, TyId, Fields)>> {
        let mut members: Vec<(u32, TyId, Fields)> = vec![];
        for v in 0..n {
            let [pt] = self.cx.variant_tys(ty, v)[..] else {
                continue;
            };
            if let Some(fs) = self.literal_fields_of(pt) {
                members.push((v, pt, fs));
            }
        }
        // One such member next to a record member (`X | Record<string, string>`): an object
        // with `X`'s literals is the `X`, as velt_sema converts it, and the record view takes
        // the rest (union_record_view.rs).
        let record = (0..n)
            .any(|v| matches!(self.cx.variant_tys(ty, v)[..], [pt] if self.cx.record_view(pt)));
        if members.len() < 2 && !(members.len() == 1 && record) {
            return None;
        }
        for (i, (_, _, fs)) in members.iter().enumerate() {
            if fs.is_empty() {
                return None;
            }
            let apart = |gs: &[(String, Lit)]| {
                fs.iter()
                    .any(|(f, l)| gs.iter().any(|(g, k)| g == f && k != l))
            };
            let others = members.iter().enumerate().filter(|(j, _)| *j != i);
            if !others.into_iter().all(|(_, (_, _, gs))| apart(gs)) {
                return None;
            }
        }
        Some(members)
    }

    /// [`Self::any_unbox_view`] at the union `core` (`ty`, or its payload): the view as the member
    /// it is one of.
    pub(in crate::lower) fn any_unbox_union_view(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        core: TyId,
    ) -> Operand {
        let (vt, ct) = (self.cx.ty(ty), self.cx.ty(core));
        let (out, val) = (Place::local(self.temp(vt)), Place::local(self.temp(ct)));
        let (made, done) = (self.new_block(), self.new_block());
        self.union_member_views(p, core, &val, made);
        let v = self.any_unbox(p, from, ty);
        if !self.dead() {
            self.assign(out.clone(), Rvalue::Use(v));
            self.goto(done);
        }
        self.switch_to(made);
        self.view_goes(val, (core, ty), out, done)
    }

    /// In a conversion that makes views (any_view.rs `any_unbox_view`) of the `any` at `p`
    /// (owned) to the union `ty`: an object of a type that has a view at a member, and that
    /// member's literals, as the view of it, into `out` and on to `done`. Anything else goes on
    /// in the current block.
    pub(in crate::lower) fn union_member_views(
        &mut self,
        p: &Place,
        ty: TyId,
        out: &Place,
        done: vir::BlockId,
    ) {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let members = match self.union_literal_members(ty, n) {
            Some(ms) => ms.into_iter().map(|(v, pt, _)| (v, pt)).collect(),
            // One object member takes every object no other member's type is of.
            None => self.only_object_member(ty, n),
        };
        let view = |lw: &mut Self, v: u32, pt: TyId| {
            let val = Place::local(lw.temp(Ty::Ptr));
            let (made, next) = (lw.new_block(), lw.new_block());
            lw.any_view_of_sources(p, pt, &val, made);
            lw.goto(next);
            lw.switch_to(made);
            let vp = proj(out, Proj::Cast(lw.cx.view(ty, v)));
            lw.assign(
                proj(&vp, Proj::Field(0)),
                Rvalue::Use(cint(v as i128, Ty::U32)),
            );
            lw.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(Operand::Copy(val)));
            lw.goto(done);
            lw.switch_to(next);
        };
        if members.is_empty() {
            // Several that no literal tells apart: the one the object fits, as where a copy is made
            // (any_object_fill.rs `union_object_fill`).
            let members = self.filled_members(ty, n);
            return self.union_object_member(p, ty, &members, view);
        }
        for (v, pt) in members {
            view(self, v, pt);
        }
    }

    /// The object type member of the union `ty` (`n` variants), where no other member may hold
    /// an object of another type.
    fn only_object_member(&mut self, ty: TyId, n: u32) -> Vec<(u32, TyId)> {
        let mut out = vec![];
        for v in 0..n {
            let [pt] = self.cx.variant_tys(ty, v)[..] else {
                continue;
            };
            if matches!(self.cx.kind(pt), TyKind::Adt(..) | TyKind::Dyn(..)) && !self.is_enum(pt) {
                out.push((v, pt));
            }
        }
        match out[..] {
            [_] => out,
            _ => vec![],
        }
    }

    /// Has the `any` at `p` (borrowed), where it holds an object, each literal field of the
    /// interface `ty` (`k: "a"`) as its type says? An object converts to an interface by its
    /// members' names (any_iface.rs), so one whose `k` is another value would be a `ty` until `k`
    /// is read. One a cast adds (`(x as Marked).mark = true`, velt_sema `object_widen.rs`) may be
    /// missing before it is written. `None`: `ty` has no such field.
    pub(in crate::lower) fn iface_literals_hold(&mut self, p: &Place, ty: TyId) -> Option<Operand> {
        let fields = self.literal_fields_of(ty).filter(|fs| !fs.is_empty())?;
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        let all = Place::local(self.temp(Ty::Bool));
        let yes = Operand::Const(Const::Bool(true), Ty::Bool);
        self.assign(all.clone(), Rvalue::Use(yes));
        let tag = self.any_tag_of(desc.clone());
        let obj = cint(TAG_OBJECT as i128, Ty::U64);
        let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, obj));
        let (object, join) = (self.new_block(), self.new_block());
        self.branch(is_obj, object, join);
        self.switch_to(object);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        for (f, l) in &fields {
            let fp = Place::local(self.temp(avt));
            let s = self.str_lit(f);
            let key = self.operand_addr(s, Ty::Agg(STR_AGG));
            let at = self.addr(fp.clone());
            self.any_get_name(&data, &desc, f, (key, at));
            let mut is = self.any_is_lit(&fp, l);
            if self.cx.cast_adds(f) {
                let tag = self.any_tag_of(Operand::Copy(proj(&fp, Proj::Field(1))));
                let none = cint(TAG_UNDEFINED as i128, Ty::U64);
                let absent = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, none));
                is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, is, absent));
            }
            self.drop_glue(fp, any);
            let both = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(all.clone()), is);
            self.assign(all.clone(), both);
        }
        self.goto(join);
        self.switch_to(join);
        Some(Operand::Copy(all))
    }

    /// The string and boolean literal fields of the object type or interface `t`, with their
    /// literals; `None` for another type (a class, a primitive, an array).
    fn literal_fields_of(&mut self, t: TyId) -> Option<Vec<(String, Lit)>> {
        let fields: Vec<(String, TyId)> = match self.cx.kind(t) {
            TyKind::Adt(d, _)
                if !self.cx.is_class(t) && matches!(self.cx.hir.def(d), Def::Adt(_)) =>
            {
                let names: Vec<String> = (self.cx.adt_def(d).fields.iter())
                    .map(|f| f.name.clone())
                    .collect();
                let tys = self.cx.adt_field_tys(t);
                names.into_iter().zip(tys).collect()
            }
            TyKind::Dyn(d, args) => {
                let Def::Interface(i) = self.cx.hir.def(d) else {
                    return None;
                };
                let fs: Vec<(String, TyId)> =
                    i.fields.iter().map(|f| (f.name.clone(), f.ty)).collect();
                fs.into_iter()
                    .map(|(n, f)| (n, self.cx.subst(f, &args)))
                    .collect()
            }
            _ => return None,
        };
        let mut out = vec![];
        for (name, ft) in fields {
            match self.cx.kind(ft) {
                TyKind::Literal(LitValue::Str(s)) => out.push((name, Lit::Str(s.to_string()))),
                TyKind::Literal(LitValue::Bool(b)) => out.push((name, Lit::Bool(b))),
                // As sema's tests take them (`dynamic_discriminants.rs` `literal_fields`).
                TyKind::Literal(LitValue::Int(_, v)) => out.push((name, Lit::Num(v as f64))),
                _ => {}
            }
        }
        Some(out)
    }

    /// Has variant `v` of the union `ty` a literal field that tells it from others?
    pub(in crate::lower) fn told_by_literals(&mut self, ty: TyId, v: u32) -> bool {
        let [pt] = self.cx.variant_tys(ty, v)[..] else {
            return false;
        };
        self.literal_fields_of(pt).is_some_and(|fs| !fs.is_empty())
    }

    /// Does an object of type `t` hold the literals of the interface `ty` for good: none of its own
    /// fields of those names is of another type (`state: string`, `"a" | "b"`)?
    pub(in crate::lower) fn keeps_literals(&mut self, t: TyId, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return true;
        };
        let wanted = self.literal_fields_of(ty).unwrap_or_default();
        let names: Vec<String> = (self.cx.adt_def(d).fields.iter())
            .map(|f| f.name.clone())
            .collect();
        let tys = self.cx.adt_field_tys(t);
        let mut own: Vec<(String, TyId)> = names.into_iter().zip(tys).collect();
        // A getter's, as the interface the literal was made with has it.
        let o = crate::lower::record::never_kept("the interfaces of a literal");
        for imp in self.cx.hir.all_impls(o) {
            // As the value's type is, or as another definition of its shape (`Cx::impl_shape`).
            if imp.ty != t && (imp.generics > 0 || self.cx.canon(imp.ty) != t) {
                continue;
            }
            if let Def::Interface(i) = self.cx.hir.def(imp.iface) {
                own.extend(i.fields.iter().map(|f| (f.name.clone(), f.ty)));
            }
        }
        own.iter().all(|(n, t)| {
            !wanted.iter().any(|(w, _)| w == n) || matches!(self.cx.kind(*t), TyKind::Literal(_))
        })
    }

    /// Does the `any` at `fp` (borrowed) hold the string, boolean or number `l`? A number of any
    /// width compares by value, as `===` compares it (any_eq.rs).
    pub(in crate::lower) fn any_is_lit(&mut self, fp: &Place, l: &Lit) -> Operand {
        let data = Operand::Copy(proj(fp, Proj::Field(0)));
        let desc = Operand::Copy(proj(fp, Proj::Field(1)));
        let is = match l {
            Lit::Num(_) => {
                let tag = self.any_tag_of(desc.clone());
                let num = cint(TAG_NUMBER as i128, Ty::U64);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, num))
            }
            Lit::Str(_) | Lit::Bool(_) => {
                let imp = self.cx.hir.any_impl().unwrap_or(0);
                let held = match l {
                    Lit::Str(_) => self.cx.str_ty(),
                    _ => self.cx.intern(TyKind::Bool),
                };
                let own = self.vtable_addr(VtableKey::Impl(imp, held));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), own))
            }
        };
        let r = Place::local(self.temp(Ty::Bool));
        let (test, no, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, test, no);
        self.switch_to(test);
        let eq = match l {
            Lit::Num(n) => {
                let x = self.any_slot_call(desc, SLOT_NUMBER, vec![data], Ty::F64);
                let want = Operand::Const(Const::Float(*n), Ty::F64);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, want))
            }
            Lit::Str(s) => {
                let lit = self.str_lit(s);
                let sa = self.operand_addr(lit, Ty::Agg(STR_AGG));
                self.str_eq(data, sa)
            }
            Lit::Bool(b) => {
                let bool_ = self.cx.intern(TyKind::Bool);
                let vt = self.cx.ty(bool_);
                let dp = self.operand_place(data, Ty::Ptr);
                let v =
                    self.rvalue_temp(vt, Rvalue::Use(Operand::Copy(proj(&dp, Proj::Deref(vt)))));
                let want = Operand::Const(Const::Bool(*b), vt);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, v, want))
            }
        };
        self.assign(r.clone(), Rvalue::Use(eq));
        self.goto(join);
        self.switch_to(no);
        self.assign(
            r.clone(),
            Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
        );
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(r)
    }
}

impl Cx<'_> {
    /// Is variant `v` of the union type `t` the one that holds its view?
    pub(in crate::lower) fn is_view_variant(&self, t: TyId, v: u32) -> bool {
        matches!(self.kind(t), TyKind::Adt(d, _) if (self.enum_def(d).variants.get(v as usize))
            .is_some_and(|x| x.name == UNION_VIEW_VARIANT))
    }
}

impl Cx<'_> {
    /// Does a cast add a field `name` to objects made without it (`hir::FieldDef::cell`)?
    pub(in crate::lower) fn cast_adds(&self, name: &str) -> bool {
        record::answer("cast_adds", name, |o| {
            (self.hir.all_defs(o).iter()).any(|d| match d {
                Def::Adt(a) => a.fields.iter().any(|f| f.cell && f.name == name),
                _ => false,
            })
        })
    }
}
