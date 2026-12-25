//! `AnyTo` an interface type `I<B>` (any.rs `any_unbox`) when the `any` holds a value of a type
//! implementing `I<A>`: an object literal's struct or a class instance, which is what a
//! conversion of an interface value to `any` holds (`make_dyn_any`). The value becomes an
//! `I<A>` through its own implementation (or that of the nearest base class implementing the
//! interface) and, when `A` is not `B`, an `I<B>` through the instance of the generic adapter
//! sema made for `I<B>` (velt_sema `iface_adapt_dynamic.rs`) at `A`, as Node keeps the object.
//!
//! The conversion is the glue `AnyIface` of `I<B>`, `(data, desc, out) -> bool`: one comparison
//! of the `any`'s descriptor per type converting to `I<B>`, each with that type's own
//! implementation and arguments. A value of another type converts through none of them (the
//! caller then reports a `TypeError`). The types are those the program's `any` values may hold
//! (`facts.dyn_types`), and, for a class that doesn't implement the interface, its subclasses that
//! do, whose objects it may be holding (told by their own table, any_subclass.rs, #5673). They are known only once everything else is lowered: the glue is
//! built last and again whenever more such types appeared ([`Cx::build_iface_glues`]).

use velt_sema::hir::{DefId, TyId, TyKind};

use super::glue::Glue;
use super::operand::proj;
use super::record::Say;
use super::{Cx, FnLower, ScopeKind, VtableKey, Work};
use crate::vir::{self, BinOp, Callee, Const, Operand, Place, Rvalue, Terminator, Ty};

/// The most types converting without an adapter that each get code of their own.
const SHARED_FROM: usize = 8;

/// How a value of one concrete type converts to the target: its implementation and the type
/// (it or a base class) the implementation is for, and the adapter to the target's arguments
/// (its implementation, its instance, the wrapped interface type).
struct Source {
    desc_ty: TyId,
    /// The subclass of `desc_ty` the object must be of, where `desc_ty` itself doesn't convert.
    object: Option<TyId>,
    imp: u32,
    imp_ty: TyId,
    adapter: Option<(u32, TyId, TyId)>,
}

impl Cx<'_> {
    /// The implementation of `iface` a value of the concrete type `t` converts through: that of
    /// `t` or of its nearest base class implementing it, as the implementation index, the type
    /// it is for, and the interface's arguments.
    /// An `extend … implements` block's impl comes after those, as in a direct conversion
    /// (impl_lookup.rs).
    fn iface_impl_of(
        &mut self,
        t: TyId,
        iface: DefId,
        to: &[TyId],
    ) -> Option<(u32, TyId, Vec<TyId>)> {
        if let Some(found) = self.own_iface_impl_of(t, iface, to) {
            return Some(found);
        }
        if self.hir.extension_impls().is_empty() {
            return None;
        }
        let fit = self.ext_impl_for(iface, None, t)?;
        let unknown = self.intern(TyKind::Error);
        let xs: Vec<TyId> = fit.binds.iter().map(|b| b.unwrap_or(unknown)).collect();
        let args = self.hir.imp(fit.index).iface_args.clone();
        let from: Vec<TyId> = args.iter().map(|a| self.subst(*a, &xs)).collect();
        from.iter()
            .all(|a| self.closed(*a, 0))
            .then_some((fit.index, fit.ty, from))
    }

    /// [`Self::iface_impl_of`] among the impls of the type and its base classes: the first one,
    /// or one at the arguments `to` when the type has several (an object type converted to the
    /// interface at several arguments, velt_sema `object_ifaces.rs`).
    fn own_iface_impl_of(
        &mut self,
        t: TyId,
        iface: DefId,
        to: &[TyId],
    ) -> Option<(u32, TyId, Vec<TyId>)> {
        let mut cur = t;
        let impls = self.impls_of(iface);
        let mut first = None;
        for _ in 0..64 {
            for &j in impls.iter() {
                if self.hir.extension_impls().contains_key(&j) {
                    continue;
                }
                let imp = self.hir.imp(j);
                if imp.iface != iface || self.is_adapter(imp.ty) || self.is_dynamic(imp.ty) {
                    continue;
                }
                let (ty, n, args) = (imp.ty, imp.generics, imp.iface_args.clone());
                if n == 0 {
                    // The value's type is canonical, its functions' types as found (can_throw/).
                    let ty = self.canon(ty);
                    let args: Vec<TyId> = args.iter().map(|a| self.canon(*a)).collect();
                    if ty == cur && args.as_slice() == to {
                        return Some((j, cur, args));
                    }
                    if ty == cur && first.is_none() {
                        first = Some((j, cur, args));
                    }
                    continue;
                }
                if first.is_some() {
                    continue;
                }
                if let Some(xs) = self.identity_instance(ty, n, cur) {
                    let from: Vec<TyId> = args.iter().map(|a| self.subst(*a, &xs)).collect();
                    if from.iter().all(|a| self.closed(*a, 0)) {
                        return Some((j, cur, from));
                    }
                }
            }
            if first.is_some() {
                return first;
            }
            let TyKind::Adt(d, xs) = self.kind(cur) else {
                return None;
            };
            match self.adt_def(d).base {
                Some(b) if self.is_class(cur) => cur = self.subst(b, &xs),
                _ => return None,
            }
        }
        None
    }

    /// The type arguments of `t` when it is an instance of `pat`, a generic type whose type
    /// arguments are among its implementation's `generics` parameters (`G<T0, …>`; an object
    /// literal's struct in a generic function may name some of them only, in another order), or
    /// an array `T0[]` (the prelude's `extend<T> Array<T>` makes arrays `Iterable<T>`, #4284).
    fn identity_instance(&mut self, pat: TyId, generics: u32, t: TyId) -> Option<Vec<TyId>> {
        let (params, args) = match (self.kind(pat), self.kind(t)) {
            (TyKind::Adt(d, params), TyKind::Adt(e, args)) if d == e => (params, args),
            (TyKind::Array(p), TyKind::Array(a)) => (vec![p], vec![a]),
            _ => return None,
        };
        if params.len() != args.len() {
            return None;
        }
        let top = params.iter().filter_map(|p| match self.kind(*p) {
            TyKind::Param(n) => Some(n + 1),
            _ => None,
        });
        let n = top.max().unwrap_or(0).max(generics).min(64);
        let mut slots: Vec<Option<TyId>> = vec![None; n as usize];
        for (p, a) in params.iter().zip(&args) {
            match self.kind(*p) {
                TyKind::Param(n) if (n as usize) < slots.len() => match slots[n as usize] {
                    Some(b) if b != *a => return None,
                    _ => slots[n as usize] = Some(*a),
                },
                _ => return None,
            }
        }
        // A parameter the type does not name stands for an unknown type (the implementation's
        // arguments must not mention it, `iface_impl_of`).
        let unknown = self.intern(TyKind::Error);
        Some(slots.into_iter().map(|s| s.unwrap_or(unknown)).collect())
    }

    /// The generic adapter sema made to `iface<to>`: its implementation and its struct.
    fn dynamic_adapter(&self, iface: DefId, to: &[TyId]) -> Option<(u32, DefId)> {
        let o = crate::lower::record::never_kept("the adapter to an interface");
        (self.hir.all_impls(o).iter().enumerate()).find_map(|(k, a)| {
            if a.iface != iface || a.generics == 0 || a.iface_args != to || !self.is_adapter(a.ty) {
                return None;
            }
            match self.kind(a.ty) {
                TyKind::Adt(d, _) => Some((k as u32, d)),
                _ => None,
            }
        })
    }

    /// The instance of the adapter `(k, d)` to `iface<to>` for a value of `iface<from>`, and the
    /// interface type it wraps: `from`'s arguments where `to`'s are dynamic, the others equal.
    /// `None` when the arguments differ elsewhere or one is a type the adapter's slots cannot
    /// box (a promise, `void`). No value is a `never`.
    fn adapter_instance(&mut self, (k, d): (u32, DefId), from: &[TyId]) -> Option<(TyId, TyId)> {
        let imp = &self.hir.imp(k);
        let (iface, to) = (imp.iface, imp.iface_args.clone());
        let inner = self.adt_def(d).fields[0].ty;
        let TyKind::Dyn(_, pattern) = self.kind(inner) else {
            return None;
        };
        if pattern.len() != from.len() {
            return None;
        }
        let mut args = vec![];
        for ((p, f), t) in pattern.iter().zip(from).zip(&to) {
            match self.kind(*p) {
                TyKind::Param(_) if self.is_never(*f) || self.boxable(*f, 0) => args.push(*f),
                _ if p == t && f == t => {}
                _ => return None,
            }
        }
        let aty = self.intern(TyKind::Adt(d, args));
        let wrapped = self.intern(TyKind::Dyn(iface, from.to_vec()));
        Some((aty, wrapped))
    }

    /// The instance of the adapter sema made for a value of `iface<from>` that has `never` where
    /// `to` has another argument (velt_sema `iface_adapt_dynamic.rs` `never_adapter`), as
    /// [`Self::adapter_instance`] gives one: over all of `to`.
    fn never_adapter_instance(
        &mut self,
        iface: DefId,
        from: &[TyId],
        to: &[TyId],
    ) -> Option<(u32, TyId, TyId)> {
        if !from.iter().any(|f| self.is_never(*f)) || from.len() != to.len() {
            return None;
        }
        let imps =
            (self.hir).all_impls(crate::lower::record::never_kept("the adapter of a `never`"));
        let (k, d) = (imps.iter().enumerate()).find_map(|(k, a)| {
            let TyKind::Adt(d, _) = self.kind(a.ty) else {
                return None;
            };
            if a.iface != iface || a.generics as usize != to.len() || !self.is_adapter(a.ty) {
                return None;
            }
            let TyKind::Dyn(_, own) = self.kind(self.adt_def(d).fields[0].ty) else {
                return None;
            };
            let param =
                |i: usize, t: TyId| matches!(self.kind(t), TyKind::Param(p) if p as usize == i);
            let fits = (own.iter().enumerate()).all(|(i, &o)| match self.is_never(o) {
                true => self.is_never(from[i]) && !self.is_never(to[i]),
                false => param(i, o) && from[i] == to[i],
            });
            let over = (a.iface_args.iter().enumerate()).all(|(i, &t)| param(i, t));
            (fits && over).then_some((k as u32, d))
        })?;
        let aty = self.intern(TyKind::Adt(d, to.to_vec()));
        let wrapped = self.intern(TyKind::Dyn(iface, from.to_vec()));
        Some((k, aty, wrapped))
    }

    /// Can a value of the concrete type `t` go into an `any` and come back (what a generic
    /// adapter's slots do with its type arguments)?
    fn boxable(&self, t: TyId, depth: u32) -> bool {
        let all = |ts: &[TyId]| ts.iter().all(|x| self.boxable(*x, depth + 1));
        if depth > 32 {
            return false;
        }
        match self.raw_kind(t) {
            TyKind::Param(_) | TyKind::Error | TyKind::Op(..) => false,
            TyKind::Promise(..) | TyKind::Unit | TyKind::Never => false,
            TyKind::Adt(_, xs) | TyKind::Dyn(_, xs) | TyKind::Tuple(xs) => all(xs),
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => all(&[*x]),
            TyKind::Map(a, b) | TyKind::Result(a, b) => all(&[*a, *b]),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => all(params) && all(&[*ret]) && self.closed(*throws, depth + 1),
            _ => true,
        }
    }

    /// Does `t` mention no type parameter (nor a deferred type)?
    fn closed(&self, t: TyId, depth: u32) -> bool {
        let all = |ts: &[TyId]| ts.iter().all(|x| self.closed(*x, depth + 1));
        if depth > 32 {
            return false;
        }
        match self.raw_kind(t) {
            TyKind::Param(_) | TyKind::Error | TyKind::Op(..) => false,
            TyKind::Adt(_, xs) | TyKind::Dyn(_, xs) | TyKind::Tuple(xs) => all(xs),
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => all(&[*x]),
            TyKind::Map(a, b) | TyKind::Promise(a, b) | TyKind::Result(a, b) => all(&[*a, *b]),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => all(params) && all(&[*ret, *throws]),
            _ => true,
        }
    }

    /// Does some `any` value made so far hold a `t`?
    pub(super) fn held_as_any(&self, t: TyId) -> bool {
        // So far: which functions were built before this one.
        super::record::own("what any values hold so far");
        self.facts.dyn_types.contains(&t)
    }

    /// The types `any` values hold so far, in an order that only the program decides.
    pub(super) fn types_held_as_any(&mut self) -> Vec<TyId> {
        super::record::own("what any values hold so far");
        let mut held: Vec<TyId> = self.facts.dyn_types.iter().copied().collect();
        // In the order of the types' spelling, not of their ids: sema numbers types in the order
        // it meets them, which differs as std's modules load on demand or up front, and the order
        // of the comparisons (and of the layouts they lower first) is in the VIR. Types that spell
        // the same (object literals with the same fields and other methods) go in the order of
        // their descriptors, which lowering made as it met their values.
        let any_imp = self.hir.any_impl().unwrap_or(0);
        held.sort_by_cached_key(|t| {
            let desc = self.lay.vtables.get(&VtableKey::Impl(any_imp, *t));
            (self.type_key(*t), desc.map_or(u32::MAX, |s| s.0))
        });
        held
    }

    /// The types `any` values hold that convert to the interface type `ty` (module docs).
    fn iface_sources(&mut self, ty: TyId) -> Vec<Source> {
        let TyKind::Dyn(iface, to) = self.kind(ty) else {
            return vec![];
        };
        let held = self.types_held_as_any();
        let adapter = self.dynamic_adapter(iface, &to);
        let mut out = vec![];
        for t in held {
            if self.is_adapter(t) || self.is_dynamic(t) || !self.closed(t, 0) {
                continue;
            }
            let mut objects = vec![(None, t)];
            if self.iface_impl_of(t, iface, &to).is_none() {
                let subs = self.subclass_types(t);
                objects = subs.into_iter().map(|s| (Some(s), s)).collect();
            }
            for (object, c) in objects {
                let Some((imp, imp_ty, from)) = self.iface_impl_of(c, iface, &to) else {
                    continue;
                };
                let adapter = match from == to {
                    true => None,
                    false => {
                        let dynamic = adapter.and_then(|a| {
                            let (aty, wrapped) = self.adapter_instance(a, &from)?;
                            Some((a.0, aty, wrapped))
                        });
                        match dynamic.or_else(|| self.never_adapter_instance(iface, &from, &to)) {
                            Some(a) => Some(a),
                            None => continue,
                        }
                    }
                };
                out.push(Source {
                    desc_ty: t,
                    object,
                    imp,
                    imp_ty,
                    adapter,
                });
            }
        }
        out
    }

    /// Build the `AnyIface` glues (module docs) once everything else is lowered, and again
    /// while building them (or what they reach) adds types `any` values hold. Returns whether
    /// it built any, so the caller drains the queue again.
    pub(super) fn build_iface_glues(&mut self) -> bool {
        let mut built = false;
        loop {
            let held = self.facts.dyn_types.len();
            let stale: Vec<(vir::FuncId, Work)> = (self.iface_glues.iter())
                .filter(|g| g.2 != Some(held))
                .map(|g| (g.0, g.1.clone()))
                .collect();
            if stale.is_empty() {
                return built;
            }
            for (fid, work) in stale {
                self.funcs[fid.0 as usize] = None;
                self.build_now(fid, &work);
                if let Some(g) = self.iface_glues.iter_mut().find(|g| g.0 == fid) {
                    g.2 = Some(held);
                }
                built = true;
            }
            while let Some((fid, work)) = self.queue.pop_front() {
                self.build_now(fid, &work);
            }
        }
    }
}

impl FnLower<'_, '_> {
    /// The `any` at `p` as the interface type `ty` through an implementation of its interface
    /// (module docs): on a match the value goes into `out` and on to `done`; otherwise the code
    /// goes on in the current block.
    pub(super) fn any_to_iface(&mut self, p: &Place, ty: TyId, out: &Place, done: vir::BlockId) {
        self.any_to_iface_by(Glue::AnyIface, p, ty, out, done);
    }

    /// [`Self::any_to_iface`] with the glue `g`.
    fn any_to_iface_by(&mut self, g: Glue, p: &Place, ty: TyId, out: &Place, done: vir::BlockId) {
        if !self.method_iface(ty) {
            return;
        }
        let other = self.iface_literals_hold(p, ty).map(|hold| {
            let (fits, other) = (self.new_block(), self.new_block());
            self.branch(hold, fits, other);
            self.switch_to(fits);
            other
        });
        let f = self.cx.late_glue(g, ty);
        let vt = self.cx.ty(ty);
        let slot = Place::local(self.temp(vt));
        let ok = Place::local(self.temp(Ty::Bool));
        let args = vec![
            Operand::Copy(proj(p, vir::Proj::Field(0))),
            Operand::Copy(proj(p, vir::Proj::Field(1))),
            self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(slot.clone())),
        ];
        self.call(Callee::Func(f), args, Some(ok.clone()), false);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(ok), yes, no);
        self.switch_to(yes);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(slot)));
        self.goto(done);
        self.switch_to(no);
        if let Some(other) = other {
            self.goto(other);
            self.switch_to(other);
        }
    }

    /// The `any` at `p` as the first member of the union `ty` (of `n` variants) that is an
    /// interface its value implements ([`Self::any_to_iface`]), in the union type's order of its
    /// variants (not the order written in the source): `s as Named | Sided` for a `Shape` value
    /// (#3073). On a match the variant goes into `out` and on to `done`; otherwise the code goes
    /// on in the current block.
    pub(super) fn union_iface(
        &mut self,
        p: &Place,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        // The union's view before its members (velt_sema `union_views.rs`): the object itself, whose
        // fields may change, where a member is told by what they were.
        // Members told apart by literals (`state: "a"`): an object that may hold another one later is
        // the view or none of them.
        let view = (0..n).rev().find(|&v| self.cx.is_view_variant(ty, v));
        let told = (0..n)
            .filter(|&v| Some(v) != view && self.told_by_literals(ty, v))
            .count();
        let member = match told > 1 {
            true => Glue::AnyIfaceMember,
            false => Glue::AnyIface,
        };
        for v in view.into_iter().chain((0..n).filter(|&v| Some(v) != view)) {
            let g = if Some(v) == view {
                Glue::AnyIface
            } else {
                member
            };
            self.iface_variant(g, p, (ty, v), out, done);
        }
    }

    /// The `any` at `p` as variant `v` of the union `ty`, an interface, through the glue `g`: on a
    /// match into `out` and on to `done`; otherwise, or for another variant, the code goes on.
    fn iface_variant(
        &mut self,
        g: Glue,
        p: &Place,
        (ty, v): (TyId, u32),
        out: &Place,
        done: vir::BlockId,
    ) {
        let [pt] = self.cx.variant_tys(ty, v)[..] else {
            return;
        };
        if !self.method_iface(pt) {
            return;
        }
        let vt = self.cx.ty(pt);
        let val = Place::local(self.temp(vt));
        let made = self.new_block();
        self.any_to_iface_by(g, p, pt, &val, made);
        let other = self.new_block();
        self.goto(other);
        self.switch_to(made);
        let vp = proj(out, vir::Proj::Cast(self.cx.view(ty, v)));
        let tag = Operand::Const(Const::int(v as i128), Ty::U32);
        self.assign(proj(&vp, vir::Proj::Field(0)), Rvalue::Use(tag));
        self.assign(
            proj(&vp, vir::Proj::Field(1)),
            Rvalue::Use(Operand::Copy(val)),
        );
        self.goto(done);
        self.switch_to(other);
    }

    /// Is `t` an interface value's type (not `any` or another dynamic type)?
    pub(super) fn method_iface(&self, t: TyId) -> bool {
        matches!(self.cx.kind(t), TyKind::Dyn(..))
            && !self.cx.is_dynamic(t)
            && !self.cx.is_narrow_dynamic(t)
    }

    /// The `any` at `p`, whose literal fields name variant `v` of the union `ty`, an interface: as
    /// the union's view, or as that member when it stays one ([`Self::union_iface`]). Goes on when
    /// it is neither.
    pub(super) fn told_iface(
        &mut self,
        p: &Place,
        (ty, v, n): (TyId, u32, u32),
        out: &Place,
        done: vir::BlockId,
    ) {
        if let Some(view) = (0..n).rev().find(|&v| self.cx.is_view_variant(ty, v)) {
            self.iface_variant(Glue::AnyIface, p, (ty, view), out, done);
        }
        self.iface_variant(Glue::AnyIfaceMember, p, (ty, v), out, done);
    }

    /// `Glue::AnyIface` of the interface type `ty`: the `any` of data `data` and descriptor
    /// `desc` as a `ty` written to `out` (taking the data) and `true`, or `false` (module docs).
    pub(super) fn any_iface_body(
        &mut self,
        data: vir::Local,
        desc: vir::Local,
        out: vir::Local,
        ty: TyId,
        member: bool,
    ) {
        let dest = self.deref_param(out, ty);
        let mut sources: Vec<Source> = (self.cx.iface_sources(ty).into_iter())
            // A generic closure's table is per instance: `any_to_generic_fn` finds it.
            .filter(|s| !matches!(self.cx.kind(s.imp_ty), TyKind::Closure(_)))
            .collect();
        if member {
            sources.retain(|s| self.keeps_literals(s.imp_ty, ty));
        }
        self.push_scope(ScopeKind::Block);
        self.view_to_iface((data, desc, out), ty, member);
        self.scopes.pop();
        let new = self.cx.facts.proxy_new.get();
        super::record::asked("proxy_new", || ().say(), || new.say());
        if self.cx.boxing.proxies_anywhere.get() || new {
            self.proxy_to_iface(data, desc, &dest, ty, &sources);
        }
        // Many types that differ only in their tables share the code that takes one: with a copy
        // for each, `n` literals cast to `n` interfaces cost `n * n` of them.
        let plain = sources.iter().filter(|s| s.adapter.is_none()).count();
        let shared =
            (plain > SHARED_FROM).then(|| (Place::local(self.temp(Ty::Ptr)), self.new_block()));
        for s in &sources {
            let d = Operand::Copy(Place::local(desc));
            let data = Operand::Copy(Place::local(data));
            self.iface_source_test((data.clone(), d), s, |lw| match &shared {
                Some((table, take)) if s.adapter.is_none() => {
                    let own = lw.vtable_addr(VtableKey::Impl(s.imp, s.imp_ty));
                    lw.assign(table.clone(), Rvalue::Use(own));
                    lw.goto(*take);
                }
                _ => lw.iface_from_source(data, s, &dest, ty),
            });
        }
        if let Some((table, take)) = shared {
            let no = self.new_block();
            self.goto(no);
            self.switch_to(take);
            let data = Operand::Copy(Place::local(data));
            self.iface_from_table(data, Operand::Copy(table), None, &dest, ty);
            self.switch_to(no);
        }
        self.terminate(Terminator::Return(Operand::Const(
            Const::Bool(false),
            Ty::Bool,
        )));
    }

    /// When the `any` of data `data` and descriptor `desc` holds a value of the source `s`'s type:
    /// `hit` (which returns from the glue); otherwise on in the current block.
    fn iface_source_test(
        &mut self,
        (data, desc): (Operand, Operand),
        s: &Source,
        hit: impl FnOnce(&mut Self),
    ) {
        let any_imp = self.cx.hir.any_impl().unwrap_or(0);
        let own = self.vtable_addr(VtableKey::Impl(any_imp, s.desc_ty));
        let hit_now = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, own));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(hit_now, yes, no);
        self.switch_to(yes);
        if let Some(object) = s.object {
            let vt = self.obj_vtable(data, s.desc_ty);
            let is = self.table_of_class(vt, object);
            let own = self.new_block();
            self.branch(is, own, no);
            self.switch_to(own);
        }
        hit(self);
        self.switch_to(no);
    }

    /// The data `data` of a value of the source `s`'s type as the interface type `ty` into
    /// `dest`, and `true` returned.
    fn iface_from_source(&mut self, data: Operand, s: &Source, dest: &Place, ty: TyId) {
        let table = self.vtable_addr(VtableKey::Impl(s.imp, s.imp_ty));
        self.iface_from_table(data, table, s.adapter, dest, ty);
    }

    /// [`Self::iface_from_source`] with the type's `table` for the interface (that `adapter`
    /// wraps).
    fn iface_from_table(
        &mut self,
        data: Operand,
        table: Operand,
        adapter: Option<(u32, TyId, TyId)>,
        dest: &Place,
        ty: TyId,
    ) {
        self.push_scope(ScopeKind::Temps);
        let mid = adapter.map_or(ty, |a| a.2);
        let v = self.build_agg(mid, vec![data, table]);
        let mut v = self.take_owned(v);
        if let Some((k, aty, wrapped)) = adapter {
            // Values of the wrapped type are compared by identity (adapters.rs).
            self.cx.note_identity(wrapped);
            let w = self.build_agg(aty, vec![v]);
            let w = self.take_owned(w);
            let r = self.value_to_dyn(w, aty, ty, k);
            v = self.take_owned(r);
        }
        self.assign(dest.clone(), Rvalue::Use(v));
        self.pop_scope();
        self.terminate(Terminator::Return(Operand::Const(
            Const::Bool(true),
            Ty::Bool,
        )));
    }

    /// An `any` holding a view (any_view.rs), as the receiver a getter reached through one gets,
    /// converts as the object it views.
    fn view_to_iface(
        &mut self,
        (data, desc, out): (vir::Local, vir::Local, vir::Local),
        ty: TyId,
        member: bool,
    ) {
        // (Not known in the first pass; the next one makes the glue again.)
        if self.cx.boxing.proxy_class.get().is_none() {
            return;
        }
        let d = Operand::Copy(Place::local(desc));
        let pt = self.proxy_table();
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, d.clone(), pt));
        let (proxy, view, no) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, proxy, no);
        self.switch_to(proxy);
        let (pd, _) = self.proxy_def();
        let obj = Place::local(data);
        let is = self.proxy_is_view(pd, &obj);
        self.branch(is, view, no);
        self.switch_to(view);
        let held = self.proxy_view_target(pd, &obj);
        let part = |i| Operand::Copy(proj(&held, vir::Proj::Field(i)));
        let g = match member {
            true => Glue::AnyIfaceMember,
            false => Glue::AnyIface,
        };
        let args = vec![part(0), part(1), Operand::Copy(Place::local(out))];
        let f = self.cx.late_glue(g, ty);
        let fits = Place::local(self.temp(Ty::Bool));
        self.call(Callee::Func(f), args, Some(fits.clone()), false);
        let fits = Operand::Copy(fits);
        let (took, left) = (self.new_block(), self.new_block());
        self.branch(fits, took, left);
        let any = self.cx.any_ty();
        // The view is taken with a match, else the caller's.
        self.switch_to(took);
        let avt = self.cx.ty(any);
        let own = Operand::Copy(obj);
        let own = self.build_agg(any, vec![own, d]);
        let own = Place::local(self.copy_to_temp(own, avt));
        self.drop_glue(own, any);
        self.terminate(Terminator::Return(Operand::Const(
            Const::Bool(true),
            Ty::Bool,
        )));
        self.switch_to(left);
        self.drop_glue(held.clone(), any);
        self.terminate(Terminator::Return(Operand::Const(
            Const::Bool(false),
            Ty::Bool,
        )));
        self.switch_to(no);
    }

    /// In a program that makes proxies: an `any` holding a `Proxy` object (`desc` is the
    /// `Proxy` class's table) converts through the source whose type its target has, as the
    /// tagged proxy (proxy_typed.rs), so the interface's methods run with `this` the proxy, as
    /// in JavaScript (#5062). Each source type is a proxy target, so its code tells a tagged
    /// proxy from its own values. A target of no source's type goes on to the caller's
    /// `TypeError`.
    fn proxy_to_iface(
        &mut self,
        data: vir::Local,
        desc: vir::Local,
        dest: &Place,
        ty: TyId,
        sources: &[Source],
    ) {
        for s in sources {
            self.cx.note_proxy_target(s.desc_ty);
        }
        let sources: Vec<&Source> = sources
            .iter()
            .filter(|s| self.cx.proxiable(s.desc_ty))
            .collect();
        if sources.is_empty() {
            return;
        }
        let pt = self.proxy_table();
        let d = Operand::Copy(Place::local(desc));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, d, pt));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let pty = self.cx.proxy_class_ty();
        let data_op = Operand::Copy(Place::local(data));
        // The innermost target: a proxy of a proxy converts through what the last one holds.
        let cur = Place::local(self.copy_to_temp(data_op.clone(), Ty::Ptr));
        let (head, inner, found) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(head);
        self.switch_to(head);
        let target = self.proxy_hot_place(&Operand::Copy(cur.clone()), pty, 0);
        let td = Operand::Copy(proj(&target, vir::Proj::Field(1)));
        let pt = self.proxy_table();
        let again = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, td, pt));
        self.branch(again, inner, found);
        self.switch_to(inner);
        let next = Operand::Copy(proj(&target, vir::Proj::Field(0)));
        self.assign(cur.clone(), Rvalue::Use(next));
        self.goto(head);
        self.switch_to(found);
        let target = self.proxy_hot_place(&Operand::Copy(cur), pty, 0);
        for s in sources {
            let td = [0, 1]
                .map(|k| Operand::Copy(proj(&target, vir::Proj::Field(k))))
                .into();
            if self.cx.method_fields(s.desc_ty) {
                // Its methods are function values read through the proxy, which can't be called
                // as the interface's methods yet: a `TypeError` naming that, not a later one.
                let name = self.any_target_name(ty);
                self.iface_source_test(td, s, |lw| {
                    lw.panic_msg(&format!(
                        "TypeError: a proxy of an object whose methods are function values can't be used as a {name} yet (#5075)"
                    ));
                    lw.terminate(Terminator::Unreachable);
                });
                continue;
            }
            let tagged = self.proxy_tag(data_op.clone());
            self.iface_source_test(td, s, |lw| lw.iface_from_source(tagged, s, dest, ty));
        }
        self.terminate(Terminator::Return(Operand::Const(
            Const::Bool(false),
            Ty::Bool,
        )));
        self.switch_to(no);
    }
}

impl Cx<'_> {
    /// Is `t` the type of an object literal with methods (the type sema makes for it, named
    /// `… literal` as velt_sema `object_views.rs` tells it), whose methods are fields holding
    /// functions?
    fn method_fields(&mut self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return false;
        };
        if !self.adt_def(d).name.ends_with(" literal") {
            return false;
        }
        let tys = self.adt_field_tys(t);
        tys.into_iter().any(|f| {
            matches!(self.kind(f), TyKind::FnPtr { .. } | TyKind::Closure(_))
                || self.is_function_object(f)
        })
    }

    /// The glue `g` of `ty` that depends on the types `any` values hold (`AnyIface`,
    /// `AnyNumeric`), built last ([`Cx::build_iface_glues`]).
    pub(super) fn late_glue(&mut self, g: Glue, ty: TyId) -> vir::FuncId {
        let id = self.find_late_glue(g, ty);
        super::record::called(id);
        id
    }

    fn find_late_glue(&mut self, g: Glue, ty: TyId) -> vir::FuncId {
        let work = Work::Glue(g, ty);
        if let Some(&f) = self.work_map.get(&work) {
            return f;
        }
        let f = vir::FuncId(self.funcs.len() as u32);
        self.funcs.push(None);
        self.work_map.insert(work.clone(), f);
        self.iface_glues.push((f, work, None));
        f
    }
}
