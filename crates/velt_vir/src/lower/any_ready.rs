//! Members of a value held as `any` that glue can call (any_glue.rs's slots): which method or
//! getter is ready to call from glue (`ready`), the receiver it gets (`any_this`, a share of the
//! object for an async method, whose promise keeps it), and the arguments converted from the
//! `any[]` a slot receives (`any_params`).

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, DynMember, LitValue, Nothing, PassMode, TyId, TyKind};

use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// How deeply the result of a member called from glue may nest types when that is deeper than
/// its receiver's type ([`FnLower::grows_past_bound`]).
const MAX_GLUE_DEPTH: u32 = 16;

/// How deeply [`FnLower::type_depth`] counts: far enough past [`MAX_GLUE_DEPTH`] that a
/// receiver past the bound still compares with its result, however much a call nests.
const DEPTH_CAP: u32 = 8 * MAX_GLUE_DEPTH;

/// How large, written out, the result of a member called from glue may be when that is larger
/// than its receiver's type ([`FnLower::grows_past_bound`]).
const MAX_GLUE_SIZE: usize = 128;

/// How far [`FnLower::type_size`] counts: far enough past [`MAX_GLUE_SIZE`] that one call's
/// result still compares with its receiver, however much it multiplies.
const SIZE_CAP: usize = 64 * MAX_GLUE_SIZE;

/// std's collections found in by a key ([`FnLower::any_lookup`]).
const KEYED: [&str; 4] = [
    "std/prelude/map::Map",
    "std/collections/set::Set",
    "std/collections/sorted_map::SortedMap",
    "std/collections/btree_map::BTreeMap",
];

/// A method or getter ready to call (only a `Proxy` method throws: proxy_throws.rs).
pub(super) struct Ready {
    pub(super) def: DefId,
    pub(super) targs: Vec<TyId>,
    pub(super) ret: TyId,
    pub(super) throws: Option<TyId>,
}

impl FnLower<'_, '_> {
    /// Member `m` of a value of type `ty`, when it can be called from glue.
    pub(super) fn ready(&mut self, ty: TyId, m: &DynMember) -> Option<Ready> {
        self.ready_with(ty, m, false)
    }

    /// [`ready`](Self::ready), also for a member that throws when `throwing` (a method called,
    /// a getter read or a setter written through `any`: its error leaves the slot as uncaught,
    /// `finish_ready_call`, or, for a method in a program whose calls through `any` throw, with
    /// the slot's status, any_threw.rs).
    pub(super) fn ready_with(&mut self, ty: TyId, m: &DynMember, throwing: bool) -> Option<Ready> {
        let (_, args) = self.plain_adt(ty)?;
        let owner = self.cx.subst(m.owner, &args);
        let TyKind::Adt(_, targs) = self.cx.kind(owner) else {
            return None;
        };
        let f = self.cx.fn_def(m.def);
        if f.generics as usize != targs.len() || f.is_generator {
            return None;
        }
        // A method whose promise or closure keeps `this` takes it owned: glue passes a share of a
        // class object (`invoke_ready`). Another owned `this` is not called from glue.
        let owned_class = self.cx.is_class(owner);
        if f.params
            .first()
            .is_none_or(|p| p.mode == PassMode::Owned && !owned_class)
        {
            return None;
        }
        let throws = self.cx.fn_throws(m.def, &targs).filter(|_| !f.is_async);
        // With one error type for all, std's own (a record's, which may read a view) may throw it.
        let std = !throwing && self.cx.hir.types().one_error.is_some();
        (throws.is_none()
            || throwing
            || std
            || self.literal_accessor(owner, m)
            || self.is_proxy(owner))
        .then_some(())?;
        let (ret, _) = self.cx.call_sig(m.def, &targs);
        if !self.cx.any_boxable(ret) || self.grows_past_bound(ty, ret) {
            return None;
        }
        Some(Ready {
            def: m.def,
            targs,
            ret,
            throws,
        })
    }

    /// Does a member of a value of type `recv` that returns `ret` grow its receiver's type past
    /// [`MAX_GLUE_DEPTH`]: is `ret` deeper than `recv`, and either past the bound and made again
    /// of a class or object type `recv` is made of, or deeper than a receiver already past it?
    /// Its result goes back as an `any`, whose glue is made for its type, whose members' glue is
    /// made for theirs: a method of `Box<T>` returning a `Box<{ value: T }>`, or two classes
    /// returning each other at a deeper argument (`Ping<T>`'s `pong` returning a `Pong<T[]>`,
    /// made of no class `recv` is), would ask for ever deeper types, and lowering never finished
    /// (#4906). Such a member is not called from glue past the bound (`ST_UNSUPPORTED`). A
    /// result deep once (a plain class's method returning `number[][]…`), or as deep as its
    /// receiver, makes its glue and stops: it is called.
    ///
    /// Or is `ret` larger written out than `recv`, and past [`MAX_GLUE_SIZE`]? A method of
    /// `T<X>` returning a `T<[X, X, X]>` or a `T<{ a: X; b: X }>` multiplies its type at each
    /// step, and glue for a type takes time in its written-out size, long before the depth bound.
    fn grows_past_bound(&mut self, recv: TyId, ret: TyId) -> bool {
        let mut sizes = FxHashMap::default();
        let big = self.type_size(ret, &mut sizes);
        if big > MAX_GLUE_SIZE && big > self.type_size(recv, &mut sizes) {
            return true;
        }
        let mut memo = FxHashMap::default();
        let deep = self.type_depth(ret, &mut memo);
        let from = self.type_depth(recv, &mut memo);
        if deep <= MAX_GLUE_DEPTH || deep <= from {
            return false;
        }
        if from > MAX_GLUE_DEPTH {
            return true;
        }
        let mut own = vec![];
        self.adt_defs(recv, 0, &mut |d| own.push(d));
        let mut again = false;
        self.adt_defs(ret, 0, &mut |d| again |= own.contains(&d));
        again
    }

    /// Each class, struct, object type and union `t` is made of, to [`MAX_GLUE_DEPTH`] levels.
    /// Each type is visited once (a part that appears twice would double the walk per level).
    fn adt_defs(&self, t: TyId, d: u32, f: &mut dyn FnMut(DefId)) {
        let mut seen = rustc_hash::FxHashSet::default();
        let mut work = vec![(t, d)];
        while let Some((t, d)) = work.pop() {
            if d > MAX_GLUE_DEPTH || !seen.insert(t) {
                continue;
            }
            if let TyKind::Adt(def, _) = self.cx.kind(t) {
                f(def);
            }
            work.extend(self.type_parts(t).into_iter().map(|p| (p, d + 1)));
        }
    }

    /// How large `t` is written out, counted up to one past [`SIZE_CAP`]: its parts are those of
    /// [`Self::type_parts`] and an object type's fields. Each type is measured once (`memo`); a
    /// type that reaches itself (a recursive object type) counts no more through itself.
    fn type_size(&mut self, t: TyId, memo: &mut FxHashMap<TyId, usize>) -> usize {
        if let Some(&s) = memo.get(&t) {
            return s;
        }
        memo.insert(t, 0);
        let mut parts = self.type_parts(t);
        if let TyKind::Adt(d, args) = self.cx.kind(t) {
            let fields: Option<Vec<TyId>> = match self.cx.hir.def(d) {
                velt_sema::hir::Def::Adt(a) if a.kind == velt_sema::hir::AdtKind::Anon => {
                    Some(a.fields.iter().map(|f| f.ty).collect())
                }
                _ => None,
            };
            // An object type with type arguments (`{ l: X[]; p: [X, X] }` at `X`, as a check by
            // units keeps it): its fields at those arguments, each occurrence of `X` counted, as
            // the type is written out; not the bare arguments.
            if let Some(fields) = fields {
                parts = (fields.into_iter())
                    .map(|f| self.cx.subst(f, &args))
                    .collect();
            }
        }
        let mut s = 1usize;
        for p in parts {
            s = s.saturating_add(self.type_size(p, memo));
            if s > SIZE_CAP {
                break;
            }
        }
        let s = s.min(SIZE_CAP + 1);
        memo.insert(t, s);
        s
    }

    /// The types `t` is made of directly: type arguments, elements and payloads.
    fn type_parts(&self, t: TyId) -> Vec<TyId> {
        match self.cx.kind(t) {
            TyKind::Adt(_, a) | TyKind::Tuple(a) => a,
            TyKind::Array(e) | TyKind::Option(e, _) => vec![e],
            TyKind::Map(k, v) | TyKind::Promise(k, v) => vec![k, v],
            _ => vec![],
        }
    }

    /// How deeply `t` nests types (through type arguments, elements and payloads), counted up
    /// to one past [`DEPTH_CAP`]. Each type is measured once (`memo`): a type made of the same
    /// part twice (`Map<K, K>`) would double the walk at each level.
    fn type_depth(&self, t: TyId, memo: &mut FxHashMap<TyId, u32>) -> u32 {
        if let Some(&h) = memo.get(&t) {
            return h;
        }
        let mut h = 0;
        for p in self.type_parts(t) {
            h = h.max(1 + self.type_depth(p, memo));
            if h > DEPTH_CAP {
                break;
            }
        }
        let h = h.min(DEPTH_CAP + 1);
        memo.insert(t, h);
        h
    }

    /// `this` for a method called on the value of type `ty` an `any`'s `data` holds.
    pub(super) fn any_this(&mut self, data: vir::Local, ty: TyId) -> Operand {
        let vp = self.any_value_place(data, ty);
        match self.cx.ty(ty) {
            Ty::Agg(_) => self.addr(vp),
            _ => Operand::Copy(vp),
        }
    }

    /// Call `r` with `this` and the owned argument values `args`; box the result into `out`.
    pub(super) fn any_invoke(
        &mut self,
        r: &Ready,
        this: Operand,
        args: Vec<(Place, TyId)>,
        out: &Place,
    ) {
        let v = self.invoke_ready(r, this, args);
        self.any_box_result(v, r, out);
    }

    /// [`any_invoke`](Self::any_invoke)'s boxing of `r`'s result `v` into `out`.
    pub(super) fn any_box_result(&mut self, v: Operand, r: &Ready, out: &Place) {
        let f = self.cx.fn_def(r.def);
        // An absent `T | null` is `null` and an absent `T | undefined` is `undefined`, std's too:
        // `RegExp.exec` and `Headers.get` give `null`, `Map.get` and `find` `undefined`.
        self.any_box_declared(v, r.ret, out, false, Some((f.ret, &r.targs)));
    }

    /// Call `r` with `this` and the owned argument values `args`: its result, owned (of type
    /// `r.ret`).
    pub(super) fn invoke_ready(
        &mut self,
        r: &Ready,
        this: Operand,
        args: Vec<(Place, TyId)>,
    ) -> Operand {
        let f = self.cx.fn_def(r.def);
        let modes: Vec<PassMode> = f.params.iter().map(|p| p.mode).collect();
        let owned_this = f
            .params
            .first()
            .filter(|p| p.mode == PassMode::Owned && self.cx.is_class(p.ty))
            .map(|p| p.ty);
        // Glue has no source location: a standard-library method it calls (a proxy's `__keys`)
        // reports none either, rather than its own line in the prelude.
        let fid = match self.panic_loc() {
            None if self.cx.tracks_caller(r.def) => self.cx.func(super::Work::Tracked(
                r.def,
                r.targs.clone(),
                super::srcloc::UNKNOWN_LOC,
            )),
            _ => self.cx.func_for(r.def, r.targs.clone()),
        };
        // An owned `this` (`ready_with`): a share of the class object the `any` holds, which the
        // method's promise or closure keeps.
        let this = match owned_this {
            Some(t) => {
                let t = self.cx.subst(t, &r.targs);
                self.share_value(this, t)
            }
            None => this,
        };
        let mut argv = vec![this];
        let mut after = vec![];
        for ((p, t), mode) in args.into_iter().zip(modes.into_iter().skip(1)) {
            match (self.cx.ty(t), mode) {
                (Ty::Unit, _) => {}
                (Ty::Agg(_), PassMode::Owned) => argv.push(self.addr(p)),
                (Ty::Agg(_), _) => {
                    argv.push(self.addr(p.clone()));
                    after.push((p, t));
                }
                (_, PassMode::Owned) => argv.push(Operand::Copy(p)),
                _ => {
                    argv.push(Operand::Copy(p.clone()));
                    after.push((p, t));
                }
            }
        }
        // In a slot catching the error (any_threw.rs), what the call borrows is dropped on
        // both ways out.
        let catching = self.slot_catch;
        if catching {
            for (p, t) in std::mem::take(&mut after) {
                self.own_place(p, t);
            }
        }
        let v = self.finish_ready_call(Callee::Func(fid), argv, r);
        for (p, t) in after {
            self.drop_glue(p, t);
        }
        if let Operand::Copy(p) = &v {
            self.take_temp(&p.clone());
        }
        v
    }

    /// The arguments converted to `params` (owned temporaries): argument `k` checked as by
    /// `AnyTo`, a missing one `undefined` (`null` for a nullable parameter, a `TypeError` for
    /// another); extra arguments are dropped. `exact`: as for `any_fixed_params`.
    pub(super) fn any_params(
        &mut self,
        argv: vir::Local,
        argc: vir::Local,
        params: &[TyId],
        exact: &[bool],
    ) -> Vec<(Place, TyId)> {
        let out = self.any_fixed_params(argv, argc, params, exact);
        self.any_drop_args(argv, params.len() as u64, argc);
        out
    }

    /// The arguments of the method `def` (or of a function value: `None`) called through `any`,
    /// converted to `params` (the last one a rest parameter when `rest`: it gets the arguments
    /// past the fixed ones, packed). A number passed to an integer parameter of the program's own
    /// method, or of a function value, converts as a write through `any` does: kept, or a
    /// `TypeError` (`x.set(1.5)` on a `set(v: i32)`, #2533). A std method truncates it for a
    /// parameter it declares an integer, as JS's own `charAt(1.5)` does, and keeps it for one of a
    /// type parameter's type, a value it stores or looks for (`set(key: K, value: V)`, #5563).
    pub(super) fn any_method_params(
        &mut self,
        def: Option<DefId>,
        rest: bool,
        (argv, argc): (vir::Local, vir::Local),
        params: &[TyId],
    ) -> Vec<(Place, TyId)> {
        let std = velt_common::std_modules::CANONICAL_PREFIX;
        let std = def.filter(|d| self.cx.fn_def(*d).name.starts_with(std));
        let exact = self.exact_params(std, params);
        let args = match (rest, params.split_last()) {
            (true, Some((&last, fixed))) => {
                let mut args = self.any_fixed_params(argv, argc, fixed, &exact);
                self.any_exact_args = exact[fixed.len()];
                if let Some(a) = &mut self.cast_fail.args {
                    a.done.clone_from(&args);
                }
                args.push(self.any_rest_arg(argv, argc, fixed.len() as u64, last));
                self.any_exact_args = false;
                args
            }
            _ => self.any_params(argv, argc, params, &exact),
        };
        if std.is_none() {
            self.keep_any_never(argv, argc, params);
        }
        args
    }

    /// A place for a parameter's value of type `t`; a stand-in one where `t` has no storage (a
    /// `void`, one literal), which `invoke_ready` passes nothing for.
    pub(super) fn param_slot(&mut self, t: TyId) -> Place {
        let vt = self.cx.ty(t);
        Place::local(self.temp(if vt == Ty::Unit { Ty::U8 } else { vt }))
    }

    /// Is the method `def`, with the parameters `params`, a lookup of a key in one of std's keyed
    /// collections ([`KEYED`])? A key the collection's type can't hold is not in it, so a call
    /// through `any` answers so, as JavaScript does (`has(2.5)` on a `Map<i32, …>`, a string
    /// looked for in a `Set<number>`), with no `TypeError` (#5563). From here to
    /// [`Self::any_lookup_missed`] the conversion of such a key goes to the block returned.
    pub(super) fn any_lookup(&mut self, def: DefId, params: &[TyId]) -> Option<vir::BlockId> {
        let (owner, method) = self.cx.fn_def(def).name.rsplit_once('.')?;
        if !KEYED.contains(&owner) || !matches!(method, "has" | "get" | "delete") {
            return None;
        }
        let &[key] = params else {
            return None;
        };
        if self.cx.is_dynamic(key) || !self.converts_all_held(key) {
            return None;
        }
        let miss = self.new_block();
        self.cast_fail.miss = Some((self.scopes.len(), miss));
        Some(miss)
    }

    /// Is an argument not passed for a parameter of type `t` its nothing? `null` too for a
    /// `T | null`, but a lookup's missing key is `undefined`, which `null` is not.
    fn takes_missing(&self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Option(_, n) => n != Nothing::Null || self.cast_fail.miss.is_none(),
            _ => false,
        }
    }

    /// Does every value of `t` held as `any` convert to `t` in glue? A number literal type and a
    /// union's enum member don't yet (`any_unbox_union`): a value refused may then be one of `t`.
    fn converts_all_held(&mut self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Option(x, _) => self.converts_all_held(x),
            TyKind::Literal(v) => matches!(v, LitValue::Str(_) | LitValue::Bool(_)),
            TyKind::Adt(d, _) if self.cx.is_union(t) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                (0..n).all(|v| match self.cx.variant_tys(t, v)[..] {
                    [pt] => self.any_unboxes_enum(pt).is_none() && self.converts_all_held(pt),
                    _ => false,
                })
            }
            _ => true,
        }
    }

    /// The block `miss` of the lookup `def` ([`Self::any_lookup`]), whose key was dropped: the
    /// arguments after it go, and `out` is what a key that is not there gives.
    pub(super) fn any_lookup_missed(
        &mut self,
        miss: vir::BlockId,
        def: DefId,
        (argv, argc): (vir::Local, vir::Local),
        out: &Place,
    ) {
        self.switch_to(miss);
        self.any_drop_args(argv, 1, argc);
        if self.cx.fn_def(def).name.ends_with(".get") {
            return self.any_nothing_into(Nothing::Undefined, out);
        }
        let b = self.cx.intern(TyKind::Bool);
        let no = Operand::Const(vir::Const::Bool(false), Ty::Bool);
        self.any_box_into(no, b, out);
    }

    /// [`Self::any_params`] without dropping the arguments past `params`. A number for the
    /// integer parameter `k` is kept or stops where `exact[k]` (`any_method_params`).
    pub(super) fn any_fixed_params(
        &mut self,
        argv: vir::Local,
        argc: vir::Local,
        params: &[TyId],
        exact: &[bool],
    ) -> Vec<(Place, TyId)> {
        let any = self.cx.any_ty();
        let mut out = vec![];
        for (k, &p) in params.iter().enumerate() {
            if exact.get(k) == Some(&true) && self.takes_never(p) {
                // Kept once the others are converted (never_args.rs).
                continue;
            }
            // A missing argument of a `void` parameter is fine.
            let unit = self.cx.is_unit(p);
            let slot = self.param_slot(p);
            let has = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(
                    BinOp::Lt,
                    cint(k as i128, Ty::U64),
                    Operand::Copy(Place::local(argc)),
                ),
            );
            let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(has, yes, no);
            self.switch_to(yes);
            let ap = self.any_arg_place(argv, cint(k as i128, Ty::U64));
            let avt = self.cx.ty(any);
            let ap = Place::local(self.copy_to_temp(Operand::Copy(ap), avt));
            // An arrow's default, which its callers place (fn_shapes.rs): for `undefined` too.
            let code =
                (self.any_fn_code.clone()).filter(|_| !unit && self.has_arrow_default(k as u32, p));
            if code.is_some() {
                let desc = Operand::Copy(proj(&ap, Proj::Field(1)));
                let tag = self.any_tag_of(desc);
                let undefined = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
                let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, undefined));
                let given = self.new_block();
                self.branch(is, no, given);
                self.switch_to(given);
            }
            self.any_exact_args = exact.get(k) == Some(&true);
            self.converting_arg(cint(k as i128 + 1, Ty::U64), |a| a.done.clone_from(&out));
            let v = match self.any_exact_args {
                true => self.any_unbox_view_kept(&ap, p),
                false => self.any_unbox_view(&ap, any, p),
            };
            self.any_exact_args = false;
            if !unit {
                self.store(slot.clone(), v);
            }
            self.goto(done);
            self.switch_to(no);
            if let Some(code) = code {
                self.arrow_default_into(code, (k as u32, p), &slot, done);
            }
            if unit {
            } else if self.cx.is_dynamic(p) {
                self.any_nothing_into(Nothing::Undefined, &slot);
            } else if self.takes_missing(p) {
                let none = self.none_value(p);
                self.store(slot.clone(), none);
            } else if self.cast_missed() {
                let dead = self.new_block();
                self.switch_to(dead);
            } else {
                let want = self.any_target_name(p);
                let an = super::any_errors::article_of(&want);
                let msg = format!("the value is not {an} {want} (it is undefined)");
                self.converting_arg(cint(k as i128 + 1, Ty::U64), |a| a.done.clone_from(&out));
                match self.cast_fail.args.is_some() {
                    true => self.cast_failed(&msg),
                    false => {
                        self.panic_msg(&format!("TypeError: {msg}"));
                        self.terminate(Terminator::Unreachable);
                    }
                }
                let dead = self.new_block();
                self.switch_to(dead);
            }
            self.goto(done);
            self.switch_to(done);
            out.push((slot, p));
        }
        out
    }
}
