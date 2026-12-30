//! Test-only helpers to hand-construct HIR the way sema will produce it.

use velt_common::Span;
use velt_sema::hir::*;

pub(super) const SP: Span = Span::DUMMY;

/// Pre-interned common types.
#[derive(Clone, Copy)]
pub(super) struct T {
    pub i32: TyId,
    pub i64: TyId,
    pub u8: TyId,
    pub usize: TyId,
    pub f64: TyId,
    pub bool: TyId,
    pub str: TyId,
    pub unit: TyId,
    pub never: TyId,
}

pub(super) struct PB {
    pub types: TyTable,
    pub defs: Vec<Option<Def>>,
    pub t: T,
    pub entry: Option<DefId>,
    pub impls: Vec<ImplDef>,
}

impl PB {
    pub fn new() -> Self {
        let mut types = TyTable::new();
        let t = T {
            i32: types.intern(TyKind::Int(IntTy::I32)),
            i64: types.intern(TyKind::Int(IntTy::I64)),
            u8: types.intern(TyKind::Int(IntTy::U8)),
            usize: types.intern(TyKind::Int(IntTy::USize)),
            f64: types.intern(TyKind::Float(FloatTy::F64)),
            bool: types.intern(TyKind::Bool),
            str: types.intern(TyKind::Str),
            unit: types.intern(TyKind::Unit),
            never: types.intern(TyKind::Never),
        };
        PB {
            types,
            defs: vec![],
            t,
            entry: None,
            impls: vec![],
        }
    }

    /// Reserve a DefId (for forward references / recursion).
    pub fn declare(&mut self) -> DefId {
        self.defs.push(None);
        DefId(self.defs.len() as u32 - 1)
    }

    pub fn define(&mut self, id: DefId, f: FnDef) {
        self.defs[id.0 as usize] = Some(Def::Fn(f));
    }

    pub fn add_fn(&mut self, f: FnDef) -> DefId {
        let id = self.declare();
        self.define(id, f);
        id
    }

    pub fn add_main(&mut self, f: FnDef) -> DefId {
        let id = self.add_fn(f);
        self.entry = Some(id);
        id
    }

    /// `console.log`'s number writers (velt_common `std_hooks.rs` `int_write`, `uint_write`,
    /// `number_write`), which a hand-built program has no std for: each forwards to an extern the
    /// interpreter prints with (`velt_test_write_i64`, `_u64`, `_f64`), so these tests keep printing
    /// numbers (#2197), and its mark of a stdout write, which does nothing here. Tests of the hooks
    /// themselves load the real std (std_src.rs).
    fn console_writers(&mut self) {
        let u8 = self.types.intern(TyKind::Int(IntTy::U8));
        let u32 = self.types.intern(TyKind::Int(IntTy::U32));
        let u64 = self.types.intern(TyKind::Int(IntTy::U64));
        let writers = [
            (
                velt_common::std_hook!(int_write),
                self.t.i64,
                "velt_test_write_i64",
            ),
            (
                velt_common::std_hook!(uint_write),
                u64,
                "velt_test_write_u64",
            ),
            (
                velt_common::std_hook!(number_write),
                self.t.f64,
                "velt_test_write_f64",
            ),
        ];
        for (hook, ty, symbol) in writers {
            let ext = self.declare();
            self.defs[ext.0 as usize] = Some(Def::ExternFn(ExternFnDef {
                name: symbol.into(),
                symbol: symbol.into(),
                params: vec![u32, ty, u8],
                ret: self.t.unit,
                is_async: false,
                host: None,
                c: None,
                is_decorator: false,
                span: SP,
            }));
            let mut f = FB::new(hook, self.t.unit);
            let stream = f.param("stream", u32, PassMode::Copy);
            let v = f.param("v", ty, PassMode::Copy);
            let end = f.param("end", u8, PassMode::Copy);
            let body = vec![se(call(
                ext,
                vec![f.cp(stream), f.cp(v), f.cp(end)],
                self.t.unit,
            ))];
            self.add_fn(f.build(body));
        }
        // `console.log`'s mark of a stdout write (`stdout_written`): nothing to mark here.
        let f = FB::new(velt_common::std_hook!(stdout_written), self.t.unit);
        self.add_fn(f.build(vec![]));
        self.stream_writers(u32, u8);
    }

    /// The writers of strings, bools and bytes (std/lang/hooks/stdout.velt `writeStr`,
    /// `writeBool`, `writeByte`), each forwarding to an extern the interpreter prints with
    /// (`velt_test_write_str`, `_bool`, `_byte`), and the start's and the exits' hooks
    /// (`processStart`, `initOutput`, `flushForExit`), which have nothing to do here: the
    /// interpreter's output is never buffered.
    fn stream_writers(&mut self, u32: TyId, u8: TyId) {
        let writers = [
            (
                velt_common::std_hook!(write_str),
                self.t.str,
                PassMode::Borrow,
                "velt_test_write_str",
            ),
            (
                velt_common::std_hook!(write_bool),
                self.t.bool,
                PassMode::Copy,
                "velt_test_write_bool",
            ),
            (
                velt_common::std_hook!(write_byte),
                u8,
                PassMode::Copy,
                "velt_test_write_byte",
            ),
        ];
        for (hook, ty, mode, symbol) in writers {
            let ext = self.declare();
            self.defs[ext.0 as usize] = Some(Def::ExternFn(ExternFnDef {
                name: symbol.into(),
                symbol: symbol.into(),
                params: vec![u32, ty],
                ret: self.t.unit,
                is_async: false,
                host: None,
                c: None,
                is_decorator: false,
                span: SP,
            }));
            let mut f = FB::new(hook, self.t.unit);
            let stream = f.param("stream", u32, PassMode::Copy);
            let v = f.param("v", ty, mode);
            let arg = match mode {
                PassMode::Borrow => f.bw(v),
                _ => f.cp(v),
            };
            let body = vec![se(call(ext, vec![f.cp(stream), arg], self.t.unit))];
            self.add_fn(f.build(body));
        }
        // The end of a panic (std/lang/hooks/panic.velt `panicExit`), forwarding its message to
        // an extern the interpreter reports as a panic (`velt_test_panic`).
        let ext = self.declare();
        self.defs[ext.0 as usize] = Some(Def::ExternFn(ExternFnDef {
            name: "velt_test_panic".into(),
            symbol: "velt_test_panic".into(),
            params: vec![self.t.str],
            ret: self.t.never,
            is_async: false,
            host: None,
            c: None,
            is_decorator: false,
            span: SP,
        }));
        let mut f = FB::new(velt_common::std_hook!(panic_exit), self.t.never);
        let msg = f.param("msg", self.t.str, PassMode::Borrow);
        f.param("flush", self.t.bool, PassMode::Copy);
        let body = vec![se(call(ext, vec![f.bw(msg)], self.t.never))];
        self.add_fn(f.build(body));
        // The end of the process (std/lang/hooks/exit.velt `endProcess`), forwarding its code to
        // the C library's `exit`, which the interpreter ends the program with.
        let ext = self.declare();
        self.defs[ext.0 as usize] = Some(Def::ExternFn(ExternFnDef {
            name: "exit".into(),
            symbol: "exit".into(),
            params: vec![self.t.i32],
            ret: self.t.never,
            is_async: false,
            host: None,
            c: None,
            is_decorator: false,
            span: SP,
        }));
        let mut f = FB::new(velt_common::std_hook!(process_exit), self.t.never);
        let code = f.param("code", self.t.i32, PassMode::Copy);
        let body = vec![se(call(ext, vec![f.cp(code)], self.t.never))];
        self.add_fn(f.build(body));
        for hook in [
            velt_common::std_hook!(process_start),
            velt_common::std_hook!(flush_for_exit),
            velt_common::std_hook!(init_output),
            velt_common::std_hook!(flush_at_exit),
        ] {
            let f = FB::new(hook, self.t.unit);
            self.add_fn(f.build(vec![]));
        }
    }

    /// The float hooks of templates, `String()` and formatting glue (velt_common `std_hooks.rs`
    /// `number_text`, `number_push`, `number_inspect_push`), which a hand-built program has no std
    /// for: each forwards to an extern the interpreter formats with (`velt_test_str_from_f64`,
    /// `velt_test_strbuf_push_f64`, `velt_test_strbuf_push_inspect_f64`), so these tests keep
    /// printing floats (#2196); and the quoting of strings and keys in containers the same way.
    /// Tests of the hooks themselves are goldens.
    fn float_hooks(&mut self) {
        let t = self.t;
        let extern_fn = |pb: &mut Self, symbol: &str, params: Vec<TyId>, ret: TyId| {
            let ext = pb.declare();
            pb.defs[ext.0 as usize] = Some(Def::ExternFn(ExternFnDef {
                name: symbol.into(),
                symbol: symbol.into(),
                params,
                ret,
                is_async: false,
                host: None,
                c: None,
                is_decorator: false,
                span: SP,
            }));
            ext
        };
        let text = extern_fn(self, "velt_test_str_from_f64", vec![t.f64], t.str);
        let mut f = FB::new(velt_common::std_hook!(number_text), t.str);
        let x = f.param("x", t.f64, PassMode::Copy);
        let body = vec![ret(Some(call(text, vec![f.cp(x)], t.str)))];
        self.add_fn(f.build(body));
        for (hook, symbol) in [
            (
                velt_common::std_hook!(number_push),
                "velt_test_strbuf_push_f64",
            ),
            (
                velt_common::std_hook!(number_inspect_push),
                "velt_test_strbuf_push_inspect_f64",
            ),
        ] {
            let ext = extern_fn(self, symbol, vec![t.str, t.f64], t.unit);
            let mut f = FB::new(hook, t.unit);
            let buf = f.param("buf", t.str, PassMode::BorrowMut);
            let x = f.param("x", t.f64, PassMode::Copy);
            let body = vec![se(call(ext, vec![f.bm(buf), f.cp(x)], t.unit))];
            self.add_fn(f.build(body));
        }
        // A string and an object key inside a container (std/lang/hooks/inspect.velt
        // `inspectStr`, `inspectKey`), quoted by the interpreter as lowering quotes a literal.
        for (hook, symbol) in [
            (
                velt_common::std_hook!(inspect_str),
                "velt_test_strbuf_push_inspect_str",
            ),
            (
                velt_common::std_hook!(inspect_key),
                "velt_test_strbuf_push_inspect_key",
            ),
        ] {
            let ext = extern_fn(self, symbol, vec![t.str, t.str], t.unit);
            let mut f = FB::new(hook, t.unit);
            let buf = f.param("buf", t.str, PassMode::BorrowMut);
            let s = f.param("s", t.str, PassMode::Borrow);
            let body = vec![se(call(ext, vec![f.bm(buf), f.bw(s)], t.unit))];
            self.add_fn(f.build(body));
        }
    }

    /// Where an error was thrown and the uncaught report (velt_common `std_hooks.rs`
    /// `set_thrown_at`, `fill_thrown_at`, `thrown_at`, `uncaught_report`), which a hand-built
    /// program has no std for: the slot forwards to externs the interpreter keeps it with
    /// (`velt_test_set_thrown_at`, `velt_test_thrown_at`); the report has nothing to wait for
    /// on one thread. Tests of the hooks themselves are goldens (lang/uncaught_*).
    fn uncaught_hooks(&mut self) {
        let t = self.t;
        let u8 = self.types.intern(TyKind::Int(IntTy::U8));
        let ptr = self.types.intern(TyKind::Ptr(u8));
        let extern_fn = |pb: &mut Self, symbol: &str, params: Vec<TyId>, ret: TyId| {
            let ext = pb.declare();
            pb.defs[ext.0 as usize] = Some(Def::ExternFn(ExternFnDef {
                name: symbol.into(),
                symbol: symbol.into(),
                params,
                ret,
                is_async: false,
                host: None,
                c: None,
                is_decorator: false,
                span: SP,
            }));
            ext
        };
        let set = extern_fn(self, "velt_test_set_thrown_at", vec![ptr], t.unit);
        let mut f = FB::new(velt_common::std_hook!(set_thrown_at), t.unit);
        let loc = f.param("loc", ptr, PassMode::Copy);
        let body = vec![se(call(set, vec![f.cp(loc)], t.unit))];
        self.add_fn(f.build(body));
        let fill = extern_fn(self, "velt_test_fill_thrown_at", vec![ptr], t.unit);
        let mut f = FB::new(velt_common::std_hook!(fill_thrown_at), t.unit);
        let loc = f.param("loc", ptr, PassMode::Copy);
        let body = vec![se(call(fill, vec![f.cp(loc)], t.unit))];
        self.add_fn(f.build(body));
        let get = extern_fn(self, "velt_test_thrown_at", vec![], ptr);
        let f = FB::new(velt_common::std_hook!(thrown_at), ptr);
        let body = vec![ret(Some(call(get, vec![], ptr)))];
        self.add_fn(f.build(body));
        let f = FB::new(velt_common::std_hook!(uncaught_report), t.unit);
        self.add_fn(f.build(vec![]));
        let u32 = self.types.intern(TyKind::Int(IntTy::U32));
        let write = extern_fn(self, "velt_test_write_str", vec![u32, t.str], t.unit);
        let reports = [
            velt_common::std_hook!(uncaught_write),
            velt_common::std_hook!(uncaught_fault),
        ];
        for hook in reports {
            let mut f = FB::new(hook, t.unit);
            let text = f.param("text", t.str, PassMode::Borrow);
            let stream = int(2, u32);
            let body = vec![se(call(write, vec![stream, f.bw(text)], t.unit))];
            self.add_fn(f.build(body));
        }
    }

    /// A string's `==`, key hash and order and a boolean's text (velt_common `std_hooks.rs`
    /// `str_equals`, `str_hash`, `str_compare`, `bool_text`), which a hand-built program has no
    /// std for: each forwards to an extern the interpreter compares, hashes or writes the bytes
    /// with (`velt_test_str_eq`, `velt_test_str_hash`, `velt_test_str_cmp`,
    /// `velt_test_str_from_bool`). Tests of the hooks
    /// themselves load the real std (std/lang/hooks/str_key.test.velt, str_order.test.velt).
    fn str_key_hooks(&mut self) {
        let t = self.t;
        let u64 = self.types.intern(TyKind::Int(IntTy::U64));
        let extern_fn = |pb: &mut Self, symbol: &str, params: Vec<TyId>, ret: TyId| {
            let ext = pb.declare();
            pb.defs[ext.0 as usize] = Some(Def::ExternFn(ExternFnDef {
                name: symbol.into(),
                symbol: symbol.into(),
                params,
                ret,
                is_async: false,
                host: None,
                c: None,
                is_decorator: false,
                span: SP,
            }));
            ext
        };
        let eq = extern_fn(self, "velt_test_str_eq", vec![t.str, t.str], t.bool);
        let mut f = FB::new(velt_common::std_hook!(str_equals), t.bool);
        let a = f.param("a", t.str, PassMode::Borrow);
        let b = f.param("b", t.str, PassMode::Borrow);
        let body = vec![ret(Some(call(eq, vec![f.bw(a), f.bw(b)], t.bool)))];
        self.add_fn(f.build(body));
        let hash = extern_fn(self, "velt_test_str_hash", vec![t.str], u64);
        let mut f = FB::new(velt_common::std_hook!(str_hash), u64);
        let s = f.param("s", t.str, PassMode::Borrow);
        let body = vec![ret(Some(call(hash, vec![f.bw(s)], u64)))];
        self.add_fn(f.build(body));
        let i32 = self.types.intern(TyKind::Int(IntTy::I32));
        let cmp = extern_fn(self, "velt_test_str_cmp", vec![t.str, t.str], i32);
        let mut f = FB::new(velt_common::std_hook!(str_compare), i32);
        let a = f.param("a", t.str, PassMode::Borrow);
        let b = f.param("b", t.str, PassMode::Borrow);
        let body = vec![ret(Some(call(cmp, vec![f.bw(a), f.bw(b)], i32)))];
        self.add_fn(f.build(body));
        // A boolean's text (`bool_text`, std/lang/hooks/string.velt).
        let text = extern_fn(self, "velt_test_str_from_bool", vec![t.bool], t.str);
        let mut f = FB::new(velt_common::std_hook!(bool_text), t.str);
        let b = f.param("b", t.bool, PassMode::Copy);
        let body = vec![ret(Some(call(text, vec![f.cp(b)], t.str)))];
        self.add_fn(f.build(body));
    }

    /// A string's copy, drop, append and concatenation, and the builder's hooks
    /// (std/lang/hooks/str_core.velt), as a build that links their prebuilt object declares them
    /// (velt_sema `hook_stubs::declared`): externs named by their prebuilt symbols, which the
    /// interpreter runs.
    fn str_core_hooks(&mut self) {
        let t = self.t;
        let u64 = self.types.intern(TyKind::Int(IntTy::U64));
        let hooks = [
            ("str_clone", vec![t.str], t.str),
            ("str_drop", vec![t.str], t.unit),
            ("str_append", vec![t.str, t.str], t.unit),
            ("str_concat", vec![t.str, t.str], t.str),
            ("strbuf_new", vec![u64], t.str),
            ("strbuf_adopt", vec![t.str, t.str, u64, t.str], t.bool),
            ("strbuf_finish", vec![t.str], t.str),
            ("str_push_text", vec![t.str, u64, u64], t.unit),
            ("str_push_words", vec![t.str, u64, u64, u64, u64], t.unit),
            ("str_push_byte", vec![t.str, t.u8], t.unit),
        ];
        for (name, params, ret) in hooks {
            let hook = (velt_common::std_hooks::HOOKS.iter()).find(|h| h.name == name);
            let symbol = velt_common::std_hooks::prebuilt::symbol(hook.expect("str_core hook"));
            let ext = self.declare();
            self.defs[ext.0 as usize] = Some(Def::ExternFn(ExternFnDef {
                name: symbol.clone(),
                symbol,
                params,
                ret,
                is_async: false,
                host: None,
                c: None,
                is_decorator: false,
                span: SP,
            }));
        }
    }

    /// The cycle hooks of what `console.log` prints (std/lang/hooks/inspect_cycles.velt), which a
    /// hand-built program has no std for: the programs here print no cyclic graph and no
    /// container of more than 100 entries, and none at `%o`'s depth, so every object is printed (`inspectEnter` is true,
    /// `inspectCircular` false) and the rest write nothing. Tests of the hooks themselves are
    /// goldens (lang/inspect_cycles_std).
    fn inspect_hooks(&mut self) {
        let u64 = self.types.intern(TyKind::Int(IntTy::U64));
        let t = self.t;
        let hooks = [
            (velt_common::std_hook!(inspect_enter), true, Some(true)),
            (velt_common::std_hook!(inspect_circular), true, Some(false)),
            (velt_common::std_hook!(inspect_leave), false, None),
            (velt_common::std_hook!(inspect_more), true, None),
            (velt_common::std_hook!(inspect_length), true, None),
        ];
        for (hook, with_id, result) in hooks {
            let rty = if result.is_some() { t.bool } else { t.unit };
            let mut f = FB::new(hook, rty);
            f.param("buf", t.str, PassMode::BorrowMut);
            if with_id {
                f.param("id", u64, PassMode::Copy);
            }
            let body = result.map(|b| vec![ret(Some(boolean(b, t)))]);
            self.add_fn(f.build(body.unwrap_or_default()));
        }
        // Around a custom inspect: nothing to save.
        let save = FB::new(velt_common::std_hook!(inspect_save), u64);
        self.add_fn(save.build(vec![ret(Some(int(0, u64)))]));
        let mut restore = FB::new(velt_common::std_hook!(inspect_restore), t.unit);
        restore.param("s", u64, PassMode::Copy);
        self.add_fn(restore.build(vec![]));
    }

    /// The `fallback` hooks of the modules the hooks above come from that they leave out, as
    /// definitions sema left unchecked (`Program::unchecked`): lowering finds every hook of a
    /// module the program has (lower/std_defs.rs) and writes its own glue for an unchecked one,
    /// as for a program whose live types don't need them.
    fn unchecked_fallbacks(&mut self) -> Vec<DefId> {
        let defined: Vec<String> = (self.defs.iter().flatten())
            .filter_map(|d| match d {
                Def::Fn(f) => Some(f.name.clone()),
                _ => None,
            })
            .collect();
        let module = |name: &str| name.split_once("::").map(|(m, _)| m.to_string());
        let modules: Vec<String> = defined.iter().filter_map(|n| module(n)).collect();
        let mut out = vec![];
        for h in velt_common::std_hooks::HOOKS.iter().filter(|h| h.fallback) {
            let name = h.qualified();
            let has = |all: &[String], n: &str| all.iter().any(|x| x == n);
            if has(&modules, h.module()) && !has(&defined, name) {
                out.push(self.add_fn(FB::new(name, self.t.unit).build(vec![])));
            }
        }
        out
    }

    pub fn finish(mut self) -> Program {
        self.console_writers();
        self.float_hooks();
        self.inspect_hooks();
        self.str_key_hooks();
        self.str_core_hooks();
        self.uncaught_hooks();
        let unchecked = self.unchecked_fallbacks();
        // Sema demands the writers of a program that prints a number; a hand-built program says
        // so here, for the hooks it defines above.
        let mut hooks_demanded = velt_common::std_hooks::HookSet::default();
        for i in [
            velt_common::std_hooks::hook_index::int_write,
            velt_common::std_hooks::hook_index::uint_write,
            velt_common::std_hooks::hook_index::number_write,
            velt_common::std_hooks::hook_index::number_text,
            velt_common::std_hooks::hook_index::number_push,
            velt_common::std_hooks::hook_index::number_inspect_push,
            velt_common::std_hooks::hook_index::inspect_enter,
            velt_common::std_hooks::hook_index::inspect_circular,
            velt_common::std_hooks::hook_index::inspect_leave,
            velt_common::std_hooks::hook_index::inspect_more,
            velt_common::std_hooks::hook_index::inspect_length,
            velt_common::std_hooks::hook_index::inspect_str,
            velt_common::std_hooks::hook_index::inspect_key,
            velt_common::std_hooks::hook_index::inspect_save,
            velt_common::std_hooks::hook_index::inspect_restore,
            velt_common::std_hooks::hook_index::str_clone,
            velt_common::std_hooks::hook_index::str_drop,
            velt_common::std_hooks::hook_index::str_append,
            velt_common::std_hooks::hook_index::str_concat,
            velt_common::std_hooks::hook_index::strbuf_new,
            velt_common::std_hooks::hook_index::strbuf_adopt,
            velt_common::std_hooks::hook_index::strbuf_finish,
            velt_common::std_hooks::hook_index::str_push_text,
            velt_common::std_hooks::hook_index::str_push_words,
            velt_common::std_hooks::hook_index::str_push_byte,
            velt_common::std_hooks::hook_index::str_compare,
        ] {
            hooks_demanded.insert(i);
        }
        Program {
            types: self.types,
            defs: self
                .defs
                .into_iter()
                .map(|d| d.expect("declared but not defined"))
                .collect(),
            entry: self.entry,
            impls: self.impls,
            anon_shapes: Default::default(),
            union_shapes: Default::default(),
            union_templates: Default::default(),
            counted_objects: Vec::new(),
            assigned_objects: Default::default(),
            unset_fields: Default::default(),
            kept_closures: Default::default(),
            freezable: Default::default(),
            disposed_explicitly: Default::default(),
            changes_held: Default::default(),
            closure_changes: Default::default(),
            runs_code: Default::default(),
            code_written: Default::default(),
            code_writes_values: false,
            weak_crossed: Default::default(),
            key_orders: Default::default(),
            literal_orders: Default::default(),
            arrow_defaults: Default::default(),
            glue_bodies: Default::default(),
            null_proto_records: false,
            void_members_kept: false,
            own_object_changes: false,
            fn_shapes: Default::default(),
            record_fills: false,
            module_state: None,
            type_ops: Default::default(),
            any_impl: None,
            array_methods_open: false,
            any_call_names: vec![],
            read_first: vec![],
            std_noted: vec![],
            dyn_members: None,
            generator_throw: false,
            nothing_slots: false,
            named_errors: Default::default(),
            any_calls_throw: false,
            refusals_caught: false,
            proxy_field_errors: false,
            any_generators: false,
            any_generator_casts: false,
            closes_delegates: false,
            gives_cause: false,
            object: None,
            function: None,
            unknown: None,
            throwing_ops: Default::default(),
            tested_reads: Default::default(),
            super_calls: Default::default(),
            upcasts: Default::default(),
            upcast_impls: Default::default(),
            extension_impls: Default::default(),
            dyn_bounds: Default::default(),
            lock_free_callbacks: Default::default(),
            ends_uncaught: Default::default(),
            viewless_callbacks: Default::default(),
            gpu_code: vec![],
            any_fn_views: vec![],
            object_views: Default::default(),
            unchecked: unchecked.into_iter().collect(),
            entries: Default::default(),
            entry_facts: vec![],
            hooks_demanded,
            live: None,
            decorators: Default::default(),
            c_exports: Default::default(),
            c_callbacks: false,
            generated: Default::default(),
            cpu_targets: Default::default(),
            type_names: Default::default(),
            generic_dyn_methods: Default::default(),
            arg_free_generic_fns: Default::default(),
            fresh_closures: Default::default(),
            fn_wrappers: Default::default(),
            added_keys: Default::default(),
            extra_keys: Default::default(),
            whole_copies: Default::default(),
            extra_sources: Default::default(),
            any_rejecting: Default::default(),
            any_held: None,
            source_members: Default::default(),
            symbol_members: Default::default(),
        }
    }
}

pub(super) struct FB {
    name: String,
    locals: Vec<LocalDef>,
    params: Vec<Param>,
    ret: TyId,
    pub generics: u32,
    pub self_ty: Option<TyId>,
    pub throws: Option<TyId>,
    pub captures: Vec<Capture>,
}

impl FB {
    pub fn new(name: &str, ret: TyId) -> Self {
        FB {
            name: name.into(),
            locals: vec![],
            params: vec![],
            ret,
            generics: 0,
            self_ty: None,
            throws: None,
            captures: vec![],
        }
    }

    pub fn param(&mut self, name: &str, ty: TyId, mode: PassMode) -> LocalId {
        assert_eq!(
            self.locals.len(),
            self.params.len(),
            "params must be declared first"
        );
        let id = self.local(name, ty);
        self.params.push(Param {
            local: id,
            ty,
            mode,
        });
        id
    }

    pub fn local(&mut self, name: &str, ty: TyId) -> LocalId {
        self.locals.push(LocalDef {
            name: name.into(),
            ty,
            mutable: true,
            boxed: false,
            weak: false,
            cursor: false,
            span: SP,
        });
        LocalId(self.locals.len() as u32 - 1)
    }

    /// Declare local `id` immutable (a param the body never writes).
    pub fn immutable(&mut self, id: LocalId) {
        self.locals[id.0 as usize].mutable = false;
    }

    pub fn get(&self, id: LocalId, mode: UseMode) -> Expr {
        ex(ExprKind::Local(id, mode), self.locals[id.0 as usize].ty)
    }
    pub fn cp(&self, id: LocalId) -> Expr {
        self.get(id, UseMode::Copy)
    }
    pub fn bw(&self, id: LocalId) -> Expr {
        self.get(id, UseMode::Borrow)
    }
    pub fn bm(&self, id: LocalId) -> Expr {
        self.get(id, UseMode::BorrowMut)
    }
    pub fn mv(&self, id: LocalId) -> Expr {
        self.get(id, UseMode::Move)
    }

    pub fn build(self, stmts: Vec<Stmt>) -> FnDef {
        FnDef {
            name: self.name,
            generics: self.generics,
            params: self.params,
            ret: self.ret,
            is_async: false,
            is_generator: false,
            throws: self.throws,
            self_ty: self.self_ty,
            captures: self.captures,
            shares_captures: false,
            let_go: vec![],
            body: Body {
                locals: self.locals,
                block: block(stmts),
            },
            span: SP,
        }
    }
}

pub(super) fn ex(kind: ExprKind, ty: TyId) -> Expr {
    Expr { kind, ty, span: SP }
}
pub(super) fn int(v: u128, ty: TyId) -> Expr {
    ex(ExprKind::Lit(Lit::Int(velt_common::U128::new(v))), ty)
}
pub(super) fn flt(v: f64, ty: TyId) -> Expr {
    ex(ExprKind::Lit(Lit::Float(v)), ty)
}
pub(super) fn boolean(b: bool, t: T) -> Expr {
    ex(ExprKind::Lit(Lit::Bool(b)), t.bool)
}
pub(super) fn s(v: &str, t: T) -> Expr {
    ex(ExprKind::Lit(Lit::Str(v.into())), t.str)
}
pub(super) fn un(op: UnOp, e: Expr) -> Expr {
    let ty = e.ty;
    ex(
        ExprKind::Unary {
            op,
            expr: Box::new(e),
        },
        ty,
    )
}
pub(super) fn not(e: Expr) -> Expr {
    un(UnOp::Not, e)
}
pub(super) fn neg(e: Expr) -> Expr {
    un(UnOp::Neg, e)
}
/// Arithmetic/bitwise binary op; result has the operand type.
pub(super) fn bin(op: BinOp, l: Expr, r: Expr) -> Expr {
    let ty = l.ty;
    ex(
        ExprKind::Binary {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        },
        ty,
    )
}
pub(super) fn cmp(op: BinOp, l: Expr, r: Expr, t: T) -> Expr {
    ex(
        ExprKind::Binary {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        },
        t.bool,
    )
}
pub(super) fn logic(op: LogicOp, l: Expr, r: Expr, t: T) -> Expr {
    ex(
        ExprKind::Logical {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        },
        t.bool,
    )
}
pub(super) fn assign(place: Expr, value: Expr, t: T) -> Expr {
    ex(
        ExprKind::Assign {
            place: Box::new(place),
            value: Box::new(value),
        },
        t.unit,
    )
}
pub(super) fn cassign(op: BinOp, place: Expr, value: Expr, t: T) -> Expr {
    ex(
        ExprKind::CompoundAssign {
            op,
            place: Box::new(place),
            value: Box::new(value),
        },
        t.unit,
    )
}
pub(super) fn call(def: DefId, args: Vec<Expr>, ret: TyId) -> Expr {
    ex(
        ExprKind::Call {
            callee: Callee::Def(def, vec![]),
            args,
        },
        ret,
    )
}
pub(super) fn intr(i: Intrinsic, args: Vec<Expr>, ty: TyId) -> Expr {
    ex(
        ExprKind::Call {
            callee: Callee::Intrinsic(i),
            args,
        },
        ty,
    )
}
pub(super) fn print(args: Vec<Expr>, t: T) -> Expr {
    intr(Intrinsic::Print, args, t.unit)
}
pub(super) fn concat(a: Expr, b: Expr, t: T) -> Expr {
    intr(Intrinsic::StrConcat, vec![a, b], t.str)
}
pub(super) fn to_s(a: Expr, t: T) -> Expr {
    intr(Intrinsic::ToString, vec![a], t.str)
}
pub(super) fn cast(e: Expr, ty: TyId) -> Expr {
    ex(ExprKind::Cast(Box::new(e)), ty)
}
pub(super) fn ifx(c: Expr, a: Expr, b: Expr) -> Expr {
    let ty = a.ty;
    ex(
        ExprKind::If {
            cond: Box::new(c),
            then: Box::new(a),
            els: Box::new(b),
        },
        ty,
    )
}
pub(super) fn bexpr(stmts: Vec<Stmt>, value: Expr) -> Expr {
    let ty = value.ty;
    ex(
        ExprKind::Block(Block {
            stmts,
            value: Some(Box::new(value)),
            span: SP,
        }),
        ty,
    )
}

pub(super) fn st(kind: StmtKind) -> Stmt {
    Stmt { kind, span: SP }
}
pub(super) fn let_(local: LocalId, init: Expr) -> Stmt {
    st(StmtKind::Let {
        local,
        init: Some(init),
    })
}
pub(super) fn se(e: Expr) -> Stmt {
    st(StmtKind::Expr(e))
}
pub(super) fn ret(e: Option<Expr>) -> Stmt {
    st(StmtKind::Return(e))
}
pub(super) fn if_(cond: Expr, then: Vec<Stmt>, els: Option<Vec<Stmt>>) -> Stmt {
    st(StmtKind::If {
        cond: Box::new(cond),
        then: block(then),
        els: els.map(block).map(Box::new),
    })
}
pub(super) fn while_(label: Option<&str>, cond: Expr, body: Vec<Stmt>, step: Option<Expr>) -> Stmt {
    st(StmtKind::While {
        label: label.map(String::from),
        cond: Box::new(cond),
        body: Box::new(block(body)),
        step: step.map(Box::new),
    })
}
pub(super) fn brk(label: Option<&str>) -> Stmt {
    st(StmtKind::Break(label.map(String::from)))
}
pub(super) fn cont(label: Option<&str>) -> Stmt {
    st(StmtKind::Continue(label.map(String::from)))
}
pub(super) fn sblock(stmts: Vec<Stmt>) -> Stmt {
    st(StmtKind::Block(block(stmts)))
}
pub(super) fn block(stmts: Vec<Stmt>) -> Block {
    Block {
        stmts,
        value: None,
        span: SP,
    }
}
