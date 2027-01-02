//! Tests of `prebuilt.rs`.

use super::*;
use crate::hook_sig::{FnSig, Param};

fn sig(params: &[Param], ret: T) -> Sig {
    let params: &'static [Param] = Vec::leak(params.to_vec());
    Sig::Fn(FnSig {
        generics: 0,
        params,
        ret,
        throws: None,
        is_async: false,
    })
}

const fn value(ty: T) -> Param {
    Param {
        mode: Mode::Value,
        ty,
    }
}

const fn borrow(ty: T) -> Param {
    Param {
        mode: Mode::Borrow,
        ty,
    }
}

#[test]
fn numbers_and_borrowed_strings_cross() {
    assert!(scalar(&sig(&[value(T::F64), value(T::I64)], T::Str)));
    assert!(scalar(&sig(
        &[borrow(T::Str), value(T::USize), value(T::USize)],
        T::F64
    )));
    assert!(scalar(&sig(&[], T::Void)));
    assert!(scalar(&sig(&[value(T::U8)], T::I32)));
    assert!(scalar(&sig(&[value(T::Bool), value(T::U32)], T::Bool)));
    // A string rewritten in place (`strAppend`).
    let rewritten = Param {
        mode: Mode::BorrowMut,
        ty: T::Str,
    };
    assert!(scalar(&sig(&[rewritten, borrow(T::Str)], T::Void)));
    // An entry point that doesn't return (the executor's exit).
    assert!(scalar(&sig(&[value(T::I32)], T::Never)));
}

/// Anything a program's facts could change the layout or ownership of is refused: the
/// object would otherwise depend on the program that called it.
#[test]
fn anything_else_is_refused() {
    const BYTES: T = T::Array(&T::U8);
    let refused = [
        sig(&[value(T::Str)], T::Str),
        sig(
            &[Param {
                mode: Mode::Owned,
                ty: T::Str,
            }],
            T::Str,
        ),
        sig(
            &[Param {
                mode: Mode::BorrowMut,
                ty: BYTES,
            }],
            T::Void,
        ),
        sig(&[borrow(BYTES)], T::Str),
        sig(&[value(T::F64)], BYTES),
        sig(&[value(T::Param(0))], T::Str),
        sig(&[value(T::F64)], T::OrNull(&T::Str)),
        Sig::Class,
        Sig::Decorator,
        Sig::ProcessStatic,
        Sig::TypeKind,
    ];
    for s in refused {
        assert!(!scalar(&s), "{s}");
    }
    let generic = Sig::Fn(FnSig {
        generics: 1,
        params: &[],
        ret: T::Str,
        throws: None,
        is_async: false,
    });
    let throwing = Sig::Fn(FnSig {
        generics: 0,
        params: &[],
        ret: T::Str,
        throws: Some(T::Str),
        is_async: false,
    });
    let is_async = Sig::Fn(FnSig {
        generics: 0,
        params: &[],
        ret: T::Str,
        throws: None,
        is_async: true,
    });
    for s in [generic, throwing, is_async] {
        assert!(!scalar(&s), "{s}");
    }
}

/// Every prebuilt entry passes, its symbol finds it again, and its module is one that
/// programs load only on demand (a module the prelude loads has nothing to save; the
/// executor's are the loader's executor modules, `velt_loader` `more.rs`, the TLS engine's
/// come with the TLS client and server, and that of regular expressions with `RegExp`, which calls
/// it by role: a program without one loads `pattern.velt` alone, `velt_loader` `globals_tests.rs`).
#[test]
fn the_table_s_prebuilt_entries() {
    for (i, h) in HOOKS.iter().enumerate().filter(|(_, h)| h.prebuilt) {
        assert!(scalar(&h.sig), "{}", h.name);
        assert_eq!(of_symbol(&symbol(h)), Some(i));
        assert!(
            super::super::ON_DEMAND_MODULES.contains(&h.module())
                || object_of(h.module_entry, true) == EXECUTOR
                || TLS_MODULES.contains(&h.module_entry)
                || h.module_entry == REGEX,
            "{}: {} is not loaded on demand",
            h.name,
            h.module()
        );
    }
    assert_eq!(of_symbol("velt_hook_f64_to_string"), None);
}

/// Each hook an object may call out to crosses as a prebuilt hook's entry does (the end of a
/// panic, which never returns, gives back nothing, as `void`), is no prebuilt hook itself, and
/// is live in every program that loads its module: lowered, listed by no construct (`velt_sema`
/// `live_roots.rs` `seed_hooks`).
#[test]
fn calls_out_are_always_live_hooks_that_cross() {
    assert_eq!(calls_out().count(), CALLS_OUT.len(), "{CALLS_OUT:?}");
    for h in calls_out() {
        let ends = matches!(&h.sig, Sig::Fn(f) if f.ret == T::Never && scalar_params(f));
        assert!(scalar(&h.sig) || ends, "{}", h.name);
        assert!(
            !h.prebuilt && h.lowered && h.constructs.is_empty(),
            "{}",
            h.name
        );
        assert!(
            !super::super::ON_DEMAND_MODULES.contains(&h.module()),
            "{}: {} is loaded on demand",
            h.name,
            h.module()
        );
    }
}

/// One object serves the executor's modules, on WebAssembly module_blocks.velt's too; natively
/// that one and the stdout writer have their own, whose entry points the executor's calls. Every
/// hook of the executor's modules is in the object.
#[test]
fn the_executor_is_one_object() {
    let spawn = "lang_hooks_sched_spawn";
    assert_eq!(object_of(spawn, true), EXECUTOR);
    assert_eq!(object_of(BLOCKS_MODULE_ENTRY, true), EXECUTOR);
    assert_eq!(object_of(BLOCKS_MODULE_ENTRY, false), BLOCKS_MODULE_ENTRY);
    assert_eq!(object_of(spawn, false), EXECUTOR);
    assert!(for_target(EXECUTOR, true, false) && for_target(EXECUTOR, false, false));
    // Native release builds compile the executor in.
    assert!(executor_object(true, true) && executor_object(true, false));
    assert!(executor_object(false, false) && !executor_object(false, true));
    assert!(calls_objects(EXECUTOR, true).is_empty());
    for other in calls_objects(EXECUTOR, false) {
        assert!(for_target(other, false, false), "{other}");
        assert!(of_module(other).next().is_some(), "{other}");
        assert!(calls_objects(other, false).is_empty(), "{other}");
    }
    assert!(!for_target(spawn, false, false) && !for_target(spawn, true, false));
    assert!(
        for_target(BLOCKS_MODULE_ENTRY, false, false)
            && !for_target(BLOCKS_MODULE_ENTRY, true, false)
    );
    // Any other module's object is linked on both, its own.
    let argv = "lang_hooks_process_argv";
    assert!(for_target(argv, false, false) && for_target(argv, true, false));
    assert!(for_target(argv, true, true));
    for m in C_CALLERS {
        assert!(
            for_target(m, true, false) && !for_target(m, true, true),
            "{m}"
        );
    }
    assert_eq!(object_of(argv, true), argv);
    for m in NATIVE_ONLY {
        assert!(
            for_target(m, false, false) && !for_target(m, true, false),
            "{m}"
        );
    }
    assert!(of_object(EXECUTOR, true, false).any(|(_, h)| h.module_entry == BLOCKS_MODULE_ENTRY));
    assert!(of_object(EXECUTOR, true, false).any(|(_, h)| h.module_entry == spawn));
    assert!(of_object(EXECUTOR, false, false).any(|(_, h)| h.module_entry == spawn));
    assert!(
        of_object(EXECUTOR, false, false).all(|(_, h)| EXECUTOR_MODULES.contains(&h.module_entry))
    );
    for h in HOOKS
        .iter()
        .filter(|h| EXECUTOR_MODULES.contains(&h.module_entry))
    {
        assert!(h.prebuilt, "{}", h.name);
    }
}

/// One object serves the TLS engine's modules, in native debug builds only: a release build compiles
/// the engine into the program, and WebAssembly has no sockets.
#[test]
fn the_tls_engine_is_one_object_of_debug_builds() {
    for m in TLS_MODULES {
        assert_eq!(object_of(m, false), TLS, "{m}");
        assert_eq!(for_target(m, false, false), *m == TLS, "{m}");
        assert!(
            !for_target(m, true, false) && !for_target(m, true, true),
            "{m}"
        );
        assert!(of_module(m).next().is_some(), "{m}");
    }
    assert!(linked_in(TLS, false, false) && !linked_in(TLS, false, true));
    assert!(linked_in("lang_hooks_process_argv", false, true));
    let served = of_object(TLS, false, false).count();
    assert_eq!(
        served,
        HOOKS.iter().filter(|h| h.name.starts_with("tls_")).count()
    );
    for other in calls_objects(TLS, false) {
        assert!(
            for_target(other, false, false) && linked_in(other, false, false),
            "{other}"
        );
        assert!(calls_objects(other, false).is_empty(), "{other}");
    }
}

/// On a JS host the executor's object also serves the turns the host drives (sched_host.velt)
/// and keeps the C functions the glue calls; on WASI it serves none of them; natively no
/// object serves them.
#[test]
fn the_js_host_s_turns_are_in_the_executor_s_object_on_a_js_host_only() {
    let host = HOST_MODULES[0];
    assert_eq!(object_of(host, true), EXECUTOR);
    assert!(!for_target(host, false, false) && !for_target(host, true, false));
    assert!(of_object(EXECUTOR, true, true).any(|(_, h)| h.module_entry == host));
    assert!(of_object(EXECUTOR, true, false).all(|(_, h)| h.module_entry != host));
    assert!(of_object(host, false, false).next().is_none());
    assert_eq!(kept_exports(EXECUTOR, true), ["velt_turn", "velt_settle"]);
    assert!(kept_exports(EXECUTOR, false).is_empty());
    for h in HOOKS
        .iter()
        .filter(|h| HOST_MODULES.contains(&h.module_entry))
    {
        assert!(h.prebuilt, "{}", h.name);
    }
}
/// Facts an object's code reads that no program linking it notes, so its object is right to
/// leave their paths out: `foreignLoop` is noted only by the foreign loop's native modules
/// (std/lang/hooks/foreign_loop_*.velt `prepare`); on WebAssembly `#foreign-loop` is the variant
/// that notes nothing, and natively the object is compiled with it on (veltc
/// `std_cache/prebuilt_entries.rs` `FACTS`); `isolates`, on there too, only by
/// `installOnWorkers` (std/task/install.velt), whose module imports the executor's private
/// sched_isolate_pin.velt, so a WebAssembly program that notes it compiles the executor and calls
/// none of its object (module docs of `prebuilt.rs`, "State"); [`LIBRARY`] only by a library, which
/// links no such object; `spawns` only by the variants of `#sched-thread` with threads, which the
/// object reaches where the target has some.
const NEVER_ON: &[(&str, &[&str])] = &[(EXECUTOR, &["foreignLoop", "isolates", LIBRARY, "spawns"])];

/// Every fact an object's code reads (`stdUsed("name")` in its private modules) is noted
/// there too (`noteStdUse("name")`), on in its world ([`facts_on`]) or noted by no program
/// of its target ([`NEVER_ON`]): an object compiled with a fact off would leave out the path
/// of the programs that note it (a Node timer never firing in the executor's object).
#[test]
fn an_object_is_compiled_with_every_fact_it_reads() {
    let std = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    // The names of `call("name")` in code (not in comments, which name them too).
    let names = |src: &str, call: &str| -> Vec<String> {
        let open = format!("{call}(\"");
        let code = (src.lines()).filter(|l| {
            let l = l.trim_start();
            !(l.starts_with("//") || l.starts_with('*') || l.starts_with("/*"))
        });
        code.flat_map(|l| l.split(open.as_str()).skip(1))
            .filter_map(|rest| rest.split('"').next().map(str::to_string))
            .collect()
    };
    for (object, modules) in PRIVATE {
        let (mut read, mut noted) = (vec![], vec![]);
        for m in *modules {
            let path = std.join(format!("{}.velt", m.trim_start_matches("std/")));
            let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{m}: {e}"));
            read.extend(names(&src, "stdUsed"));
            noted.extend(names(&src, "noteStdUse"));
        }
        let never = (NEVER_ON.iter())
            .find(|(o, _)| o == object)
            .map_or(&[][..], |(_, list)| *list);
        for fact in read {
            let on = noted.contains(&fact)
                || facts_on(object).contains(&fact.as_str())
                || never.contains(&fact.as_str());
            assert!(
                on,
                "{object} reads `stdUsed(\"{fact}\")`, on in no world of it"
            );
        }
    }
    assert!(facts_on(EXECUTOR).contains(&"nodeTimers"));
    // The variant WebAssembly builds load notes none of `NEVER_ON` (its native ones do).
    let none = std::fs::read_to_string(std.join("lang/hooks/foreign_loop_none.velt")).unwrap();
    for (_, list) in NEVER_ON {
        for fact in *list {
            assert!(
                !names(&none, "noteStdUse").contains(&fact.to_string()),
                "{fact}"
            );
        }
    }
}

/// A module's private list names the module itself, and only modules of prebuilt hooks.
#[test]
fn private_modules_name_their_module() {
    for (entry, list) in PRIVATE {
        let (_, h) = of_module(entry).next().expect("a prebuilt module");
        assert!(list.contains(&h.module()), "{entry}");
    }
}

/// Each process static has a symbol of its own that leads back to it, named by its
/// qualified name; no other hook has one.
#[test]
fn process_statics_have_symbols() {
    let epoch = process_static("std/lang/hooks/process_statics::STR_EPOCH").expect("STR_EPOCH");
    assert_eq!(static_symbol(epoch), "velt_process_str_epoch");
    for (i, h) in HOOKS.iter().enumerate() {
        let named = of_static_symbol(&static_symbol(h));
        match h.sig {
            Sig::ProcessStatic => {
                assert_eq!(named, Some(i), "{}", h.name);
                assert!(process_static(h.qualified()).is_some_and(|p| p.name == h.name));
            }
            _ => assert_eq!(named, None, "{}", h.name),
        }
    }
    assert_eq!(of_static_symbol("velt_static_atomic_7"), None);
}

/// The hooks marked pure are prebuilt functions std calls by role, which throw nothing (the
/// table's `throws`, which velt_sema's test `std_hooks.rs` checks against each definition) and
/// whose modules keep no state of their own: natively each has an object of its own, which is refused
/// where its code reaches state ([`private`]); WebAssembly's object of text ([`TEXT`]) has state of
/// other modules beside them. No other is pure.
#[test]
fn pure_hooks_throw_nothing_and_keep_no_state() {
    for name in PURE {
        let h = HOOKS.iter().find(|h| h.name == *name);
        let h = h.unwrap_or_else(|| panic!("`{name}` is no hook"));
        assert!(h.prebuilt && pure(h) && !h.lowered, "{name}");
        let Sig::Fn(f) = &h.sig else {
            panic!("`{name}` is no function")
        };
        assert!(f.throws.is_none() && !f.is_async, "{name}");
        let object = object_of(h.module_entry, false);
        assert!(private(object).is_empty(), "{name} ({object})");
        let wasm = object_of(h.module_entry, true);
        assert!(!private(wasm).contains(&h.module()), "{name} ({wasm})");
    }
    let marked = HOOKS.iter().filter(|h| pure(h)).count();
    assert_eq!(marked, PURE.len());
}

/// Every module with entries is a file of std, named once.
#[test]
fn entry_modules_are_std_s() {
    let std = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let mut seen = std::collections::HashSet::new();
    for m in super::entry_modules::all() {
        assert!(seen.insert(m), "{m} twice");
        let file = std.join(format!("{}.velt", m.trim_start_matches("std/")));
        assert!(file.is_file(), "{m} is no std module");
        assert!(entry_module(m));
    }
    assert!(!entry_module("std/lang/hooks/no_such"));
}
