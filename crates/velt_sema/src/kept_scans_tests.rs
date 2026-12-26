//! Which modules a reload asks a source scan of, and that the rewrites hand on the trees they made
//! for the others.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::{each, map, with, Scans};
use crate::SourceModule;

fn module(file: u32, src: &str) -> SourceModule {
    let (ast, diags) = velt_syntax::parse_file(velt_common::FileId(file), src);
    assert!(diags.iter().all(|d| !d.is_error()), "{diags:?}");
    SourceModule {
        path: format!("m{file}"),
        is_std: false,
        package: None,
        worker_class: Default::default(),
        extra: false,
        file: velt_common::FileId(file),
        ast: ast.into(),
        imports: Default::default(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
    }
}

#[test]
fn a_scan_is_asked_again_only_of_a_new_tree_or_when_told_something_else() {
    let mut modules = vec![module(0, "let a = 1;"), module(1, "let b = 1; let c = 2;")];
    let asked = AtomicUsize::new(0);
    let mut scans = Scans::default();
    let mut round = |modules: &[SourceModule], told: [u32; 2]| {
        asked.store(0, Ordering::Relaxed);
        let work: Vec<_> = (modules.iter().enumerate())
            .map(|(i, m)| (i, m, told[i]))
            .collect();
        let found = with(&mut scans, || {
            map("items", &work, |(_, m, told)| {
                asked.fetch_add(1, Ordering::Relaxed);
                (m.ast.items.len(), *told)
            })
        });
        let found: Vec<_> = found.iter().map(|f| **f).collect();
        (found, asked.load(Ordering::Relaxed))
    };
    let items = |ms: &[SourceModule]| [ms[0].ast.items.len(), ms[1].ast.items.len()];
    let [a, b] = items(&modules);
    assert_eq!(round(&modules, [7, 7]), (vec![(a, 7), (b, 7)], 2));
    assert_eq!(round(&modules, [7, 7]), (vec![(a, 7), (b, 7)], 0));
    assert_eq!(round(&modules, [7, 8]), (vec![(a, 7), (b, 8)], 1));
    modules[0] = module(0, "function f() {} let a = 1;");
    let [now, _] = items(&modules);
    assert_ne!(now, a);
    assert_eq!(round(&modules, [7, 8]), (vec![(now, 7), (b, 8)], 1));
}

/// An answer the last reload did not ask for is let go, with the tree it holds.
#[test]
fn an_answer_no_longer_asked_for_goes() {
    let modules = [module(0, "let a = 1;")];
    let mut scans = Scans::default();
    with(&mut scans, || each("one", &modules, |_, _| ()));
    assert_eq!(Arc::strong_count(&modules[0].ast), 2);
    with(&mut scans, || each("another", &modules, |_, _| ()));
    assert_eq!(Arc::strong_count(&modules[0].ast), 2);
    with(&mut scans, || ());
    assert_eq!(Arc::strong_count(&modules[0].ast), 1);
}

/// A rewrite gives a module it changed the same tree as in the reload before, so that the next one
/// knows it again; without a reload asking, each run makes its own.
#[test]
fn a_rewrite_hands_on_the_tree_it_made_before() {
    let modules = [
        module(0, "function f(o: { n?: number }) { o.n! += 1; }"),
        module(1, "function g() {}"),
    ];
    let rewrite = || crate::asserted_targets::rewrite(&modules).modules;
    let mut scans = Scans::default();
    let first = with(&mut scans, rewrite).expect("one is rewritten");
    let again = with(&mut scans, rewrite).expect("one is rewritten");
    assert_eq!(scans.found(), 2);
    assert!(!Arc::ptr_eq(&first[0].ast, &modules[0].ast));
    assert!(Arc::ptr_eq(&first[0].ast, &again[0].ast));
    assert!(Arc::ptr_eq(&again[1].ast, &modules[1].ast));
    let alone = rewrite().expect("one is rewritten");
    assert!(!Arc::ptr_eq(&alone[0].ast, &first[0].ast));
}

/// So do those that add to a module what another one says: the tree is the one before as long as
/// that says the same.
#[test]
fn a_tree_with_what_another_module_adds_is_handed_on_while_that_stays() {
    let of = |value: &str, ty: &str| {
        module(
            1,
            &format!(
                "const KEY = Symbol(\"k\"); function brand(o: Cell) {{
  Object.defineProperty(o, KEY, {{ value: {value} }});
}}
function count() {{ (globalThis as {{ n?: {ty} }}).n = {value}; }}"
            ),
        )
    };
    let mut modules = [
        module(0, "interface Cell { a: number; }"),
        of("1", "number"),
    ];
    let mut scans = Scans::default();
    let mut brands = |ms: &[SourceModule]| {
        let out = with(&mut scans, || crate::defined_props::rewrite(ms).1);
        out.expect("`Cell` gets a member")[0].ast.clone()
    };
    let first = brands(&modules);
    assert!(!Arc::ptr_eq(&first, &modules[0].ast));
    assert!(Arc::ptr_eq(&first, &brands(&modules)));
    // A brand has its value's type, which another value of it keeps.
    modules[1] = of("2", "number");
    assert!(Arc::ptr_eq(&first, &brands(&modules)));
    modules[1] = of("\"two\"", "string");
    let now = brands(&modules);
    assert!(!Arc::ptr_eq(&first, &now));
    assert!(format!("{now:?}").contains("\"string\""), "{now:?}");

    let mut scans = Scans::default();
    let mut slots = |ms: &[SourceModule]| {
        let out = with(&mut scans, || crate::global_this::rewrite(ms).2);
        out.expect("a slot is made")[1].ast.clone()
    };
    let first = slots(&modules);
    assert!(first.items.len() > modules[1].ast.items.len());
    assert!(Arc::ptr_eq(&first, &slots(&modules)));
    modules[1] = of("3", "number");
    assert!(!Arc::ptr_eq(&first, &slots(&modules)));
}

/// And a module whose interface another one augments.
#[test]
fn a_tree_another_module_augments_is_handed_on_while_that_stays() {
    let of = |field: &str| {
        let src = format!("declare module \"./m0\" {{ interface Cell {{ {field}: string; }} }}");
        let mut m = module(1, &src);
        m.imports = vec![("./m0".to_string(), "m0".to_string())].into();
        m
    };
    let mut modules = [module(0, "export interface Cell { a: number; }"), of("b")];
    let mut scans = Scans::default();
    let mut merged = |ms: &[SourceModule]| {
        let (out, diags) = with(&mut scans, || crate::interface_merge::rewrite(ms));
        assert!(diags.is_empty(), "{diags:?}");
        let out = out.expect("`Cell` gets a member");
        [out[0].ast.clone(), out[1].ast.clone()]
    };
    let first = merged(&modules);
    assert!(format!("{:?}", first[0]).contains("\"b\""));
    let again = merged(&modules);
    assert!(Arc::ptr_eq(&first[0], &again[0]) && Arc::ptr_eq(&first[1], &again[1]));
    modules[1] = of("c");
    let now = merged(&modules);
    assert!(format!("{:?}", now[0]).contains("\"c\""), "{now:?}");
    assert!(!format!("{:?}", now[0]).contains("\"b\""), "{now:?}");
}
