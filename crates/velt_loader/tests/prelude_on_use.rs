//! The rules for a prelude module loaded on use (#2248; std/prelude/on_use.velt states them),
//! checked for every module std/prelude/on_use.velt lists:
//!
//! 1. it changes no type relation: no `extend … implements` (the std index's `implements`);
//! 2. the compiler never names what it adds: no export or `extend` member of it is a string
//!    literal (`"name"`) in velt_sema's or velt_vir's sources, unless [`REVIEWED`] says why that
//!    literal cannot reach the module (a list of Node's names, or a hook row, which demands its
//!    module). The scan cannot tell receivers apart (`"join"` is also `string`'s), so each
//!    literal is reviewed once, and an entry that no longer matches fails too;
//! 3. a key known only at run time reaches none of its members without std code naming them:
//!    `in` and `Reflect.has` on a built-in answer from fixed lists of Node's names
//!    (velt_sema `js_protos`, velt_vir `any_has_builtin`), a run-time key read of a built-in's
//!    member is not supported (#924), and a call through `any` by a written name dispatches
//!    through std code naming the member, which the loader's scan of loaded code finds. Nothing
//!    here to check per module; #924's issue carries the rule for the path it adds;
//! 4. the conditional global of its name (std/prelude/global) imports it for a program that
//!    mentions any of what it adds, and a std file that calls one of its members imports it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use velt_loader::std_index::{self, ModuleIndex, StdIndex};

/// Compiler string literals naming something an on-use module adds, each reviewed: (the name,
/// the file below `crates/`, why the literal does not need the module loaded).
const REVIEWED: &[(&str, &str, &str)] = &[];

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

/// Every `"identifier"` literal in the compiler crates' sources: (name, file below `crates/`).
fn compiler_literals() -> BTreeSet<(String, String)> {
    let crates = repo().join("crates");
    let mut out = BTreeSet::new();
    let mut dirs = vec![crates.join("velt_sema/src"), crates.join("velt_vir/src")];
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
    }
    out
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

/// Rule 4: a module's conditional global names everything it adds.
#[test]
fn every_module_loaded_on_use_has_a_global_naming_what_it_adds() {
    let index = std_index::load(&repo().join("std"), None);
    for path in on_use_list() {
        let m = module(&index, &path);
        let name = path.rsplit('/').next().unwrap();
        let global = repo().join(format!("std/prelude/global/{name}.velt"));
        let src = std::fs::read_to_string(&global).unwrap_or_else(|e| panic!("{global:?}: {e}"));
        let import = format!("import \"velt/prelude/{name}\";");
        assert!(src.contains(&import), "{global:?}: no `{import}`");
        let words: BTreeSet<&str> = (src.lines())
            .find_map(|l| l.strip_prefix("// load when ")?.split_once(" uses: "))
            .map(|(_, words)| words.split(' ').collect())
            .unwrap_or_else(|| panic!("{global:?}: no `load when` line"));
        let added: BTreeSet<&str> = (m.exports.iter().map(|e| e.name.as_str()))
            .chain(m.extends.iter().map(|e| e.member.as_str()))
            .collect();
        assert_eq!(words, added, "{global:?}");
    }
}

/// Rule 4: a std file that calls a member of a module loaded on use imports the module, when no
/// other std module adds a member of that name.
#[test]
fn std_imports_the_modules_loaded_on_use_it_calls() {
    let std = repo().join("std");
    let index = std_index::load(&std, None);
    let listed = on_use_list();
    let mut found = vec![];
    for path in &listed {
        let only_there = |member: &str| {
            let adds = |m: &ModuleIndex| m.extends.iter().any(|e| e.member == member);
            let all = || index.packages.iter().flat_map(|p| &p.modules);
            !all().any(|m| m.path != *path && adds(m))
        };
        let members: BTreeSet<String> = (module(&index, path).extends.iter())
            .filter(|e| only_there(&e.member))
            .map(|e| e.member.clone())
            .collect();
        let import = format!("\"velt/{}\"", path.strip_prefix("std/").unwrap());
        let mut dirs = vec![std.clone()];
        while let Some(dir) = dirs.pop() {
            for file in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
                if file.is_dir() {
                    dirs.push(file);
                    continue;
                }
                let own = file
                    == std
                        .join(path.strip_prefix("std/").unwrap())
                        .with_extension("velt");
                if own || file.extension().is_none_or(|e| e != "velt") {
                    continue;
                }
                let src = std::fs::read_to_string(&file).unwrap();
                let code = src.lines().filter(|l| {
                    let l = l.trim_start();
                    !l.starts_with("//") && !l.starts_with('*') && !l.starts_with("/*")
                });
                for line in code {
                    let calls = members.iter().find(|m| line.contains(&format!(".{m}(")));
                    if let Some(m) = calls.filter(|_| !src.contains(&import)) {
                        found.push(format!(
                            "{}: calls `{m}` without importing {import}",
                            file.display()
                        ));
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// The std modules `from` imports, directly or through others, `from` included.
fn import_closure(index: &StdIndex, from: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![from.to_string()];
    while let Some(path) = todo.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let found = index.packages.iter().flat_map(|p| &p.modules);
        if let Some(m) = found.into_iter().find(|m| m.path == path) {
            todo.extend(m.imports.iter().filter(|i| i.starts_with("std/")).cloned());
        }
    }
    seen
}

/// Rule 4, for a hook's module, which a check demands in its middle (`hookCall`): a module
/// loaded on use that it imports, directly or through others, can't be added there (it extends
/// built-in types, which the (a1) rule refuses), so the program would be checked again with it
/// up front. A std file that calls such a hook imports the module itself, so it is in the
/// program's first load whenever the hook can be demanded (a program that connects with TLS
/// reaches the record layer's bit methods, #4761).
#[test]
fn std_calling_a_hook_imports_the_modules_loaded_on_use_it_reaches() {
    let std = repo().join("std");
    let index = std_index::load(&std, None);
    let listed = on_use_list();
    let mut reached: Vec<(String, String)> = vec![];
    for hook in velt_common::std_hooks::HOOKS {
        let closure = import_closure(&index, &hook.module());
        for on_use in listed.iter().filter(|p| closure.contains(*p)) {
            reached.push((hook.name.to_string(), on_use.clone()));
        }
    }
    let mut found = vec![];
    let mut dirs = vec![std.clone()];
    while let Some(dir) = dirs.pop() {
        for file in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
            if file.is_dir() {
                dirs.push(file);
                continue;
            }
            if file.extension().is_none_or(|e| e != "velt") {
                continue;
            }
            let src = std::fs::read_to_string(&file).unwrap();
            for (hook, on_use) in &reached {
                let import = format!("\"velt/{}\"", on_use.strip_prefix("std/").unwrap());
                if src.contains(&format!("hookCall(\"{hook}\"")) && !src.contains(&import) {
                    found.push(format!(
                        "{}: calls hook `{hook}`, whose module reaches {on_use}, without importing {import}",
                        file.display()
                    ));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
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
