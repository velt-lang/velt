//! The (a1) rule (module docs) over the real std: the modules a reach-time hook would demand
//! today may be served in place; the rest is listed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use velt_common::SourceMap;

use super::*;
use crate::{load_program, LoadOptions};

fn real_std() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std")
}

/// The std modules a program of `src` loads, leaving what a demand serves to [`load_more`].
fn loaded(src: &str, sm: &mut SourceMap) -> crate::Loaded {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("main.velt");
    let mut diags = vec![];
    let opts = LoadOptions {
        std_root: Some(real_std()),
        root_source: Some(src.to_string()),
        demand_std: true,
        ..Default::default()
    };
    let l = load_program(sm, &root, opts, &mut diags).unwrap();
    assert!(diags.is_empty(), "{src}: {diags:?}");
    l
}

/// A read of a whole file needs the target's descriptor flags. Probing a re-export for
/// side effects reads its file too, so count the modules the loader actually kept.
#[test]
fn reading_a_file_leaves_out_other_file_apis_and_machine_statistics() {
    for (name, wait) in [("readFileSync", ""), ("readFile", "await ")] {
        let src = format!(
            r#"import {{ {name} }} from "velt/fs";
console.log({wait}{name}("input"));
"#
        );
        let program = loaded(&src, &mut SourceMap::default());
        assert!(program.modules.iter().any(|m| m.path == "std/fs/rt_files"));
        for module in &program.modules {
            let path = module.path.as_str();
            assert!(
                !matches!(
                    path,
                    "std/fs/mapped_file"
                        | "std/fs/stream_sched"
                        | "std/fs/rt"
                        | "std/os/machine"
                        | "std/os/sys_linux"
                ) && !path.starts_with("std/fs/paths/")
                    && !path.starts_with("std/fs/tree/"),
                "{name} loaded {path}"
            );
        }
    }
}

/// The modules a reach-time demand would load that break the rule, with the reason: the design
/// (#2161 §2) expected none. `velt/io/error`'s `IoError` extends the prelude's `Error`, a loaded
/// class, so loading it in place would change `Error`'s subclass closure. Until it is moved
/// (into the prelude, or `host_async` demands it through (a2)), `host_async` stays on its trigger
/// (`std/prelude/global/host_async.velt`) and is listed here: a new entry fails this test, and so
/// does one that is gone.
const KNOWN: &[&str] = &["host_async demands std/io/error: class `IoError` extends `Error`"];

/// Modules loaded on demand elsewhere that a program of `console.log` alone may load already on
/// some target, so a demand of them there serves nothing: `Mutex`'s lock, with which the writer of
/// stdout and stderr locks its shared buffer (`#thread-lock`, #2196), loaded with the writer on
/// Windows; on Linux and macOS it comes with the writer's on-demand module. Where such a program
/// doesn't load one of them, its demand is checked as any other.
const LOADED_WITH_HELLO_ON_SOME_TARGET: &[&str] = &["std/lang/hooks/mutex"];

/// `{ ...r }`'s module for a program that can define properties on records
/// (std/lang/record/spread_defined.velt), which sema demands only where `Record` has the method
/// std/lang/record/spread_takes.velt adds (loaded with the record-symbols global), is served in
/// place there: a demand refused for an `extend` throws the check away mid-way.
#[test]
fn the_spread_of_a_record_with_defined_properties_is_served_in_place() {
    let mut sm = SourceMap::default();
    let src = "const r: Record<string, number> = {};\n\
               Object.defineProperty(r, \"g\", { value: 1 });\n";
    let mut l = loaded(src, &mut sm);
    let takes = "std/lang/record/spread_takes";
    assert!(
        l.modules.iter().any(|m| m.path == takes),
        "{takes} not loaded"
    );
    let opts = LoadOptions {
        std_root: Some(real_std()),
        demand_std: true,
        refuse_out_of_rule: true,
        ..Default::default()
    };
    let mut diags = vec![];
    let path = velt_common::std_module!(lang_record_spread_defined);
    let batch = crate::load_more(
        &mut sm,
        &mut l.state,
        &l.modules,
        &[path.to_string()],
        &opts,
        &mut diags,
    );
    assert!(diags.is_empty(), "{diags:?}");
    assert!(batch.refused.is_empty(), "{:?}", batch.refused);
    assert!(batch.modules.iter().any(|m| m.path == path), "{path}");
}

/// The global module of `Proxy`, which a program whose casts make views demands once its bodies
/// are checked (velt_sema `object_view_demand.rs`), is served in place: one module it brings that
/// can't be starts the check over, and each of its rounds then checks more.
#[test]
fn proxy_is_served_in_place_to_a_program_with_views() {
    let mut sm = SourceMap::default();
    let src = "interface A { p: number; q: string }\n\
               const a: A = { p: 1, q: \"\" };\n\
               const b = a as unknown as { p: number };\n\
               b.p = 2;\n\
               console.log(a.p);\n";
    let mut l = loaded(src, &mut sm);
    let path = "std/prelude/global/proxy";
    assert!(l.modules.iter().all(|m| m.path != path), "{path} is loaded");
    let opts = LoadOptions {
        std_root: Some(real_std()),
        demand_std: true,
        refuse_out_of_rule: true,
        ..Default::default()
    };
    let mut diags = vec![];
    let batch = crate::load_more(
        &mut sm,
        &mut l.state,
        &l.modules,
        &[path.to_string()],
        &opts,
        &mut diags,
    );
    assert!(diags.is_empty(), "{diags:?}");
    assert!(batch.refused.is_empty(), "{:?}", batch.refused);
    assert!(batch.modules.iter().any(|m| m.path == path), "{path}");
}

#[test]
fn every_module_a_reach_time_hook_demands_may_be_served_in_place() {
    let index = load(&real_std(), None);
    let by_path = |p: &str| {
        index
            .packages
            .iter()
            .flat_map(|pk| &pk.modules)
            .find(|m| m.path == p)
            .unwrap_or_else(|| panic!("{p} is not in the index"))
    };
    let mut problems = vec![];
    // What each demand serves after a program that demanded nothing.
    let mut demands: Vec<(&str, BTreeSet<String>)> = vec![];
    for path in velt_common::std_hooks::ON_DEMAND_MODULES {
        let mut sm = SourceMap::default();
        let mut l = loaded("console.log(\"hello\");\n", &mut sm);
        if l.modules.iter().any(|m| m.path == *path) {
            assert!(
                LOADED_WITH_HELLO_ON_SOME_TARGET.contains(path),
                "{path}: loaded by a program of `console.log` alone, so its demand serves nothing"
            );
            continue;
        }
        let opts = LoadOptions {
            std_root: Some(real_std()),
            demand_std: true,
            ..Default::default()
        };
        let mut diags = vec![];
        let batch = crate::load_more(
            &mut sm,
            &mut l.state,
            &l.modules,
            &[path.to_string()],
            &opts,
            &mut diags,
        );
        assert!(diags.is_empty(), "{path}: {diags:?}");
        assert!(batch.modules.iter().any(|m| m.path == *path), "{path}");
        demands.push((path, batch.modules.into_iter().map(|m| m.path).collect()));
    }
    // `host_async`'s, by the modules its trigger loads on top of a program that has no host call.
    let mut sm = SourceMap::default();
    let base: BTreeSet<String> = loaded("console.log(\"hello\");\n", &mut sm)
        .modules
        .into_iter()
        .map(|m| m.path)
        .collect();
    let mut sm = SourceMap::default();
    let host = "declare host(\"m\") async function f(): Promise<void>;\nconsole.log(\"hi\");\n";
    let with: BTreeSet<String> = loaded(host, &mut sm)
        .modules
        .into_iter()
        .map(|m| m.path)
        .filter(|p| p.starts_with("std/"))
        .collect();
    demands.push(("host_async", with.difference(&base).cloned().collect()));
    for (global, added) in &demands {
        eprintln!("{global}: {added:?}");
        for m in added
            .iter()
            .filter(|m| !m.starts_with("std/prelude/global/"))
        {
            let module = by_path(m);
            if !module.in_place() {
                let why: Vec<String> = module.violations.iter().map(|v| v.to_string()).collect();
                problems.push(format!("{global} demands {m}: {}", why.join("; ")));
            }
        }
    }
    assert_eq!(problems, KNOWN);
    // The hooks each demand is for are among what it loads.
    for (module, hook) in [
        ("std/lang/hooks/number_text", "int_text"),
        ("std/lang/hooks/number_write", "number_write"),
        ("std/lang/hooks/number_float", "float_text"),
        ("std/host/promise", "host_await"),
    ] {
        assert!(by_path(module).hooks.iter().any(|h| h == hook), "{module}");
    }
}

/// With std up front (`VELT_EAGER_STD`), the module of every hook of the compiler is loaded, or a
/// check may still demand it (`crate::loaded_up_front`) and gets it, or is told to start again with
/// it: no hook is left that such a check can't have.
#[test]
fn every_hook_s_module_is_loaded_up_front_or_may_be_demanded() {
    let mut sm = SourceMap::default();
    let tmp = tempfile::tempdir().unwrap();
    let opts = |src: Option<&str>| LoadOptions {
        std_root: Some(real_std()),
        root_source: src.map(str::to_string),
        demand_std: false,
        refuse_out_of_rule: true,
        ..Default::default()
    };
    let mut diags = vec![];
    let hello = opts(Some("console.log(\"hello\");\n"));
    let mut l = load_program(&mut sm, &tmp.path().join("main.velt"), hello, &mut diags).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    let mut have: BTreeSet<String> = l.modules.iter().map(|m| m.path.clone()).collect();
    let hooks: BTreeSet<String> = (velt_common::std_hooks::HOOKS.iter())
        .map(|h| h.module().to_string())
        .collect();
    let mut demanded = 0;
    for path in hooks {
        if have.contains(&path) {
            continue;
        }
        assert!(
            !crate::loaded_up_front(&path),
            "{path} is to be loaded up front, and isn't"
        );
        demanded += 1;
        let batch = crate::load_more(
            &mut sm,
            &mut l.state,
            &l.modules,
            std::slice::from_ref(&path),
            &opts(None),
            &mut diags,
        );
        assert!(diags.is_empty(), "{path}: {diags:?}");
        have.extend(batch.modules.into_iter().map(|m| m.path));
        assert!(
            have.contains(&path) || !batch.refused.is_empty(),
            "{path} is demanded, and neither served nor refused"
        );
    }
    assert!(demanded > 20, "{demanded} hooks' modules to demand");
}

/// The modules the rule sends through a new round ((a2)), with the reasons: printed for the
/// record (`cargo test -p velt_loader std_index::rule -- --nocapture`), and checked for the kinds
/// of module the design names.
#[test]
fn modules_that_may_not_be_served_in_place() {
    let index = load(&real_std(), None);
    let modules: Vec<&ModuleIndex> = index.packages.iter().flat_map(|p| &p.modules).collect();
    let failing: Vec<&&ModuleIndex> = modules.iter().filter(|m| !m.in_place()).collect();
    for m in &failing {
        let why: Vec<String> = m.violations.iter().map(|v| v.to_string()).collect();
        eprintln!("{}: {}", m.path, why.join("; "));
    }
    eprintln!(
        "{} of {} modules may not be served in place",
        failing.len(),
        modules.len()
    );
    let path_of = |p: &str| *modules.iter().find(|m| m.path == p).unwrap();
    // The prelude's `extend` modules (the design's "all the `extend` modules").
    for path in [
        "std/prelude/string",
        "std/prelude/array",
        "std/prelude/number",
    ] {
        let m = path_of(path);
        assert!(!m.extends.is_empty(), "{path}");
        assert!(
            m.violations
                .iter()
                .all(|v| matches!(v, Violation::ExtendsForeignType { .. })),
            "{path}: {:?}",
            m.violations
        );
    }
    // A subclass of a prelude class.
    assert_eq!(
        path_of("std/prelude/assert").violations,
        [Violation::SubclassesForeignClass {
            class: "AssertionError".into(),
            base: "Error".into()
        }]
    );
    // velt/simd only adds methods to the built-in vector types (`extend u8x16 { … }`, no type
    // parameters, no `implements`), which may be served in place (#3634; the checker checks
    // they shadow nothing: velt_sema `collect::vector_extends`).
    for path in [
        "std/simd/bytes",
        "std/simd/floats",
        "std/simd/masks",
        "std/simd/words",
    ] {
        let m = path_of(path);
        assert!(!m.extends.is_empty(), "{path}");
        assert!(m.in_place(), "{path}: {:?}", m.violations);
    }
    // A global's import line, and the hook modules, are served in place.
    for path in ["std/prelude/global/to_fixed", "std/lang/hooks/any_record"] {
        assert!(path_of(path).in_place(), "{path}");
    }
}

fn local_subclass(class: &str, base: &str) -> Vec<Violation> {
    vec![Violation::SubclassesForeignClass {
        class: class.into(),
        base: base.into(),
    }]
}

/// Each reason of the rule, on hand-written modules.
#[test]
fn each_reason_of_the_rule() {
    let tmp = tempfile::tempdir().unwrap();
    let files = [
        (
            "ok",
            "import { Base } from \"velt/x\";\n\
             export struct P { x: i64 }\nexport class C implements Base { n: i64 = 0; }\n\
             class D extends C {}\nextend P { len(): i64 { return this.x; } }\n\
             interface I { f(): i64; }\nenum E { A }\ntype T = i64;\n\
             export const K = 1;\nexport function f(): i64 { return K; }\n",
            vec![],
        ),
        (
            "script",
            "export function f(): void {}\nf();\n",
            vec![Violation::TopLevelStatements],
        ),
        (
            "extend",
            "extend<T> T { a(): void {} }\nextend<T> Array<T> { b(): void {} }\n\
             extend Array<u8> implements I { c(): void {} }\n",
            vec![
                Violation::ExtendsForeignType { ty: "*".into() },
                Violation::ExtendsForeignType { ty: "Array".into() },
            ],
        ),
        (
            // Methods added to a built-in vector type are allowed; with `implements` they are
            // not (an interface implementation changes what other code sees).
            "extend_vector",
            "extend u8x16 { a(): void {} }\nextend mask8x16 { b(): void {} }\n\
             extend i32x4 implements I { c(): void {} }\n",
            vec![Violation::ExtendsForeignType { ty: "i32x4".into() }],
        ),
        (
            "subclass",
            "import { Base } from \"velt/x\";\nexport class C extends Base {}\n",
            vec![Violation::SubclassesForeignClass {
                class: "C".into(),
                base: "Base".into(),
            }],
        ),
        (
            "merge",
            "interface I { a(): void; }\ninterface I { b(): void; }\n",
            vec![Violation::MergesInterface { name: "I".into() }],
        ),
        (
            "extend_alias",
            "export type V = V;\nextend V { a(): void {} }\n",
            vec![Violation::ExtendsForeignType { ty: "V".into() }],
        ),
        (
            "subclass_alias",
            "type B = Error;\nclass C extends B {}\n",
            vec![Violation::SubclassesForeignClass {
                class: "C".into(),
                base: "B".into(),
            }],
        ),
        (
            "local_subclass",
            "export function f(): void { class L extends Error {} }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_binding",
            "export function f(): void { const L = class extends Error {}; }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_method",
            "export class K { m(): void { if (true) { class L extends Error {} } } }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_arrow",
            "export const g = (): void => { class L extends Error {} };\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_arrow_default",
            "export const g = (x: i64 = (() => { class L extends Error {} return 1; })()): i64 => x;\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_object_method",
            "export const o = { *[Symbol.iterator]() { class L extends Error {} } };\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_switch",
            "export function f(n: i64): void { switch (n) { case 1: class L extends Error {} } }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_alias_shadows_own_class",
            "class Base {}\nexport function f(): void { type Base = Error; class L extends Base {} }\n",
            local_subclass("L", "Base"),
        ),
        (
            "local_class_of_another_function",
            "function f(): void { class Error {} }\n\
             export function g(): void { class L extends Error {} }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_static_block",
            "export class K { static { class L extends Error {} } }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_field",
            "export class K { f: () => void = () => { class L extends Error {} }; }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_interface_default",
            "export interface I { m(): void { class L extends Error {} } }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_destructuring_default",
            "export function f(): void {\n\
             const [a = () => { class L extends Error {} }] = [];\n\
             }\n",
            local_subclass("L", "Error"),
        ),
        (
            "local_in_parameter_pattern",
            "export function f({ a = () => { class L extends Error {} } }: T): void {}\n",
            local_subclass("L", "Error"),
        ),
        (
            "extend_interface_of_a_namespace",
            "namespace N { export interface I { a(): void; } }\nextend N.I { z(): void {} }\n",
            vec![],
        ),
        (
            "extend_alias_of_a_namespace",
            "namespace N { export type A = string; }\nextend N.A { z(): void {} }\n",
            vec![Violation::ExtendsForeignType { ty: "N.A".into() }],
        ),
        (
            "local_own",
            "class Own {}\n\
             export function f(): void {\n\
             class A extends Own {}\n\
             function g(): void { class B extends A {} }\n\
             try { class D {} class E extends D {} } catch { class D {} class E extends D {} }\n\
             interface I { a(): void; }\n\
             }\n\
             export function h(): void { interface I { b(): void; } }\n",
            vec![],
        ),
        (
            "merge_in_namespace",
            "namespace N { export interface I { a(): void; } }\n\
             namespace N { export interface I { b(): void; } }\n",
            vec![Violation::MergesInterface { name: "N.I".into() }],
        ),
        (
            "merge_in_nested_namespace",
            "namespace A.B { export interface I { a(): void; } }\n\
             namespace A { export namespace B { export interface I { b(): void; } } }\n",
            vec![Violation::MergesInterface {
                name: "A.B.I".into(),
            }],
        ),
        (
            "same_name_in_two_namespaces",
            "interface I { a(): void; }\n\
             namespace M { export interface I { b(): void; } }\n\
             namespace N { export interface I { c(): void; } }\n",
            vec![],
        ),
        (
            "merge_in_body",
            "export function f(): void {\n\
             interface I { a(): void; }\n\
             interface I { b(): void; }\n\
             }\n",
            vec![Violation::MergesInterface { name: "I".into() }],
        ),
        (
            "global",
            "declare global { interface Array<T> { x(): void; } }\n",
            vec![Violation::AugmentsGlobal],
        ),
        (
            "augment",
            "declare module \"velt/x\" { interface Base { y(): void; } }\n",
            vec![Violation::AugmentsModule {
                spec: "velt/x".into(),
            }],
        ),
    ];
    for (name, src, _) in &files {
        std::fs::write(tmp.path().join(format!("{name}.velt")), src).unwrap();
    }
    let index = load(tmp.path(), None);
    for (name, src, want) in &files {
        let path = format!("std/{name}");
        // A case the parser rejects would test its recovery, not the rule.
        let (_, diags) = velt_syntax::parse_file(crate::std_ast::NO_FILE, src);
        assert!(diags.is_empty(), "{path}: {diags:?}");
        let m = index.packages[0]
            .modules
            .iter()
            .find(|m| m.path == path)
            .unwrap();
        assert_eq!(&m.violations, want, "{path}");
    }
}
