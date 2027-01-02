//! Built-in methods of strings, arrays, numbers and booleans called through `any` (#924): the
//! `AnyCall` slot of such a type (any_glue.rs) compares the key with the names of std's methods
//! for its kind, the hook table's rows of its receiver (velt_common `std_hooks::any_methods`:
//! std/lang/hooks/any_methods.velt's `anyStr_<name>(s, args)`, `anyArr_<name><T>(a, args)`
//! instantiated at the element type, `anyNum_<name>(n, args)`, `anyBool_<name>(b, args)`), and
//! calls the one named, with the value borrowed and the arguments packed into an `any[]`; its
//! `any` result is the call's. A row's module loaded without its function is an internal error
//! (`std_defs.rs`); its module not loaded, the method is not in the program. Another JavaScript
//! built-in is a member not supported yet (`ST_UNSUPPORTED`, a `TypeError` naming #924), and any
//! other name is not a function (`ST_NOT_FN`: Node's `x.foo is not a function`). Only the names the
//! program calls through `any` are compared (`Boxing::any_call_keys`), so a program that calls
//! none of them has the slots it had before.

use velt_common::std_hooks::any_methods::{methods, record_key};
use velt_common::std_hooks::{Receiver, LATER_LISTS};
use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::any_member::{ST_NOT_FN, ST_OK, ST_UNSUPPORTED};
use super::any_ready::Ready;
use super::glue::Glue;
use super::FnLower;
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The receiver of std's methods for values of the concrete type `ty`, if it has built-in
    /// methods.
    pub(super) fn builtin_receiver(&self, ty: TyId) -> Option<Receiver> {
        match self.cx.kind(ty) {
            TyKind::Str => Some(Receiver::Str),
            // An array of nothing but `void` (an empty literal's type) has no element to hand out.
            TyKind::Array(e) if !matches!(self.cx.kind(e), TyKind::Unit | TyKind::Never) => {
                Some(Receiver::Arr)
            }
            TyKind::Int(_) | TyKind::Float(_) => Some(Receiver::Num),
            TyKind::Bool => Some(Receiver::Bool),
            // A function has none here yet: `call`, `apply`, `bind` and `toString` are not
            // supported, and any other name is not a function.
            TyKind::FnPtr { .. } | TyKind::Closure(_) => Some(Receiver::Fn),
            // A promise held as `any` (#924): `toString`; `then`, `catch` and `finally` come through
            // sema's own route (`any_promise_members.rs`).
            TyKind::Promise(..) => Some(Receiver::Promise),
            _ => None,
        }
    }

    /// std's methods of receiver `r` in the program, by name: the hook table's rows of `r`
    /// (velt_common `std_hooks::any_methods`) whose module the program loads. Those of an array that
    /// few programs call are there where the program asked for them (`LATER_LISTS`).
    fn builtin_methods(&self, r: Receiver) -> Vec<(&'static str, DefId)> {
        methods(r)
            .filter_map(|(name, h)| {
                let hook = match h.module_entry == LATER_LISTS {
                    true => self.cx.std_hook_live(h.qualified()),
                    false => self.cx.std_hook_if_loaded(h.qualified()),
                };
                Some((name, hook?))
            })
            .collect()
    }

    /// The `AnyCall` slot body of a value of the concrete type `ty` with built-in methods
    /// (module docs).
    pub(super) fn any_builtin_call(
        &mut self,
        r: Receiver,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        // They share the elements they read, which an `Atomic` can't be (#5986).
        let atomics = matches!(self.cx.kind(ty), TyKind::Array(e) if self.cx.is_atomic(e));
        let keys = &self.cx.boxing.any_call_keys;
        // As for a typed call, a byte array's own methods win over the generic ones.
        // Uint8Array is a class, so it never comes through this branch.
        let mut available = self.builtin_methods(r);
        let bytes = self.cx.types.is_byte_array(ty);
        if bytes {
            let own = self.builtin_methods(Receiver::Bytes);
            available.retain(|(n, _)| !own.iter().any(|(m, _)| n == m));
            available.extend(own);
        }
        let methods: Vec<(&str, DefId)> = available
            .into_iter()
            .filter(|_| !atomics)
            .filter(|(name, _)| keys.contains("") || keys.contains(*name))
            .collect();
        if keys.is_empty() {
            // No call through `any` names a member: the slot as before.
            self.any_drop_args(argv, 0, argc);
            return self.ret_status(ST_UNSUPPORTED);
        }
        // The JavaScript built-ins of this kind the program may call that are not here yet:
        // a `TypeError` naming #924; any other name is not a function, as in Node.
        let missing: Vec<&str> = js_methods(r)
            .iter()
            .chain(OBJECT_METHODS)
            .copied()
            .filter(|n| keys.contains("") || keys.contains(*n))
            .filter(|n| !methods.iter().any(|(m, _)| m == n))
            .collect();
        let outp = self.any_out(out);
        let targs = match self.cx.kind(ty) {
            TyKind::Array(e) => vec![e],
            // (Std's code names no error type of a promise where all have one.)
            TyKind::Promise(t, _) if self.cx.hir.types().one_error.is_some() => vec![t],
            TyKind::Promise(t, e) => vec![t, e],
            _ => vec![],
        };
        let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
        for &(name, def) in &methods {
            // Only the generic array methods take the element type.
            let targs = if bytes && self.cx.fn_def(def).generics == 0 {
                &[][..]
            } else {
                &targs[..]
            };
            if self.cx.fn_def(def).generics as usize != targs.len() {
                continue;
            }
            if r == Receiver::Arr && matches!(name, "push" | "unshift" | "splice") {
                self.cx.note_item_views(targs[0]);
            }
            let next = self.on_key(key, name);
            self.refuse_frozen_call(data, ty, name, (argv, argc), out);
            let this = match self.cx.kind(ty) {
                // A number held at another width (`size` read through `any`) is a `number`.
                TyKind::Int(_) | TyKind::Float(_) if ty != f64_ => {
                    let vp = self.any_value_place(data, ty);
                    match self.cx.kind(ty) {
                        TyKind::Float(_) => self.float_as_f64(Operand::Copy(vp), ty),
                        _ => {
                            let from = self.cx.ty(ty);
                            self.cast_to(Operand::Copy(vp), from, Ty::F64)
                        }
                    }
                }
                _ => self.builtin_this(data, ty, def),
            };
            if let (TyKind::Array(e), Some(from)) = (self.cx.kind(ty), new_elements(name)) {
                self.refuse_elements((argv, argc), from, e, out);
            }
            self.call_builtin(def, targs, this, (argv, argc), &outp, None);
            self.switch_to(next);
        }
        // `Object.prototype`'s, of an array, a string, a function and the rest too.
        let function = matches!(self.cx.kind(ty), TyKind::FnPtr { .. } | TyKind::Closure(_));
        let protos: Vec<&str> = (self.record_protos().into_iter())
            .filter(|n| !methods.iter().any(|(m, _)| m == n))
            .filter(|n| *n != "toString")
            // Functions of one shape share a table, so this one can't be put into an `any` again here.
            .filter(|n| *n != "valueOf" || !function)
            .collect();
        for name in protos {
            let next = self.on_key(key, name);
            if !self.object_proto_call(name, (data, argv, argc), &outp, ty) {
                self.any_drop_args(argv, 0, argc);
                self.ret_status(ST_UNSUPPORTED);
            }
            self.switch_to(next);
        }
        if !missing.is_empty() {
            let next = self.on_keys(key, missing);
            self.any_drop_args(argv, 0, argc);
            self.ret_status(ST_UNSUPPORTED);
            self.switch_to(next);
        }
        self.any_drop_args(argv, 0, argc);
        self.ret_status(ST_NOT_FN);
    }
}

/// The first argument of the array method `name` that is a new element, for the methods that
/// convert theirs to the array's element type.
fn new_elements(name: &str) -> Option<u64> {
    match name {
        "push" | "unshift" => Some(0),
        "splice" => Some(2),
        _ => None,
    }
}

impl FnLower<'_, '_> {
    /// In a program that takes refused writes (#6622): the arguments of `argv` past the first `from`,
    /// new elements of an array of `elem`, converted before std's method runs
    /// (`Glue::AnyElements`); one that doesn't convert leaves the slot as `ST_REFUSED`. One value of
    /// the element's own type, what a loop pushes, costs a comparison here.
    fn refuse_elements(
        &mut self,
        (argv, argc): (vir::Local, vir::Local),
        from: u64,
        elem: TyId,
        out: vir::Local,
    ) {
        let converts = self.cx.any_unboxable(elem) && self.cx.any_boxable(elem);
        if !self.cx.hir.refusals_caught() || self.cx.is_dynamic(elem) || !converts {
            return;
        }
        let [n, args, outp] = [argc, argv, out].map(|l| Operand::Copy(Place::local(l)));
        let first = super::cint(from as i128, Ty::U64);
        let (look, call, done) = (self.new_block(), self.new_block(), self.new_block());
        if from == 0 && self.has_own_descriptor(elem) {
            let one = Rvalue::Binary(BinOp::Eq, n.clone(), super::cint(1, Ty::U64));
            let one = self.rvalue_temp(Ty::Bool, one);
            self.branch(one, look, call);
            self.switch_to(look);
            let any = self.cx.any_ty();
            let ap = self.any_arg_place(argv, super::cint(0, Ty::U64));
            let own = self.any_holds_own(&ap, any, elem);
            self.branch(own, done, call);
        } else {
            self.goto(look);
            self.switch_to(look);
            let more = Rvalue::Binary(BinOp::Gt, n.clone(), first.clone());
            let more = self.rvalue_temp(Ty::Bool, more);
            self.branch(more, call, done);
        }
        self.switch_to(call);
        let st = self.call_glue(Glue::AnyElements, elem, vec![args, n, first, outp]);
        let ok = Rvalue::Binary(BinOp::Eq, st.clone(), super::cint(ST_OK, Ty::U8));
        let ok = self.rvalue_temp(Ty::Bool, ok);
        let refused = self.new_block();
        self.branch(ok, done, refused);
        self.switch_to(refused);
        self.terminate(vir::Terminator::Return(st));
        self.switch_to(done);
    }

    /// Has a value of type `t` held as `any` a descriptor of its own, which `any_holds_own` compares?
    fn has_own_descriptor(&mut self, t: TyId) -> bool {
        !matches!(self.cx.kind(t), TyKind::Option(..) | TyKind::Literal(_))
            && !self.cx.is_union(t)
            && self.any_unboxes_enum(t).is_none()
    }

    /// `Glue::AnyElements` of `elem` (`refuse_elements`): each argument of `argv` from `from` on
    /// converted in its place, so std's method finds a value of the element's own type. `ST_REFUSED`
    /// for one that doesn't convert: the arguments dropped, the message in the `any` at `out`.
    pub(super) fn any_elements_body(
        &mut self,
        [argv, argc, from, out]: [vir::Local; 4],
        elem: TyId,
    ) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let own = self.has_own_descriptor(elem);
        let outp = self.any_out(out);
        self.push_scope(super::ScopeKind::Block);
        self.refusing_args((argv, argc), &outp, |lw| {
            let k = lw.temp(Ty::U64);
            let start = Rvalue::Use(Operand::Copy(Place::local(from)));
            lw.assign(Place::local(k), start);
            lw.count_loop(k, Operand::Copy(Place::local(argc)), |lw, k| {
                let ap = lw.any_arg_place(argv, k);
                let done = lw.new_block();
                if own {
                    let is = lw.any_holds_own(&ap, any, elem);
                    let other = lw.new_block();
                    lw.branch(is, done, other);
                    lw.switch_to(other);
                }
                let held = Place::local(lw.copy_to_temp(Operand::Copy(ap.clone()), avt));
                // Every argument is still the call's to drop: this one is `undefined` meanwhile.
                lw.any_nothing_into(hir::Nothing::Undefined, &ap);
                lw.converting_arg(super::cint(0, Ty::U64), |_| ());
                let v = lw.any_unbox_written(&held, elem);
                lw.any_into(v, elem, any, &ap);
                lw.goto(done);
                lw.switch_to(done);
            });
        });
        self.ret_status(ST_OK);
        self.scopes.pop();
    }

    /// The `AnyCall` slot body of a `Record<string, V>`: std's methods of a record, the hook
    /// table's `Receiver::Rec` rows (std/lang/record/reflect.velt's `anyRec_<name>`), each called
    /// for the key of std's symbol `record<Name>` (std/lang/hooks/keys.velt: `r[RECORD_SYM_GET](s)`,
    /// which no program's key reaches; `record_key`), given the record and the arguments; any
    /// other name is not supported yet, as before.
    pub(super) fn any_record_call(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let keys = &self.cx.boxing.any_call_keys;
        let methods: Vec<(String, DefId)> = self
            .builtin_methods(Receiver::Rec)
            .into_iter()
            .map(|(name, d)| (record_key(name), d))
            .filter(|(key, _)| keys.contains(key))
            .collect();
        let Some((k, v)) = self.prelude_record(ty) else {
            crate::lower::ice("a record");
        };
        if !matches!(self.cx.kind(k), TyKind::Str) {
            self.any_drop_args(argv, 0, argc);
            return self.ret_status(ST_UNSUPPORTED);
        }
        let outp = self.any_out(out);
        for (name, def) in methods {
            if self.cx.fn_def(def).generics != 1 {
                continue;
            }
            let next = self.on_key(key, &name);
            let this = self.any_this(data, ty);
            self.call_builtin(def, &[v], this, (argv, argc), &outp, None);
            self.switch_to(next);
        }
        self.any_record_value_call((data, key, argv, argc, out), ty);
    }

    /// `this` for the standard library's method `def` on the value of type `ty` that `data`
    /// holds: a share when the method keeps it (passes it on as an `any`), else borrowed.
    fn builtin_this(&mut self, data: vir::Local, ty: TyId, def: DefId) -> Operand {
        // (`invoke_ready` shares the object itself where the parameter's type is a class.)
        let this = &self.cx.fn_def(def).params[0];
        if this.mode != PassMode::Owned || self.cx.is_class(this.ty) {
            return self.any_this(data, ty);
        }
        let vp = self.any_value_place(data, ty);
        let v = self.share_value(Operand::Copy(vp), ty);
        let vt = self.cx.ty(ty);
        let p = Place::local(self.copy_to_temp(v, vt));
        self.take_temp(&p);
        match vt {
            Ty::Agg(_) => self.addr(p),
            _ => Operand::Copy(p),
        }
    }

    /// Call `def(this, args)`, the arguments packed into an `any[]`; its `any` result is the
    /// call's (`ST_OK`). A `def` with a third parameter takes the receiver as an `any` of its
    /// own type `whole` (a user class extending `Map`, with its own members), held at `data`.
    pub(super) fn call_builtin(
        &mut self,
        def: DefId,
        targs: &[TyId],
        this: Operand,
        (argv, argc): (vir::Local, vir::Local),
        outp: &Place,
        whole: Option<(vir::Local, TyId)>,
    ) {
        self.invoke_builtin(def, targs, this, (argv, argc), outp, whole);
        self.ret_status(ST_OK);
    }

    /// [`Self::call_builtin`], going on after the call.
    pub(super) fn invoke_builtin(
        &mut self,
        def: DefId,
        targs: &[TyId],
        this: Operand,
        (argv, argc): (vir::Local, vir::Local),
        outp: &Place,
        whole: Option<(vir::Local, TyId)>,
    ) {
        let any = self.cx.any_ty();
        let rest = self.cx.intern(TyKind::Array(any));
        let mut args = vec![self.any_rest_arg(argv, argc, 0, rest)];
        if let (Some((data, ty)), 3) = (whole, self.cx.fn_def(def).params.len()) {
            let vp = self.any_value_place(data, ty);
            let v = self.share_value(Operand::Copy(vp), ty);
            let avt = self.cx.ty(any);
            let slot = Place::local(self.temp(avt));
            self.any_box_with(v, ty, &slot, false);
            args.push((slot, any));
        }
        let r = Ready {
            def,
            targs: targs.to_vec(),
            ret: any,
            throws: self.cx.fn_throws(def, targs),
        };
        // A callback's error (`ANY_CALL_MODULES`) is the slot's, as a method's of the program.
        match self.slot_catches(r.throws) {
            Some(e) => {
                let v = self.call_catching(e, outp, vec![], |s| s.invoke_ready(&r, this, args));
                self.any_box_result(v, &r, outp);
            }
            None => self.any_invoke(&r, this, args, outp),
        }
    }

    /// The methods of a standard library class `d` (a `Map` or `Set`, type `ty`) that glue
    /// cannot call as declared (`forEach`, whose callback has a `throws` type parameter): the
    /// hook table's rows of the class's receiver (`any<Class>_<name>` taking the value and an
    /// `any[]`), instantiated at the class's type arguments, for the names the program calls
    /// through `any`. Continues in the block for other names.
    pub(super) fn any_class_call(
        &mut self,
        (data, key, argv, argc): (vir::Local, vir::Local, vir::Local, vir::Local),
        (ty, d): (TyId, DefId),
        outp: &Place,
    ) {
        if self.cx.boxing.any_call_keys.is_empty() {
            return;
        }
        // A user class extending `Map` or `Set` (`class MyMap extends Map<string, number>`):
        // the standard class it extends, at the type arguments it gives it.
        let (mut base, mut bd) = (ty, d);
        let class = loop {
            let (name, b) = match self.cx.hir.def(bd) {
                hir::Def::Adt(a) => (a.name.clone(), a.base),
                _ => return,
            };
            if name.starts_with(velt_common::std_modules::CANONICAL_PREFIX) {
                match name.rsplit_once("::") {
                    Some((_, class)) => break class.to_string(),
                    None => return,
                }
            }
            let (Some(b), Some((_, args))) = (b, self.plain_adt(base)) else {
                return;
            };
            base = self.cx.subst(b, &args);
            let Some((next, _)) = self.plain_adt(base) else {
                return;
            };
            bd = next;
        };
        let Some(r) = Receiver::of_class(&class) else {
            return;
        };
        let keys = &self.cx.boxing.any_call_keys;
        let methods: Vec<(&str, DefId)> = (self.builtin_methods(r).into_iter())
            .filter(|(name, _)| keys.contains("") || keys.contains(*name))
            .collect();
        let Some((_, targs)) = self.plain_adt(base) else {
            return;
        };
        for (name, def) in methods {
            if self.cx.fn_def(def).generics as usize != targs.len() {
                continue;
            }
            let next = self.on_key(key, name);
            let this = self.builtin_this(data, ty, def);
            self.call_builtin(def, &targs, this, (argv, argc), outp, Some((data, ty)));
            self.switch_to(next);
        }
    }
}

/// The methods of JavaScript's `String`, `Array`, `Number`, `Boolean` and `Function`
/// prototypes.
fn js_methods(r: Receiver) -> &'static [&'static str] {
    match r {
        Receiver::Str => &[
            "at",
            "charAt",
            "charCodeAt",
            "codePointAt",
            "concat",
            "endsWith",
            "includes",
            "indexOf",
            "isWellFormed",
            "lastIndexOf",
            "localeCompare",
            "match",
            "matchAll",
            "normalize",
            "padEnd",
            "padStart",
            "repeat",
            "replace",
            "replaceAll",
            "search",
            "slice",
            "split",
            "startsWith",
            "substr",
            "substring",
            "toLocaleLowerCase",
            "toLocaleUpperCase",
            "toLowerCase",
            "toString",
            "toUpperCase",
            "toWellFormed",
            "trim",
            "trimEnd",
            "trimLeft",
            "trimRight",
            "trimStart",
            "valueOf",
        ],
        Receiver::Arr => &[
            "at",
            "concat",
            "copyWithin",
            "entries",
            "every",
            "fill",
            "filter",
            "find",
            "findIndex",
            "findLast",
            "findLastIndex",
            "flat",
            "flatMap",
            "forEach",
            "includes",
            "indexOf",
            "join",
            "keys",
            "lastIndexOf",
            "map",
            "pop",
            "push",
            "reduce",
            "reduceRight",
            "reverse",
            "shift",
            "slice",
            "some",
            "sort",
            "splice",
            "toReversed",
            "toSorted",
            "toSpliced",
            "toString",
            "unshift",
            "values",
            "with",
        ],
        Receiver::Num => &[
            "toExponential",
            "toFixed",
            "toPrecision",
            "toString",
            "valueOf",
        ],
        Receiver::Fn => &["apply", "bind", "call", "toString", "valueOf"],
        Receiver::Promise => &["catch", "finally", "then", "toString", "valueOf"],
        _ => &["toString", "valueOf"],
    }
}

/// The methods every value has from `Object.prototype`.
const OBJECT_METHODS: &[&str] = &[
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
];
