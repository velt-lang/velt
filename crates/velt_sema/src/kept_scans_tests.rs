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
