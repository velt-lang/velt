//! Frozen marks (#2623, rt_abi.md "Counted objects", `RC_FROZEN`): an object type in
//! `hir::Program::freezable` is a counted object whose count word carries bit 60 once
//! `Object.freeze` froze the object (`Intrinsic::Freeze`); `Intrinsic::IsFrozen` reads it, and
//! sema tests it before each write of the type. Such a type's release compares the count
//! without the bit (`release_frozen`, and the weak release masks it too); every uniqueness test
//! keeps comparing the whole word with 1, so a frozen object is never unique and is never
//! written in place by copy-on-write. Lock sets never hold one (boxing/locks.rs). An array type
//! `Object.freeze` is given a value of (#3513) is one too (`Boxing::frozen_arrays`): counted from
//! the next lowering pass on, its box's count word carrying the mark.
//!
//! A typed proxy or a view keeps no mark: `Object.freeze` and `Object.isFrozen` of one go to the
//! object behind it, through proxies of proxies (`FnLower::behind_proxy`, #4730). That may be a record,
//! a view's of what `JSON.parse` made, whose mark is its map's (std/lang/record/frozen.velt, #8282).

mod record;

use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, ice, FnLower, ScopeKind};
use crate::vir::Terminator;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};
use velt_sema::hir::{self, TyId, TyKind};

/// The start of the names of std/lang/hooks/frozen.velt's functions, the errors of a write to a
/// frozen value: a call of one from the program's code is a [`FnLower::frozen_fault`] (the
/// hooks' own calls of each other are ordinary).
pub(super) const FROZEN_HOOKS: &str = concat!(velt_common::std_dir!(lang_hooks), "frozen::");

/// How an uncaught error is reported (`FnLower::uncaught_error`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UncaughtVia {
    /// Here, as the function's code.
    Inline,
    /// By a call of `Glue::Uncaught` ([`FnLower::frozen_fault`]).
    Glue,
    /// As `Glue`, an `any` error as the `Error` it can only be ([`FnLower::json_fault`]).
    StdErrorGlue,
}

/// Node's message of a write of a key a frozen object has, around the key.
pub(super) const FROZEN_KEY: (&str, &str) = (
    "Cannot assign to read only property '",
    "' of object '#<Object>'",
);
/// The same of a key it doesn't have.
pub(super) const FROZEN_ADD: (&str, &str) = ("Cannot add property ", ", object is not extensible");

/// The frozen bit of a counted object's count word.
pub(super) const FROZEN: i128 = 1 << 60;

impl super::Cx<'_> {
    /// Is `t` a freezable object type (`hir::Program::freezable`), whose count word may carry
    /// [`FROZEN`]?
    pub(in crate::lower) fn freezable(&mut self, t: TyId) -> bool {
        if self.frozen_array(t) {
            return true;
        }
        if self.hir.freezable().is_empty() {
            return false;
        }
        let t = self.ph_rep(t);
        matches!(self.raw_kind(t), TyKind::Adt(d, _) if self.marked(crate::lower::std_defs::not_there::Mark::Freezable, *d))
            && self.boxed(t)
    }

    /// Is `t` an array type `Object.freeze` was given a value of (`Boxing::frozen_arrays`, #3513),
    /// counted, whose count word may carry [`FROZEN`]?
    pub(in crate::lower) fn frozen_array(&mut self, t: TyId) -> bool {
        if self.boxing.frozen_arrays.is_empty() {
            return false;
        }
        self.boxing.frozen_arrays.contains(&self.ph_rep(t)) && self.boxed(t)
    }
}

impl FnLower<'_, '_> {
    /// `Object.freeze(v)` of a freezable type's value (`Intrinsic::Freeze`): `v`, its mark set.
    pub(super) fn freeze_object(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        if let TyKind::Dyn(i, _) = self.cx.kind(t) {
            return self.freeze_iface_value(a, i, t);
        }
        // An array type: counted from the next pass on, with its mark (#3513).
        if matches!(self.cx.raw_kind(t), TyKind::Array(_)) {
            let r = self.cx.ph_rep(t);
            self.cx.facts.frozen_arrays.insert(r);
            // Std's code that asks whether an array is frozen (`Reflect.set`).
            self.cx.note_std_use("frozenArrays");
        }
        // The value is moved in and handed back owned, so a result nothing takes (the
        // statement `Object.freeze(x);` of an `x` not used again) is dropped with the
        // statement's temporaries.
        let v = self.consume(a);
        if self.dead() || !self.cx.freezable(t) || !self.cx.counted(t) {
            return self.own_value(v, t);
        }
        // A boxed object type's value is the pointer to its payload.
        let v = self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
        let mark = |lw: &mut Self| {
            let p = lw.count_ptr(v.clone(), t);
            lw.set_frozen(p);
        };
        match self.proxied(t) {
            true => self.proxy_split(
                &v,
                |lw, u| {
                    lw.cx.note_std_use("recordFrozen");
                    lw.behind_proxy(
                        u,
                        false,
                        |lw, data| lw.set_frozen(data),
                        |lw, r, v| {
                            hooks::record_freeze(lw, [v], ty::Record::arg(r)).emit(lw);
                        },
                    )
                },
                mark,
            ),
            false => mark(self),
        }
        self.own_value(v, t)
    }

    /// Set the frozen mark of the counted object at `p`.
    fn set_frozen(&mut self, p: Operand) {
        let c = self.count_place(p);
        let n = Rvalue::Binary(
            BinOp::BitOr,
            Operand::Copy(c.clone()),
            cint(FROZEN, Ty::U64),
        );
        let n = self.rvalue_temp(Ty::U64, n);
        self.assign(c, Rvalue::Use(n));
    }

    /// Is the counted object at `p` marked frozen?
    fn has_frozen(&mut self, p: Operand) -> Operand {
        let c = self.count_place(p);
        let bit = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, Operand::Copy(c), cint(FROZEN, Ty::U64)),
        );
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64)))
    }

    /// May a value of type `t` be a typed proxy or a view, in a program that has the hook that
    /// finds the object behind one (sema demands it with `Ctx::frozen_through_proxy`)?
    fn proxied(&mut self, t: TyId) -> bool {
        self.cx.proxiable(t)
            && self
                .cx
                .std_hook_callable(velt_common::std_hook!(proxy_innermost))
    }

    /// `then` on the data pointer of the object behind the `Proxy` object `u` (a view's object, a
    /// typed proxy's target, through proxies of proxies), where it is of a type that keeps a
    /// frozen mark; nothing for any other. `write`: nor for a proxy with a `set` trap.
    /// `record`: on a record there and the type of its values.
    fn behind_proxy(
        &mut self,
        u: Operand,
        write: bool,
        then: impl Fn(&mut Self, Operand),
        record: impl Fn(&mut Self, Operand, TyId),
    ) {
        let any = self.cx.any_ty();
        let table = self.proxy_table();
        let held = self.any_from_parts(&u, &table);
        let avt = self.cx.ty(any);
        let inner = Place::local(self.temp(avt));
        let held = ty::Any::arg(self.addr(held));
        let hook = match write {
            true => hooks::proxy_write_innermost,
            false => hooks::proxy_innermost,
        };
        hook(self, held).emit_to(self, inner.clone());
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let o = crate::lower::record::never_kept("the types that keep a frozen mark");
        let defs: Vec<hir::DefId> = (0..self.cx.hir.all_defs(o).len() as u32)
            .map(hir::DefId)
            .filter(|d| {
                self.cx
                    .marked(crate::lower::std_defs::not_there::Mark::Freezable, *d)
            })
            .collect();
        let done = self.new_block();
        for d in defs {
            let m = self.cx.intern(TyKind::Adt(d, vec![]));
            let generic = self.cx.adt_def(d).generics > 0;
            if generic || !self.cx.freezable(m) || !self.cx.counted(m) {
                continue;
            }
            let m = self.cx.canon(m);
            let want = self.vtable_addr(super::glue::VtableKey::Impl(imp, m));
            let table = Operand::Copy(proj(&inner, Proj::Field(1)));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, table, want));
            let (yes, next) = (self.new_block(), self.new_block());
            self.branch(is, yes, next);
            self.switch_to(yes);
            then(self, Operand::Copy(proj(&inner, Proj::Field(0))));
            self.goto(done);
            self.switch_to(next);
        }
        if let Some(t) = self.frozen_record() {
            let want = self.vtable_addr(super::glue::VtableKey::Impl(imp, t));
            let table = Operand::Copy(proj(&inner, Proj::Field(1)));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, table, want));
            let yes = self.new_block();
            self.branch(is, yes, done);
            self.switch_to(yes);
            let data = Operand::Copy(proj(&inner, Proj::Field(0)));
            let data = self.copy_to_temp(data, Ty::Ptr);
            let r = self.any_this(data, t);
            record(self, r, any);
        }
        self.goto(done);
        self.switch_to(done);
        self.drop_glue(inner, any);
    }

    /// `Object.freeze(v)` of a value of interface `i` (type `t`) every implementation of which
    /// is a freezable counted type (sema's `iface_marked`): `v`, the mark of the object it holds
    /// (the one its adapters wrap) set.
    fn freeze_iface_value(&mut self, a: &hir::Expr, i: hir::DefId, t: TyId) -> Operand {
        let v = self.consume(a);
        if self.dead() {
            return self.own_value(v, t);
        }
        let (hir, all) = (self.cx.hir, self.cx.impls_of(i));
        let impls: Vec<TyId> = (all.iter().map(|&k| hir.imp(k)))
            .filter(|m| !matches!(self.cx.kind(m.ty), TyKind::Dyn(..)))
            .filter(|m| !self.cx.is_adapter(m.ty))
            .map(|m| m.ty)
            .collect();
        for m in impls {
            if !self.cx.freezable(m) || !self.cx.counted(m) {
                ice("`Object.freeze` of an interface value with an implementation that keeps no frozen mark");
            }
        }
        let p = self.place_of(v, t);
        let inner = self.through_adapters(&p, t);
        let data = Operand::Copy(proj(&inner, Proj::Field(0)));
        let data = self.proxy_untag(data);
        let c = self.count_place(data);
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(
                BinOp::BitOr,
                Operand::Copy(c.clone()),
                cint(FROZEN, Ty::U64),
            ),
        );
        self.assign(c, Rvalue::Use(n));
        self.own_value(Operand::Copy(p), t)
    }

    /// `Object.isFrozen(v)` of an object type's value (`Intrinsic::IsFrozen`): its mark, or
    /// `false` for a type that is not freezable (none of its values can be frozen). `write`: asked
    /// before a write, `false` for a proxy with a `set` trap, which the write runs.
    pub(super) fn is_frozen(&mut self, a: &hir::Expr, write: bool) -> Operand {
        let no = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        let t = self.sub(a.ty);
        // At an instance of a generic body (#5092), a value sema refuses outside generics (an
        // optional, a union, an `any`) is refused here too, unless it can only be primitives
        // (`null`, `undefined` and primitives are frozen).
        // Before a write only one that may hold a marked object is: an `any`'s own write tests it.
        if t != a.ty && !(write && !self.may_hold_frozen(t)) {
            match self.instance_frozen(t) {
                Some(true) => {
                    let _ = self.expr(a);
                    return Operand::Const(crate::vir::Const::Bool(true), Ty::Bool);
                }
                Some(false) => {
                    self.refuse_is_frozen(t, a.span);
                    let _ = self.expr(a);
                    return no;
                }
                None => {}
            }
        }
        if let TyKind::Dyn(i, _) = self.cx.kind(t) {
            return self.iface_is_frozen(a, i, t);
        }
        // A primitive, at an instance of a generic body (#5092): `true`, as in Node and as sema
        // answers outside generics.
        if primitive(self.cx.kind(t)) && !write {
            let _ = self.expr(a);
            return Operand::Const(crate::vir::Const::Bool(true), Ty::Bool);
        }
        if !self.cx.freezable(t) || !self.cx.counted(t) {
            let _ = self.expr(a);
            return no;
        }
        // An object in a field of a view or a typed proxy has no place there: it is read.
        let v = match self.proxied(t) || self.proxy_field_root(a) {
            true => self.expr(a),
            false => Operand::Copy(self.place_expr(a)),
        };
        if self.dead() {
            return no;
        }
        if !self.proxied(t) {
            let p = self.count_ptr(v, t);
            return self.has_frozen(p);
        }
        let v = self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(no));
        let into = |lw: &mut Self, p: Operand| {
            let is = lw.has_frozen(p);
            lw.assign(out.clone(), Rvalue::Use(is));
        };
        self.proxy_split(
            &v,
            |lw, u| {
                lw.behind_proxy(u, write, into, |lw, r, v| {
                    let r = ty::Record::arg(r);
                    let is = hooks::record_is_frozen(lw, [v], r).emit(lw).op();
                    lw.assign(out.clone(), Rvalue::Use(is));
                })
            },
            |lw| {
                let p = lw.count_ptr(v.clone(), t);
                into(lw, p);
            },
        );
        Operand::Copy(out)
    }

    /// At an instance of a generic body, what `Object.isFrozen` of a value of type `t` is where
    /// sema would refuse it outside generics: `Some(true)` for an optional or a union that can
    /// only hold primitives, `null` or `undefined` (all frozen; `never | undefined` included),
    /// `Some(false)` for one that may hold an object, or for an `any` / `unknown` value, which
    /// is refused ([`Self::refuse_is_frozen`]), `None` for every other type (answered below).
    fn instance_frozen(&mut self, t: TyId) -> Option<bool> {
        if self.cx.is_dynamic(t) {
            return Some(false);
        }
        match self.cx.kind(t) {
            TyKind::Option(..) => {}
            _ if self.cx.is_union(t) => {}
            _ => return None,
        }
        Some(self.only_primitives(t, 0))
    }

    /// Can a value of `t` only be a primitive, `null` or `undefined`: through optionals and
    /// unions, nested ones too (`number | string | null`)?
    fn only_primitives(&mut self, t: TyId, depth: u32) -> bool {
        let t = self.sub(t);
        if depth > 8 {
            return false;
        }
        match self.cx.kind(t) {
            TyKind::Option(p, _) => self.only_primitives(p, depth + 1),
            TyKind::Never => true,
            _ if self.cx.is_union(t) => {
                let members = self.union_members(t);
                members
                    .into_iter()
                    .all(|m| self.only_primitives(m, depth + 1))
            }
            k => primitive(k),
        }
    }

    /// Is `t` an optional or a union one of whose members keeps a frozen mark?
    fn may_hold_frozen(&mut self, t: TyId) -> bool {
        let t = self.sub(t);
        match self.cx.kind(t) {
            TyKind::Option(p, _) => {
                let p = self.sub(p);
                self.cx.freezable(p) || self.may_hold_frozen(p)
            }
            _ if self.cx.is_union(t) => (self.union_members(t).into_iter())
                .any(|m| self.cx.freezable(m) || self.may_hold_frozen(m)),
            _ => false,
        }
    }

    /// `t` as the program writes it: a union's and an optional's members by their own names
    /// (`number | string | null`, where the union's own name says `f64`).
    fn frozen_shown(&mut self, t: TyId, depth: u32) -> String {
        let t = self.sub(t);
        if depth > 8 {
            return self.any_target_name(t);
        }
        match self.cx.kind(t) {
            TyKind::Option(p, n) => format!("{}{}", self.frozen_shown(p, depth + 1), n.suffix()),
            _ if self.cx.is_union(t) => {
                let members = self.union_members(t);
                let parts: Vec<String> = (members.into_iter())
                    .map(|m| self.frozen_shown(m, depth + 1))
                    .collect();
                parts.join(" | ")
            }
            TyKind::Int(_) | TyKind::Float(_) => "number".to_string(),
            _ => self.any_target_name(t),
        }
    }

    /// The instance error for `Object.isFrozen`, `Object.isSealed` or `Object.isExtensible` (one
    /// intrinsic, so the message names all three) of a value of type `t` at `span` in a generic
    /// body: what sema says of such a value outside generics, labelled with the call that made
    /// the instance.
    fn refuse_is_frozen(&mut self, t: TyId, span: velt_common::Span) {
        const ASKED: &str = "`Object.isFrozen` (`isSealed`, `isExtensible`)";
        let dynamic = self.cx.is_dynamic(t);
        let shown = match dynamic {
            true => "`any` or `unknown` value".to_string(),
            false => format!("`{}`", self.frozen_shown(t, 0)),
        };
        let message = match dynamic {
            true => format!("{ASKED} of an {shown} is not supported yet (#924)"),
            false => format!("{ASKED} of a {shown} is not supported yet"),
        };
        let mut d = velt_common::Diagnostic::error(message, span);
        let site = self.cx.inst.site;
        if site != velt_common::Span::DUMMY && site != span {
            let article = if dynamic { "an" } else { "a" };
            d = d.with_label(site, format!("the value is {article} {shown} at this call"));
            let outer = self.cx.inst.outer;
            if outer != velt_common::Span::DUMMY && outer != site {
                d = d.with_label(outer, "in the instance this call made");
            }
        }
        let d = d.with_note(
            "at this instantiation the value may be an object Velt can't ask for its frozen mark \
             (an optional or a union that may hold one, or an `any` value); outside generics the \
             call is refused the same way: narrow the value to one object type first",
        );
        if !super::any_cast_lacks::same_error(&self.cx.instance_errors, &d) {
            self.cx.instance_errors.push(d);
        }
    }

    /// `Object.isFrozen(v)` of a value of interface `i` (type `t`, #5060): the mark of the object
    /// it holds (the one its adapters wrap) when that object is of an implementation keeping one
    /// (a freezable counted type, told by its table), else `false`.
    fn iface_is_frozen(&mut self, a: &hir::Expr, i: hir::DefId, t: TyId) -> Operand {
        let no = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        let (hir, all) = (self.cx.hir, self.cx.impls_of(i));
        let marked: Vec<(u32, TyId)> = (all.iter().map(|&k| (k, hir.imp(k).ty)))
            .filter(|(_, m)| !matches!(self.cx.kind(*m), TyKind::Dyn(..)))
            .collect::<Vec<_>>()
            .into_iter()
            .filter(|&(_, m)| self.cx.freezable(m) && self.cx.counted(m))
            .collect();
        if marked.is_empty() {
            let _ = self.expr(a);
            return no;
        }
        let place = self.place_expr(a);
        if self.dead() {
            return no;
        }
        let inner = self.through_adapters(&place, t);
        let table = Operand::Copy(proj(&inner, Proj::Field(1)));
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(no));
        let done = self.new_block();
        for (index, m) in marked {
            let want = self.vtable_addr(super::glue::VtableKey::Impl(index, m));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, table.clone(), want));
            let (yes, next) = (self.new_block(), self.new_block());
            self.branch(is, yes, next);
            self.switch_to(yes);
            let data = Operand::Copy(proj(&inner, Proj::Field(0)));
            let data = self.proxy_untag(data);
            let c = self.count_place(data);
            let bit = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitAnd, Operand::Copy(c), cint(FROZEN, Ty::U64)),
            );
            let set = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64)));
            self.assign(out.clone(), Rvalue::Use(set));
            self.goto(done);
            self.switch_to(next);
        }
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Whether the value of type `t` at `place` (an `any`'s object, in its write glue) is frozen:
    /// `None` for a type whose values are never frozen (no test is made).
    pub(super) fn frozen_test(&mut self, place: &Place, t: TyId) -> Option<Operand> {
        if !self.cx.freezable(t) || !self.cx.counted(t) {
            return None;
        }
        let p = self.count_ptr(Operand::Copy(place.clone()), t);
        let c = self.count_place(p);
        let bit = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, Operand::Copy(c), cint(FROZEN, Ty::U64)),
        );
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64))))
    }

    /// Branch on `frozen` ([`Self::frozen_test`]), `on_frozen` ending its block; the code after
    /// this continues where the value is not frozen.
    pub(super) fn unless_frozen(
        &mut self,
        frozen: &Option<Operand>,
        on_frozen: impl FnOnce(&mut Self),
    ) {
        let Some(f) = frozen else {
            return;
        };
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(f.clone(), yes, no);
        self.switch_to(yes);
        on_frozen(self);
        self.switch_to(no);
    }

    /// A write through `any` of the field named by the string at address `key` of a frozen
    /// object (any_set_site.rs, record_view.rs): Node's `TypeError: Cannot assign to read only
    /// property 'f' of object '#<Object>'`, a runtime fault as `frozen_fault`'s: thrown to the
    /// `catch` of this function that takes it, else Node's `Uncaught TypeError: …` report. Ends the
    /// block.
    pub(super) fn frozen_key_fault(&mut self, key: &Operand) {
        self.type_error_key_fault(FROZEN_KEY.0, key, FROZEN_KEY.1);
    }

    /// Node's `TypeError: <before><key><after>`, the key the string at address `key`, as a
    /// runtime fault as `frozen_key_fault`'s. Ends the block.
    pub(super) fn type_error_key_fault(&mut self, before: &str, key: &Operand, after: &str) {
        if self.dead() || self.throw_type_error_key(before, (key, None), after) {
            return;
        }
        self.record_throw_loc();
        let key = key.clone();
        self.report_uncaught_with(|lw, buf| {
            lw.push_text(buf, "TypeError: ");
            lw.push_text(buf, before);
            lw.push_str(buf, key);
            lw.push_text(buf, after);
        });
        self.exit_uncaught();
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
    }

    /// Release one reference to the counted object `p` of a freezable type: `last` runs when it
    /// was the only one (the count without [`FROZEN`] is 1); otherwise the count goes down,
    /// keeping the bit.
    pub(super) fn release_frozen(&mut self, p: Operand, last: impl FnOnce(&mut Self)) {
        let c = self.count_place(p);
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(c.clone())));
        let k = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, n.clone(), cint(!FROZEN, Ty::U64)),
        );
        let one = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, k, cint(1, Ty::U64)));
        let (last_bb, dec_bb, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(one, last_bb, dec_bb);
        self.switch_to(last_bb);
        last(self);
        self.goto(join);
        self.switch_to(dec_bb);
        let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, n, cint(1, Ty::U64)));
        self.assign(c, Rvalue::Use(m));
        self.goto(join);
        self.switch_to(join);
    }

    /// Is a call of the function named `callee` from this body a [`Self::frozen_fault`]: one of
    /// [`FROZEN_HOOKS`] from the program's code, or one of `ToString`'s (velt_common
    /// `std_hooks::text_faults`, #4376) from any function that is none of them?
    pub(super) fn fault_call(&self, callee: &str) -> bool {
        use velt_common::std_hooks::is_text_fault;
        if callee.starts_with(FROZEN_HOOKS) {
            return self.user_body;
        }
        is_text_fault(callee)
            && !(self.cx.cur_def).is_some_and(
                |d| matches!(self.cx.hir.def(d), hir::Def::Fn(f) if is_text_fault(&f.name)),
            )
    }

    /// The call `call` makes of an error of a write to a frozen value (std/lang/hooks/frozen.velt;
    /// #3513), or of `ToString`'s (#4376). It is a runtime fault outside the typed throw sets,
    /// the way a call through `any` of a value that is no function is (any_not_fn.rs, #3967).
    /// Its `TypeError` goes to the innermost `catch` of this function when that `catch` takes
    /// one. Anywhere else it ends the process with Node's `Uncaught TypeError: …` report: it
    /// never leaves the function.
    pub(super) fn frozen_fault(&mut self, call: impl FnOnce(&mut Self) -> Operand) -> Operand {
        self.fault_as(UncaughtVia::Glue, call)
    }

    /// [`Self::frozen_fault`] of a call of `callee`, one of `JSON.stringify`'s
    /// (`is_json_fault`): its error is an `any`, which only the program's own code can make
    /// anything but one of std's errors (a `toJSON`, a getter or a trap that throws). In a
    /// program none of whose functions throws, an uncaught one is reported as the `Error` it is
    /// (`UncaughtVia::StdErrorGlue`), without what writes any other value.
    ///
    /// In a program whose proxies' traps may throw, the error a trap threw is the program's own:
    /// it goes to the `catch` of this function that takes its class, or leaves the function when
    /// its error type does (velt_sema `json_trap_src`, #5424); any other error is as above
    /// (`any_error_into`).
    pub(super) fn json_fault(&mut self, call: impl FnOnce(&mut Self) -> Operand) -> Operand {
        if self.user_body && self.cx.trap_errors() && self.error_leaves() {
            return call(self);
        }
        let via = match self.user_throws() {
            true => UncaughtVia::Glue,
            false => UncaughtVia::StdErrorGlue,
        };
        self.fault_as(via, call)
    }

    /// Does a function of the program throw anything but one of std's errors? With one error type for all
    /// each says that it may. There an `any` that is an `Error` is reported as one whatever its class, and
    /// what is asked is whether the program throws, or gives std to throw, a value that is none: velt_sema
    /// notes it (`note_thrown`).
    pub(super) fn user_throws(&mut self) -> bool {
        if self.cx.hir.types().one_error.is_some() {
            return self.cx.std_used(super::thrown_value::USED);
        }
        crate::lower::record::answer("user_throws", (), |o| {
            self.cx.hir.all_defs(o).iter().any(|d| match d {
                hir::Def::Fn(f) if !f.name.starts_with("std/") => {
                    f.throws.is_some_and(|t| !self.std_errors_only(t))
                }
                _ => false,
            })
        })
    }

    /// Does an error thrown here reach a `catch` of this function, or leave the function?
    fn error_leaves(&mut self) -> bool {
        let handler = (self.scopes.iter().enumerate().rev())
            .filter(|(i, _)| !self.left_by_edge(*i))
            .find_map(|(_, s)| match s.kind {
                ScopeKind::Try { .. } => Some(true),
                ScopeKind::Uncaught | ScopeKind::CatchesNothing => Some(false),
                _ => None,
            });
        handler.unwrap_or_else(|| self.may_leave(None).is_some())
    }

    /// Does error type `t` hold only std's classes (`Error`, `TypeError`, …), or nothing?
    fn std_errors_only(&mut self, t: TyId) -> bool {
        if self.cx.is_union(t) {
            return (0..self.union_len(t)).all(|k| {
                let m = self.cx.variant_tys(t, k)[0];
                self.std_errors_only(m)
            });
        }
        match self.cx.kind(t) {
            TyKind::Never => true,
            TyKind::Adt(d, _) => {
                self.cx.is_class(t)
                    && matches!(self.cx.hir.def(d), hir::Def::Adt(a) if a.name.starts_with("std/"))
            }
            _ => false,
        }
    }

    fn fault_as(&mut self, via: UncaughtVia, call: impl FnOnce(&mut Self) -> Operand) -> Operand {
        // With one error type for all such a call is one of a function that throws, as any other:
        // can_throw/ has seen it, and the error leaves this function.
        let one = self.cx.hir.types().one_error.is_some()
            && (self.throws.is_some() || self.never_throws.is_some());
        if one || self.routes_type_error() {
            return call(self);
        }
        self.push_scope(ScopeKind::Uncaught);
        let outlined = std::mem::replace(&mut self.uncaught_glue, via);
        let v = call(self);
        self.uncaught_glue = outlined;
        self.pop_uncaught();
        v
    }

    /// Ends the `ScopeKind::Uncaught` scope around a call: what it owns (the call's result and
    /// argument temporaries) is the enclosing scope's to drop, as if the scope had not been there.
    /// The uncaught `any` error at `p` of a [`Self::json_fault`] in a program whose own code
    /// throws nothing: one of std's errors, reported by `Error`'s `Glue::Uncaught` (no glue that
    /// writes any value, which would change what the program's hot code inlines).
    pub(super) fn uncaught_std_error(&mut self, p: Place) {
        let any = self.cx.any_ty();
        let Some(e) = self.cx.prelude_error() else {
            return self.terminate(vir::Terminator::Unreachable);
        };
        let et = self.cx.intern(TyKind::Adt(e, vec![]));
        let hit = self.instance_test(&p, any, e);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(hit, yes, no);
        self.switch_to(yes);
        let obj = self.downcast_value(Operand::Copy(p), (any, et), true, false);
        let via = std::mem::replace(&mut self.uncaught_glue, UncaughtVia::Glue);
        self.uncaught_error(obj, et);
        self.uncaught_glue = via;
        self.switch_to(no);
        match self.uncaught_glue {
            UncaughtVia::StdErrorGlue => self.terminate(vir::Terminator::Unreachable),
            // (Were can_throw/ wrong of the function too, the program ends, without its value.)
            _ => self.panic_msg("Uncaught error"),
        }
    }

    pub(super) fn pop_uncaught(&mut self) {
        let Some(s) = self.scopes.pop() else {
            ice("an uncaught scope's end without the scope");
        };
        match self.scopes.last_mut() {
            Some(outer) => outer.drops.extend(s.drops),
            None if s.drops.is_empty() => {}
            None => ice("an uncaught scope owning temporaries with no scope around it"),
        }
    }

    /// The report shared by all exits with an uncaught error of type `ty`.
    /// `uncaught_error` passes a pointer value directly and other errors by address.
    pub(super) fn uncaught_body(&mut self, err: vir::Local, ty: TyId) {
        let vt = self.cx.ty(ty);
        let ep = match vt {
            Ty::Ptr => Place::local(err),
            _ => proj(&Place::local(err), Proj::Deref(vt)),
        };
        self.report_uncaught(&ep, ty);
        if vt != Ty::Unit {
            self.drop_glue(ep, ty);
        }
        self.exit_uncaught();
        if !self.dead() {
            self.terminate(vir::Terminator::Unreachable);
        }
    }

    /// The frozen bit of the counted object `from`, copied onto `to` (the transfer glue's copy of
    /// a freezable type's object keeps it).
    pub(super) fn copy_frozen_mark(&mut self, from: Operand, to: Operand) {
        let c = self.count_place(from);
        let bit = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, Operand::Copy(c), cint(FROZEN, Ty::U64)),
        );
        let d = self.count_place(to);
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitOr, Operand::Copy(d.clone()), bit),
        );
        self.assign(d, Rvalue::Use(n));
    }
}

/// A primitive type: no object, so `Object.isFrozen` of it is `true`.
fn primitive(k: TyKind) -> bool {
    matches!(
        k,
        TyKind::Bool
            | TyKind::Str
            | TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Symbol
            | TyKind::Unit
            | TyKind::Literal(_)
            | TyKind::Simd(_)
    )
}
