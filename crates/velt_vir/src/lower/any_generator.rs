//! A generator held as `any` (#4466): its `return(v)` and `next(v)` called through `any`
//! (any_glue.rs's call slot), and what a program that holds none as `any` leaves out.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId, DynMember, DynMemberKind, TyId, TyKind};

use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::any_ready::Ready;
use super::instance_unions::VariantAt;
use super::operand::proj;
use super::{cint, ice, Cx, FnLower};
use crate::lower::record::Overview;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

impl Cx<'_> {
    /// Of a generator type that throws `any`, or what every one does (`TyTable::one_error`): its class
    /// and type arguments.
    fn caught_generator(&mut self, ty: TyId) -> Option<(DefId, Vec<TyId>)> {
        let one = self.hir.types().one_error;
        match self.kind(ty) {
            TyKind::Adt(d, args)
                if args.len() >= 2
                    && self.is_generator(d)
                    && (self.is_dynamic(args[1]) || one == Some(args[1])) =>
            {
                Some((d, args))
            }
            _ => None,
        }
    }

    /// The types of generator class `d` that this program has tables of, as an `any` that holds
    /// one does (all of them from the next pass on).
    pub(super) fn held_generators(&mut self, d: DefId) -> Vec<TyId> {
        self.note_instances_asked(d);
        super::record::answer("held_generators", d, |o| {
            let all: Vec<TyId> = self.boxing.class_instances.all(o).copied().collect();
            (all.into_iter())
                .filter(|&t| matches!(self.kind(t), TyKind::Adt(c, _) if c == d))
                .collect()
        })
    }

    /// Is `ty` such a generator type (what a cast of an `any` gives) of which no
    /// `any` holds an object? The test for one must not build its table, which would then count
    /// as a held one (`held_generators`).
    pub(super) fn generator_never_held(&mut self, ty: TyId) -> bool {
        match self.caught_generator(ty) {
            Some((d, _)) => !self.held_generators(d).contains(&ty),
            None => false,
        }
    }

    /// Has the generator type `t` the values, given and taken, of one with the arguments `args`?
    fn same_values(&mut self, t: TyId, args: &[TyId]) -> bool {
        matches!(self.kind(t), TyKind::Adt(_, a) if a[0] == args[0] && a[2..] == args[2..])
    }

    /// Is `d` std's `Generator` or `AsyncGenerator` class?
    pub(in crate::lower) fn is_generator(&self, d: DefId) -> bool {
        let generator = [
            velt_common::std_item!(prelude_iter, "Generator"),
            velt_common::std_item!(prelude_async_generator, "AsyncGenerator"),
        ];
        generator.contains(&self.adt_def(d).name.as_str())
    }
}

impl FnLower<'_, '_> {
    /// In a call slot, before member `name` of class `d` (the `any`'s value, of type `ty` at
    /// `data`) is called with the `argc` arguments at `argv`: a generator's `return(v)` finishes
    /// with `v` as its value in JavaScript, which Velt's typed `return()` can't take (#4497). It
    /// goes to the class's `[GENERATOR_RETURN_VALUE](v)` (std/prelude/iter.velt,
    /// async_generator.velt), which closes the generator as `return()` does and gives
    /// `{ value: v, done: true }` (a promise of it for an async generator), into `out`. A
    /// `Generator`'s `return()` without a value goes there too: it throws JavaScript's
    /// `TypeError` where the body calls its own `return` (typed `return()` stops the process).
    /// An `AsyncGenerator`'s continues to its `return()` where no argument came. Only where the
    /// program's own code calls `return` through `any` (`Program::any_call_names`): a value or
    /// a running body's own `return` can come from nowhere else, and std's calls on the
    /// program's behalf (destructuring, spreading) pass none, so they keep `return()` and a
    /// program without such a call compiles none of this.
    pub(super) fn generator_return_value(
        &mut self,
        name: &str,
        (ty, d): (TyId, DefId),
        (data, argv, argc): (vir::Local, vir::Local, vir::Local),
        out: &Place,
    ) {
        if name != "return" || !self.is_generator_class(d) {
            return;
        }
        if !(self.cx.hir.any_call_names()).contains(&"return".to_string()) {
            return;
        }
        let sync = self.cx.adt_def(d).name == velt_common::std_item!(prelude_iter, "Generator");
        let (some, none) = (self.new_block(), self.new_block());
        match sync {
            true => self.goto(some),
            false => {
                let given = self.rvalue_temp(
                    Ty::Bool,
                    Rvalue::Binary(
                        BinOp::Ne,
                        Operand::Copy(Place::local(argc)),
                        cint(0, Ty::U64),
                    ),
                );
                self.branch(given, some, none);
            }
        }
        self.switch_to(some);
        match self.generator_return_member(ty, d) {
            Some(r) => {
                let f = self.cx.fn_def(r.def);
                let params: Vec<TyId> = f.params[1..].iter().map(|p| p.ty).collect();
                let params: Vec<TyId> = params
                    .into_iter()
                    .map(|t| self.cx.subst(t, &r.targs))
                    .collect();
                // `(value, none)`: the first argument (or `undefined`), then an `undefined` of the
                // slot's own, so std converts nothing to `any`; more arguments are dropped.
                let (first, rest) = params.split_at(1);
                let mut args = self.any_fixed_params(argv, argc, first, &[]);
                self.any_drop_args(argv, 1, argc);
                let zero = self.temp(Ty::U64);
                self.assign(Place::local(zero), Rvalue::Use(cint(0, Ty::U64)));
                args.extend(self.any_fixed_params(argv, zero, rest, &[]));
                let this = self.any_this(data, ty);
                match self.slot_catches(r.throws) {
                    Some(e) => {
                        let v =
                            self.call_catching(e, out, vec![], |s| s.invoke_ready(&r, this, args));
                        self.any_box_result(v, &r, out);
                    }
                    None => self.any_invoke(&r, this, args, out),
                }
                self.ret_status(ST_OK);
            }
            None => {
                self.any_drop_args(argv, 0, argc);
                self.ret_status(ST_UNSUPPORTED);
            }
        }
        self.switch_to(none);
    }

    /// In a call slot, before member `name` of class `d` is called (as
    /// [`generator_return_value`](Self::generator_return_value)): `next(v)` on a `Generator`
    /// that takes values (an `N`) goes to its `nextWith(v)`, `v` converted to `N` as any call's
    /// argument is, so the paused `yield` evaluates to `v` as in JavaScript (typed `next(v)` is
    /// sema's call of the same method). `next()` without an argument continues to `next()`.
    pub(super) fn generator_next_value(
        &mut self,
        name: &str,
        (ty, d): (TyId, DefId),
        (data, argv, argc): (vir::Local, vir::Local, vir::Local),
        out: &Place,
    ) {
        if name != "next"
            || self.cx.adt_def(d).name != velt_common::std_item!(prelude_iter, "Generator")
        {
            return;
        }
        let n = match self.cx.kind(ty) {
            TyKind::Adt(_, a) => a.get(2).copied(),
            _ => None,
        };
        if n.is_none_or(|n| matches!(self.cx.kind(n), TyKind::Never)) {
            return;
        }
        let Some(r) = self.generator_member(ty, d, "nextWith") else {
            return;
        };
        let (some, none) = (self.new_block(), self.new_block());
        let given = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Ne,
                Operand::Copy(Place::local(argc)),
                cint(0, Ty::U64),
            ),
        );
        self.branch(given, some, none);
        self.switch_to(some);
        // A value the `yield` can't take (as `AnySet` would convert it without a `TypeError`)
        // goes to `nextRejected(v)`, which throws a catchable `TypeError`.
        let first = self.any_arg_place(argv, cint(0, Ty::U64));
        let fits = self.value_accepts(&first, n.unwrap_or_else(|| ice("generator without N")));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(fits, yes, no);
        self.switch_to(no);
        match self.generator_member(ty, d, "nextRejected") {
            Some(rej) => self.call_generator_member(rej, (ty, data, argv, argc), out),
            None => {
                self.any_drop_args(argv, 0, argc);
                self.ret_status(ST_UNSUPPORTED);
            }
        }
        self.switch_to(yes);
        self.call_generator_member(r, (ty, data, argv, argc), out);
        self.switch_to(none);
    }

    /// In a call slot: call generator method `r` with the first argument (converted to its
    /// parameter's type; more are dropped) and finish with `ST_OK`, or `ST_THREW` where the slot
    /// catches its error (any_threw.rs).
    fn call_generator_member(
        &mut self,
        r: Ready,
        (ty, data, argv, argc): (TyId, vir::Local, vir::Local, vir::Local),
        out: &Place,
    ) {
        let f = self.cx.fn_def(r.def);
        let params: Vec<TyId> = f.params[1..].iter().map(|p| p.ty).collect();
        let params: Vec<TyId> = params
            .into_iter()
            .map(|t| self.cx.subst(t, &r.targs))
            .collect();
        let args = self.any_fixed_params(argv, argc, &params, &[]);
        self.any_drop_args(argv, params.len() as u64, argc);
        let this = self.any_this(data, ty);
        match self.slot_catches(r.throws) {
            Some(e) => {
                let v = self.call_catching(e, out, vec![], |s| s.invoke_ready(&r, this, args));
                self.any_box_result(v, &r, out);
            }
            None => self.any_invoke(&r, this, args, out),
        }
        self.ret_status(ST_OK);
    }

    /// Generator class `d`'s `[GENERATOR_RETURN_VALUE](value)`, ready to call on a `ty`.
    fn generator_return_member(&mut self, ty: TyId, d: DefId) -> Option<Ready> {
        let key = velt_common::std_key!(generator_return_value).to_string();
        self.generator_member(ty, d, &key)
    }

    /// Generator class `d`'s method `member`, ready to call on a `ty`.
    fn generator_member(&mut self, ty: TyId, d: DefId, member: &str) -> Option<Ready> {
        let (class, generics) = {
            let a = self.cx.adt_def(d);
            (a.name.clone(), a.generics)
        };
        let full = format!("{class}.{member}");
        let def = self.cx.method_named(&full)?;
        let args: Vec<TyId> = (0..generics)
            .map(|k| self.cx.intern(TyKind::Param(k)))
            .collect();
        let owner = self.cx.intern(TyKind::Adt(d, args));
        let m = DynMember {
            name: full,
            kind: DynMemberKind::Method,
            def,
            owner,
            rest: false,
        };
        self.ready_with(ty, &m, true)
    }

    /// `x as Generator<T, any>` where the `any` at `p` holds a generator of the same values with
    /// another error type: the same object (async_fn/gen_error.rs), written to `out`, then `done`;
    /// else on to the next test. All of them are counted, as an object an `any` holds is.
    pub(super) fn any_to_generator(
        &mut self,
        p: &Place,
        ty: TyId,
        out: &Place,
        done: vir::BlockId,
    ) {
        let Some((d, args)) = self.cx.caught_generator(ty) else {
            return;
        };
        let held = self.cx.held_generators(d);
        let same: Vec<TyId> = (held.into_iter())
            .filter(|&t| t != ty && self.cx.same_values(t, &args))
            .collect();
        self.cx.note_share(ty);
        for &t in &same {
            self.cx.note_share(t);
        }
        let any = self.cx.any_ty();
        for t in same {
            if self.cx.counted(ty) != self.cx.counted(t) {
                continue;
            }
            let is = self.any_holds_own(p, any, t);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let v = self.any_take_own(p, t);
            self.assign(out.clone(), Rvalue::Use(v));
            self.goto(done);
            self.switch_to(no);
        }
    }

    /// May an `any` hold a generator of the class of `ty`, a generator type, that isn't one of
    /// `ty`'s values as it is ([`any_to_generator`](Self::any_to_generator))? One of other values
    /// passes them through a generator that converts them (any_generic_fn.rs `any_to_fn_view`).
    pub(super) fn holds_other_generator(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, args) = self.cx.kind(ty) else {
            return true;
        };
        let caught = self.cx.caught_generator(ty).is_some();
        (self.cx.held_generators(d).into_iter())
            .any(|t| t != ty && !(caught && self.cx.same_values(t, &args)))
    }

    /// Is `d` std's `Generator` or `AsyncGenerator` class?
    pub(super) fn is_generator_class(&self, d: DefId) -> bool {
        self.cx.is_generator(d)
    }
}

impl Cx<'_> {
    /// Is the generic union `d` (`IteratorResult<T>`, what every std iterator's `next()`
    /// returns, or the program's `Maybe<T>`) boxed for `any`? Only where a call through `any`
    /// may return one: the program may hold a generator as `any` (`Program::any_generators`:
    /// std's hooks call its `next()` on the program's behalf), or a method the program calls
    /// through `any` by name (`Program::any_call_names`) returns it. Elsewhere its instances
    /// would only add glue, as in a program whose proxies open every method but call none by
    /// name, or one that calls a `sort` through `any` and iterates arrays.
    pub(super) fn generic_union_boxed(&self, d: DefId) -> bool {
        crate::lower::record::answer("generic_union_boxed", d, |o| {
            self.find_generic_union_boxed(d, o)
        })
    }

    fn find_generic_union_boxed(&self, d: DefId, o: Overview<'_>) -> bool {
        if self.hir.any_generators() {
            return true;
        }
        let unions = self.any_call_unions.get_or_init(|| {
            let mut out = FxHashSet::default();
            if self.hir.any_call_names().is_empty() {
                return out;
            }
            for def in self.hir.all_defs(o) {
                let hir::Def::Fn(f) = def else { continue };
                if f.self_ty.is_none() {
                    continue;
                }
                let short = f.name.rsplit('.').next().unwrap_or(&f.name);
                if !self.hir.any_call_names().all(o).iter().any(|n| n == short) {
                    continue;
                }
                // An async method's result is boxed as the promise it is.
                let ret = match self.raw_kind(f.ret) {
                    TyKind::Promise(t, ..) => *t,
                    _ => f.ret,
                };
                if let TyKind::Adt(u, args) = self.raw_kind(ret) {
                    if !args.is_empty() {
                        out.insert(*u);
                    }
                }
            }
            out
        });
        unions.contains(&d)
    }
}

impl FnLower<'_, '_> {
    /// The type member `v` of the generic union `t`, of the type `pt`, is boxed for `any` as: an
    /// object type whose fields are the union's type parameters or hold none (`{ value: T;
    /// done: false }`, a member of `IteratorResult<T>`) is boxed as its `any` instance (`{ value:
    /// any; done: false }`), one shape, and so one `any` table, for every `T`
    /// (`any_box_shared`), with which fields to box; `None`: as `pt` itself. JavaScript makes a
    /// new result object on each call, so no identity is lost.
    ///
    /// A concrete union (`{ value: number; done: false } | …`) that is the result of a function
    /// declared to return a generic one (`declared`: its type, and the type arguments): the
    /// generic union's member. Which of the two types an `IteratorResult<number>` has depends on
    /// whether any code of the program writes that type out.
    pub(super) fn shared_member(
        &mut self,
        t: TyId,
        v: u32,
        pt: TyId,
        declared: Option<(TyId, &[TyId])>,
    ) -> Option<(TyId, Vec<bool>)> {
        let TyKind::Adt(u, uargs) = self.cx.kind(t) else {
            return None;
        };
        let (u, uargs, v) = match declared {
            Some(of) if uargs.is_empty() => self.declared_member(t, v, of)?,
            _ => (u, uargs, v),
        };
        let [gp] = self.cx.enum_def(u).variants.get(v as usize)?.payload[..] else {
            return None;
        };
        let TyKind::Adt(d, dargs) = self.cx.raw_kind(gp).clone() else {
            return None;
        };
        let hir::Def::Adt(a) = self.cx.hir.def(d) else {
            return None;
        };
        if uargs.is_empty() || a.kind == hir::AdtKind::Class || a.fields.iter().any(|f| f.presence)
        {
            return None;
        }
        let any = self.cx.any_ty();
        let anys = vec![any; uargs.len()];
        let mut params = vec![];
        for f in &a.fields {
            let ft = self.cx.subst_raw(f.ty, &dargs);
            let param = matches!(self.cx.raw_kind(ft), TyKind::Param(_));
            if !param && self.cx.subst(ft, &uargs) != self.cx.subst(ft, &anys) {
                return None;
            }
            params.push(param);
        }
        let shared = self.cx.subst(gp, &anys);
        // A member whose value is no plain box (an interface's, read as its class through the
        // member's own table) stays itself. So does one that may have keys its type lacks.
        if shared == pt || self.cx.extras_slot(pt).is_some() {
            return None;
        }
        let names = |t: TyId| match self.cx.raw_kind(t) {
            TyKind::Adt(d, _) => match self.cx.hir.def(*d) {
                hir::Def::Adt(a) => a.fields.iter().map(|f| f.name.as_str()).collect(),
                _ => vec![],
            },
            _ => vec![],
        };
        if names(pt) != names(shared) {
            return None;
        }
        let from = self.cx.adt_field_tys(pt);
        if from.len() != params.len()
            || (params.iter().zip(&from)).any(|(&p, &ft)| p && !self.cx.any_boxable(ft))
        {
            return None;
        }
        Some((shared, params))
    }

    /// The generic union, its type arguments and the member of it that member `v` of the concrete
    /// union `t` is, where `declared` (a type and its type arguments) is that union.
    fn declared_member(
        &mut self,
        t: TyId,
        v: u32,
        (declared, targs): (TyId, &[TyId]),
    ) -> Option<(DefId, Vec<TyId>, u32)> {
        let raw = self.cx.subst_raw(declared, targs);
        let TyKind::Adt(u, uargs) = self.cx.raw_kind(raw).clone() else {
            return None;
        };
        let n = match self.cx.hir.def(u) {
            hir::Def::Enum(e) if e.is_union && !uargs.is_empty() => e.variants.len() as u32,
            _ => return None,
        };
        let i = (0..n).find(|&i| {
            let at = self.cx.union_variant(declared, targs, i, t);
            matches!(at, VariantAt::Index(k) if k == v)
        })?;
        Some((u, uargs, i))
    }

    /// Box the member at `pp` of type `pt` as `shared` (`shared_member`) into `out`: each field
    /// that is a type parameter (`params`) boxed into an `any`, the others moved as they are. A
    /// member that is a counted box (the program writes through `any` to its type) may be shared:
    /// its fields are copied and the member dropped.
    pub(super) fn any_box_shared(
        &mut self,
        pp: &Place,
        pt: TyId,
        (shared, params): (TyId, Vec<bool>),
        out: &Place,
    ) {
        let from = self.cx.adt_field_tys(pt);
        let to = self.cx.adt_field_tys(shared);
        if from.len() != params.len() || to.len() != params.len() {
            ice("a shared member of another shape than its union's")
        }
        // The inline value; a new counted box holding it where the shared type is one.
        let st = match self.cx.boxed(shared) {
            true => self.cx.payload_ty(shared),
            false => self.cx.ty(shared),
        };
        let tmp = Place::local(self.temp(st));
        let counted = self.cx.boxed(pt);
        for (i, ((&param, &ft), &tt)) in params.iter().zip(&from).zip(&to).enumerate() {
            // A zero-sized field (`done: false`) takes no room in either.
            if self.cx.ty(tt) == Ty::Unit {
                continue;
            }
            let src = self.field_place(pp, pt, i as u32);
            let dst = proj(&tmp, Proj::Field(self.cx.vir_field(shared, i as u32)));
            let v = match counted {
                // The value the generator gave, not a copy of it (#6196).
                true => self.share_value(Operand::Copy(src), ft),
                false => Operand::Copy(src),
            };
            if param {
                self.any_box_into(v, ft, &dst);
            } else {
                self.assign(dst, Rvalue::Use(v));
            }
        }
        // The words no field names (`build_agg`): the order of its keys, and no others.
        if let Some(slot) = self.cx.order_slot(shared) {
            // One of the same fields has its own.
            let own = self.order_place(pp, pt).map(Operand::Copy);
            if let Some(word) = own.or_else(|| self.order_operand(shared, None)) {
                self.assign(proj(&tmp, Proj::Field(slot)), Rvalue::Use(word));
            }
        }
        if let Some((slot, none)) = self.cx.extras_slot(shared).zip(self.no_extras(shared)) {
            self.assign(proj(&tmp, Proj::Field(slot)), Rvalue::Use(none));
        }
        if counted {
            self.drop_glue(pp.clone(), pt);
        }
        let v = self.box_value(Operand::Copy(tmp), shared);
        self.any_box_into(v, shared, out);
    }
}
