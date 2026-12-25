//! Member reads and calls on `any` (phase 1b of #924; hir_encodings.md "any and unknown"):
//! `Intrinsic::AnyGet`, `AnyIndex`, `AnyCall` and `AnyApply`. Each is one indirect call
//! through a descriptor slot of the value held (any_glue.rs builds the slots per concrete
//! type), so every dynamic member access goes through this single entry point:
//!
//! | slot | entry |
//! |---|---|
//! | 5 | `AnyGet`: `(data, key: *string, out: *any) -> u8` |
//! | 6 | `AnyIndex`: `(data, i: f64, out: *any) -> u8` |
//! | 7 | `AnyCall`: `(data, key: *string, argv: *any, argc: u64, out: *any) -> u8` |
//! | 8 | `AnyApply`: `(data, argv: *any, argc: u64, out: *any) -> u8` |
//! | 9, 10 | `AnySet`, `AnySetIndex` (any_set.rs; only in a program that writes through `any`) |
//! | 11 | `AnyHas` (any_has.rs; only in a program that tests `key in x` on an `any`) |
//! | 15 | `AnyDelete` (any_delete.rs; only in a program that deletes through `any`) |
//!
//! The arguments `argv[0..argc]` are owned by the slot (converted to the parameter types or
//! dropped). The status is `ST_OK` (`*out` written), `ST_UNSUPPORTED` (a member this phase
//! cannot reach yet), `ST_NOT_FN` (the member is not a function) or `ST_CLASS_CALL` (a class
//! object called without `new`, its message in `*out`: any_not_fn.rs); the caller turns the
//! last three into a `TypeError`. A call slot also returns `ST_THREW` (the function threw, its
//! error boxed in `*out`) in a program whose calls through `any` throw (any_threw.rs). The slots
//! exist only when `Program::dyn_members` is set.

use velt_sema::hir::{self, Nothing, TyId, TyKind};

use super::any::{SLOT_NUMBER, TAG_NUMBER, TAG_STRING};
use super::any_awaited::Awaits;
use super::any_nullish::NullKey;
use super::any_proxy::ProxyKey;
use super::glue::{Glue, VtableKey};
use super::late_answers::No;
use super::operand::proj;
use super::{cint, ice, Cx, FnLower, Work};
use crate::vir::{self, Callee, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

pub(super) const SLOT_GET: i128 = 5;
pub(super) const SLOT_INDEX: i128 = 6;
pub(super) const SLOT_CALL: i128 = 7;
pub(super) const SLOT_APPLY: i128 = 8;

/// Is `slot` one of the slots `any_member_entries` adds only with the member slots?
fn is_member_slot(slot: i128) -> bool {
    use super::{any_delete::SLOT_DELETE, any_has::SLOT_HAS, any_set};
    (SLOT_GET..=SLOT_APPLY).contains(&slot)
        || [
            any_set::SLOT_SET,
            any_set::SLOT_SET_INDEX,
            SLOT_HAS,
            SLOT_DELETE,
        ]
        .contains(&slot)
}

pub(super) const ST_OK: i128 = 0;
pub(super) const ST_UNSUPPORTED: i128 = 1;
pub(super) const ST_NOT_FN: i128 = 2;
pub(super) const ST_CLASS_CALL: i128 = 3;
/// The function called threw: `*out` holds its error, boxed (any_threw.rs).
pub(super) const ST_THREW: i128 = 4;

/// The `stdUsed` name of "the program's own code indexes an `any`" ([`FnLower::note_own_index`]).
pub(super) const ANY_INDEX: &str = "anyIndex";

impl Cx<'_> {
    /// The type `any`.
    pub(in crate::lower) fn any_ty(&mut self) -> TyId {
        let i = self
            .hir
            .any_impl()
            .unwrap_or_else(|| ice("`any` without its implementation"));
        let iface = self.hir.imp(i).iface;
        self.intern(TyKind::Dyn(iface, vec![]))
    }

    /// Can the program call a member named `name` through `any`: is that name called, or a
    /// computed one (`""`)? Every key that reaches an `AnyCall` slot has been noted
    /// (`FnLower::any_call`), so a slot compares only these.
    pub(super) fn any_called(&self, name: &str) -> bool {
        let keys = &self.boxing.any_call_keys;
        let yes = keys.contains(name) || keys.contains("");
        if !yes {
            self.late.note(|| No::Name(name.to_string()));
        }
        yes
    }

    /// Can the program or std call the member `m` through `any` ([`Self::any_called`])? One only std
    /// can name by that name alone.
    pub(super) fn any_calls(&self, m: &hir::DynMember) -> bool {
        let keys = &self.boxing.any_call_keys;
        keys.contains(&m.name) || !self.std_only(m) && self.any_called(&m.name)
    }

    /// Is the member `m` one only std can name: a method of its own keyed by a symbol no program
    /// has (`[MAP_ADVANCE](c)`)? No key a program computes reaches it, and it is called, never read
    /// as a value; its glue would convert its parameters and result, and `Map`'s take the cursor
    /// whose type every loop over a map in the program shares.
    pub(super) fn std_only(&self, m: &hir::DynMember) -> bool {
        m.kind == hir::DynMemberKind::Method && self.std_only_method(&m.name, m.def)
    }

    /// [`Self::std_only`] of the method `def`, which a program or std calls `name`.
    pub(super) fn std_only_method(&self, name: &str, def: hir::DefId) -> bool {
        name.starts_with("\u{FFFF}Symbol(")
            && (self.fn_def(def).name).starts_with(velt_common::std_modules::CANONICAL_PREFIX)
            && !velt_common::std_hooks::is_registered(name)
    }

    /// `Intrinsic::AnyMethodCalled`: can the array method `name` run on a proxy? Called by name,
    /// or held as a value (velt/lang/proxy/array's `ArrayMethod`), which only a read can make, so
    /// a `call`, `apply` or `bind` of one comes with `array_methods_open`.
    pub(super) fn any_method_called(&self, name: &str) -> bool {
        self.hir.array_methods_open() || self.any_called(name)
    }

    /// `e`, when it is a call of `Intrinsic::AnyMethodCalled` or `StdUsed`: its value.
    pub(super) fn std_fact_of(&self, e: &hir::Expr) -> Option<bool> {
        let hir::ExprKind::Call {
            callee:
                hir::Callee::Intrinsic(i @ (hir::Intrinsic::AnyMethodCalled | hir::Intrinsic::StdUsed)),
            args,
        } = &e.kind
        else {
            return None;
        };
        Some(self.std_fact(*i, args.first()?))
    }

    /// `Intrinsic::AnyMethodCalled` or `StdUsed` of `name`: a non-literal argument counts as used.
    pub(super) fn std_fact(&self, i: hir::Intrinsic, name: &hir::Expr) -> bool {
        let hir::ExprKind::Lit(hir::Lit::Str(n)) = &name.kind else {
            return true;
        };
        match i {
            hir::Intrinsic::StdUsed => self.std_used(n),
            _ => self.any_method_called(n),
        }
    }

    /// `Intrinsic::StdUsed`: is `NoteStdUse(name)` in code the program reaches? It is kept with
    /// the call keys under the prefix U+0001, and grows from pass to pass like them. A method a
    /// program itself names with that prefix could only turn a guard on, which is safe.
    pub(super) fn std_used(&self, name: &str) -> bool {
        let name = format!("\u{1}{name}");
        let yes = self.boxing.any_call_keys.contains(&name);
        if !yes {
            self.late.note(|| No::Name(name));
        }
        yes
    }

    /// Records `Intrinsic::NoteStdUse`.
    pub(super) fn note_std_use(&mut self, name: &str) {
        self.note_any_call_key(&format!("\u{1}{name}"));
    }

    /// The member slots of the `any` table of `ty` (module docs), when the program has them.
    pub(super) fn any_member_entries(&mut self, ty: TyId) -> Vec<(i128, Const)> {
        if self.hir.dyn_members().is_none() && !self.boxing.any_members.get() {
            return vec![];
        }
        let mut slots = vec![
            (SLOT_GET, Glue::AnyGet),
            (SLOT_INDEX, Glue::AnyIndex),
            (SLOT_CALL, Glue::AnyCall),
            (SLOT_APPLY, Glue::AnyApply),
        ];
        // The write slots only when the program writes through `any` (from the pass before).
        if self.boxing.any_writes.get() {
            slots.push((super::any_set::SLOT_SET, Glue::AnySet));
            slots.push((super::any_set::SLOT_SET_INDEX, Glue::AnySetIndex));
        }
        if self.boxing.any_has.get() {
            slots.push((super::any_has::SLOT_HAS, Glue::AnyHas));
        }
        if self.boxing.any_delete.get() {
            slots.push((super::any_delete::SLOT_DELETE, Glue::AnyDelete));
        }
        // Records alone (any_named_get.rs).
        if self.view_record_value(ty).is_some() {
            slots.push((super::any_named_get::SLOT_GET_NAMED, Glue::AnyGetNamed));
        }
        if self.member_slot() {
            slots.push((super::extra_members::SLOT_MEMBER, Glue::AnyMember));
        }
        slots
            .into_iter()
            .map(|(s, g)| (s, Const::Func(self.func(Work::Glue(g, ty)))))
            .collect()
    }

    /// Can glue box a value of `t` (`any_box_into`)? Generic function values are not reached yet.
    pub(super) fn any_boxable(&self, t: TyId) -> bool {
        if self.is_dynamic(t) {
            return true;
        }
        match self.raw_kind(t) {
            TyKind::Unit => true,
            // `null` alone (`{ a: null }`'s field) is boxed as its nothing.
            // A `Promise<T> | null` is boxed even where the program runs no async code: it is
            // always `null` there (`any_box_raw` stops on the promise it never holds).
            TyKind::Option(inner, _) => {
                self.is_dynamic(*inner)
                    || matches!(self.raw_kind(*inner), TyKind::Never | TyKind::Promise(..))
                    || self.any_boxable_plain(*inner)
            }
            _ => self.any_boxable_plain(t),
        }
    }

    fn any_boxable_plain(&self, t: TyId) -> bool {
        match self.raw_kind(t) {
            TyKind::Bool
            | TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Str
            | TyKind::Symbol
            | TyKind::Array(_)
            | TyKind::Tuple(_)
            | TyKind::FnPtr { .. }
            // The value its type names, in no storage (any_literal.rs).
            | TyKind::Literal(_) => true,
            // A promise, boxed as it is (any_await.rs): a field, element or result read through
            // `any` (#924). Only where the executor runs: a program with no async code holds none.
            TyKind::Promise(..) => self.executor_loaded(),
            // An interface value (`{ get st() { … } }` of an object type is one too): the object
            // it holds.
            TyKind::Dyn(..) => !self.is_dynamic(t) && !self.is_generic_fn_value(t),
            TyKind::Adt(d, args) => match self.hir.def(*d) {
                // An `Atomic` is its word, used where it is: an `any` would hold a copy (#5986).
                hir::Def::Adt(_) => !self.is_atomic(t),
                // A C-like or string enum: boxed as its member's number or string.
                hir::Def::Enum(e) if !e.is_union => {
                    !e.variants.is_empty() && e.variants.iter().all(|v| v.payload.is_empty())
                }
                // A union whose members are boxable (`string | symbol`, an element of the keys
                // `Reflect.ownKeys` lists): boxed as the member it holds. A generic one
                // (`IteratorResult<T>`, what a generator's `next()` returns) too: a member that is
                // a type parameter is judged by its argument, and the box takes the member's
                // type with the arguments in (`variant_tys`).
                hir::Def::Enum(e) => {
                    (args.is_empty() || self.generic_union_boxed(*d))
                        && e.variants.iter().all(|v| match v.payload.as_slice() {
                            [p] => {
                                let p = match self.raw_kind(*p) {
                                    TyKind::Param(k) => match args.get(*k as usize) {
                                        Some(&a) => a,
                                        None => return false,
                                    },
                                    _ => *p,
                                };
                                // A promise member is boxed as it is (any_await.rs).
                                !self.is_dynamic(p)
                                    && (self.any_boxable_plain(p)
                                        || matches!(self.raw_kind(p), TyKind::Promise(..)))
                            }
                            _ => false,
                        })
                }
                _ => false,
            },
            _ => false,
        }
    }
}

impl FnLower<'_, '_> {
    /// Notes that the program's own code reads an element of an `any`: only then has the `AnyIndex`
    /// of a string (any_glue.rs) what reads the unit there, about 6,400 lines of release IR.
    fn note_own_index(&mut self) {
        if !self.in_std() {
            self.cx.note_std_use(ANY_INDEX);
        }
    }

    /// The `any` place `*out` for a pointer local `out`.
    pub(super) fn any_out(&mut self, out: vir::Local) -> Place {
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        Place {
            local: out,
            proj: vec![Proj::Deref(vt)],
        }
    }

    /// Box the owned value `v` of type `t` (`Cx::any_boxable`) into the uninitialized `any` at
    /// `out`, as `ToDyn` after sema's unpacking: an option holds its payload or the dynamic
    /// `null` / `undefined`, `void` is `undefined`.
    pub(super) fn any_box_into(&mut self, v: Operand, t: TyId, out: &Place) {
        self.any_box_with(v, t, out, false);
    }

    /// `any_box_into`; `std_result`: an absent `T | null` is JavaScript's `undefined`: a
    /// left-out optional field, or the result of a `Proxy` trap's helper.
    pub(super) fn any_box_with(&mut self, v: Operand, t: TyId, out: &Place, std_result: bool) {
        self.any_box_declared(v, t, out, std_result, None);
    }

    /// [`Self::any_box_with`] of a function's result, whose type `declared` is declared as before
    /// the call's type arguments are put in.
    pub(super) fn any_box_declared(
        &mut self,
        v: Operand,
        t: TyId,
        out: &Place,
        std_result: bool,
        declared: Option<(TyId, &[TyId])>,
    ) {
        // Kept as an `any` (a call through `any` boxes its result here): a sync-or-async
        // result's promise runs now, as at a call that keeps the union (async_fn/lazy_union.rs).
        // So does an async function's promise, which nobody may await (`f()` as a statement).
        if !self.dead() {
            self.start_union_promises(&v, t);
            self.start_boxed_promise(&v, t);
        }
        if self.cx.is_dynamic(t) {
            self.assign(out.clone(), Rvalue::Use(v));
            return;
        }
        match self.cx.kind(t) {
            TyKind::Unit => self.any_nothing_into(Nothing::Undefined, out),
            // A literal type (zero-sized, `flag?: false`'s payload): the value its type names.
            TyKind::Literal(l) => self.any_literal_into(&l, out),
            // `null` or `undefined` alone (`{ a: null }`'s field): no value to test.
            TyKind::Option(inner, n) if matches!(self.cx.kind(inner), TyKind::Never) => {
                let n = if std_result { Nothing::Undefined } else { n };
                self.any_nothing_into(n, out);
            }
            TyKind::Option(inner, n) => {
                let vt = self.cx.ty(t);
                let p = Place::local(self.copy_to_temp(v, vt));
                let some = self.option_is_some(&p, t);
                let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(some, yes, no);
                self.switch_to(yes);
                let pp = self.some_payload(&p, t);
                self.any_box_into(Operand::Copy(pp), inner, out);
                self.goto(done);
                self.switch_to(no);
                let n = if std_result { Nothing::Undefined } else { n };
                self.any_nothing_into(n, out);
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Adt(d, _) if matches!(self.cx.hir.def(d), hir::Def::Enum(e) if e.is_union) => {
                // A union (`Cx::any_boxable`): the member it holds.
                let vt = self.cx.ty(t);
                let p = Place::local(self.copy_to_temp(v, vt));
                let after =
                    self.when_undefined(&p, t, |lw| lw.any_nothing_into(Nothing::Undefined, out));
                self.for_each_variant_total(&p, t, |lw, v, parts| match parts.as_slice() {
                    // A program running no async code holds no promise, and can't build the
                    // table of one (its glue is the executor's): that member never comes.
                    [(_, pt)]
                        if matches!(lw.cx.kind(*pt), TyKind::Promise(..))
                            && !lw.cx.executor_loaded() =>
                    {
                        lw.panic_msg("TypeError: a promise held as `any` without async code");
                        lw.terminate(Terminator::Unreachable);
                        let next = lw.new_block();
                        lw.switch_to(next);
                    }
                    // A generic union's object member: as its `any` instance (any_generator.rs).
                    [(pp, pt)] => match lw.shared_member(t, v, *pt, declared) {
                        Some(shared) => lw.any_box_shared(pp, *pt, shared, out),
                        None => lw.any_box_into(Operand::Copy(pp.clone()), *pt, out),
                    },
                    // A zero-sized member (`undefined`, a literal type such as `"a"`): the value
                    // its type names.
                    [] => match lw.cx.variant_tys(t, v).as_slice() {
                        [m] => match lw.cx.kind(*m) {
                            TyKind::Literal(l) => lw.any_literal_into(&l, out),
                            _ => lw.any_box_into(super::unit(), *m, out),
                        },
                        _ => ice(format_args!("a union member without one payload boxed")),
                    },
                    _ => ice(format_args!("a union member without one payload boxed")),
                });
                self.unset_join(after);
            }
            // The object an interface value holds, as `ToDyn` of one.
            TyKind::Dyn(..) => {
                let any = self.cx.any_ty();
                let v = self.make_dyn_any(v, t, any);
                let v = self.take_owned(v);
                self.assign(out.clone(), Rvalue::Use(v));
            }
            // An enum of numbers or strings: the member's (param_any.rs).
            _ if self.any_unboxes_enum(t).is_some() => self.any_enum_into(v, t, out),
            _ if self.cx.is_json_value(t) => self.any_json_value_into(v, t, out),
            _ => self.any_box_raw(v, t, out),
        }
    }

    /// The dynamic `null` / `undefined` into `out`.
    pub(super) fn any_nothing_into(&mut self, n: Nothing, out: &Place) {
        let b = self.cx.intern(TyKind::Bool);
        let n = if n.has_null() {
            Nothing::Null
        } else {
            Nothing::Undefined
        };
        let t = self.cx.intern(TyKind::Option(b, n));
        // One immortal box for every `undefined` (`Cx::undefined_box`) and one for every `null`
        // (`Cx::null_box`, #379): no allocation, and their drops free nothing.
        let s = match n {
            Nothing::Undefined => self.cx.undefined_box(),
            _ => self.cx.null_box(),
        };
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let data = Operand::Const(Const::Static(s), Ty::Ptr);
        let desc = self.vtable_addr(VtableKey::Impl(imp, t));
        let any = self.cx.any_ty();
        let Ty::Agg(a) = self.cx.ty(any) else {
            ice("an `any` is an aggregate")
        };
        self.assign(out.clone(), Rvalue::Aggregate(a, vec![data, desc]));
    }

    pub(super) fn any_box_raw(&mut self, v: Operand, t: TyId, out: &Place) {
        // A program running no async code holds no promise, and can't build the table of one
        // (its glue is the executor's): an option's promise payload never comes.
        if matches!(self.cx.kind(t), TyKind::Promise(..)) && !self.cx.executor_loaded() {
            self.panic_msg("TypeError: a promise held as `any` without async code");
            self.terminate(Terminator::Unreachable);
            let next = self.new_block();
            self.switch_to(next);
            return;
        }
        if self.cx.is_overload_set(t) {
            let f = self.set_as_any(v, t);
            let f = self.take_owned(f);
            self.assign(out.clone(), Rvalue::Use(f));
            return;
        }
        // An object type is one counted object when the program writes through `any`
        // (`any_set`), so the box holds the object itself, not a copy.
        let any = self.cx.any_ty();
        self.cx.note_dyn_identity(any, t);
        let data = if self.cx.is_class(t) || self.cx.boxed(t) {
            v
        } else {
            self.dyn_box_new(v, t)
        };
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let table = self.vtable_addr(VtableKey::Impl(imp, t));
        let own = table.clone();
        let (data, table) = match self.cx.proxiable(t) {
            true => self.proxy_any_parts(data, table),
            false => (data, table),
        };
        let (data, table) = match self.cx.array_view(t) {
            true => self.view_any_parts(data, table, t),
            false => (data, table),
        };
        let (data, table) = match self.cx.tuple_view(t) {
            true => self.tuple_view_any_parts(data, table, t),
            false => (data, table),
        };
        let (data, table) = match self.cx.record_view(t) {
            true => self.record_view_any_parts(data, table, own, t),
            false => (data, table),
        };
        self.assign(proj(out, Proj::Field(0)), Rvalue::Use(data));
        self.assign(proj(out, Proj::Field(1)), Rvalue::Use(table));
    }

    /// Call descriptor slot `slot` of `desc` with `args` of VIR types `params`. A member slot
    /// (`SLOT_GET` to `SLOT_APPLY`, and the write, `has` and `delete` slots, which
    /// `any_member_entries` adds only with them) is in the tables when sema saw a member of an
    /// `any` used (`hir::Program::dyn_members`), or when a pass before built such a call
    /// (`Boxing::any_members`): without it the call would jump past the table (#2578). Std
    /// called by name doesn't tell sema (`FnCx::note_dyn_members`), so a `"k" in v` there in a
    /// program with no member use of its own is one (#3492).
    pub(super) fn any_slot(
        &mut self,
        desc: Operand,
        slot: i128,
        args: Vec<Operand>,
        params: Vec<Ty>,
    ) -> Operand {
        if is_member_slot(slot) && self.cx.hir.dyn_members().is_none() {
            self.cx.note_any_member_call();
        }
        if slot == SLOT_APPLY {
            self.cx.note_any_apply();
        }
        let f = self.dispatch(desc, slot);
        let out = Place::local(self.temp(Ty::U8));
        let callee = Callee::ptr(f, params, Ty::U8);
        self.call(callee, args, Some(out.clone()), false);
        Operand::Copy(out)
    }

    /// The `(data, descriptor)` of the `any` expression `o`, read once. The access may run any
    /// getter or method of the value held, which may replace the field `o` is read from
    /// (`box.g.kill()` where `kill` sets `this.box.g = null`): a receiver reached through a
    /// counted object or a shared cell is shared for the statement, as `stable_borrow` does for
    /// a counted receiver, so the old value lives until the call returns.
    pub(super) fn any_receiver(&mut self, o: &hir::Expr) -> (Operand, Operand) {
        let t = self.sub(o.ty);
        let v = if !self.dead() && (self.through_counted(o, t) || self.in_shared_cell(o)) {
            let v = self.expr(o);
            let s = self.share_value(v, t);
            self.own_value(s, t)
        } else {
            self.expr(o)
        };
        let (data, desc) = self.any_parts(v, t);
        (
            self.rvalue_temp(Ty::Ptr, Rvalue::Use(data)),
            self.rvalue_temp(Ty::Ptr, Rvalue::Use(desc)),
        )
    }

    /// Stop with `before` + the string at address `key` + `after`.
    pub(super) fn panic_with_key(&mut self, before: &str, key: &Operand, after: &str) {
        // The process ends: the text is never freed.
        let (_, allp, _) = self.key_message(before, key, after);
        self.panic_call(allp);
    }

    /// `AnyGet`: `o[k]` with a string key, or an `any` key read by its `typeof`.
    pub(super) fn any_get(&mut self, o: &hir::Expr, k: &hir::Expr, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        let (data, desc) = self.any_receiver(o);
        let kt = self.sub(k.ty);
        let kv = self.expr(k);
        if self.dead() {
            let vt = self.cx.ty(ty);
            return self.zero_value(vt);
        }
        let avt = self.cx.ty(ty);
        let out = self.temp(avt);
        let oa = self.addr(Place::local(out));
        if self.cx.is_dynamic(kt) {
            // An `any` key: a string names a member, a number an element.
            let kp = self.place_of(kv, kt);
            let kdata = Operand::Copy(proj(&kp, Proj::Field(0)));
            let kdesc = Operand::Copy(proj(&kp, Proj::Field(1)));
            let ktag = self.any_tag_of(kdesc.clone());
            let (s_bb, n_bb, bad, done) = (
                self.new_block(),
                self.new_block(),
                self.new_block(),
                self.new_block(),
            );
            self.terminate(Terminator::Switch {
                value: ktag,
                cases: vec![(TAG_STRING as i128, s_bb), (TAG_NUMBER as i128, n_bb)],
                default: bad,
            });
            self.switch_to(s_bb);
            self.any_get_str(&data, &desc, kdata, oa.clone());
            self.goto(done);
            self.switch_to(n_bb);
            let num = self.any_key_number(&kp);
            self.note_own_index();
            self.any_index_at(&data, &desc, num, oa);
            self.goto(done);
            self.switch_to(bad);
            self.panic_msg(
                "TypeError: a key of this type is not supported through `any` yet (#924)",
            );
            self.terminate(Terminator::Unreachable);
            self.switch_to(done);
        } else {
            let kp = self.place_of(kv, kt);
            let ka = self.addr(kp);
            match &k.kind {
                hir::ExprKind::Lit(hir::Lit::Str(name)) => {
                    self.any_get_name(&data, &desc, name, (ka, oa));
                }
                _ => self.any_get_str(&data, &desc, ka, oa),
            }
        }
        self.own_value(Operand::Copy(Place::local(out)), ty)
    }

    /// The number an `any` key at `kp` holds (`ToNumber`; its tag is `number`).
    pub(super) fn any_key_number(&mut self, kp: &Place) -> Operand {
        let kdata = Operand::Copy(proj(kp, Proj::Field(0)));
        let kdesc = Operand::Copy(proj(kp, Proj::Field(1)));
        let f = self.dispatch(kdesc, SLOT_NUMBER);
        let out = Place::local(self.temp(Ty::F64));
        let callee = Callee::ptr(f, vec![Ty::Ptr], Ty::F64);
        self.call(callee, vec![kdata], Some(out.clone()), false);
        Operand::Copy(out)
    }

    pub(super) fn any_get_str(
        &mut self,
        data: &Operand,
        desc: &Operand,
        key: Operand,
        out: Operand,
    ) {
        self.any_nullish_check(desc, NullKey::Str(&key));
        let done = self.proxy_branch(
            velt_common::std_key!(proxy_get),
            data,
            desc,
            |lw, obj, pty, r| {
                let any = lw.cx.any_ty();
                let args = [Operand::Copy(Place::local(obj)), key.clone(), out.clone()];
                if !r.throws.is_some_and(|e| lw.proxy_get_try(e, args, any)) {
                    let k = lw.copy_to_temp(key.clone(), Ty::Ptr);
                    lw.proxy_get_direct((obj, pty, r), ProxyKey::Str(k), out.clone());
                }
            },
        );
        let args = vec![data.clone(), key.clone(), out.clone()];
        let st = self.any_slot(desc.clone(), SLOT_GET, args, vec![Ty::Ptr; 3]);
        let st = self.any_get_again(st, (data, desc), (&key, &out));
        if self.cx.hir.types().one_error.is_some() && self.cx.any_calls_throw() {
            let st = Operand::Copy(Place::local(self.copy_to_temp(st.clone(), Ty::U8)));
            let any = self.cx.any_ty();
            let avt = self.cx.ty(any);
            let read = proj(&self.operand_place(out.clone(), Ty::Ptr), Proj::Deref(avt));
            self.any_threw_check(&st, &read, true);
        }
        let st = match self.in_reflect {
            true => self.reflect_fn_method_read(st, &key, &out),
            false => st,
        };
        // In `Reflect.get`, the read a proxy forwards to its target: a method of a class
        // instance, which a method call through a proxy with traps reads, is the common case.
        let tail = if self.in_reflect {
            "' through a proxy or `Reflect.get` is not supported for this value yet, such as a method of a class instance (#823)"
        } else {
            "' through `any` is not supported for this value yet (#924)"
        };
        self.uses_this_check(&st, None, true);
        self.any_status_check(st, ("TypeError: reading '", Some(&key), tail), None, None);
        self.proxy_join(done);
    }

    pub(super) fn any_index_at(
        &mut self,
        data: &Operand,
        desc: &Operand,
        i: Operand,
        out: Operand,
    ) {
        self.any_nullish_check(desc, NullKey::Num(&i));
        let done = self.proxy_branch(
            velt_common::std_key!(proxy_get),
            data,
            desc,
            |lw, obj, pty, r| {
                let n = lw.copy_to_temp(i.clone(), Ty::F64);
                lw.proxy_get_direct((obj, pty, r), ProxyKey::Num(n), out.clone());
            },
        );
        let args = vec![data.clone(), i, out];
        let st = self.any_slot(
            desc.clone(),
            SLOT_INDEX,
            args,
            vec![Ty::Ptr, Ty::F64, Ty::Ptr],
        );
        self.any_status_check(
            st,
            (
                "TypeError: indexing through `any` is not supported for this value yet (#924)",
                None,
                "",
            ),
            None,
            None,
        );
        self.proxy_join(done);
    }

    /// `AnyIndex`: `o[i]` with a number key.
    pub(super) fn any_index(&mut self, o: &hir::Expr, i: &hir::Expr, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        self.note_own_index();
        let (data, desc) = self.any_receiver(o);
        let iv = self.expr(i);
        let iv = self.rvalue_temp(Ty::F64, Rvalue::Use(iv));
        if self.dead() {
            let vt = self.cx.ty(ty);
            return self.zero_value(vt);
        }
        let avt = self.cx.ty(ty);
        let out = self.temp(avt);
        let oa = self.addr(Place::local(out));
        self.any_index_at(&data, &desc, iv, oa);
        self.own_value(Operand::Copy(Place::local(out)), ty)
    }

    /// `AnyCall` (`key` given) and `AnyApply`: the arguments boxed into a buffer the slot owns.
    pub(super) fn any_call(
        &mut self,
        o: &hir::Expr,
        key: Option<&hir::Expr>,
        this: Option<&hir::Expr>,
        text: &hir::Expr,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        let ty = self.sub(ty);
        // Not a call in the receiver or an argument.
        let awaited = std::mem::take(&mut self.awaited_call);
        if let Some(k) = key {
            // The built-in methods the `AnyCall` slots look for (any_builtin.rs).
            match &k.kind {
                hir::ExprKind::Lit(hir::Lit::Str(name)) => self.cx.note_any_call_key(name),
                _ => self.cx.note_any_call_key(""),
            }
        }
        let (data, desc) = self.any_receiver(o);
        // `AnyApplyThis`: the address of the borrowed `this`, read before the arguments.
        let this = this.map(|t| {
            let tt = self.sub(t.ty);
            let tv = self.expr(t);
            let tp = self.place_of(tv, tt);
            self.addr(tp)
        });
        let ka = key.map(|k| {
            let kt = self.sub(k.ty);
            let kv = self.expr(k);
            let kp = self.place_of(kv, kt);
            self.addr(kp)
        });
        // A `null` / `undefined` receiver throws before the arguments are evaluated, as in
        // JavaScript (`n.f(g())` never calls `g`).
        if let (Some(ka), false) = (&ka, self.dead()) {
            self.any_nullish_check(&desc, NullKey::Str(ka));
        }
        // A spread call (`f(...xs)`, `o.m(a, ...xs)`): sema built the arguments as one `any[]`,
        // whose elements move into the call; its buffer is freed after it.
        let spread = match args {
            [a] => {
                let at = self.sub(a.ty);
                matches!(self.cx.kind(at), TyKind::Array(_)).then_some(at)
            }
            _ => None,
        };
        let vals = self.consume_each(args);
        if self.dead() {
            let vt = self.cx.ty(ty);
            return self.zero_value(vt);
        }
        let text = match &text.kind {
            hir::ExprKind::Lit(hir::Lit::Str(s)) => s.clone(),
            _ => "the value".to_string(),
        };
        let avt = self.cx.ty(ty);
        let (argv, argc) = match spread {
            Some(at) => {
                let v = vals
                    .into_iter()
                    .next()
                    .expect("ICE: spread call without its array");
                let vt = self.cx.ty(at);
                let held = Place::local(self.copy_to_temp(v, vt));
                let arr = self.content(&held, at);
                let argv = Operand::Copy(proj(&arr, Proj::Field(0)));
                let argc = Rvalue::Use(Operand::Copy(proj(&arr, Proj::Field(1))));
                let argc = self.rvalue_temp(Ty::U64, argc);
                // The call owns the elements: the array keeps none of them, and its buffer is
                // freed after the call, also when it throws.
                self.assign(proj(&arr, Proj::Field(1)), Rvalue::Use(cint(0, Ty::U64)));
                self.own_place(held, at);
                (argv, argc)
            }
            None if vals.is_empty() => (cint(0, Ty::Ptr), cint(0, Ty::U64)),
            None => {
                let tvt = self.cx.any_args_ty(vals.len());
                let buf = Place::local(self.temp(tvt));
                for (k, v) in vals.into_iter().enumerate() {
                    self.assign(proj(&buf, Proj::Field(k as u32)), Rvalue::Use(v));
                }
                (self.addr(buf), cint(args.len() as i128, Ty::U64))
            }
        };
        let out = self.temp(avt);
        let awaits = match awaited {
            true => Awaits::Yes,
            false => Awaits::No,
        };
        let call = (argv, argc, out);
        let st = self.any_call_status((key, ka.as_ref(), this), (data, desc), call, awaits);
        self.class_call_check(&st, Place::local(out), ty);
        let what = "TypeError: calling '";
        let tail = "' through `any` is not supported for this value yet (#924)";
        let threw = Some((&Place::local(out), true));
        match &ka {
            Some(k) => self.any_status_check(st, (what, Some(k), tail), Some((&text, true)), threw),
            None => self.any_status_check(
                st,
                (
                    "TypeError: calling this function through `any` is not supported yet (#924)",
                    None,
                    "",
                ),
                Some((&text, true)),
                threw,
            ),
        }
        self.own_value(Operand::Copy(Place::local(out)), ty)
    }
}
