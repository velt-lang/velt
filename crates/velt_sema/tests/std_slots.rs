//! Under `velt dev` std's classes have the same tables whatever else of std a program loads: velt_sema's list of
//! the methods another module's class overrides (`collect::std_slots`), beside std.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::programs::{load_src, repo_root};
use velt_sema::hir::{AdtDef, Def, Program};
use velt_sema::OVERRIDDEN_ACROSS_STD;

/// The std modules that declare a class extending another, as the program imports them.
fn with_subclasses() -> Vec<String> {
    let std = repo_root().join("std");
    let mut out = vec![];
    let mut dirs = vec![std.clone()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(&dir).expect("std").flatten() {
            let path = e.path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                dirs.push(path);
            } else if name.ends_with(".velt") && !name.ends_with(".test.velt") {
                let src = std::fs::read_to_string(&path).expect("a std file");
                let extends = |l: &str| l.contains("class ") && l.contains(" extends ");
                if src.lines().any(extends) {
                    let rel = path.strip_prefix(&std).unwrap().with_extension("");
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    out.push(rel.trim_end_matches("/index").to_string());
                }
            }
        }
    }
    out.sort();
    out
}

fn checked(modules: &[String], jit: bool) -> Program {
    let lines = modules.iter().map(|m| format!("import \"velt/{m}\";\n"));
    let src = lines.collect::<String>() + "function main() { console.log(\"a\"); }\n";
    let l = load_src(&src);
    let opts = velt_sema::CheckOptions {
        jit,
        ..Default::default()
    };
    let (p, d) = velt_sema::check_with(&l.modules, l.root, opts);
    assert!(!d.iter().any(|d| d.is_error()), "{}", l.render(&d));
    p.expect("a program")
}

/// Std's classes, but for those no value of the program is of: they have no table.
fn classes(p: &Program) -> impl Iterator<Item = &AdtDef> {
    p.defs.iter().filter_map(|d| match d {
        Def::Adt(a) if a.name.starts_with("std/") && !a.absent => Some(a),
        _ => None,
    })
}

/// The names of the methods in the slots of a class.
fn slots(p: &Program, a: &AdtDef) -> Vec<String> {
    let name = |d: &velt_sema::hir::DefId| match p.def(*d) {
        Def::Fn(f) => f.name.rsplit("::").next().unwrap_or_default().to_string(),
        _ => String::new(),
    };
    // (`Error.cause` has a slot only beside the class that overrides it: `OVERRIDDEN_ACROSS_STD`.)
    let is_cause = |name: &String| name.ends_with("cause");
    (a.vtable.iter().map(name))
        .filter(|name| !is_cause(name))
        .collect()
}

#[test]
fn a_class_of_std_s_has_the_same_table_whatever_is_loaded() {
    let all = with_subclasses();
    assert!(all.len() > 30, "{all:?}");
    let whole = checked(&all, true);
    let tables: BTreeMap<&str, Vec<String>> = (classes(&whole))
        .map(|a| (a.name.as_str(), slots(&whole, a)))
        .collect();
    let mut wrong = BTreeSet::new();
    let mut alone: Vec<String> = all.clone();
    let of = |c: &str| c.split("::").next().unwrap()[4..].to_string();
    alone.extend(OVERRIDDEN_ACROSS_STD.iter().map(|(class, _)| of(class)));
    alone.sort();
    alone.dedup();
    for module in alone {
        let few = checked(std::slice::from_ref(&module), true);
        for a in classes(&few) {
            // (One the whole program has no value of has none there.)
            let had = slots(&few, a);
            if let Some(has) = tables.get(a.name.as_str()).filter(|has| had != **has) {
                wrong.insert(format!("{}: {had:?} alone, {has:?} beside all", a.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// With all of std loaded no class has a slot for the list alone: what is in it is overridden somewhere.
#[test]
fn the_list_has_no_method_that_nothing_overrides() {
    let all = with_subclasses();
    let (listed, needed) = (checked(&all, true), checked(&all, false));
    let of = |p: &Program| -> BTreeMap<String, Vec<String>> {
        (classes(p).map(|a| (a.name.clone(), slots(p, a)))).collect()
    };
    let needed = of(&needed);
    let more: Vec<_> = (of(&listed).into_iter())
        .filter(|(class, slots)| needed.get(class).is_some_and(|n| n != slots))
        .collect();
    assert!(more.is_empty(), "{more:#?}");
}

/// A built program has the slots it needs alone.
#[test]
fn a_built_program_has_no_slot_for_what_it_does_not_load() {
    let class = "std/lang/bytes/view_bytes::ViewBytes";
    let module = ["lang/bytes/view_bytes".to_string()];
    let of = |jit| {
        let p = checked(&module, jit);
        let a = classes(&p).find(|a| a.name == class).expect("ViewBytes");
        a.vtable.len()
    };
    assert!(of(false) < of(true));
}
