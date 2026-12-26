//! Which std interfaces `in` answers as the program's (`in_std_types`): one of std/lang/dom's
//! whose values std never makes, and no other.

use velt_common::FileId;

use crate::SourceModule;

fn module(
    path: &str,
    file: u32,
    src: &str,
    is_std: bool,
    imports: &[(&str, &str)],
) -> SourceModule {
    let (ast, d) = velt_syntax::parse_file(FileId(file), src);
    assert!(d.is_empty(), "{d:?}");
    SourceModule {
        path: path.into(),
        is_std,
        package: None,
        worker_class: Default::default(),
        extra: false,
        file: FileId(file),
        ast: ast.into(),
        imports: imports
            .iter()
            .map(|(s, p)| (s.to_string(), p.to_string()))
            .collect(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
    }
}

const USE: &str = r#"
import { Probe } from "probe";
export function has(p: Probe, k: string): boolean { return k in p; }
export function lit(p: Probe): boolean { return "a" in p; }
"#;

/// The `in` errors of `USE` over a std module at `path` holding `std_src`.
fn in_errors(path: &str, std_src: &str) -> Vec<String> {
    let modules = [
        module("main", 0, USE, false, &[("probe", path)]),
        module(path, 1, std_src, true, &[]),
    ];
    let (_, diags) = crate::check(&modules, 0);
    diags
        .iter()
        .map(|d| d.message.clone())
        .filter(|m| m.contains("`in` with a key") || m.contains("cannot tell whether"))
        .collect()
}

#[test]
fn a_dom_interface_std_never_makes_is_answered_as_the_programs() {
    let errs = in_errors(
        "std/lang/dom/probe",
        "export interface Probe { a: string; m(): void; }",
    );
    assert!(errs.is_empty(), "{errs:#?}");
}

#[test]
fn a_dom_interface_a_std_class_implements_keeps_the_error() {
    let src = "export interface Probe { a: string; m(): void; }\nexport class Maker implements Probe { a = \"x\"; b = 1; m(): void {} }";
    let errs = in_errors("std/lang/dom/probe", src);
    assert_eq!(errs.len(), 2, "{errs:#?}");
}

#[test]
fn a_dom_interface_a_std_function_returns_keeps_the_error() {
    let errs = in_errors(
        "std/lang/dom/probe",
        "export interface Probe { a: string; m(): void; }\nexport function make(): Probe | null { return null; }",
    );
    assert_eq!(errs.len(), 2, "{errs:#?}");
}

#[test]
fn a_std_interface_outside_the_dom_subset_keeps_the_error() {
    let errs = in_errors(
        "std/lang/probe",
        "export interface Probe { a: string; m(): void; }",
    );
    assert_eq!(errs.len(), 2, "{errs:#?}");
}
