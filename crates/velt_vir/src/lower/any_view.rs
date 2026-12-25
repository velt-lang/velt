//! Views of dynamic values (#1485; hir_encodings.md "Proxy and Reflect", typed proxies): in a
//! program with typed proxies, an `any` holding an object of another type converted to a
//! proxiable object type `P` (`x as VNode` of a class instance, or of an object literal with
//! more fields) is a *view* of that object, where Node keeps the one object. The view is
//! `Proxy[PROXY_VIEW](x)` (std/lang/proxy/index.velt), a `Proxy` without traps, tagged as a typed proxy
//! (proxy_typed.rs): each field read and write goes to the object (`[PROXY_GET]` / `[PROXY_SET]`, the
//! value checked as the field's type, so a missing or mistyped member is a `TypeError` where
//! it is read), and nothing is copied. Converting the view back to `any` gives the object
//! itself (`FnLower::proxy_any_parts`), so `===` on dynamic values, weak map keys, `in` and
//! `instanceof` see the object, as in Node.
//!
//! An object has at most one live view: std keeps a table from the object's data pointer
//! to its view (rt_abi.md "Views"), which the conversion asks first and fills when it makes a
//! view, and which the view's drop empties (`proxy_unview`). The table holds no reference, and
//! the view holds the object, so an entry lives exactly as long as its view. So converting an
//! object again while its view lives gives that view: a view's identity is its pointer, and
//! `===`, hashes and `Map` / `Set` keys of a proxiable type are the pointer code of any other
//! object type. Weak collections, which must not hold a view alive, key a view by its object
//! (weak_view.rs).
//!
//! `null` or `undefined` converted to any proxiable type, a class too, is a view of that nothing
//! (hir_encodings.md "A nothing in a slot"): `Proxy[PROXY_VIEW]` gives one view per nothing, whose
//! `get` and `set` traps throw Node's `TypeError`, so a member read fails where JavaScript's does
//! and nothing before it does. It has no entry in the table of views, and each conversion makes
//! one, so `===` compares two of them by the nothing they view (`same_nothing`). `=== null`, truthiness and
//! the patterns of a `T | null` holding one (`option_present`) ask `view_nothing`.
//!
//! A primitive stays a `TypeError`, as does an object converted to a class (whose methods would
//! run on another type's layout). A program without typed proxies has no views: there `P` holds
//! only its own layout, and the conversion stays checked by type.

use velt_common::Span;
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::any::{TAG_FUNCTION, TAG_NULL, TAG_OBJECT};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Callee, Const, Operand, Place, Proj, Rvalue, Ty};

/// The class of `Cx::nothing_carrier`.
const NOTHING_CARRIER: &str = concat!(velt_common::std_module!(lang_proxy), "/array::ArrayMethod");

/// The qualified name of the prelude function that makes a view.
const PROXY_VIEW: &str = concat!(
    velt_common::std_module!(lang_proxy),
    "::Proxy.",
    velt_common::std_key!(proxy_view)
);

impl super::Cx<'_> {
    /// The pairs of `Program::object_views` whose types lowering tells apart, as it names them.
    pub(super) fn object_view_pairs(&mut self) -> Vec<(TyId, TyId)> {
        let hir = self.hir;
        (hir.object_views().pairs.iter())
            .map(|&(s, t)| (self.canon(s), self.canon(t)))
            .filter(|(s, t)| s != t)
            .collect()
    }

    /// Is no object of another type copied to `ty` (`ObjectViews::uncopied`)?
    pub(super) fn uncopied(&mut self, ty: TyId) -> bool {
        let hir = self.hir;
        let ty = self.canon(ty);
        (hir.object_views().uncopied.iter()).any(|&t| self.canon(t) == ty)
    }

    /// Is the conversion of a value written at `span`, in the function being lowered, one of
    /// `Program::object_views`?
    pub(super) fn view_site(&self, span: Span) -> bool {
        let views = &self.hir.object_views();
        !views.pairs.is_empty()
            && (views.casts.contains(&span)
                || self.cur_def.is_some_and(|d| views.getters.contains(&d))
                || self.in_element_view())
    }

    /// Is the function being lowered one of std's that convert the elements of an array view or a
    /// record view (std/lang/hooks/array_view.velt, any_record.velt): objects converted to objects
    /// of another type, views as one converted by itself (#5879)?
    fn in_element_view(&self) -> bool {
        const MODULES: [&str; 2] = [
            concat!(velt_common::std_module!(lang_hooks_array_view), "::"),
            concat!(velt_common::std_module!(lang_hooks_any_record), "::"),
        ];
        let of = |f: &hir::FnDef| MODULES.iter().any(|m| f.name.starts_with(m));
        self.cur_def
            .is_some_and(|d| matches!(self.hir.def(d), hir::Def::Fn(f) if of(f)))
    }
}

impl FnLower<'_, '_> {
    /// The function that makes a view, where sema demanded the table of views: elsewhere the
    /// program makes none, though `Proxy` may be there all the same (a build by units loads every
    /// std hook; view_table.rs `views_demanded`).
    fn view_maker(&mut self) -> Option<DefId> {
        match self.views_on() {
            true => self.cx.view_fn(),
            false => None,
        }
    }

    /// In `AnyTo` to the proxiable `ty`, once the `any` at `p` (owned) holds neither a `ty` nor
    /// a proxy: an object of another type becomes a view of it (module docs), written to `out`,
    /// and on to `done`; anything else goes on in the current block.
    pub(super) fn any_view(&mut self, p: &Place, ty: TyId, out: &Place, done: vir::BlockId) {
        self.any_view_made(p, ty, out, done, true);
    }

    /// [`Self::any_view`], `make`: also of an object that has no live view.
    fn any_view_made(&mut self, p: &Place, ty: TyId, out: &Place, done: vir::BlockId, make: bool) {
        if self.cx.is_class(ty) || !matches!(self.cx.kind(ty), TyKind::Adt(..)) {
            return;
        }
        let Some(view) = self.view_maker() else {
            return;
        };
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let obj = cint(TAG_OBJECT as i128, Ty::U64);
        let fun = cint(TAG_FUNCTION as i128, Ty::U64);
        let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag.clone(), obj));
        let is_fun = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, fun));
        let either = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, is_obj, is_fun));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(either, yes, no);
        self.switch_to(yes);
        // The object's live view, if it has one (std's table, view_table.rs): a new reference to
        // it, and the `any` released.
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(proj(p, Proj::Field(0)))));
        let live = Place::local(self.temp(Ty::Ptr));
        self.view_get(data.clone(), live.clone());
        let has = self.non_null(Operand::Copy(live.clone()));
        let (hit, miss) = (self.new_block(), self.new_block());
        self.branch(has, hit, miss);
        self.switch_to(hit);
        let pty = self.cx.proxy_class_ty();
        let kept = self.share_value(Operand::Copy(live), pty);
        let any = self.cx.any_ty();
        self.drop_glue(p.clone(), any);
        let tagged = self.proxy_tag(kept);
        self.assign(out.clone(), Rvalue::Use(tagged));
        self.goto(done);
        self.switch_to(miss);
        if !make {
            self.goto(no);
            self.switch_to(no);
            return;
        }
        // `__view(target: any): Proxy` takes the `any` by move (an aggregate, by address).
        let f = self.cx.func_for_direct(view, vec![], self.mode);
        let arg = self.addr(p.clone());
        let r = self.temp(Ty::Ptr);
        self.call(Callee::Func(f), vec![arg], Some(Place::local(r)), false);
        let r = Operand::Copy(Place::local(r));
        self.view_put(data, r.clone());
        let tagged = self.proxy_tag(r);
        self.assign(out.clone(), Rvalue::Use(tagged));
        self.goto(done);
        self.switch_to(no);
    }

    /// `any_unbox` of the value written at `span`, as `Program::object_views` says it converts.
    pub(super) fn any_unbox_at(&mut self, p: &Place, from: TyId, ty: TyId, span: Span) -> Operand {
        self.string_site = self.cx.hir.object_views().strings.contains(&span);
        let v = match self.cx.view_site(span) {
            true => self.any_unbox_view(p, from, ty),
            false => self.any_unbox(p, from, ty),
        };
        self.string_site = false;
        v
    }

    /// A dynamic value of type `from` is made a view of: the view and the program's own variable
    /// are one object, which is counted, not copied into the value (boxing/mod.rs
    /// `identity_dyns`).
    pub(super) fn note_viewed(&mut self, from: TyId) {
        let any = self.cx.any_ty();
        self.cx.note_identity(from);
        self.cx.note_identity(any);
    }

    /// `any_unbox` at a conversion of `Program::object_views`, and of a field read through a view
    /// (whose object's field may be an object of another layout too): an object of a type with
    /// a pair of `ty` (or its payload) becomes a view of it, unless a member of it is no value of
    /// `ty`'s literal type for it (`literal_members_fit`): that conversion fails as any other.
    pub(super) fn any_unbox_view(&mut self, p: &Place, from: TyId, ty: TyId) -> Operand {
        let core = match self.cx.kind(ty) {
            TyKind::Option(inner, _) => inner,
            _ => ty,
        };
        if self.cx.is_union(core) {
            return self.any_unbox_union_view(p, from, ty, core);
        }
        let sources = self.view_sources(core);
        if sources.is_empty() {
            return self.any_unbox(p, from, ty);
        }
        self.note_viewed(from);
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        let val = Place::local(self.temp(Ty::Ptr));
        let (made, done) = (self.new_block(), self.new_block());
        self.any_view_of_sources(p, core, &val, made);
        let v = self.any_unbox(p, from, ty);
        if !self.dead() {
            self.assign(out.clone(), Rvalue::Use(v));
            self.goto(done);
        }
        self.switch_to(made);
        let v = Operand::Copy(val);
        let v = match vt {
            Ty::Ptr => Rvalue::Use(v),
            Ty::Agg(a) => {
                let some = Operand::Const(Const::Bool(true), Ty::Bool);
                Rvalue::Aggregate(a, vec![some, v])
            }
            t => super::ice(format_args!("a view of type {t:?}")),
        };
        self.assign(out.clone(), v);
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// An object the `any` at `p` (owned) holds, of a type with a pair of `core`, as a view of it
    /// into `val`, and on to `made`, unless a member of it is no value of `core`'s literal type for
    /// it; anything else goes on in the current block.
    pub(super) fn any_view_of_sources(
        &mut self,
        p: &Place,
        core: TyId,
        val: &Place,
        made: vir::BlockId,
    ) {
        let sources = self.view_sources(core);
        self.for_view_sources(p, &sources, |lw| {
            match lw.literal_members_fit(p, &sources, core) {
                None => lw.any_view(p, core, val, made),
                Some(fits) => {
                    let (view, not) = (lw.new_block(), lw.new_block());
                    lw.branch(fits, view, not);
                    lw.switch_to(view);
                    lw.any_view(p, core, val, made);
                    lw.goto(not);
                    lw.switch_to(not);
                }
            }
        });
    }

    /// [`Self::any_unbox_view`] at the union `core` (`ty`, or its payload): the view as the member
    /// it is one of (any_unbox_slow/union_literal_fields.rs).
    fn any_unbox_union_view(&mut self, p: &Place, from: TyId, ty: TyId, core: TyId) -> Operand {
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
        let v = match vt {
            _ if ty == core => Rvalue::Use(Operand::Copy(val)),
            Ty::Agg(a) => {
                let some = Operand::Const(Const::Bool(true), Ty::Bool);
                Rvalue::Aggregate(a, vec![some, Operand::Copy(val)])
            }
            t => super::ice(format_args!("a view of type {t:?}")),
        };
        self.assign(out.clone(), v);
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// In any other `AnyTo` to `ty`, which would copy the object the `any` at `p` (owned) holds:
    /// one that a live view at `ty` may stand for is that view, into `out` and on to `done`
    /// (a view the program holds, converted to `any`, is its object there: converted back
    /// without this, it would be a copy).
    pub(super) fn any_live_view(&mut self, p: &Place, ty: TyId, out: &Place, done: vir::BlockId) {
        let sources = self.view_sources(ty);
        self.for_view_sources(p, &sources, |lw| lw.any_view_made(p, ty, out, done, false));
    }

    /// The object types whose objects may be a view at `ty` (`Program::object_views`); none
    /// where every conversion makes views.
    pub(super) fn view_sources(&mut self, ty: TyId) -> Vec<TyId> {
        if self.cx.boxing.proxies_anywhere.get() || !self.cx.proxiable(ty) {
            return vec![];
        }
        let mut pairs = self.cx.object_view_pairs();
        pairs.retain(|p| p.1 == ty);
        pairs.into_iter().map(|p| p.0).collect()
    }

    /// Where the `any` at `p` holds an object of one of `sources`: `yes`, whose current block
    /// then goes on with the others.
    fn for_view_sources(&mut self, p: &Place, sources: &[TyId], yes: impl Fn(&mut Self)) {
        let Some(imp) = self.cx.hir.any_impl().filter(|_| !sources.is_empty()) else {
            return;
        };
        let (hit, no) = (self.new_block(), self.new_block());
        for &s in sources {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let want = self.vtable_addr(super::glue::VtableKey::Impl(imp, s));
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
    fn view_source_as_base(&mut self, p: &Place, imp: u32, s: TyId, hit: vir::BlockId) {
        let d = match self.cx.kind(s) {
            TyKind::Adt(d, _) if self.cx.is_class(s) && self.cx.has_header(d) => d,
            _ => return,
        };
        let id = self.cx.class_id(d);
        for base in self.cx.self_and_bases(s).into_iter().skip(1) {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let want = self.vtable_addr(super::glue::VtableKey::Impl(imp, base));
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

    /// In `AnyTo` to a proxiable type: when the `any` at `p` (owned) holds `null` or `undefined`,
    /// the view of that nothing (module docs) into `out` and on to `done`; anything else goes on
    /// in the current block.
    pub(super) fn any_nothing_view(&mut self, p: &Place, out: &Place, done: vir::BlockId) {
        let Some(view) = self.view_maker() else {
            return;
        };
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let nil = cint(TAG_NULL as i128, Ty::U64);
        let nil = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, tag, nil));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(nil, yes, no);
        self.switch_to(yes);
        let f = self.cx.func_for_direct(view, vec![], self.mode);
        let arg = self.addr(p.clone());
        let r = self.temp(Ty::Ptr);
        self.call(Callee::Func(f), vec![arg], Some(Place::local(r)), false);
        let tagged = self.proxy_tag(Operand::Copy(Place::local(r)));
        self.assign(out.clone(), Rvalue::Use(tagged));
        self.goto(done);
        self.switch_to(no);
    }

    /// Is the value `v` (a pointer, of a proxiable type) a view of `null` (`loose`: or of
    /// `undefined`)? Tagged, it is a `Proxy`, and only a view of a nothing has a nothing as its
    /// target.
    pub(super) fn view_nothing(&mut self, v: Operand, loose: bool) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        let v = self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
        self.proxy_split(
            &v,
            |lw, u| {
                let (pd, pty) = lw.proxy_def();
                let i = lw.proxy_field_index(pd, "#target");
                let target = lw.proxy_hot_place(&u, pty, i);
                let tag = lw.any_tag_of(Operand::Copy(proj(&target, Proj::Field(1))));
                let null = cint(TAG_NULL as i128, Ty::U64);
                let op = if loose { BinOp::Le } else { BinOp::Eq };
                let is = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(op, tag, null));
                lw.assign(out.clone(), Rvalue::Use(is));
            },
            |lw| {
                lw.assign(
                    out.clone(),
                    Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
                );
            },
        );
        Operand::Copy(out)
    }

    /// Before reading (`setting`: writing) member `key` of the `Proxy` at `u` (untagged) where a
    /// `catch` of this function takes a `TypeError`: on a view of a nothing, Node's `TypeError`
    /// thrown to it (the trap would end the program: an error never leaves a trap).
    pub(super) fn view_member_error(&mut self, u: &Operand, key: &str, setting: bool) {
        if self.routes_type_error() {
            self.view_call_error(u, key, setting);
        }
    }

    /// [`Self::view_member_error`] before a method call, which runs no trap that would say so:
    /// where no `catch` of this function takes the `TypeError`, the program stops with it.
    pub(super) fn view_call_error(&mut self, u: &Operand, key: &str, setting: bool) {
        if self.dead() || self.cx.view_fn().is_none() {
            return;
        }
        let routed = self.routes_type_error();
        let (pd, pty) = self.proxy_def();
        let i = self.proxy_field_index(pd, "#target");
        let target = self.proxy_hot_place(u, pty, i);
        let tag = self.any_tag_of(Operand::Copy(proj(&target, Proj::Field(1))));
        for (t, word) in [(TAG_NULL, "null"), (super::any::TAG_UNDEFINED, "undefined")] {
            let want = cint(t as i128, Ty::U64);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag.clone(), want));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let msg = match setting {
                true => format!("Cannot set properties of {word} (setting '{key}')"),
                false => format!("Cannot read properties of {word} (reading '{key}')"),
            };
            if !routed || !self.throw_type_error(&msg) {
                self.panic_msg(&format!("TypeError: {msg}"));
                self.terminate(vir::Terminator::Unreachable);
            }
            self.switch_to(no);
        }
    }

    /// `a === b` of two pointers of a proxiable type, given `eq`, their identity: two views of
    /// the same nothing are the same value too.
    /// Only two different pointers that are both tagged need the test.
    pub(super) fn same_nothing(&mut self, a: &Place, b: &Place, eq: Operand) -> Operand {
        let (pa, pb) = (Operand::Copy(a.clone()), Operand::Copy(b.clone()));
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(eq.clone()));
        let wa = self.rvalue_temp(Ty::U64, Rvalue::Cast(pa.clone(), Ty::U64));
        let wb = self.rvalue_temp(Ty::U64, Rvalue::Cast(pb.clone(), Ty::U64));
        let both = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, wa, wb));
        let bit = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, both, cint(1, Ty::U64)),
        );
        let tagged = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64)));
        let (cold, join) = (self.new_block(), self.new_block());
        self.branch(tagged, cold, join);
        self.switch_to(cold);
        let nil_a = self.view_nothing(pa.clone(), true);
        let nil_b = self.view_nothing(pb.clone(), true);
        let null_a = self.view_nothing(pa, false);
        let null_b = self.view_nothing(pb, false);
        let nils = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, nil_a, nil_b));
        let kind = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, null_a, null_b));
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, nils, kind));
        let r = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, eq, same));
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(out)
    }

    /// The hash of the object at `p` (of type `ty`), given `h`, its identity's: a view of a
    /// nothing hashes as every other view of one, as `same_nothing` compares them.
    pub(super) fn nothing_hash(&mut self, p: &Place, ty: TyId, h: Operand) -> Operand {
        let v = match self.cx.is_fn_or_dyn(ty) && !self.parts_hold_view(ty) {
            true => None,
            false => self.view_ptr(p, ty),
        };
        let Some(v) = v else {
            return h;
        };
        let out = Place::local(self.temp(Ty::U64));
        self.assign(out.clone(), Rvalue::Use(h));
        let nil = self.view_nothing(v, true);
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(nil, yes, join);
        self.switch_to(yes);
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::U64)));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(out)
    }

    /// Does the option at `p` (of type `ty`) hold a value, as a pattern and `=== null` see it.
    /// An option never holds a view of a nothing (view_options.rs): it is the option's own test,
    /// but for a `void` in one with `undefined` (`T | undefined` at `T = void`), which is it.
    pub(super) fn option_present(&mut self, p: &Place, ty: TyId) -> Operand {
        let some = self.option_is_some(p, ty);
        match self.void_in(p, ty) {
            Some(void) => {
                let not = self.rvalue_temp(Ty::Bool, Rvalue::Unary(vir::UnOp::Not, void));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, some, not))
            }
            None => some,
        }
    }

    /// In `AnyTo` to the union `ty` (`n` variants) of the `any` at `p` (owned) that holds none
    /// of its members, as glue converts it (the prelude's `x as T` at a union `T`, such as an
    /// array view's element): an object of another type is a view of it as the first
    /// proxiable object member it fits (any_union_object.rs), into `out`, and on to `done` (what
    /// sema's own conversion of a union does member by member); anything else (an array too) goes
    /// on in the current block.
    pub(super) fn union_object_view(
        &mut self,
        p: &Place,
        desc: Operand,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        let mut members = vec![];
        for v in 0..n {
            let [pt] = self.cx.variant_tys(ty, v)[..] else {
                continue;
            };
            let object = matches!(self.cx.kind(pt), TyKind::Adt(..)) && !self.cx.is_class(pt);
            if object && self.cx.proxiable(pt) {
                members.push((v, pt));
            }
        }
        if members.is_empty() {
            return;
        }
        // An array (or tuple) is never an object's view: it stays an array (a view of it
        // as an array member is `union_array_view`).
        let id = self.vtable_class_id(desc);
        let want = cint(super::any_set_site::ARRAY_ID as i128, Ty::U64);
        let array = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, want));
        let (object, other) = (self.new_block(), self.new_block());
        self.branch(array, other, object);
        self.switch_to(object);
        self.union_object_member(p, ty, &members, |lw, v, pt| {
            let vt = lw.cx.ty(pt);
            let val = Place::local(lw.temp(vt));
            let made = lw.new_block();
            lw.any_view(p, pt, &val, made);
            let next = lw.new_block();
            lw.goto(next);
            lw.switch_to(made);
            lw.union_member_into(ty, v, val, out);
            lw.goto(done);
            lw.switch_to(next);
        });
        self.goto(other);
        self.switch_to(other);
    }

    /// The `Proxy` class and its type.
    pub(super) fn proxy_def(&mut self) -> (DefId, TyId) {
        let pty = self.cx.proxy_class_ty();
        match self.cx.kind(pty) {
            TyKind::Adt(d, _) => (d, pty),
            _ => super::ice("the `Proxy` class is not a class"),
        }
    }

    /// In the drop of the class `d` object at `this` (the untagged pointer), before its fields
    /// drop: a view of a `Proxy`, in a program with views, leaves std's table of live views
    /// (view_table.rs), keyed by what the fields themselves hold (`#view`, `#target`).
    pub(in crate::lower) fn proxy_unview(&mut self, this: Operand, d: DefId) {
        if self.cx.boxing.proxy_class.get() != Some(d)
            || self.cx.view_fn().is_none()
            || !self.views_on()
        {
            return;
        }
        let pty = self.cx.proxy_class_ty();
        let view = self.proxy_hot_place(&this, pty, self.proxy_field_index(d, "#view"));
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(view), yes, join);
        self.switch_to(yes);
        let target = self.proxy_hot_place(&this, pty, self.proxy_field_index(d, "#target"));
        let data = Operand::Copy(proj(&target, Proj::Field(0)));
        self.view_remove(data, this);
        self.goto(join);
        self.switch_to(join);
    }

    /// In the transfer or deep copy of the class `d` object at `this` (the untagged pointer) for
    /// the thread that gets it: a view of a `Proxy`, in a program with views, is recorded as the
    /// live view of the object its `#target` now holds (`view_put`, which keeps an entry
    /// already there). A transfer first takes the view out of the table (`proxy_unview`, while
    /// `#target` is still the sender's object), since it may replace `#target` by a copy: the
    /// sender's next conversion of its object then makes a view of its own.
    pub(in crate::lower) fn proxy_review(&mut self, this: Operand, d: DefId) {
        if self.cx.boxing.proxy_class.get() != Some(d)
            || self.cx.view_fn().is_none()
            || !self.views_on()
        {
            return;
        }
        let pty = self.cx.proxy_class_ty();
        let view = self.proxy_hot_place(&this, pty, self.proxy_field_index(d, "#view"));
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(view), yes, join);
        self.switch_to(yes);
        let target = self.proxy_hot_place(&this, pty, self.proxy_field_index(d, "#target"));
        let data = Operand::Copy(proj(&target, Proj::Field(0)));
        self.view_put(data, this);
        self.goto(join);
        self.switch_to(join);
    }

    /// May a value of the object type `t` be a view of an object of another type?
    pub(super) fn object_viewed(&mut self, t: TyId) -> bool {
        self.cx.proxiable(t)
            && !self.cx.is_class(t)
            && self.cx.view_fn().is_some()
            && (self.cx.boxing.proxies_anywhere.get() || !self.view_sources(t).is_empty())
    }

    /// Where the value at `p`, of a type [`Self::object_viewed`] says so of, is a view: it keeps
    /// its numbers from here on (any_kept.rs).
    pub(super) fn keep_object_view(&mut self, p: &Place) {
        let v = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(p.clone())));
        self.proxy_split(
            &v,
            |lw, u| {
                let (pd, pty) = lw.proxy_def();
                let view = lw.proxy_hot_place(&u, pty, lw.proxy_field_index(pd, "#view"));
                let done = lw.new_block();
                lw.when(Operand::Copy(view), done);
                let kept = lw.proxy_hot_place(&u, pty, lw.proxy_field_index(pd, "#kept"));
                lw.assign(kept, Rvalue::Use(Self::ctrue()));
                lw.goto(done);
                lw.switch_to(done);
            },
            |_| {},
        );
    }

    /// Whether the `Proxy` at `u` (untagged) is a view that keeps its numbers.
    pub(super) fn object_view_kept(&mut self, u: &Operand) -> Operand {
        let (pd, pty) = self.proxy_def();
        let i = self.proxy_field_index(pd, "#kept");
        Operand::Copy(self.proxy_hot_place(u, pty, i))
    }

    /// What the untagged proxy `u` stands for: its `any`, in place.
    pub(super) fn view_target_place(&mut self, u: &Operand) -> Place {
        let (pd, pty) = self.proxy_def();
        let i = self.proxy_field_index(pd, "#target");
        self.proxy_hot_place(u, pty, i)
    }

    /// Is the untagged proxy `u` a view, without traps of its own?
    pub(super) fn is_object_view(&mut self, u: &Operand) -> Operand {
        let (pd, pty) = self.proxy_def();
        let i = self.proxy_field_index(pd, "#view");
        Operand::Copy(self.proxy_hot_place(u, pty, i))
    }

    /// The address of the `any` table of type `ty`.
    pub(super) fn any_table_of(&mut self, ty: TyId) -> Option<Operand> {
        let imp = self.cx.hir.any_impl()?;
        Some(self.vtable_addr(super::glue::VtableKey::Impl(imp, ty)))
    }

    /// The index of the `Proxy` class's field `name`.
    pub(super) fn proxy_field_index(&self, pd: DefId, name: &str) -> u32 {
        let fields = &self.cx.adt_def(pd).fields;
        match fields.iter().position(|f| f.name == name) {
            Some(i) => i as u32,
            None => super::ice(format_args!("the `Proxy` class without `{name}`")),
        }
    }

    /// For the tagged pointer `p` (borrowed) of a typed proxy: whether it is a view, and then
    /// the `any` it views (owned: the caller drops it), else an `any` not to be read or dropped.
    pub(super) fn view_target_of(&mut self, p: Operand) -> (Operand, Place) {
        let (pd, _) = self.proxy_def();
        let obj = Place::local(self.temp(Ty::Ptr));
        let u = self.proxy_untag(p);
        self.assign(obj.clone(), Rvalue::Use(u));
        let is = Place::local(self.temp(Ty::Bool));
        let b = self.proxy_is_view(pd, &obj);
        self.assign(is.clone(), Rvalue::Use(b));
        let any = self.cx.any_ty();
        let any_vir = self.cx.ty(any);
        let held = Place::local(self.temp(any_vir));
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(is.clone()), yes, join);
        self.switch_to(yes);
        let target = self.proxy_view_target(pd, &obj);
        self.assign(held.clone(), Rvalue::Use(Operand::Copy(target)));
        self.goto(join);
        self.switch_to(join);
        (Operand::Copy(is), held)
    }

    /// `Proxy[PROXY_IS_VIEW]()` of the (untagged, borrowed) `Proxy` object at `obj`.
    pub(super) fn proxy_is_view(&mut self, pd: DefId, obj: &Place) -> Operand {
        let m = self.class_method(pd, velt_common::std_key!(proxy_is_view));
        let f = self.cx.func_for_direct(m, vec![], self.mode);
        let b = self.temp(Ty::Bool);
        let this = Operand::Copy(obj.clone());
        self.call(Callee::Func(f), vec![this], Some(Place::local(b)), false);
        Operand::Copy(Place::local(b))
    }

    /// `Proxy[PROXY_TARGET]()` of the (untagged, borrowed) `Proxy` object at `obj`: an owned `any`.
    pub(super) fn proxy_view_target(&mut self, pd: DefId, obj: &Place) -> Place {
        let m = self.class_method(pd, velt_common::std_key!(proxy_target));
        let f = self.cx.func_for_direct(m, vec![], self.mode);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let held = Place::local(self.temp(avt));
        let abi = self.cx.ret_abi(any, None);
        let this = Operand::Copy(obj.clone());
        match abi.out {
            Some(_) => {
                let a = self.addr(held.clone());
                self.call(Callee::Func(f), vec![this, a], None, false);
            }
            None => self.call(Callee::Func(f), vec![this], Some(held.clone()), false),
        }
        held
    }

    /// The `(data, table)` of the `any` for the untagged `Proxy` object `u` (owned): the
    /// object itself with the `Proxy` table `table`, or, for a view, the `any` it views (a
    /// new reference to it; the view is released).
    pub(super) fn proxy_or_view_parts(&mut self, u: Operand, table: Operand) -> (Operand, Operand) {
        let (d, t) = (self.temp(Ty::Ptr), self.temp(Ty::Ptr));
        if self.cx.view_fn().is_none() {
            self.assign(Place::local(d), Rvalue::Use(u));
            self.assign(Place::local(t), Rvalue::Use(table));
            return (
                Operand::Copy(Place::local(d)),
                Operand::Copy(Place::local(t)),
            );
        }
        let (pd, pty) = self.proxy_def();
        let obj = Place::local(self.temp(Ty::Ptr));
        self.assign(obj.clone(), Rvalue::Use(u));
        let b = self.proxy_is_view(pd, &obj);
        let (yes, no, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(b, yes, no);
        self.switch_to(yes);
        let held = self.proxy_view_target(pd, &obj);
        self.drop_glue(obj.clone(), pty);
        let hd = Operand::Copy(proj(&held, Proj::Field(0)));
        let ht = Operand::Copy(proj(&held, Proj::Field(1)));
        self.assign(Place::local(d), Rvalue::Use(hd));
        self.assign(Place::local(t), Rvalue::Use(ht));
        self.goto(join);
        self.switch_to(no);
        self.assign(Place::local(d), Rvalue::Use(Operand::Copy(obj)));
        self.assign(Place::local(t), Rvalue::Use(table));
        self.goto(join);
        self.switch_to(join);
        (
            Operand::Copy(Place::local(d)),
            Operand::Copy(Place::local(t)),
        )
    }
}

impl super::Cx<'_> {
    /// The class of the `Proxy` module whose glue a view of a nothing behind an interface has
    /// (view_options.rs `nothing_table_type`): any class would do, as the glue of one that may be
    /// a proxy drops, shares and prints the view itself. No program names this one.
    pub(super) fn nothing_carrier(&mut self) -> Option<TyId> {
        if let Some(t) = self.nothing_carrier {
            return t;
        }
        let is = |d: &hir::Def| matches!(d, hir::Def::Adt(a) if a.name == NOTHING_CARRIER);
        let found = self.hir.all_defs().iter().position(is);
        let t = found.map(|i| self.intern(TyKind::Adt(DefId(i as u32), vec![])));
        self.nothing_carrier = Some(t);
        t
    }

    /// The prelude's `Proxy[PROXY_VIEW]`, in a program that has loaded `Proxy`.
    pub(super) fn view_fn(&mut self) -> Option<DefId> {
        crate::lower::record::answer("view_fn", (), || self.find_view_fn())
    }

    fn find_view_fn(&mut self) -> Option<DefId> {
        if let Some(f) = self.view_fn {
            return f;
        }
        let found = self.hir.all_defs().iter().position(|d| match d {
            hir::Def::Fn(f) => f.name == PROXY_VIEW && f.params.len() == 1,
            _ => false,
        });
        let f = found.map(|i| DefId(i as u32));
        // A program whose casts make views, where sema demanded the table of views, but whose
        // `Proxy` has no view maker: a build by units whose walk didn't reach it (std's unit has
        // a stub of `Proxy` there). Without it every cast that should make a view would throw
        // `TypeError: the value is not a V`, so the build refuses and is built whole-program
        // (`crate::refusing`).
        let views = !self.hir.object_views().pairs.is_empty()
            && (self.hir.hooks_demanded()).contains(velt_common::std_hooks::hook_index::view_get);
        if f.is_none() && views {
            crate::refusing::refuse("the `Proxy` class without `[PROXY_VIEW]`");
        }
        self.view_fn = Some(f);
        f
    }
}
