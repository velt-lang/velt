use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::FileId;
use velt_syntax::ast::{self, StmtKind as S};

use super::{find, first_runs, inert};

/// The statements of `function main() { <body> }`.
fn body(src: &str) -> Vec<ast::Stmt> {
    let src = format!("function main() {{ {src} }}");
    let (module, diags) = velt_syntax::parse_file(FileId(0), &src);
    assert!(diags.is_empty(), "{diags:?}");
    let ast::ItemKind::Function(main) = &module.items[0].kind else {
        panic!("not a function");
    };
    main.body.stmts.clone()
}

/// The walk `first_runs` replaced, one name at a time, as the reference: may code up to `decl`
/// run a closure reaching `name`?
fn walk(stmts: &[ast::Stmt], decl: usize, name: &str) -> bool {
    use crate::nested_closures::scan::scan_stmt;
    let mut naming: FxHashMap<String, Vec<usize>> = FxHashMap::default();
    for (i, s) in stmts.iter().enumerate() {
        for r in scan_stmt(s).refs {
            naming.entry(r).or_default().push(i);
        }
    }
    let mut held: FxHashSet<String> = FxHashSet::default();
    let mut work = vec![name.to_string()];
    held.insert(name.to_string());
    while let Some(x) = work.pop() {
        let Some(at) = naming.get(&x) else { continue };
        for &i in at.iter().take_while(|&&i| i <= decl) {
            match &stmts[i].kind {
                S::Var(v) if v.init.as_ref().is_none_or(inert) => match &v.pattern.kind {
                    ast::PatternKind::Ident(n) => {
                        if held.insert(n.name.clone()) {
                            work.push(n.name.clone());
                        }
                    }
                    _ => return true,
                },
                _ => return true,
            }
        }
    }
    false
}

/// Checks `first_runs` against [`walk`] for every name and every statement of `src`.
fn same_as_walk(src: &str, names: &[String]) {
    let stmts = body(src);
    let runs = first_runs(&stmts, stmts.len() - 1);
    for name in names {
        for decl in 0..stmts.len() {
            let fast = runs.get(name.as_str()).is_some_and(|&m| m <= decl);
            assert_eq!(
                fast,
                walk(&stmts, decl, name),
                "`{name}` at {decl} in:\n{src}"
            );
        }
    }
}

/// The flags `find` gives the block's forward variables, by name.
fn flags(src: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = find(&body(src), &mut vec![])
        .into_iter()
        .map(|f| (f.name, f.flag))
        .collect();
    out.sort();
    out
}

#[test]
fn a_chain_of_forward_closures() {
    let chain = |n: usize, between: &str| {
        let mut s = String::new();
        for i in 0..n - 1 {
            s += &format!("const c{i} = (): number => c{}() + 1;\n", i + 1);
        }
        s += &format!(
            "const c{} = (): number => k;\n{between}\nconst k = 1;",
            n - 1
        );
        s
    };
    // Nothing between runs a closure: no flag for any of them.
    let quiet = flags(&chain(300, "console.log(\"start\");"));
    assert_eq!(quiet.len(), 300);
    assert!(quiet.iter().all(|(_, f)| !f), "{quiet:?}");
    // A call of the first closure before `k` reaches `k` through the whole chain; the closures
    // themselves are all assigned before it.
    let ran = flags(&chain(300, "c0();"));
    assert_eq!(ran.len(), 300);
    assert!(ran.iter().all(|(n, f)| *f == (n == "k")), "{ran:?}");
}

#[test]
fn holders_and_runners_against_the_walk() {
    // A small generator (a fixed linear congruential sequence): blocks of bindings that only
    // create values (closures, arrays, object literals naming earlier or later variables),
    // statements that may run what they name (calls, pushes, destructuring, a call in an
    // initializer), and statements naming nothing.
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |n: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    for _ in 0..400 {
        let vars = 2 + next(10) as usize;
        let mut order: Vec<usize> = (0..vars).collect();
        for i in (1..vars).rev() {
            order.swap(i, next(i as u64 + 1) as usize);
        }
        let mut src = String::new();
        for &i in &order {
            let (a, b) = (next(vars as u64 + 1), next(vars as u64 + 1));
            // `v{vars}` stands for the late reader `k`.
            let v = |x: u64| match x as usize == vars {
                true => "k".to_string(),
                false => format!("v{x}"),
            };
            let (a, b) = (v(a), v(b));
            src += &match next(7) {
                0 => format!("const v{i} = () => {a}() + {b}();\n"),
                1 => format!("const v{i} = [{a}, {b}];\n"),
                2 => format!("const v{i} = {{ f: {a}, g: () => {b} }};\n"),
                3 => format!("const v{i} = {a};\n"),
                4 => format!("const [v{i}] = [{a}];\n"),
                5 => format!("const v{i} = run({a});\n"),
                _ => format!("const v{i} = 1;\n"),
            };
            match next(4) {
                0 => src += &format!("run({a});\n"),
                1 => src += &format!("list.push({b});\n"),
                2 => src += "console.log(\"x\");\n",
                _ => {}
            }
        }
        src += "const k = 1;\n";
        let mut names: Vec<String> = (0..vars).map(|i| format!("v{i}")).collect();
        names.push("k".into());
        same_as_walk(&src, &names);
    }
}
