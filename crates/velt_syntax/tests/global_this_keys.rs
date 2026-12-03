//! `[globalThis.Symbol.<name>]` is the well-known symbol's key only in a module that declares no
//! value named `globalThis` (#4384): where one does, the key reads the expression, as the
//! name's scopes decide, wherever the declaration is (in a template's `${…}`, after a regular
//! expression with a backtick, after the key).

mod common;

use common::*;

/// Does `src` read a key `[globalThis.Symbol.iterator]` as the well-known symbol's?
fn well_known(src: &str) -> bool {
    format!("{:?}", parse_ok(src)).contains("\"[Symbol.iterator]\"")
}

const KEY: &str = "const k = [1][globalThis.Symbol.iterator]();\n";

#[test]
fn a_module_without_the_name_declared_reads_the_well_known_key() {
    assert!(well_known(KEY));
    // Reads of the global object and the name as a property or in text declare nothing.
    for other in [
        "const g = globalThis;",
        "const o = { globalThis: 1 }; const v = o.globalThis;",
        "type T = { globalThis: number };",
        "// globalThis\nconst s = \"globalThis\";",
        "const t = `${globalThis}`;",
        "const re = /globalThis`/;",
        "function f(g: (globalThis: number) => void): void {}",
    ] {
        assert!(well_known(&format!("{other}\n{KEY}")), "{other}");
    }
}

#[test]
fn a_declaration_anywhere_in_the_module_keeps_the_expression() {
    for decl in [
        "function f(globalThis: number): void {}",
        "const globalThis = 1;",
        "const { globalThis } = { globalThis: 1 };",
        "function f({ globalThis }: { globalThis: number }): void {}",
        "try {} catch (globalThis) {}",
        "import { G as globalThis } from \"./m\";",
        "import * as globalThis from \"./m\";",
        "function globalThis(): void {}",
        "class C { m(globalThis: number): void {} }",
        "const o = { m(globalThis: number): void {} };",
        "const f = (globalThis: number): number => globalThis;",
        "const s = `${((globalThis: number): number => globalThis)(1)}`;",
        "const re = /`/;\nfunction f(globalThis: number): void {}\nconst q = `end`;",
    ] {
        assert!(!well_known(&format!("{KEY}{decl}")), "after: {decl}");
        assert!(!well_known(&format!("{decl}\n{KEY}")), "before: {decl}");
    }
}

#[test]
fn the_plain_spelling_is_the_well_known_key_beside_a_declaration() {
    let src = "function f(globalThis: number): void {}\nconst k = [1][Symbol.iterator]();";
    assert!(well_known(src));
}
