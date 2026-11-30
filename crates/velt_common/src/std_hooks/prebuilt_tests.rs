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
                ty: T::Str,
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
/// executor's are the loader's executor modules, `velt_loader` `more.rs`).
#[test]
fn the_table_s_prebuilt_entries() {
    for (i, h) in HOOKS.iter().enumerate().filter(|(_, h)| h.prebuilt) {
        assert!(scalar(&h.sig), "{}", h.name);
        assert_eq!(of_symbol(&symbol(h)), Some(i));
        assert!(
            super::super::ON_DEMAND_MODULES.contains(&h.module().as_str())
                || object_of(h.module_entry, true) == EXECUTOR,
            "{}: {} is not loaded on demand",
            h.name,
            h.module()
        );
    }
    assert_eq!(of_symbol("velt_hook_f64_to_string"), None);
}

/// Each hook an object may call out to crosses as a prebuilt hook's entry does, is no
/// prebuilt hook itself, and is live in every program that loads its module: lowered, listed
/// by no construct (`velt_sema` `live_roots.rs` `seed_hooks`).
#[test]
fn calls_out_are_always_live_hooks_that_cross() {
    assert_eq!(calls_out().count(), CALLS_OUT.len(), "{CALLS_OUT:?}");
    for h in calls_out() {
        assert!(scalar(&h.sig), "{}", h.name);
        assert!(
            !h.prebuilt && h.lowered && h.constructs.is_empty(),
            "{}",
            h.name
        );
        assert!(
            !super::super::ON_DEMAND_MODULES.contains(&h.module().as_str()),
            "{}: {} is loaded on demand",
            h.name,
            h.module()
        );
    }
}

/// On WebAssembly one object serves the executor's modules and module_blocks.velt; natively
/// module_blocks.velt has its own and the executor's modules have none. Every hook of the
/// executor's modules is in the object.
#[test]
fn the_executor_is_one_object_on_webassembly_only() {
    let spawn = "lang_hooks_sched_spawn";
    assert_eq!(object_of(spawn, true), EXECUTOR);
    assert_eq!(object_of(BLOCKS_MODULE_ENTRY, true), EXECUTOR);
    assert_eq!(object_of(BLOCKS_MODULE_ENTRY, false), BLOCKS_MODULE_ENTRY);
    assert_eq!(object_of(spawn, false), spawn);
    assert!(for_target(EXECUTOR, true) && !for_target(EXECUTOR, false));
    assert!(!for_target(spawn, false) && !for_target(spawn, true));
    assert!(for_target(BLOCKS_MODULE_ENTRY, false) && !for_target(BLOCKS_MODULE_ENTRY, true));
    assert!(of_object(EXECUTOR, true, false).any(|(_, h)| h.module_entry == BLOCKS_MODULE_ENTRY));
    assert!(of_object(EXECUTOR, true, false).any(|(_, h)| h.module_entry == spawn));
    assert!(of_object(EXECUTOR, false, false).all(|(_, h)| h.module_entry == EXECUTOR));
    for h in HOOKS
        .iter()
        .filter(|h| EXECUTOR_MODULES.contains(&h.module_entry))
    {
        assert!(h.prebuilt, "{}", h.name);
    }
}

/// A private module (outside the executor's list) is imported only by modules of its list
/// and by tests: a program loads one only with the object's own module, never after its
/// hooks were declared (`velt_sema` `hook_stubs.rs` `late_conflicts`). A module without
/// state the program's code imports too (the weak core's `weak_mem`) is not on a list.
#[test]
fn private_modules_are_imported_from_their_list_alone() {
    let std = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let mut files = vec![];
    let mut dirs = vec![std.clone()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{dir:?}: {e}")) {
            let path = e.expect("a directory entry").path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|x| x == "velt") {
                files.push(path);
            }
        }
    }
    // A module's name, `.test` kept for a test.
    let module_of = |path: &std::path::Path| {
        let rel = path
            .strip_prefix(&std)
            .expect("under std")
            .with_extension("");
        format!("std/{}", rel.to_string_lossy().replace('\\', "/"))
    };
    // Per conditional import (std/imports.velt, `"#name": { cond: "./path.velt", … }`): its
    // variants.
    let map = std::fs::read_to_string(std.join("imports.velt")).expect("std/imports.velt");
    let mut variants: Vec<(String, String)> = vec![];
    let mut name = String::new();
    for line in map.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("\"#") {
            name = format!("#{}", rest.split('"').next().unwrap_or_default());
        } else if let Some((_, path)) = line.split_once(": \"./") {
            let path = path.split('"').next().unwrap_or_default();
            let module = format!("std/{}", path.trim_end_matches(".velt"));
            variants.push((name.clone(), module));
        }
    }
    assert!(
        variants.iter().any(|(n, _)| n == "#weak-os"),
        "{variants:?}"
    );
    // (importer, imported) per import of a std module.
    let mut imports: Vec<(String, String)> = vec![];
    for path in &files {
        let importer = module_of(path);
        let dir = importer
            .rsplit_once('/')
            .map_or("std", |(d, _)| d)
            .to_string();
        let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let specs = (src.lines())
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(|l| l.split("from \"").skip(1))
            .filter_map(|rest| rest.split('"').next());
        for spec in specs {
            let imported = match (spec.strip_prefix("./"), spec.strip_prefix("velt/")) {
                (Some(local), _) => vec![format!("{dir}/{local}")],
                (_, Some(rest)) => vec![format!("std/{rest}")],
                _ => (variants.iter())
                    .filter(|(n, _)| n == spec)
                    .map(|(_, m)| m.clone())
                    .collect(),
            };
            imports.extend(imported.into_iter().map(|m| (importer.clone(), m)));
        }
    }
    // A test, or a module only tests import (weak_test_objects.velt). One nothing imports
    // is a hook's module, loaded by its role.
    let for_tests = |m: &str| {
        let by: Vec<_> = imports
            .iter()
            .filter(|(_, i)| i == m)
            .map(|(by, _)| by)
            .collect();
        m.ends_with(".test") || !by.is_empty() && by.iter().all(|by| by.ends_with(".test"))
    };
    let mut found = vec![];
    for (importer, imported) in &imports {
        for (object, list) in PRIVATE.iter().filter(|(o, _)| *o != EXECUTOR) {
            let outside = !list.contains(&importer.as_str()) && !for_tests(importer);
            if list.contains(&imported.as_str()) && outside {
                found.push(format!("{importer} imports {imported} ({object})"));
            }
        }
    }
    assert!(imports.len() > 100, "{} std imports", imports.len());
    assert!(found.is_empty(), "{found:#?}");
}

/// On a JS host the executor's object also serves the turns the host drives (sched_host.velt)
/// and keeps the C functions the glue calls; on WASI it serves none of them; natively no
/// object serves them.
#[test]
fn the_js_host_s_turns_are_in_the_executor_s_object_on_a_js_host_only() {
    let host = HOST_MODULES[0];
    assert_eq!(object_of(host, true), EXECUTOR);
    assert!(!for_target(host, false) && !for_target(host, true));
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

/// Every fact an object's code reads (`stdUsed("name")` in its private modules) is noted
/// there too (`noteStdUse("name")`) or on in its world ([`facts_on`]): an object compiled
/// with a fact off would leave out the path of the programs that note it (a Node timer never
/// firing in the executor's object).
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
        for fact in read {
            let on = noted.contains(&fact) || facts_on(object).contains(&fact.as_str());
            assert!(
                on,
                "{object} reads `stdUsed(\"{fact}\")`, on in no world of it"
            );
        }
    }
    assert!(facts_on(EXECUTOR).contains(&"nodeTimers"));
}

/// A module's private list names the module itself, and only modules of prebuilt hooks.
#[test]
fn private_modules_name_their_module() {
    for (entry, list) in PRIVATE {
        let (_, h) = of_module(entry).next().expect("a prebuilt module");
        assert!(list.contains(&h.module().as_str()), "{entry}");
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
                assert!(process_static(&h.qualified()).is_some_and(|p| p.name == h.name));
            }
            _ => assert_eq!(named, None, "{}", h.name),
        }
    }
    assert_eq!(of_static_symbol("velt_static_atomic_7"), None);
}
