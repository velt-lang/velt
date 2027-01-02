//! The compiler's hooks (velt_common `std_hooks.rs`, docs/internals/design/std-layout.md §10b):
//! every entry of the table names a definition of std with the signature the table gives
//! (compared structurally: velt_common `hook_sig.rs`), and no program can name one.
//!
//! The signatures are compared on a program checked with every std body (`velt check --std`,
//! `CheckOptions::eager_std`): what a hook throws and how it takes each parameter are inferred
//! from its body, which lazy std leaves unchecked for a hook no live code reaches.

mod common;

use common::programs::{err_src, load_src, ok_src, Loaded};
use velt_common::std_hooks::{FnSig, Mode, Sig, HOOKS, T};
use velt_sema::hir::{Def, DefId, FloatTy, FnDef, IntTy, Nothing, PassMode, Program, TyId, TyKind};

/// A program that loads every module defining a hook: the prelude loads `velt/lang/hooks`, and
/// the others come with what they implement (`Proxy`, `Set`, `Uint8Array`, `RegExp`, `JSON`; the globals
/// velt/lang/this_fn with its declared values, velt/lang/record/reflect, defined_any and the spread modules, velt/lang/hooks/any_record, tuple_elements and
/// velt/lang/hooks/number_float, which the driver's loader adds for what a module uses, and this
/// test's loader does not). velt/lang/hooks/number_text comes with the prelude; imported here,
/// its float hooks, which are checked on demand, are checked too. velt/lang/hooks/sched (the
/// executor in Velt) and what std calls of it by role (velt/lang/hooks/sched_blocking, its pool;
/// velt/process/child/child_reactor, its child processes; velt/net/dns/lookup_sched, its
/// resolver) are loaded only for a native build, and its debug cell check
/// (velt/lang/hooks/sched_cells) only by a debug compiler's. Its `main` uses a closure as a value,
/// as every program that calls an iterator helper does ([`ITERATION`]): without one, std's helper
/// modules checked up front fail the exclusive-access check (#4399).
const LOADS_ALL: &str = "import \"velt/lang/this_fn\";\nimport \"velt/lang/this_fn/declared\";\n\
    import \"velt/lang/record/reflect\";\nimport \"velt/lang/record/symbol_in\";\nimport \"velt/lang/record/defined_any\";\nimport \"velt/lang/record/frozen\";\nimport \"velt/lang/record/spread\";\n\
    import \"velt/lang/record/spread_takes\";\nimport \"velt/lang/record/spread_defined\";\n\
    import \"velt/lang/hooks/any_record\";\nimport \"velt/lang/hooks/number_text\";\n\
    import \"velt/lang/hooks/proxy_equal\";\nimport \"velt/lang/hooks/proxy_record\";\n\
    import \"velt/lang/hooks/proxy_json\";\n\
    import \"velt/lang/hooks/number_float\";\nimport \"velt/host\";\n\
    import \"velt/lang/hooks/tuple_elements\";\n\
    import \"velt/test/registry\";\nimport \"velt/test/run\";\nimport \"velt/host/promise\";\n\
    import \"velt/ffi/ptr\";\nimport \"velt/ffi/str_bytes\";\nimport \"velt/ffi/c_string\";\n\
    import \"velt/ffi/export\";\nimport \"velt/gpu/code\";\nimport \"velt/gpu/gpu\";\nimport \"velt/ffi/c_function\";\n\
    import \"velt/ffi/native_callback\";\nimport \"velt/ffi/c_str\";\n\
    import \"velt/lang/hooks/locale_compare\";\nimport \"velt/lang/hooks/sched\";\n\
    import \"velt/lang/hooks/locale_case\";\nimport \"velt/lang/hooks/assertion\";\n\
    import \"velt/lang/hooks/clock\";\n\
    import \"velt/lang/hooks/sched_blocking\";\nimport \"velt/lang/hooks/sched_host\";\n\
    import \"velt/lang/hooks/sched_cells\";\nimport \"velt/lang/hooks/sched_library\";\n\
    import \"velt/process/child/child_reactor\";\nimport \"velt/net/dns/lookup_sched\";\n\
    import \"velt/net/tls/fd_server\";\nimport \"velt/net/tls/fd_client\";\n\
    import \"velt/net/tls/engine_client\";\nimport \"velt/net/tls/engine_handle\";\n\
    import \"velt/net/tls/engine_server\";\n\
    import \"velt/text/regex/engine\";\n\
    import \"velt/lang/hooks/json_replace\";\n\
    import \"velt/lang/hooks/timer_callback\";\n\
    import \"velt/lang/hooks/class_statics\";\n\
    import \"velt/lang/hooks/proxy_literal\";\n\
    import \"velt/lang/hooks/json_revive\";\n\
    function main() {\n  const p = new Proxy({}, {});\n  const s = new Set<number>();\n  \
    const b = new Uint8Array(1);\n  const r = new RegExp(\"a\");\n  \
    const j = JSON.parse<i64>(\"1\");\n  const v: JsonValue = JsonValue.of(1);\n  \
    const f = (x: number) => x;\n}\n";

/// The modules of the iterator helpers, of loops and spreads through `any` and of the wrong
/// arguments of its methods, which a check serves on demand and this test's loader does not:
/// imported for the checks with every std body, which compare their rows.
const ITERATION: &str = "import \"velt/lang/map/iterator_helpers\";\n\
    import \"velt/lang/map/iterator_slices\";\n\
    import \"velt/lang/hooks/range_iter\";\nimport \"velt/lang/hooks/any_args\";\n\
    import \"velt/lang/hooks/any_walk\";\nimport \"velt/lang/hooks/any_values\";\n\
    import \"velt/lang/hooks/any_generators\";\nimport \"velt/lang/hooks/any_elements\";\n\
    import \"velt/lang/hooks/any_generator_view\";\n";

/// The prelude modules the driver's loader adds for what a program uses (a `Function` replacer
/// of `JSON.stringify`, a `BigInt`) and this test's loader does not.
const PRELUDE_ON_USE: &str =
    "import \"velt/prelude/json/this_walk\";\nimport \"velt/prelude/bigint/convert\";\n";

/// [`LOADS_ALL`] with [`ITERATION`]'s and [`PRELUDE_ON_USE`]'s modules, for a check with every
/// std body.
fn loads_every_hook() -> Loaded {
    load_src(&format!("{ITERATION}{PRELUDE_ON_USE}{LOADS_ALL}"))
}

/// Check `l` with every std body (`velt check --std`), requiring success.
fn check_eager(l: &Loaded) -> Program {
    let opts = velt_sema::CheckOptions {
        eager_std: true,
        ..Default::default()
    };
    let (p, d) = velt_sema::check_with(&l.modules, l.root, opts);
    assert!(
        p.is_some() && d.iter().all(|d| !d.is_error()),
        "unexpected diagnostics:\n{}",
        l.render(&d)
    );
    let p = p.unwrap();
    assert!(
        p.unchecked.is_empty(),
        "eager std left definitions unchecked"
    );
    p
}

/// Replace loaded std module `module` (`std/lang/hooks/process`) by `edit` of its source.
fn edit_module(l: &mut Loaded, module: &str, edit: impl FnOnce(&str) -> String) {
    let m = (l.modules.iter().position(|m| m.path == module))
        .unwrap_or_else(|| panic!("`{module}` is not loaded"));
    let src = edit(&l.sm.get(l.modules[m].file).src);
    let id = l.sm.add(format!("{module}.velt"), src.clone());
    let (ast, diags) = velt_syntax::parse_file(id, &src);
    assert!(diags.is_empty(), "the edit of `{module}` does not parse");
    l.modules[m].file = id;
    l.modules[m].ast = ast.into();
}

/// The type arguments a generic union's payloads are read under: its payload `Param(i)` is
/// `args[i]`, itself read under `outer` (sema renumbers a union definition's parameters,
/// `unions.rs`: the `B | string` of a hook is the definition `T0 | string` applied to `[B]`).
struct Env<'a> {
    args: &'a [TyId],
    outer: Option<&'a Env<'a>>,
}

/// `t` with the type parameters of the unions around it replaced by their arguments.
fn resolve<'a>(
    p: &'a Program,
    mut t: TyId,
    mut env: Option<&'a Env<'a>>,
) -> (TyId, Option<&'a Env<'a>>) {
    while let (TyKind::Param(i), Some(e)) = (p.types.kind(t), env) {
        let Some(&a) = e.args.get(*i as usize) else {
            break;
        };
        (t, env) = (a, e.outer);
    }
    (t, env)
}

/// A union's members: each variant's one payload (`None` when `d` is not a union).
fn union_members(p: &Program, d: DefId) -> Option<Vec<TyId>> {
    match p.def(d) {
        Def::Enum(e) if e.is_union => (e.variants.iter())
            .map(|v| match v.payload.as_slice() {
                [x] => Some(*x),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// The last segment of the name of class, interface or enum `d`.
fn short_name(p: &Program, d: DefId) -> &str {
    let name = match p.def(d) {
        Def::Adt(a) => a.name.as_str(),
        Def::Enum(e) => e.name.as_str(),
        Def::Interface(i) => i.name.as_str(),
        _ => "",
    };
    name.rsplit("::").next().unwrap_or(name)
}

/// HIR type `t` in the table's notation (`T`'s `Display`); a type the notation has no spelling
/// for in Velt's.
fn show(p: &Program, t: TyId, env: Option<&Env>) -> String {
    let (t, env) = resolve(p, t, env);
    let list = |ts: &[TyId], env: Option<&Env>| -> String {
        ts.iter()
            .map(|t| show(p, *t, env))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match p.types.kind(t) {
        TyKind::Int(i) => format!("{i:?}").to_lowercase(),
        TyKind::Float(f) => format!("{f:?}").to_lowercase(),
        TyKind::Bool => "bool".into(),
        TyKind::Str => "string".into(),
        TyKind::Unit => "void".into(),
        TyKind::Never => "never".into(),
        TyKind::Symbol => "symbol".into(),
        TyKind::Error => "<error>".into(),
        TyKind::Param(i) => T::Param(*i).to_string(),
        TyKind::Array(e) => format!("[{}]", show(p, *e, env)),
        TyKind::Map(k, v) => format!("Map({}, {})", show(p, *k, env), show(p, *v, env)),
        TyKind::Tuple(xs) => format!("tuple({})", list(xs, env)),
        TyKind::Option(x, Nothing::Null) => format!("or_null({})", show(p, *x, env)),
        TyKind::Option(x, Nothing::Undefined) => format!("or_undefined({})", show(p, *x, env)),
        TyKind::Option(x, Nothing::Both) => format!("{} | null | undefined", show(p, *x, env)),
        TyKind::Result(x, e) => format!("Result<{}, {}>", show(p, *x, env), show(p, *e, env)),
        TyKind::Promise(x, e) => format!("Promise({}, {})", show(p, *x, env), show(p, *e, env)),
        TyKind::Shared(x) => format!("Shared<{}>", show(p, *x, env)),
        TyKind::Ptr(x) => format!("Ptr({})", show(p, *x, env)),
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } => {
            let kind = if *rest { "FnRest" } else { "Fn" };
            let mut s = format!("{kind}(({}) -> {}", list(params, env), show(p, *ret, env));
            if !matches!(p.types.kind(*throws), TyKind::Never) {
                s += &format!(" throws {}", show(p, *throws, env));
            }
            s + ")"
        }
        TyKind::Closure(_) => "a closure".into(),
        TyKind::Adt(d, args) => match union_members(p, *d) {
            Some(ms) => {
                let inner = Env { args, outer: env };
                format!("union({})", list(&ms, Some(&inner)))
            }
            None => named(p, *d, args, env),
        },
        TyKind::Dyn(d, args) => named(p, *d, args, env),
        TyKind::Literal(v) => format!("the literal type {v:?}"),
        TyKind::Simd(s) => format!("{s:?}").to_lowercase(),
        TyKind::Op(op, args) => format!("{op:?}<{}>", list(args, env)),
    }
}

fn named(p: &Program, d: DefId, args: &[TyId], env: Option<&Env>) -> String {
    let n = short_name(p, d);
    match args {
        [] if n.starts_with('{') => format!("object({n:?})"),
        [] => n.to_string(),
        _ => {
            let args: Vec<String> = args.iter().map(|t| show(p, *t, env)).collect();
            format!("{n}({})", args.join(", "))
        }
    }
}

/// Does HIR type `t` (read under `env`) match the table's `want`? The innermost mismatch is
/// described in `why`.
fn same(p: &Program, t: TyId, env: Option<&Env>, want: &T, why: &mut String) -> bool {
    let (t, env) = resolve(p, t, env);
    let k = p.types.kind(t);
    let ok = match (want, k) {
        (T::I8, TyKind::Int(IntTy::I8))
        | (T::I16, TyKind::Int(IntTy::I16))
        | (T::I32, TyKind::Int(IntTy::I32))
        | (T::I64, TyKind::Int(IntTy::I64))
        | (T::ISize, TyKind::Int(IntTy::ISize))
        | (T::U8, TyKind::Int(IntTy::U8))
        | (T::U16, TyKind::Int(IntTy::U16))
        | (T::U32, TyKind::Int(IntTy::U32))
        | (T::U64, TyKind::Int(IntTy::U64))
        | (T::USize, TyKind::Int(IntTy::USize))
        | (T::F32, TyKind::Float(FloatTy::F32))
        | (T::F64, TyKind::Float(FloatTy::F64))
        | (T::Bool, TyKind::Bool)
        | (T::Str, TyKind::Str)
        | (T::Void, TyKind::Unit)
        | (T::Never, TyKind::Never)
        | (T::Symbol, TyKind::Symbol) => true,
        (T::Param(i), TyKind::Param(j)) => i == j,
        (T::Array(e), TyKind::Array(x)) => same(p, *x, env, e, why),
        (T::Promise(a, b), TyKind::Promise(x, y)) => {
            same(p, *x, env, a, why) && error_slot(p, *y, env, b, why)
        }
        (T::Tuple(ws), TyKind::Tuple(xs)) => all(p, xs, env, ws, why),
        (T::OrNull(w), TyKind::Option(x, Nothing::Null)) => same(p, *x, env, w, why),
        (T::OrUndefined(w), TyKind::Option(x, Nothing::Undefined)) => same(p, *x, env, w, why),
        (
            T::Fn {
                params,
                ret,
                throws,
                rest,
            },
            TyKind::FnPtr {
                params: xs,
                ret: r,
                throws: e,
                rest: rest_,
            },
        ) => {
            let never = T::Never;
            rest == rest_
                && all(p, xs, env, params, why)
                && same(p, *r, env, ret, why)
                && error_slot(p, *e, env, throws.unwrap_or(&never), why)
        }
        // A union is a set: its members are in canonical order (velt_sema `Ctx::canon_key`),
        // the table's as written.
        (T::Union(ws), TyKind::Adt(d, args)) => match union_members(p, *d) {
            Some(ms) => {
                let env = Some(&Env { args, outer: env });
                let mut positional = String::new();
                all(p, &ms, env, ws, &mut positional) || {
                    let set = same_set(p, &ms, env, ws);
                    if !set {
                        why.clone_from(&positional);
                    }
                    set
                }
            }
            None => false,
        },
        // `Ptr<T>` is a type kind of its own (`ffi_ptr_type`).
        (T::Named("Ptr", [w]), TyKind::Ptr(e)) => same(p, *e, env, w, why),
        (T::Named(n, ws), TyKind::Adt(d, args) | TyKind::Dyn(d, args)) => {
            // The second argument of an iterator or a generator is its error type.
            let slot = p.types.one_error.is_some() && p.types.iterators.contains(d);
            union_members(p, *d).is_none()
                && short_name(p, *d) == *n
                && args.len() == ws.len()
                && (args.iter().zip(*ws).enumerate()).all(|(i, (t, w))| match slot && i == 1 {
                    true => error_slot(p, *t, env, w, why),
                    false => same(p, *t, env, w, why),
                })
        }
        _ => false,
    };
    if !ok && why.is_empty() {
        *why = format!("`{want}` is `{}` there", show(p, t, env));
    }
    ok
}

/// Is `t` what a function, promise or iterator type of the table's says it throws? With one error
/// type it is that one, whatever the table names: no type says what is thrown.
fn error_slot(p: &Program, t: TyId, env: Option<&Env>, want: &T, why: &mut String) -> bool {
    match p.types.one_error {
        Some(one) => {
            let ok = resolve(p, t, env).0 == one;
            if !ok && why.is_empty() {
                *why = format!("an error type `{}`", show(p, t, env));
            }
            ok
        }
        None => same(p, t, env, want, why),
    }
}

/// Does each of `ts` match a different one of `ws`, in any order?
fn same_set(p: &Program, ts: &[TyId], env: Option<&Env>, ws: &[T]) -> bool {
    let mut left: Vec<&T> = ws.iter().collect();
    for t in ts {
        let found = left
            .iter()
            .position(|w| same(p, *t, env, w, &mut String::new()));
        match found {
            Some(i) => {
                left.remove(i);
            }
            None => return false,
        }
    }
    left.is_empty()
}

fn all(p: &Program, ts: &[TyId], env: Option<&Env>, ws: &[T], why: &mut String) -> bool {
    ts.len() == ws.len() && ts.iter().zip(ws).all(|(t, w)| same(p, *t, env, w, why))
}

/// How the definition named `qualified` differs from the table's `sig`: `None` when it matches,
/// what differs otherwise (a missing definition included). `p` is checked whole
/// ([`check_eager`]): every hook's `throws` and parameter modes are inferred from its body.
fn differs(p: &Program, qualified: &str, sig: &Sig) -> Option<String> {
    let found = p.defs.iter().position(|d| match d {
        Def::Fn(f) => f.name == qualified,
        Def::Adt(a) => a.name == qualified,
        Def::ExternFn(x) => x.name == qualified,
        Def::Global(g) => g.name == qualified,
        _ => false,
    });
    let Some(at) = found else {
        return Some("no such definition".to_string());
    };
    let d = &p.defs[at];
    let (f, s) = match (d, sig) {
        (Def::Adt(_), Sig::Class) => return None,
        // A type kind's declaration (`Ptr`, #3094): a struct whose name the compiler resolves.
        (Def::Adt(_), Sig::TypeKind) => return None,
        // A `declare decorator function`: what it takes is its own declaration's.
        (Def::ExternFn(x), Sig::Decorator) => {
            return (!x.is_decorator).then(|| "not a `declare decorator function`".to_string())
        }
        (Def::Fn(f), Sig::Fn(s)) => (f, s),
        // A process static: a module constant `new Atomic<u64>(literal)` (no module state slot);
        // one only the executor's object shares, which the runtime never reads,
        // may be an `Atomic<u32>` (velt_common `prebuilt::shares_static`).
        (Def::Global(g), Sig::ProcessStatic) => {
            use velt_common::std_hooks::prebuilt;
            let u32_too = prebuilt::process_static(qualified)
                .is_some_and(|h| !prebuilt::shares_static(h, false));
            let atomic = matches!(p.types.kind(g.ty), TyKind::Adt(_, args)
            if args.len() == 1 && match p.types.kind(args[0]) {
                TyKind::Int(velt_sema::hir::IntTy::U64) => true,
                TyKind::Int(velt_sema::hir::IntTy::U32) => u32_too,
                _ => false,
            });
            return match (atomic, g.is_slot) {
                (true, false) => None,
                (false, _) if u32_too => Some("not an `Atomic<u64>` or `Atomic<u32>`".to_string()),
                (false, _) => Some("not an `Atomic<u64>`".to_string()),
                (true, true) => Some("kept in the module state, not a static atomic".to_string()),
            };
        }
        _ => {
            return Some(
                "a class, function or decorator where the table has another of them".to_string(),
            )
        }
    };
    if f.is_async != s.is_async {
        return Some(format!("async: {}", f.is_async));
    }
    if f.generics != s.generics {
        return Some(format!("{} type parameters", f.generics));
    }
    if f.params.len() != s.params.len() {
        return Some(format!("{} parameters", f.params.len()));
    }
    let mut why = String::new();
    for (n, (x, w)) in f.params.iter().zip(s.params).enumerate() {
        if !same(p, x.ty, None, &w.ty, &mut why) {
            return Some(format!("parameter {}: {why}", n + 1));
        }
    }
    if !same(p, f.ret, None, &s.ret, &mut why) {
        return Some(format!("result: {why}"));
    }
    let throws = f
        .throws
        .filter(|t| !matches!(p.types.kind(*t), TyKind::Never));
    let throws = match p.types.one_error {
        // The table says "whatever its caller's code throws": only that it may throw is known.
        Some(_)
            if matches!(
                s.throws,
                Some(T::Param(_) | T::Named("any" | "unknown" | "Error", _))
            ) =>
        {
            match throws {
                Some(_) => return modes_differ(f, s),
                None => None,
            }
        }
        // Every function that calls one through a value says the one error type: what it throws by
        // name is compared. What a hook that throws nothing by the table lets through from a value
        // ends the program at its call (velt_vir `Call::ends_by_throwing`).
        Some(_) => p.named_errors.get(&DefId(at as u32)).copied(),
        None => throws,
    };
    match (throws, &s.throws) {
        (None, None) => {}
        (Some(t), Some(w)) => {
            if !same(p, t, None, w, &mut why) {
                return Some(format!("throws: {why}"));
            }
        }
        (Some(t), None) => {
            return Some(format!("throws `{}`, the table has none", show(p, t, None)))
        }
        (None, Some(w)) => return Some(format!("throws nothing, the table has `{w}`")),
    }
    modes_differ(f, s)
}

/// The parameter of `f` that it takes another way than the table's `s` says.
fn modes_differ(f: &FnDef, s: &FnSig) -> Option<String> {
    for (n, (x, w)) in f.params.iter().zip(s.params).enumerate() {
        let ok = matches!(
            (x.mode, w.mode),
            (PassMode::Copy, Mode::Value)
                | (PassMode::Borrow, Mode::Borrow)
                | (PassMode::BorrowMut, Mode::BorrowMut)
                | (PassMode::Owned, Mode::Owned)
        );
        if !ok {
            return Some(format!("parameter {}: passed {:?}", n + 1, x.mode));
        }
    }
    None
}

/// Every entry of the table that differs from `p`'s definition, described.
fn wrong_hooks(p: &Program) -> Vec<String> {
    let mut wrong = vec![];
    for h in HOOKS {
        let q = h.qualified();
        if let Some(why) = differs(p, q, &h.sig) {
            wrong.push(format!("{}: `{q}` is not `{}`: {why}", h.name, h.sig));
        }
    }
    wrong
}

#[test]
fn every_hook_resolves_with_its_signature() {
    let wrong = wrong_hooks(&check_eager(&loads_every_hook()));
    assert!(
        wrong.is_empty(),
        "velt_common std_hooks.rs:\n{}",
        wrong.join("\n")
    );
}

/// Lazy std checks the lowered hooks of the values a program has: lowering calls them
/// (`velt_common` `hook_sig.rs`). This program holds an `any`, arrays and functions, and has no
/// class object, no reference to a host value, no `**`, no `catchUnwind`, no weak collection, no
/// `RwLock`, no tuple converted to or from `any`, no `NativeCallback` and
/// no `get message()` on an error class, and no call of an array's method that few programs call
/// through `any`, which the unchecked hooks wait for. Its `any` may hold a float, so the float writers are
/// checked (`TextFloat`).
#[test]
fn lazy_std_checks_the_lowered_hooks_of_the_values_a_program_has() {
    let p = ok_src(LOADS_ALL);
    let unchecked: Vec<&str> = (HOOKS.iter().filter(|h| h.lowered))
        .filter(|h| {
            let q = h.qualified();
            let i = (p.defs.iter()).position(|d| matches!(d, Def::Fn(f) if f.name == q));
            i.is_some_and(|i| p.unchecked.contains(&DefId(i as u32)))
        })
        .map(|h| h.name)
        .collect();
    assert_eq!(
        unchecked,
        [
            "pow_f64",
            "pow_i64",
            // A `Mutex`: nothing the program reaches takes one.
            "mutex_lock",
            "mutex_unlock",
            "panic_raise",
            // A panic's message in parts: WebAssembly's (`lazy_std::panic_parts`).
            "panic_starts",
            "panic_text",
            "panic_whole",
            "panic_float",
            "panic_index",
            "panic_ends",
            "panic_exit_at",
            // A spawn, here and below: the program has none (`lazy_std::SCHED_JOBS`).
            "sched_spawn",
            // The off-task hub (share_off.velt): a promise without the executor, or a function C
            // calls.
            "share_off",
            "share_off_id",
            "share_off_arm",
            "sched_spawn_fut",
            // Tuple views: an `any` converted to or from a type holding a tuple in the program's
            // code (`Construct::TupleView`).
            "tuple_view_new",
            "tuple_view_at",
            "tuple_view_keeps",
            "tuple_view_set",
            "tuple_views_live",
            // An error's `message` through `any` where a class declares `get message()`
            // (`Construct::ErrorMessage`).
            "error_message",
            "host_ref_handle",
            // velt/ffi's callback slots: a `NativeCallback` (`Construct::NativeCallback`).
            "ffi_callback_enter",
            "ffi_callback_queue",
            "ffi_callback_bytes",
            "ffi_callback_leave",
            "ffi_callback_publish",
            // An error's cause and its hidden properties: no program text names `cause`, and no
            // format is `%o`.
            "inspect_error_has_cause",
            "inspect_error_cause",
            "inspect_error_hidden",
            // A thunk's wait for output (`Construct::CFunction`, `NativeCallback`).
            "await_output",
            // A refused write through `any` (`Construct::Refusals`).
            "write_refused",
            // The keys an object has that its type lacks (extra_keys.velt): the program converts
            // no `any` to an object type (`Construct::ExtraKeys`, #5360).
            "extra_from",
            "extra_index",
            "extra_get",
            "extra_at",
            "extra_read",
            "extra_put",
            "extra_new",
            "extra_spreads",
            "extra_shared",
            "extra_copy",
            "extra_spread",
            "extra_entries",
            "extra_placed",
            "extra_taken",
            // Those spread into a record (`Construct::SpreadRecord`).
            "extra_into",
            "extra_after",
            "extra_whole",
            "extra_claims",
            "extra_claim",
            "extra_delete",
            "extra_late",
            "extra_key_names",
            "extra_inspect",
            "extra_inspect_added",
            "extra_key_text",
            "class_object",
            "class_object_statics",
            // `Object.prototype`'s methods called through `any` (any_own.velt).
            "any_own_has",
            "any_own_has_named",
            "any_own_listed",
            "any_own_has_proxy",
            "any_own_listed_proxy",
            "any_own_shadowed",
            "any_tag_text",
            // A write of a frozen array through `any`.
            "frozen_array_refusal",
            "mutex_lock_checked",
            "mutex_lock_held",
            "mutex_unlock_held",
            "rw_read",
            "rw_read_unlock",
            "rw_write",
            "rw_write_unlock",
            "rw_read_alone",
            "rw_read_alone_unlock",
            "lk_mode",
            "lk_write",
            "lk_leave",
            "lk_leave_to",
            "lk_keep_made",
            "lk_share_made",
            "lk_kept_again",
            "lk_kept_before",
            "free_after_reads",
            "xfer_keep_shared",
            // A `Mutex`'s count, lowered in a `velt dev` build only (`Construct::MutexHeld`).
            "mutex_held_locked",
            "mutex_held_unlocked",
            // `%o`'s line breaking, for a program with `%o` only (`Construct::FormatHidden`).
            "inspect_layout_hidden",
            "weak_release",
            "weak_gone",
            "weak_map_new",
            "weak_map_set",
            "weak_map_set_traced",
            "weak_map_get",
            "weak_map_has",
            "weak_map_delete",
            "weak_map_drop",
            "weak_ref_new",
            "weak_ref_new_with",
            "weak_ref_word",
            "weak_ref_deref",
            "weak_ref_drop",
            "weak_slot",
            "weak_slot_drop",
            // Added properties: `Object.defineProperty` of a value held as `object` or `any`
            // (`Construct::AddedProps`).
            "added_index",
            "added_at",
            "added_put",
            "added_delete",
            "added_any",
            // The array in the program's `any` is not a Buffer.
            "any_arr_flat",
            "any_arr_find_last",
            "any_arr_find_last_index",
            "any_arr_to_reversed",
            "any_arr_to_sorted",
            "any_arr_to_spliced",
            "any_arr_with",
            "any_arr_keys",
            "any_arr_values",
            "any_arr_entries",
            "any_bytes_to_string",
            "any_bytes_write",
            "any_bytes_equals",
        ]
    );
}

/// A weak collection's intrinsic (`Construct::Weak`) has lazy std check std's weak core: lowering
/// calls its hooks for the collection, and for the release of the types it makes weak-capable.
#[test]
fn a_weak_collection_has_lazy_std_check_the_weak_core() {
    let p = ok_src(
        "class K { n: number = 1; }
         function main() {
           const m = new WeakMap<K, number>();
           const k = new K();
           m.set(k, 2);
           console.log(m.get(k) ?? 0, new WeakRef(k).deref() == null);
         }",
    );
    let unchecked: Vec<&str> = (HOOKS.iter())
        .filter(|h| h.name.starts_with("weak_") && h.lowered)
        .filter(|h| {
            let q = h.qualified();
            let i = (p.defs.iter()).position(|d| matches!(d, Def::Fn(f) if f.name == q));
            i.is_none_or(|i| p.unchecked.contains(&DefId(i as u32)))
        })
        .map(|h| h.name)
        .collect();
    assert!(unchecked.is_empty(), "{unchecked:?}");
}

/// A hook no code reaches is compared by its body too: lazy std leaves `processWrite` unchecked,
/// and a `throws` there (inferred from its body) differs from its entry.
#[test]
fn a_throws_on_a_hook_no_code_reaches_differs() {
    let mut l = loads_every_hook();
    edit_module(&mut l, "std/lang/hooks/process", |src| {
        let old = "s: string): bool {\n";
        assert!(src.contains(old), "processWrite's signature moved");
        src.replace(
            old,
            "s: string): bool throws RangeError {\n  if (stream > 2) {\n    \
             throw new RangeError(\"stream\");\n  }\n",
        )
    });
    let wrong = wrong_hooks(&check_eager(&l));
    assert_eq!(
        wrong,
        ["process_write: `std/lang/hooks/process::processWrite` is not `(u32, &string) -> bool`: \
          throws `RangeError`, the table has none"],
    );
}

#[test]
fn no_program_can_name_a_hook() {
    // `export` (velt/ffi's decorator) is a keyword, which no expression can name anyway.
    let mut names: Vec<&str> = (HOOKS.iter().map(|h| h.item))
        .filter(|n| *n != "export")
        .collect();
    names.sort();
    names.dedup();
    let uses: String = names
        .iter()
        .map(|n| format!("  const _{n} = {n};\n"))
        .collect();
    let err = err_src(&format!("function main() {{\n{uses}}}\n"));
    for n in names {
        assert!(
            err.contains(&format!("cannot find `{n}`")),
            "a program can name the hook `{n}`:\n{err}"
        );
    }
}

/// The hooks were prelude exports named `__…` (#1946): a program could call them.
#[test]
fn a_program_cannot_call_a_hook_by_its_old_name_or_its_new_one() {
    let err =
        err_src("function main() {\n  console.log(__f64ToString(255, 16), __anyText(42));\n}\n");
    assert!(err.contains("cannot find `__f64ToString`"), "{err}");
    assert!(err.contains("cannot find `__anyText`"), "{err}");
    let err = err_src("function main() {\n  console.log(f64ToString(255, 16));\n}\n");
    assert!(err.contains("cannot find `f64ToString`"), "{err}");
    // What the hook implements still works.
    ok_src("function main() {\n  console.log((255).toString(16));\n}\n");
}

/// Each key of the table (std/lang/hooks/keys.velt) names a std method under the member name
/// `std_key!` spells: sema names std's symbols first, so a program's own symbol of the same
/// description cannot take the name.
#[test]
fn every_key_names_a_method_of_std() {
    let src = format!("const MINE = Symbol(\"mapCursor\");\n{LOADS_ALL}");
    let p = ok_src(&src);
    for k in velt_common::std_hooks::KEYS {
        let member = format!(".\u{FFFF}Symbol({})", k.description);
        let found = p.defs.iter().any(|d| match d {
            Def::Fn(f) => f.name.starts_with("std/") && f.name.ends_with(&member),
            _ => false,
        });
        assert!(
            found,
            "no std method keyed by `{}` ({})",
            k.constant, k.name
        );
    }
    assert_eq!(
        velt_common::std_key!(map_cursor),
        velt_sema::property_order::symbol_key_name("mapCursor", 1)
    );
}

/// A generic union is compared with its type arguments: sema's definition of `B | string` is
/// `T0 | string` applied to `[B]`, so the table's `union(B, string)` matches and `union(A, string)`
/// does not (no hook takes a generic union today).
#[test]
fn a_generic_union_is_compared_with_its_type_arguments() {
    let p = ok_src("function f<A, B>(a: A, x: B | string): void {}\nfunction main() {}\n");
    let f = (p.defs.iter())
        .find_map(|d| match d {
            Def::Fn(f) if f.name == "f" => Some(f),
            _ => None,
        })
        .expect("f");
    let x = f.params[1].ty;
    // The order sema lists the members in (its canonical order); the comparison takes either.
    let b_first = show(&p, x, None) == "union(B, string)";
    let (right, wrong): (&[T], &[T]) = if b_first {
        (&[T::Param(1), T::Str], &[T::Param(0), T::Str])
    } else {
        (&[T::Str, T::Param(1)], &[T::Str, T::Param(0)])
    };
    assert!(same(&p, x, None, &T::Union(right), &mut String::new()));
    let mut why = String::new();
    assert!(!same(&p, x, None, &T::Union(wrong), &mut why));
    let shown = if b_first {
        "union(B, string)"
    } else {
        "union(string, B)"
    };
    assert_eq!(why, "`A` is `B` there");
    assert_eq!(show(&p, x, None), shown);
}

/// The rendered diagnostics of `src` checked with a loader (that serves nothing more), with each
/// `(module, "function name(")` (or `"function name<"`, generic) of `renamed` renamed in std first.
fn check_renamed(src: &str, renamed: &[(&str, &str)]) -> String {
    let mut l = load_src(src);
    for (module, item) in renamed {
        edit_module(&mut l, module, |src| {
            assert!(src.contains(item), "`{item}` moved");
            let at = item.find(['(', '<']).expect("an item ends at `(` or `<`");
            src.replace(item, &format!("{}Renamed{}", &item[..at], &item[at..]))
        });
    }
    let none = |_: &[String]| None;
    let kept = velt_sema::StdLoads::default();
    let loads = velt_sema::Loads {
        run: &none,
        kept: &kept,
        prebuilt: None,
        entries: None,
        serves: true,
        entry_facts: None,
        known: None,
        same: None,
        std_before: &[],
    };
    let opts = velt_sema::CheckOptions::default();
    let gen = Default::default();
    let (_, d) =
        velt_sema::check_generating(&l.modules, l.root, opts, &gen, &[], None, Some(loads));
    l.render(&d)
}

/// A walk through `any` whose module is loaded without its hook is an internal error, as a
/// missing iterator helper is, not a loop that runs no step or a spread that gives the `any`
/// back (#2197): `anyWalk` or `anyGenValues` renamed in std, a check with a loader.
#[test]
fn a_walk_through_any_missing_from_its_module_is_an_ice() {
    let walks = "for (const x of a) { n += 1; }";
    let spreads = "const b: any[] = [...a]; n = b.length;";
    for (hook, module, code) in [
        ("anyWalk", "std/lang/hooks/any_walk", walks),
        ("anyGenValues", "std/lang/hooks/any_generators", spreads),
    ] {
        let src = format!(
            "{ITERATION}function main() {{\n  const a: any = [1, 2, 3];\n  let n = 0;\n  {code}\n  \
             console.log(n);\n}}\n"
        );
        let err = check_renamed(&src, &[(module, &format!("function {hook}("))]);
        assert!(
            err.contains(&format!("ICE: std's `{hook}`")),
            "no internal error for the missing `{hook}`:\n{err}"
        );
    }
}

/// A prelude function sema calls by role (a row of `prelude_hooks.rs`) missing from its module
/// is an internal error, not a program that builds without it and fails at run time (a replacer
/// returning `any`) or a user error (`BigInt(10) < 11`'s mismatched types):
/// `jsonStringifyReplacedAnySpaced`,
/// `bigIntCompareNumber` and `consoleNumber` renamed in std.
#[test]
fn a_prelude_function_sema_calls_missing_is_an_ice() {
    let src = format!(
        "{ITERATION}{PRELUDE_ON_USE}import \"velt/lang/hooks/json_replace\";\n\
         function main() {{\n  const o = {{ f: 1 }};\n  \
         console.log(JSON.stringify(o, (k: string, v: any): any => k == \"f\" ? 99 : v));\n  \
         console.log(BigInt(10) < 11);\n  const v: any = 3;\n  console.log(\"%d!\", v);\n}}\n"
    );
    let err = check_renamed(
        &src,
        &[
            (
                "std/prelude/json/this_walk",
                "function jsonStringifyReplacedAnySpaced<",
            ),
            (
                "std/prelude/bigint/convert",
                "function bigIntCompareNumber(",
            ),
            ("std/prelude/console_format", "function consoleNumber("),
        ],
    );
    for hook in [
        "jsonStringifyReplacedAnySpaced",
        "bigIntCompareNumber",
        "consoleNumber",
    ] {
        assert!(
            err.contains(&format!("ICE: std's `{hook}`")),
            "no internal error for the missing `{hook}`:\n{err}"
        );
    }
}

/// A program that reaches every row moved into the table from sema's literal names (#2197), and
/// the rows whose lookup had a fallback of its own: a `BigInt` of a string, replacer arrays and a
/// number `space`, a generator widened, a float index, `toString(radix)`, a `BigInt` compared with
/// a number and a `%d` of an `any`.
const ROWS: &str = "function* g(): Generator<number> {\n  yield 1;\n}\n\
    function main() {\n  console.log(BigInt(\"7\"));\n  const o = { f: 1 };\n  \
    console.log(JSON.stringify(o, [\"f\"]));\n  console.log(JSON.stringify(o, null, 2));\n  \
    const w: Generator<number, Error> = g();\n  for (const x of w) {\n    console.log(x);\n  }\n  \
    const xs = [1, 2, 3];\n  const i: number = 1;\n  console.log(xs[i]);\n  \
    console.log((255).toString(16));\n  console.log(BigInt(10) < 11);\n  const v: any = 3;\n  \
    console.log(\"%d!\", v);\n}\n";

/// Each row sema found by a literal name (`bigIntOfString`, `jsonKeys`, `jsonSpaceOfNumber`)
/// or through a lookup with a fallback (`floatIndex`, `f64ToString`), renamed
/// in std, is an internal error, not a user error or a program built another way.
#[test]
fn a_row_sema_found_by_name_missing_is_an_ice() {
    let src = format!("{ITERATION}{PRELUDE_ON_USE}{ROWS}");
    let err = check_renamed(
        &src,
        &[
            ("std/prelude/bigint/convert", "function bigIntOfString("),
            ("std/prelude/json/layout", "function jsonKeys("),
            ("std/prelude/json/layout", "function jsonSpaceOfNumber("),
            ("std/lang/hooks/number", "function floatIndex("),
            ("std/lang/hooks/number", "function f64ToString("),
        ],
    );
    for hook in [
        "bigIntOfString",
        "jsonKeys",
        "jsonSpaceOfNumber",
        "floatIndex",
        "f64ToString",
    ] {
        assert!(
            err.contains(&format!("ICE: std's `{hook}`")),
            "no internal error for the missing `{hook}`:\n{err}"
        );
    }
}

/// A missing row is reported once, by its internal error alone: not again at a second lookup
/// of one call (`JSON.stringify` with a replacer function looks `jsonStringifyReplaced` up for
/// its type and for its call), and not followed by the user errors the fallbacks gave (a float
/// index's, `BigInt(10) < 11`'s mismatched types, `console.log`'s missing prelude).
#[test]
fn a_missing_row_is_reported_once_and_alone() {
    let src = format!(
        "{ITERATION}{PRELUDE_ON_USE}import \"velt/lang/hooks/json_replace\";\n{}",
        ROWS.replace(
            "console.log(JSON.stringify(o, [\"f\"]));",
            "console.log(JSON.stringify(o, (k: string, v: JsonValue) => v));",
        )
    );
    let err = check_renamed(
        &src,
        &[
            (
                "std/lang/hooks/json_replace",
                "function jsonStringifyReplaced<",
            ),
            ("std/lang/hooks/number", "function floatIndex("),
            (
                "std/prelude/bigint/convert",
                "function bigIntCompareNumber(",
            ),
            ("std/prelude/console_format", "function consoleNumber("),
        ],
    );
    for hook in [
        "jsonStringifyReplaced",
        "floatIndex",
        "bigIntCompareNumber",
        "consoleNumber",
    ] {
        let n = err.matches(&format!("ICE: std's `{hook}`")).count();
        assert_eq!(n, 1, "`{hook}` reported {n} times:\n{err}");
    }
    for after in [
        "array index must be an integer",
        "mismatched types",
        "needs the prelude",
    ] {
        assert!(
            !err.contains(after),
            "`{after}` after the internal errors:\n{err}"
        );
    }
}
