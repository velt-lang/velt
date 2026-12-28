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
    let rewrite = || crate::asserted_targets::rewrite(&modules, &Default::default()).modules;
    let mut scans = Scans::default();
    let first = with(&mut scans, rewrite).expect("one is rewritten");
    let again = with(&mut scans, rewrite).expect("one is rewritten");
    // Of each module, what is in it (`crate::to_rewrite`) and what the rewrite made of it.
    assert_eq!(scans.found(), 4);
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
        let out = with(&mut scans, || {
            crate::defined_props::rewrite(ms, &Default::default()).1
        });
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
        let out = with(&mut scans, || {
            crate::global_this::rewrite(ms, &Default::default()).2
        });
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

/// So does the overloads' rewrite, of a module with overloads, one that imports them and one whose
/// method overrides one of another module's, while what it is told of the others is the same.
#[test]
fn the_overloads_rewrite_hands_on_the_trees_it_made_before() {
    let lib = "export function f(a: number): number; export function f(a: string): string;
export function f(a: any): any { return a; }
export class Base { at(a: number): number; at(a: string): string; at(a: any): any { return a; } }";
    let sub = "import { Base } from \"./m0\";
export class Sub extends Base {
  override at(a: number): number; override at(a: string): string; override at(a: any): any { return a; }
}";
    let user = "import { f } from \"./m0\"; const x = f(1);";
    let imports = |mut m: SourceModule| {
        m.imports = vec![("./m0".to_string(), "m0".to_string())].into();
        m
    };
    let mut modules = vec![
        module(0, lib),
        imports(module(1, sub)),
        imports(module(2, user)),
        module(3, "let c = 1;"),
    ];
    let mut scans = Scans::default();
    let mut rewrite = |modules: &[SourceModule]| {
        let made = with(&mut scans, || crate::overloads::rewrite(modules));
        let made = made.expect("it has overloads").modules;
        let fresh = crate::overloads::rewrite(modules)
            .expect("the same")
            .modules;
        for (a, b) in made.iter().zip(&fresh) {
            assert_eq!(format!("{:?}", a.ast), format!("{:?}", b.ast));
        }
        made
    };
    let same = |a: &[SourceModule], b: &[SourceModule]| -> Vec<bool> {
        (a.iter().zip(b))
            .map(|(a, b)| Arc::ptr_eq(&a.ast, &b.ast))
            .collect()
    };
    let first = rewrite(&modules);
    assert_eq!(same(&first, &rewrite(&modules)), [true; 4]);
    // An edit of another module, and one of a body of the module with the overloads.
    modules[3] = module(3, "let c = 2;");
    assert_eq!(same(&first, &rewrite(&modules)), [true, true, true, false]);
    modules[0] = module(0, &lib.replace("return a;", "return (a);"));
    assert_eq!(same(&first, &rewrite(&modules)), [false, true, true, false]);
    // One signature more: whoever imports or overrides them is told another number.
    let more = "export function f(a: boolean): boolean; export function f(a: number)";
    modules[0] = module(0, &lib.replacen("export function f(a: number)", more, 1));
    assert_eq!(
        same(&first, &rewrite(&modules)),
        [false, true, false, false]
    );
    let less = lib.replace(
        "at(a: number): number; at(a: string): string; at(a: any)",
        "at(a: any)",
    );
    modules[0] = module(0, &less);
    // (The importer is told of two signatures again: only the last reload's answers are kept.)
    let before = rewrite(&modules);
    assert_eq!(same(&first, &before), [false; 4]);
    assert_eq!(same(&before, &rewrite(&modules)), [true; 4]);
}

/// The constants of enums used as values are made once for a module, until it or what is used
/// elsewhere of its enums changes.
#[test]
fn the_rewrite_of_enums_hands_on_the_trees_it_made_before() {
    let imports = |mut m: SourceModule| {
        m.imports = vec![("./m0".to_string(), "m0".to_string())].into();
        m
    };
    let user = |used: &str| {
        imports(module(
            1,
            &format!("import {{ A, B }} from \"./m0\"; {used}"),
        ))
    };
    let mut modules = vec![
        module(0, "export enum A { X, Y } export enum B { Z }"),
        user("const o = Object.keys(A);"),
        module(2, "let c = 1;"),
    ];
    let mut scans = Scans::default();
    let mut rewrite = |modules: &[SourceModule]| {
        let made = with(&mut scans, || {
            crate::enum_keys::rewrite(modules, &Default::default())
        })
        .expect("it uses one");
        let fresh = crate::enum_keys::rewrite(modules, &Default::default()).expect("the same");
        for (a, b) in made.iter().zip(&fresh) {
            assert_eq!(format!("{:?}", a.ast), format!("{:?}", b.ast));
        }
        made
    };
    let same = |a: &[SourceModule], b: &[SourceModule]| -> Vec<bool> {
        (a.iter().zip(b))
            .map(|(a, b)| Arc::ptr_eq(&a.ast, &b.ast))
            .collect()
    };
    let first = rewrite(&modules);
    assert!(
        !Arc::ptr_eq(&first[0].ast, &modules[0].ast),
        "A's constants"
    );
    assert_eq!(same(&first, &rewrite(&modules)), [true; 3]);
    modules[2] = module(2, "let c = 2;");
    assert_eq!(same(&first, &rewrite(&modules)), [true, true, false]);
    // The module of the enums is told that the other one is used now, too.
    modules[1] = user("const o = [Object.keys(A), Object.keys(B)];");
    assert_eq!(same(&first, &rewrite(&modules)), [false; 3]);
}

/// And a module with generic arrow constants, made functions: which of them are is told by the types
/// other modules declare.
#[test]
fn a_tree_with_lifted_arrows_is_handed_on_while_the_types_it_names_stay() {
    let types = |n: &str, g: &str, more: &str| {
        module(
            0,
            &format!("export type N = {n}; export type G = {g}; {more}"),
        )
    };
    let importing = |src: &str| {
        let mut m = module(1, src);
        m.imports = [("./types".to_string(), "m0".to_string())]
            .into_iter()
            .collect();
        m
    };
    let local = "import { N } from \"./types\";
function f(): number { const id = <T>(x: T): T => x; const p: N = id; return id(1); }";
    let named = "import { G } from \"./types\";
const id: G = (x) => x;";
    let (fixed, generic) = ("(x: number) => number", "<T>(x: T) => T");
    let changes = |src: &str, others: [SourceModule; 3]| {
        let mut scans = Scans::default();
        let mut lift = |types: &SourceModule, m: &SourceModule| {
            let modules = [types.clone(), m.clone()];
            let looks = Default::default();
            let out = with(&mut scans, || crate::generic_arrows::lift(&modules, &looks));
            out.map(|l| (l.modules[1].ast.clone(), l.local_fns.len(), l.all_fns.len()))
        };
        let m = importing(src);
        let first = lift(&types(fixed, generic, ""), &m).expect("one is lifted");
        others.map(|types| {
            let kept = lift(&types, &m);
            // As a rewrite that keeps nothing makes it.
            let alone = lift_alone(&types, &m);
            let shown = |l: &Option<(Arc<_>, usize, usize)>| format!("{l:?}");
            assert_eq!(shown(&kept), shown(&alone));
            kept.is_some_and(|k| Arc::ptr_eq(&k.0, &first.0))
        })
    };
    fn lift_alone(
        types: &SourceModule,
        m: &SourceModule,
    ) -> Option<(Arc<velt_syntax::ast::Module>, usize, usize)> {
        let modules = [types.clone(), m.clone()];
        let l = crate::generic_arrows::lift(&modules, &Default::default())?;
        Some((l.modules[1].ast.clone(), l.local_fns.len(), l.all_fns.len()))
    }
    let others = || {
        [
            types(fixed, generic, "function other() {}"),
            types(fixed, "<T>(x: T) => T[]", ""),
            types("string", generic, ""),
        ]
    };
    assert_eq!(changes(local, others()), [true, true, false]);
    // A constant whose type may be a generic one is looked at each time.
    assert_eq!(changes(named, others()), [false, false, false]);
}
