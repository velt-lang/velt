//! The rules for a prelude module loaded on use (#2248; std/prelude/on_use.velt states them),
//! checked for every module std/prelude/on_use.velt lists:
//!
//! 1. it changes no type relation: no `extend … implements` (the std index's `implements`);
//! 2. the compiler never names what it adds: no export or `extend` member of it is a string
//!    literal (`"name"`) in the compiler crates' sources ([`COMPILER`]; tests and the hook table
//!    aside: a hook row demands its module), unless [`REVIEWED`] says why that literal cannot
//!    reach the module (a list of Node's names, say). The scan cannot tell receivers apart
//!    (`"join"` is also `string`'s), so each literal is reviewed once, and an entry that no
//!    longer matches fails too;
//! 3. a key known only at run time reaches none of its members without std code naming them:
//!    `in` and `Reflect.has` on a built-in answer from fixed lists of Node's names
//!    (velt_sema `js_protos`, velt_vir `any_has_builtin`), a run-time key read of a built-in's
//!    member is not supported (#924), and a call through `any` by a written name dispatches
//!    through std code (the hook table's `method(…)` rows), which names what it calls and which
//!    the loader scans when sema demands it: [`every_method_row_dispatches_through_std_code`].
//!    #924's issue carries the rule for the path it adds;
//! 4. it holds no module state (no top-level `let` or `var`): the loader's scan errs towards
//!    loading (a field or another type's method of the same name loads it too), and module
//!    state keeps a server's connections on one worker (`spreadsConnections`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use velt_loader::std_index::{self, ModuleIndex, StdIndex};

/// The literal tests a value's class or type by name (a lookup that finds nothing finds no
/// value): an instance exists only where loaded code constructs it or names its type.
const CLASS: &str = "tests a value's class by name; its values exist only where code names it";
/// The literal is in a list of Node's names answered without the module (`typeof`, `in`,
/// `Reflect.has`, prototype tables).
const LIST: &str = "a list of Node's names, answered without the module";
/// The literal matches a call the program writes by this name, which loads the module.
const CALL: &str = "matches a call written by this name";
/// The literal names an intrinsic only the module's own code calls.
const INTRINSIC: &str = "an intrinsic only the module itself calls";

/// Compiler string literals naming something an on-use module adds, each reviewed: (the name,
/// the file below `crates/`, why the literal does not need the module loaded).
const REVIEWED: &[(&str, &str, &str)] = &[
    ("RwLock", "velt_sema/src/body/expr/sync.rs", INTRINSIC),
    ("RwLock", "velt_sema/src/body/pure_init.rs", INTRINSIC),
    ("RwLock", "velt_sema/src/known.rs", CLASS),
    ("RwLock", "velt_vir/src/lower/async_fn/sync.rs", CLASS),
    ("RwLock", "velt_vir/src/lower/param_attrs.rs", CLASS),
    ("setTimeout", "velt_sema/src/body/expr/callback.rs", CALL),
    ("setInterval", "velt_sema/src/body/expr/callback.rs", CALL),
    ("setImmediate", "velt_sema/src/body/expr/callback.rs", CALL),
    ("setTimeout", "velt_sema/src/module_scripts.rs", CALL),
    ("setInterval", "velt_sema/src/module_scripts.rs", CALL),
    ("setTimeout", "velt_sema/src/body/expr/env_globals.rs", LIST),
    (
        "setInterval",
        "velt_sema/src/body/expr/env_globals.rs",
        LIST,
    ),
    (
        "setImmediate",
        "velt_sema/src/body/expr/env_globals.rs",
        LIST,
    ),
    (
        "clearTimeout",
        "velt_sema/src/body/expr/env_globals.rs",
        LIST,
    ),
    ("WeakMap", "velt_sema/src/body/expr/env_globals.rs", LIST),
    ("WeakSet", "velt_sema/src/body/expr/env_globals.rs", LIST),
    (
        "WeakMap",
        "velt_sema/src/body/expr/object_prototypes.rs",
        LIST,
    ),
    (
        "WeakSet",
        "velt_sema/src/body/expr/object_prototypes.rs",
        LIST,
    ),
    ("WeakMap", "velt_vir/src/lower/any_has_builtin.rs", LIST),
    ("WeakSet", "velt_vir/src/lower/any_has_builtin.rs", LIST),
    ("WeakMap", "velt_sema/src/body/expr/ctor_name.rs", CLASS),
    ("WeakSet", "velt_sema/src/body/expr/ctor_name.rs", CLASS),
    ("WeakRef", "velt_sema/src/body/expr/ctor_name.rs", CLASS),
    ("WeakMap", "velt_sema/src/body/expr/method_call.rs", CLASS),
    ("WeakSet", "velt_sema/src/body/expr/method_call.rs", CLASS),
    ("WeakMap", "velt_sema/src/body/expr/object_own.rs", CLASS),
    ("WeakSet", "velt_sema/src/body/expr/object_own.rs", CLASS),
    ("WeakSet", "velt_sema/src/body/expr/construct.rs", CLASS),
    ("WeakRef", "velt_sema/src/body/expr/construct.rs", CLASS),
    ("WeakMap", "velt_sema/src/console_format.rs", CLASS),
    ("WeakSet", "velt_sema/src/console_format.rs", CLASS),
    ("WeakRef", "velt_sema/src/console_format.rs", CLASS),
    ("WeakMap", "velt_sema/src/known_weak.rs", CLASS),
    ("WeakSet", "velt_sema/src/known_weak.rs", CLASS),
    ("WeakRef", "velt_sema/src/known_weak.rs", CLASS),
    (
        "WeakMap",
        "velt_sema/src/replaced_holders/implicit.rs",
        CLASS,
    ),
    ("WeakMap", "velt_vir/src/lower/boxing/cycles.rs", CLASS),
    ("WeakMap", "velt_vir/src/lower/weak.rs", CLASS),
    ("WeakSet", "velt_vir/src/lower/weak.rs", CLASS),
    ("WeakRef", "velt_vir/src/lower/weak.rs", CLASS),
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The canonical paths of the modules std/prelude/on_use.velt lists (`std/prelude/bits`).
fn on_use_list() -> Vec<String> {
    let path = repo()
        .join("std")
        .join(velt_common::std_modules::PRELUDE_ON_USE);
    let src = std::fs::read_to_string(&path).unwrap();
    let names = velt_common::std_modules::prelude_order(&src).unwrap();
    names.iter().map(|n| format!("std/prelude/{n}")).collect()
}

fn module<'a>(index: &'a StdIndex, path: &str) -> &'a ModuleIndex {
    index
        .packages
        .iter()
        .flat_map(|p| &p.modules)
        .find(|m| m.path == path)
        .unwrap_or_else(|| panic!("no module {path}"))
}

/// The compiler crates' source folders (below `crates/`): every crate that can name a std
/// member.
const COMPILER: &[&str] = &[
    "velt_common/src",
    "velt_loader/src",
    "velt_sema/src",
    "velt_vir/src",
    "velt_opt/src",
    "velt_codegen_cl/src",
    "velt_codegen_llvm/src",
    "veltc/src",
];

/// Not scanned: unit tests, and the hook table, whose rows demand their modules.
fn skipped(rel: &str) -> bool {
    rel.contains("/tests/")
        || rel.ends_with("tests.rs")
        || rel.ends_with("_test.rs")
        || rel.starts_with("velt_common/src/std_hooks/")
}

/// Every `"identifier"` literal in the compiler crates' sources: (name, file below `crates/`).
fn compiler_literals() -> BTreeSet<(String, String)> {
    let crates = repo().join("crates");
    let mut out = BTreeSet::new();
    let mut dirs: Vec<PathBuf> = COMPILER.iter().map(|d| crates.join(d)).collect();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|x| x != "rs") {
                continue;
            }
            let rel = path.strip_prefix(&crates).unwrap();
            let rel = rel.to_string_lossy().replace('\\', "/");
            if skipped(&rel) {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            for lit in src.split('"').skip(1).step_by(2) {
                let ident = lit
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_')
                    && lit
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
                if ident {
                    out.insert((lit.to_string(), rel.clone()));
                }
            }
        }
    }
    out
}

/// What breaks the rules if `modules` were loaded on use, one line each; empty when they may be.
fn violations(index: &StdIndex, modules: &[&str]) -> Vec<String> {
    let literals = compiler_literals();
    let mut out = vec![];
    for &name in modules {
        let m = module(index, name);
        for i in &m.implements {
            out.push(format!(
                "{name}: rule 1: `extend {} implements {}`",
                i.ty, i.iface
            ));
        }
        let added: BTreeSet<&str> = m
            .exports
            .iter()
            .map(|e| e.name.as_str())
            .filter(|n| *n != "*")
            .chain(m.extends.iter().map(|e| e.member.as_str()))
            .collect();
        for (lit, file) in &literals {
            if !added.contains(lit.as_str()) {
                continue;
            }
            if REVIEWED.iter().any(|(n, f, _)| n == lit && f == file) {
                continue;
            }
            out.push(format!("{name}: rule 2: crates/{file} names \"{lit}\""));
        }
        let rel = name.strip_prefix("std/").unwrap_or(name);
        let src = std::fs::read_to_string(repo().join("std").join(format!("{rel}.velt")));
        for line in src.unwrap_or_default().lines() {
            let decl = line.strip_prefix("export ").unwrap_or(line);
            if decl.starts_with("let ") || decl.starts_with("var ") {
                out.push(format!("{name}: rule 4: module state `{}`", line.trim()));
            }
        }
    }
    out
}

/// A call through `any` by a written name (`anyStr_padStart`, a `method(…)` row) dispatches
/// through a function of std code, which names what it calls (`anyStr_includes` calls
/// `indexOf`): the loader's scan of that module, which sema demands, loads an on-use module
/// adding it (rule 3).
#[test]
fn every_method_row_dispatches_through_std_code() {
    let std = repo().join("std");
    let mut rows = 0;
    for hook in velt_common::std_hooks::HOOKS {
        if hook.method.is_none() {
            continue;
        }
        rows += 1;
        let module = hook.module();
        let rel = module.strip_prefix("std/").unwrap();
        let file = [format!("{rel}.velt"), format!("{rel}/index.velt")]
            .into_iter()
            .map(|f| std.join(f))
            .find(|p| p.is_file())
            .unwrap_or_else(|| panic!("{}: no file for {module}", hook.name));
        let src = std::fs::read_to_string(&file).unwrap();
        let defined = ["(", "<"]
            .iter()
            .any(|c| src.contains(&format!("function {}{c}", hook.item)));
        assert!(
            defined,
            "{}: {module} does not define `{}`",
            hook.name, hook.item
        );
    }
    assert!(rows > 50, "{rows} method rows");
}

#[test]
fn every_module_loaded_on_use_keeps_the_rules() {
    let index = std_index::load(&repo().join("std"), None);
    let listed = on_use_list();
    let listed: Vec<&str> = listed.iter().map(String::as_str).collect();
    let found = violations(&index, &listed);
    assert!(found.is_empty(), "{}", found.join("\n"));
    // Every reviewed literal still exists and names something a listed module adds: the list
    // only shrinks.
    let literals = compiler_literals();
    for (name, file, why) in REVIEWED {
        assert!(!why.is_empty(), "{name} in {file}: no reason");
        assert!(
            literals.contains(&(name.to_string(), file.to_string())),
            "crates/{file} no longer names \"{name}\": drop it from REVIEWED"
        );
        let added = listed.iter().any(|m| {
            let m = module(&index, m);
            m.exports.iter().any(|e| e.name == *name) || m.extends.iter().any(|e| e.member == *name)
        });
        assert!(added, "\"{name}\": no module loaded on use adds it");
    }
}

/// The check finds what breaks each rule: `array_edit`'s members are names the compiler holds
/// (rule 2), std/test/suite implements `Settles` for every type (rule 1); `bits` and
/// `int_arith_wide` add nothing the compiler names.
#[test]
fn the_rules_tell_modules_apart() {
    let index = std_index::load(&repo().join("std"), None);
    let edit = violations(&index, &["std/prelude/array_edit"]);
    assert!(
        edit.iter()
            .any(|v| v.contains("rule 2") && v.contains("\"splice\"")),
        "{edit:?}"
    );
    let suite = violations(&index, &["std/test/suite"]);
    assert!(
        suite
            .iter()
            .any(|v| v.contains("rule 1") && v.contains("Settles")),
        "{suite:?}"
    );
    assert_eq!(
        violations(&index, &["std/prelude/bits", "std/prelude/int_arith_wide"]),
        Vec::<String>::new()
    );
}
