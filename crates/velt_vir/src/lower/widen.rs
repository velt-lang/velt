//! Error values change type on their way to a handler: a callee's (or a `throw`'s) error type is
//! one member, or a subset, of the union the handler (a `catch` variable, the function's own
//! error type) holds (hir_encodings.md "Errors"). Widening is a move: tag the value with its
//! member's variant, re-tag a narrower union member by member, upcast a class (a no-op), or box
//! a value into `any`.
//! Unions built by substituting into generic unions may nest; members are found recursively.

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId, TyKind};

use super::operand::proj;
use super::{cint, ice, unit, FnLower, ScopeKind};
use crate::vir::{self, BinOp, BlockId, Const, Operand, Place, Proj, Rvalue, Ty};

/// The fewest members of a union whose tags are changed by a table (`FnLower::new_tags`).
const MIN_TABLE: u32 = 4;
/// The most types an `any` error is tested for in place (`FnLower::any_error_into`).
const MAX_TESTS: usize = 3;

impl FnLower<'_, '_> {
    /// Convert the owned error value `v` of concrete type `from` into type `to`; the result is
    /// owned by the caller (not registered as a temporary).
    pub(super) fn widen_error(&mut self, v: Operand, from: TyId, to: TyId) -> Operand {
        if from == to || self.dead() {
            return v;
        }
        // Into `E | null`: `null` stays `null`, a value is widened into the payload.
        if let TyKind::Option(payload, _) = self.cx.kind(to) {
            return self.widen_into_option(v, from, to, payload);
        }
        if self.cx.is_union(to) {
            let k = self
                .member_variant(to, from)
                .or_else(|| self.dynamic_member(to).filter(|_| !self.cx.is_union(from)));
            if let Some(k) = k {
                let payload_ty = self.cx.variant_tys(to, k)[0];
                let p = self.widen_error(v, from, payload_ty);
                return self.union_value(to, k, p, payload_ty);
            }
        }
        if self.cx.is_union(from) {
            return self.retag(v, from, to);
        }
        if self.cx.is_class(from) && self.cx.is_class(to) {
            return v;
        }
        // `any` and `unknown` are one value (a function's error through `any` reaching an
        // `unknown`, any_threw.rs).
        if self.cx.is_dynamic(to) && self.cx.is_dynamic(from) {
            return v;
        }
        // What a call through an `any` threw, where every error is an `Error`: the object in it.
        if self.is_every_error(to, from) {
            return self.any_error_into(v, to);
        }
        // A `catch` in std that knows the classes its `try` throws, where all throw the one error
        // type: the class of the object says which it is.
        if self.cx.hir.types().one_error == Some(from) && self.cx.is_union(to) {
            let any = self.cx.any_ty();
            let boxed = self.widen_error(v, from, any);
            return self.any_error_into(boxed, to);
        }
        // Into `any` (or `unknown`): boxed through the implementation every type has, as a
        // conversion to `any` is (`throw(e: any)` of a generator, a `try` that throws an
        // `AppErr` and an `any`).
        if self.cx.is_dynamic(to) && !self.cx.is_dynamic(from) {
            if let Some(i) = self.cx.hir.any_impl() {
                // Owned by the caller: not a temporary of the statement. An error sema would
                // unpack on its way into `any` (the `LoadError | null` of a promise one
                // `reject(null)` also rejects) is its payload or its `null`, as an `any` assigned
                // from it is: boxed as the option, `instanceof` and `catch` saw no class.
                let w = match self.any_unpacks(from) {
                    true => self.any_unpack(v, from, to),
                    false => self.value_to_dyn(v, from, to, i),
                };
                if let Operand::Copy(p) = &w {
                    self.take_temp(p);
                }
                return w;
            }
        }
        ice(format_args!(
            "cannot convert error `{}` to `{}`",
            self.cx.type_name(from),
            self.cx.type_name(to)
        ))
    }

    /// The variant of union `u` that can hold an error of type `m`: `m` itself, a union member
    /// containing it, a base class of it, or its class at other type arguments.
    pub(super) fn member_variant(&mut self, u: TyId, m: TyId) -> Option<u32> {
        let n = self.union_len(u);
        let members: Vec<TyId> = (0..n).map(|k| self.cx.variant_tys(u, k)[0]).collect();
        if let Some(k) = members.iter().position(|&p| p == m) {
            return Some(k as u32);
        }
        if let Some(k) = members
            .iter()
            .position(|&p| self.cx.is_union(p) && self.member_variant(p, m).is_some())
        {
            return Some(k as u32);
        }
        if self.cx.is_union(m) {
            return None;
        }
        let bases = self.cx.bases_of(m);
        if let Some(k) = members.iter().position(|p| bases.contains(p)) {
            return Some(k as u32);
        }
        // `m`'s class at other type arguments: what a function that calls itself at a growing
        // type argument throws, behind a test no such instance passes (#1251; velt_sema
        // throws/infer.rs). Never thrown, and taken as a class alone is ([`Self::widen_error`]).
        let class = self.error_class(m)?;
        let same = members
            .iter()
            .position(|&p| self.error_class(p) == Some(class));
        same.map(|k| k as u32)
    }

    fn error_class(&mut self, t: TyId) -> Option<DefId> {
        match self.cx.kind(t) {
            TyKind::Adt(d, _) if self.cx.is_class(t) => Some(d),
            _ => None,
        }
    }

    /// The variant of union `u` that holds `any` / `unknown`, if one does.
    pub(super) fn dynamic_member(&mut self, u: TyId) -> Option<u32> {
        let n = self.union_len(u);
        (0..n).find(|&k| {
            let p = self.cx.variant_tys(u, k)[0];
            self.cx.is_dynamic(p)
        })
    }

    pub(super) fn union_len(&mut self, u: TyId) -> u32 {
        match self.cx.kind(u) {
            TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len() as u32,
            _ => ice("union length of a non-union"),
        }
    }

    /// Union value of type `u` in variant `k` holding `payload` (of type `payload_ty`).
    pub(super) fn union_value(
        &mut self,
        u: TyId,
        k: u32,
        payload: Operand,
        payload_ty: TyId,
    ) -> Operand {
        let base = self.cx.ty(u);
        let view = self.cx.view(u, k);
        let t = self.temp(base);
        let vp = proj(&Place::local(t), Proj::Cast(view));
        self.assign(
            proj(&vp, Proj::Field(0)),
            Rvalue::Use(cint(k as i128, Ty::U32)),
        );
        if self.cx.ty(payload_ty) != Ty::Unit {
            self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(payload));
        }
        Operand::Copy(Place::local(t))
    }

    /// The tag in union `to` of each member of union `from`, where widening changes nothing but
    /// the tag: every member is a class, whose payload both hold at one place. `None` for other
    /// unions, for a few members ([`MIN_TABLE`]), and where a value may be no member.
    pub(super) fn new_tags(&mut self, from: TyId, to: TyId) -> Option<Rc<[u32]>> {
        super::record::answer("new_tags", (from, to), |_| self.kept_new_tags(from, to))
    }

    fn kept_new_tags(&mut self, from: TyId, to: TyId) -> Option<Rc<[u32]>> {
        if let Some(known) = self.cx.new_tags.get(&(from, to)) {
            return known.clone();
        }
        let tags = self.find_new_tags(from, to).map(Rc::from);
        self.cx.new_tags.insert((from, to), tags.clone());
        tags
    }

    fn find_new_tags(&mut self, from: TyId, to: TyId) -> Option<Vec<u32>> {
        let n = self.union_len(from);
        if n < MIN_TABLE || !self.cx.is_union(to) || self.may_be_undefined(from) {
            return None;
        }
        let at = |lw: &mut Self, u: TyId, k: u32| {
            let view = lw.cx.view(u, k);
            lw.cx.aggs[view.0 as usize].fields.get(1).copied()
        };
        let place = at(self, from, 0)?;
        let mut own = FxHashMap::default();
        for k in 0..self.union_len(to) {
            own.entry(self.cx.variant_tys(to, k)[0]).or_insert(k);
        }
        let mut tags = Vec::with_capacity(n as usize);
        for k in 0..n {
            let m = self.cx.variant_tys(from, k)[0];
            if !self.cx.is_class(m) {
                return None;
            }
            let into = match own.get(&m) {
                Some(&k) => k,
                None => self.member_variant(to, m)?,
            };
            let held = self.cx.variant_tys(to, into)[0];
            if !self.cx.is_class(held)
                || at(self, from, k)? != place
                || at(self, to, into)? != place
            {
                return None;
            }
            tags.push(into);
        }
        (place.0 == Ty::Ptr).then_some(tags)
    }

    /// [`Self::retag`] where only the tag changes, to `tags` by the one it has: a load from a table
    /// and a copy of the object's pointer. Member by member it is a test and three blocks for
    /// each, wherever an error passes on: in a program with many error classes, whose functions
    /// throw most of them, that was the larger part of its code and grew with its square.
    fn retag_by_table(&mut self, v: Operand, from: TyId, to: TyId, tags: &[u32]) -> Operand {
        let vt = self.cx.ty(from);
        let src = Place::local(self.copy_to_temp(v, vt));
        let of = |p: &Place, view, i| proj(&proj(p, Proj::Cast(view)), Proj::Field(i));
        let (narrow, wide) = (self.cx.view(from, 0), self.cx.view(to, tags[0]));
        let dt = self.cx.ty(to);
        let dst = Place::local(self.temp(dt));
        let old = Operand::Copy(proj(&src, Proj::Field(0)));
        let same = tags.iter().enumerate().all(|(i, &t)| i as u32 == t);
        let new = match same {
            true => old,
            false => {
                let bytes = tags.iter().flat_map(|t| t.to_le_bytes()).collect();
                let table = Operand::Const(Const::Static(self.cx.static_bytes(bytes, 4)), Ty::Ptr);
                let i = self.rvalue_temp(Ty::U64, Rvalue::Cast(old, Ty::U64));
                let off = Rvalue::Binary(BinOp::Mul, i, cint(4, Ty::U64));
                let off = self.rvalue_temp(Ty::U64, off);
                let entry = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, table, off));
                let entry = self.operand_place(entry, Ty::Ptr);
                let tag = Rvalue::Use(Operand::Copy(proj(&entry, Proj::Deref(Ty::U32))));
                self.rvalue_temp(Ty::U32, tag)
            }
        };
        self.assign(of(&dst, wide, 0), Rvalue::Use(new));
        let payload = Operand::Copy(of(&src, narrow, 1));
        self.assign(of(&dst, wide, 1), Rvalue::Use(payload));
        Operand::Copy(dst)
    }

    /// Convert a union error member by member (`from` narrower than or nested in `to`).
    fn retag(&mut self, v: Operand, from: TyId, to: TyId) -> Operand {
        if let Some(tags) = self.new_tags(from, to) {
            return self.retag_by_table(v, from, to, &tags);
        }
        let vt = self.cx.ty(from);
        let src = self.copy_to_temp(v, vt);
        let dt = self.cx.ty(to);
        let dst = self.temp(dt);
        // `undefined`, which no member is, stays that in a wider union and in an `any`.
        let after = match (self.undefined_tag(to), self.cx.is_dynamic(to)) {
            (Some(tag), _) => self.when_undefined(&Place::local(src), from, |lw| {
                lw.assign(proj(&Place::local(dst), Proj::Field(0)), Rvalue::Use(tag));
            }),
            (None, true) => self.when_undefined(&Place::local(src), from, |lw| {
                lw.any_nothing_into(velt_sema::hir::Nothing::Undefined, &Place::local(dst));
            }),
            (None, false) => None,
        };
        let join = self.new_block();
        self.for_each_member(&Place::local(src), from, |lw, payload, m| {
            let w = lw.widen_error(payload, m, to);
            lw.assign(Place::local(dst), Rvalue::Use(w));
            lw.goto(join);
        });
        self.switch_to(join);
        self.unset_join(after);
        Operand::Copy(Place::local(dst))
    }

    /// Branch on the tag of the union value at `p` (of concrete type `u`) and run `each` with
    /// the payload and its type in every member's block (members that cannot hold a value,
    /// such as `never`, get an unreachable block). Leaves the builder in an unreachable block.
    pub(super) fn for_each_member(
        &mut self,
        p: &Place,
        u: TyId,
        mut each: impl FnMut(&mut Self, Operand, TyId),
    ) {
        let n = self.union_len(u);
        let tag = self.rvalue_temp(Ty::U32, Rvalue::Use(Operand::Copy(proj(p, Proj::Field(0)))));
        for k in 0..n {
            let m = self.cx.variant_tys(u, k)[0];
            let (this, next) = (self.new_block(), self.new_block());
            let is_k = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, tag.clone(), cint(k as i128, Ty::U32)),
            );
            self.branch(is_k, this, next);
            self.switch_to(this);
            if self.cx.is_never(m) {
                self.terminate(crate::vir::Terminator::Unreachable);
            } else {
                let payload = match self.cx.ty(m) {
                    Ty::Unit => unit(),
                    _ => {
                        let view = self.cx.view(u, k);
                        Operand::Copy(proj(&proj(p, Proj::Cast(view)), Proj::Field(1)))
                    }
                };
                each(self, payload, m);
            }
            self.switch_to(next);
        }
        self.no_member(u);
    }
}

impl FnLower<'_, '_> {
    /// The `null` (`nothing` is `Null`) or `undefined` of option type `to`: its own nothing, or
    /// (`T | null | undefined`, an option of a `T | null`) its payload's.
    fn nothing_into(&mut self, to: TyId, nothing: velt_sema::hir::Nothing) -> Operand {
        match self.cx.kind(to) {
            TyKind::Option(mid, own)
                if own != nothing && matches!(self.cx.kind(mid), TyKind::Option(..)) =>
            {
                let inner = self.nothing_into(mid, nothing);
                self.some_of(to, inner)
            }
            _ => self.none_value(to),
        }
    }

    /// [`FnLower::widen_error`] into the option type `to` (payload `tb`): an option `from` is
    /// branched on (its `null` is `to`'s), any other value is widened into the payload.
    fn widen_into_option(&mut self, v: Operand, from: TyId, to: TyId, tb: TyId) -> Operand {
        let TyKind::Option(fa, nothing) = self.cx.kind(from) else {
            let w = self.widen_error(v, from, tb);
            return self.some_of(to, w);
        };
        let (ft, tt) = (self.cx.ty(from), self.cx.ty(to));
        let src = self.copy_to_temp(v, ft);
        let dst = self.temp(tt);
        let is_some = self.option_is_some(&Place::local(src), from);
        let (some, none, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_some, some, none);
        self.switch_to(some);
        if self.cx.is_never(fa) {
            self.terminate(crate::vir::Terminator::Unreachable);
        } else {
            let p = self.some_payload(&Place::local(src), from);
            let w = self.widen_error(Operand::Copy(p), fa, tb);
            let w = self.some_of(to, w);
            self.assign(Place::local(dst), Rvalue::Use(w));
            self.goto(join);
        }
        self.switch_to(none);
        let n = self.nothing_into(to, nothing);
        self.assign(Place::local(dst), Rvalue::Use(n));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(Place::local(dst))
    }
}

impl FnLower<'_, '_> {
    /// The `any` error `v` of calls through `any`, leaving for error type `to`, which does not
    /// hold `any` (velt_sema `any_call_report`): an object of a class `to` holds, or a value of
    /// another of its types (a callee's own error, in a union with the `any`, or what a proxy's
    /// trap throws), as that member of `to`; any other value is reported as uncaught here, as in
    /// a program whose calls through `any` throw nothing. velt_sema `any_error_sorted` names the
    /// types told apart here.
    pub(super) fn any_error_into(&mut self, v: Operand, to: TyId) -> Operand {
        if self.awaited_error {
            if let Some(w) = self.nullable_reason(&v, to) {
                return w;
            }
        }
        let any = self.cx.any_ty();
        let (mut classes, mut values) = (vec![], vec![]);
        self.error_classes(to, &mut classes);
        self.error_values(to, &mut values);
        if self.awaited_error {
            self.other_reasons(to, &mut values);
        }
        if classes.is_empty() && values.is_empty() {
            self.uncaught_error(v, any);
            return unit();
        }
        let vt = self.cx.ty(any);
        let src = self.copy_to_temp(v, vt);
        let dst = {
            let dt = self.cx.ty(to);
            self.temp(dt)
        };
        // Many tests are a function of their own, which every place such an error leaves calls: a
        // function that calls through `any` often throws most classes of its program. So is the one
        // test of one error type for all: what it does with a value that is no error is long.
        let one = self.cx.hir.types().one_error == Some(to);
        if !self.in_any_error_glue
            && !self.awaited_error
            && (one || classes.len() + values.len() > MAX_TESTS)
        {
            let args = vec![self.addr(Place::local(src)), self.addr(Place::local(dst))];
            let work = super::Work::Glue(super::glue::Glue::AnyErrorInto, to);
            let f = self.cx.func_direct(work, self.mode);
            self.call(vir::Callee::Func(f), args, None, false);
            return Operand::Copy(Place::local(dst));
        }
        let join = self.new_block();
        for c in classes {
            let TyKind::Adt(d, _) = self.cx.kind(c) else {
                continue;
            };
            let hit = self.instance_test(&Place::local(src), any, d);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(hit, yes, no);
            self.switch_to(yes);
            let obj = self.downcast_value(Operand::Copy(Place::local(src)), (any, c), true, false);
            let w = self.widen_error(obj, c, to);
            self.assign(Place::local(dst), Rvalue::Use(w));
            self.goto(join);
            self.switch_to(no);
        }
        for t in values {
            let own = match self.awaited_error {
                true => self.own_reason(&Place::local(src), t),
                false => None,
            };
            let (no, v) = own.unwrap_or_else(|| {
                let no = self.any_holds_value(&Place::local(src), any, t);
                (no, self.any_unbox(&Place::local(src), any, t))
            });
            let w = self.widen_error(v, t, to);
            self.assign(Place::local(dst), Rvalue::Use(w));
            self.goto(join);
            self.switch_to(no);
        }
        if !(self.awaited_error && self.mistyped_reason(&Place::local(src), any, (dst, to), join)) {
            match self.as_thrown(&Place::local(src), to) {
                Some(w) => {
                    self.assign(Place::local(dst), Rvalue::Use(w));
                    self.goto(join);
                }
                // (velt_sema `values_thrown.rs` finds the programs that throw another value: the
                // report of any value, with what reads it, is for no other.)
                None if one => self.panic_msg("a value that is no `Error` was thrown"),
                None => self.uncaught_error(Operand::Copy(Place::local(src)), any),
            }
        }
        self.switch_to(join);
        Operand::Copy(Place::local(dst))
    }

    /// The `any` at `p` that is no `Error` as the `Error` a `throw` of it throws
    /// (std/lang/hooks/thrown.velt), where `to` is the one error type of all, in a program that
    /// throws such a value.
    fn as_thrown(&mut self, p: &Place, to: TyId) -> Option<Operand> {
        use velt_common::std_hooks::{hook_index, HOOKS};
        if self.cx.hir.types().one_error != Some(to) || self.dead() {
            return None;
        }
        let hook = self
            .cx
            .std_hook_if_loaded(&HOOKS[hook_index::thrown_error].qualified())?;
        // What the check notes of the live set, not the set itself: that is given to lowering for its
        // assertions alone (`assert_live`), by a compiler that makes them.
        let thrown = self.cx.std_used(super::thrown_value::WRAPS);
        if !thrown || self.cx.hir.unchecked().contains(&hook) {
            return None;
        }
        // It takes the value: the `ThrownValue` holds it.
        let v = self.addr(p.clone());
        Some(self.call_std_hook(hook, vec![], vec![v]))
    }

    /// The body of `Glue::AnyErrorInto` for error type `to`.
    pub(super) fn any_error_into_body(&mut self, src: vir::Local, out: vir::Local, to: TyId) {
        let any = self.cx.any_ty();
        let (at, dst) = (self.cx.ty(any), self.cx.ty(to));
        self.in_any_error_glue = true;
        let v = Operand::Copy(proj(&Place::local(src), Proj::Deref(at)));
        self.uncaught_glue = super::frozen_mark::UncaughtVia::Glue;
        self.push_scope(ScopeKind::Temps);
        let w = self.any_error_into(v, to);
        self.pop_scope();
        if !self.dead() {
            self.assign(proj(&Place::local(out), Proj::Deref(dst)), Rvalue::Use(w));
            self.terminate(vir::Terminator::Return(unit()));
        }
    }

    /// Goes on where the `any` at `p` (of type `any`) holds a `t` as it is ([`error_values`]'s
    /// types), so that `any_unbox` takes it out; the block returned is the one it doesn't in.
    ///
    /// [`error_values`]: Self::error_values
    fn any_holds_value(&mut self, p: &Place, any: TyId, t: TyId) -> BlockId {
        let (no, held) = (self.new_block(), self.new_block());
        let Some(d) = self.any_unboxes_enum(t) else {
            let hit = self.any_holds_own(p, any, t);
            self.branch(hit, held, no);
            self.switch_to(held);
            return no;
        };
        // An enum's member is boxed as its string or number (any_enum.rs).
        let (num, str_) = (
            self.cx.intern(TyKind::Float(velt_sema::hir::FloatTy::F64)),
            self.cx.str_ty(),
        );
        let members: Vec<(i64, Option<String>)> = (self.cx.enum_def(d).variants.iter())
            .map(|m| (m.discriminant, m.str_value.clone()))
            .collect();
        for (of, text) in [(str_, true), (num, false)] {
            let (is, other) = (self.new_block(), self.new_block());
            let hit = self.any_holds_own(p, any, of);
            self.branch(hit, is, other);
            self.switch_to(is);
            let data = Operand::Copy(proj(p, Proj::Field(0)));
            for (disc, s) in members.iter().filter(|m| m.1.is_some() == text) {
                let eq = match s {
                    Some(s) => {
                        let lit = self.str_lit(s);
                        let at = self.operand_addr(lit, Ty::Agg(crate::vir::STR_AGG));
                        self.str_eq(data.clone(), at)
                    }
                    None => {
                        let shared = self.share_value(Operand::Copy(p.clone()), any);
                        let avt = self.cx.ty(any);
                        let shared = Place::local(self.copy_to_temp(shared, avt));
                        let n = self.any_unbox(&shared, any, num);
                        let value = Operand::Const(vir::Const::Float(*disc as f64), Ty::F64);
                        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, n, value))
                    }
                };
                let next = self.new_block();
                self.branch(eq, held, next);
                self.switch_to(next);
            }
            self.goto(no);
            self.switch_to(other);
        }
        self.goto(no);
        self.switch_to(held);
        no
    }

    /// The types error type `t` holds whose values are no objects of a class without type
    /// arguments: itself, or its union's members. An `any` holding one of a generic class or an
    /// object type has that very type's table.
    fn error_values(&mut self, t: TyId, out: &mut Vec<TyId>) {
        if self.cx.is_union(t) {
            for k in 0..self.union_len(t) {
                let m = self.cx.variant_tys(t, k)[0];
                self.error_values(m, out);
            }
            return;
        }
        let value = match self.cx.kind(t) {
            TyKind::Str
            | TyKind::Bool
            | TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Array(_)
            | TyKind::Tuple(_) => true,
            TyKind::Adt(_, args) => !self.cx.is_class(t) || !args.is_empty(),
            _ => false,
        };
        if value {
            out.push(t);
        }
    }

    /// The classes error type `t` holds: itself, or its union's members.
    fn error_classes(&mut self, t: TyId, out: &mut Vec<TyId>) {
        if self.cx.is_union(t) {
            for k in 0..self.union_len(t) {
                let m = self.cx.variant_tys(t, k)[0];
                self.error_classes(m, out);
            }
        } else if self.cx.is_class(t) {
            // A generic class's objects don't hold its type arguments (`error_values`).
            if matches!(self.cx.kind(t), TyKind::Adt(_, args) if args.is_empty()) {
                out.push(t);
            }
        }
    }
}
