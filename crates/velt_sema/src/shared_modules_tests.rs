//! Each source rewrite hands on a module it leaves alone as it is (`SourceModule::ast` is shared),
//! and copies the one it changes: a program with one module that needs a rewrite once had the
//! syntax trees of all its modules and of std's copied by each of them.

use std::sync::Arc;

use crate::SourceModule;

fn module(path: &str, src: &str) -> SourceModule {
    let file = velt_common::FileId(path.len() as u32);
    let (ast, diags) = velt_syntax::parse_file(file, src);
    assert!(diags.iter().all(|d| !d.is_error()), "{diags:?}");
    SourceModule {
        path: path.into(),
        is_std: false,
        package: None,
        worker_class: Default::default(),
        extra: false,
        file,
        ast: ast.into(),
        imports: vec![("./plain".into(), "plain".into())].into(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
    }
}

/// A module no rewrite has anything to do in, though it declares one of everything.
const PLAIN: &str = "export interface Shape { area(): number; name: string }
export class Square implements Shape {
  name = \"square\";
  constructor(private side: number) {}
  area(): number { return this.side * this.side; }
}
export type Id = { id: number };
export enum Kind { A, B }
export const twice = (n: number): number => n * 2;
export function total(xs: number[]): number { let t = 0; for (const x of xs) { t += x; } return t; }
";

type Rewrite = fn(&[SourceModule]) -> Option<Vec<SourceModule>>;

#[test]
fn a_rewrite_copies_only_the_modules_it_changes() {
    let cases: [(&str, &str, Rewrite); 14] = [
        ("chunks", "console.log(1); export const a = [1]; console.log(a);", |m| {
            crate::module_chunks::split(m, 0).modules
        }),
        ("asserted targets", "function f(o: { n?: number }) { o.n! += 1; }", |m| {
            crate::asserted_targets::rewrite(m, &Default::default()).modules
        }),
        ("destructuring", "const [a, b] = [1, 2]; function f() { return a + b; }", |m| {
            crate::module_destructure::rewrite(m)
        }),
        ("namespaces", "namespace N { export interface A { a: number } }", |m| {
            crate::namespaces::flatten(m).0
        }),
        ("merged interfaces", "interface A { a: number } interface A { b: number }", |m| {
            crate::interface_merge::rewrite(m).0
        }),
        ("call signatures", "interface F { (x: number): number }", |m| {
            crate::call_sigs::rewrite(m, None).0
        }),
        ("generic arrows", "const id = <T>(x: T): T => x;", |m| {
            crate::generic_arrows::lift(m, &Default::default()).map(|l| l.modules)
        }),
        ("overloads", "function f(x: number): number; function f(x: string): string; function f(x: any): any { return x; }", |m| {
            crate::overloads::rewrite(m).map(|o| o.modules)
        }),
        ("recursive aliases", "type Tree = { left?: Tree; n: number };", |m| {
            crate::recursive_aliases::rewrite(m).0
        }),
        ("globalThis", "function f() { (globalThis as { k?: number }).k = 1; }", |m| {
            crate::global_this::rewrite(m, &Default::default()).2
        }),
        ("accessors", "function f() { const o = { a: 1 }; Object.defineProperty(o, \"b\", { get() { return 1; } }); return o; }", |m| {
            crate::defined_accessors::rewrite(m, &Default::default()).1
        }),
        ("initializers", "class C { a = 1; b = new D(this); } class D { constructor(c: C) {} }", |m| {
            crate::enum_keys::rewrite(m, &Default::default())
        }),
        ("parameters", "const f = (n: number) => { n += 1; return n; };", |m| {
            crate::param_copies::rewrite(m, &Default::default()).map(|c| c.modules)
        }),
        ("nested functions", "function f(n: number) { function g() { return n; } return g(); }", |m| {
            crate::nested_closures::rewrite(m, &Default::default()).map(|c| c.modules)
        }),
    ];
    for (what, src, rewrite) in cases {
        let modules = [module("plain", PLAIN), module("main", src)];
        let out = rewrite(&modules);
        let out = out.unwrap_or_else(|| panic!("{what}: nothing rewritten"));
        assert!(Arc::ptr_eq(&out[0].ast, &modules[0].ast), "{what}: copied");
        assert!(!Arc::ptr_eq(&out[1].ast, &modules[1].ast), "{what}: kept");
    }
}
