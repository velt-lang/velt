//! One walk finds what each rewrite has to do: every form a rewrite acts on makes its answer yes,
//! also where the general walk doesn't look (defaults in patterns and of arrows' parameters), and
//! a plain module makes all of them no. And no golden has anything for a rewrite where it says no.

use std::sync::Arc;

use super::{Look, Looks};
use crate::SourceModule;

/// Something of everything.
pub(super) fn all() -> Look {
    Look {
        own_name: true,
        asserted_target: true,
        bodiless_default: true,
        fn_constant: true,
        constant_types: vec![],
        global_this: true,
        accessor: true,
        defined_prop: true,
        init_this: true,
        assigned_param: true,
        nested_fn: true,
        self_const: true,
        nested_item: true,
    }
}

pub(crate) fn module(src: &str) -> SourceModule {
    let (ast, diags) = velt_syntax::parse_file(velt_common::FileId(1), src);
    assert!(!diags.iter().any(|d| d.is_error()), "{src}: {diags:?}");
    SourceModule {
        path: "main".into(),
        is_std: false,
        package: None,
        worker_class: Default::default(),
        extra: false,
        file: velt_common::FileId(1),
        ast: ast.into(),
        imports: Default::default(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
    }
}

/// The names of what `l` says may be there.
fn yes(l: &Look) -> Vec<&'static str> {
    let Look {
        own_name,
        asserted_target,
        bodiless_default,
        fn_constant,
        constant_types,
        global_this,
        accessor,
        defined_prop,
        init_this,
        assigned_param,
        nested_fn,
        self_const,
        nested_item,
    } = l;
    [
        (*own_name, "own_name"),
        (*asserted_target, "asserted_target"),
        (*bodiless_default, "bodiless_default"),
        (*fn_constant, "fn_constant"),
        (!constant_types.is_empty(), "constant_types"),
        (*global_this, "global_this"),
        (*accessor, "accessor"),
        (*defined_prop, "defined_prop"),
        (*init_this, "init_this"),
        (*assigned_param, "assigned_param"),
        (*nested_fn, "nested_fn"),
        (*self_const, "self_const"),
        (*nested_item, "nested_item"),
    ]
    .into_iter()
    .filter_map(|(is, name)| is.then_some(name))
    .collect()
}

#[test]
fn each_form_a_rewrite_acts_on_is_found() {
    let cases: &[(&str, &[&str])] = &[
        ("class A { n = 1; f(k: number) { let t = 0; for (const x of [k]) { t += x; } this.n = t; return { t }; } }", &[]),
        ("function f(o: { n?: number }) { o.n! = 1; }", &["asserted_target"]),
        ("function f(o: { n?: number }) { (o.n!)++; }", &["asserted_target"]),
        // In a default, which the general walk leaves out.
        ("function f(o: { n?: number }) { const { a = (o.n! = 1) } = { a: 2 }; return a; }", &["asserted_target"]),
        ("function f(o: { n?: number }) { return ((a: number = (o.n! = 1)) => a)(); }", &["asserted_target"]),
        ("function f(o: { n?: number }) { for (const { a = (o.n! = 1) } of [{ a: 2 }]) { console.log(a); } }", &["asserted_target"]),
        ("interface I { f(a?: number): void; (b: number): void }", &[]),
        ("const f = (n: number) => n;", &["fn_constant"]),
        ("function g() { const f = function (n: number) { return n; }; return f; }", &["fn_constant"]),
        ("const f: <T>(x: T) => T = make();", &["fn_constant"]),
        ("const f: Same = make();", &["constant_types"]),
        ("let f: Same = make();", &[]),
        ("function f() { return globalThis; }", &["global_this"]),
        ("function f() { return global.x; }", &["global_this"]),
        ("function f(o: any) { Object.defineProperty(o, \"b\", { value: 1 }); }", &["defined_prop"]),
        ("function f(o: any) { Object.defineProperty(o, \"b\", { get() { return 1; } }); }", &["accessor", "defined_prop"]),
        ("function f(o: any) { Object.defineProperties(o, { b: { value: 1 } }); }", &["defined_prop"]),
        ("function f(o: any, k: string) { o[k] = 1; }", &["defined_prop"]),
        ("function f(k: string) { return { [k]: 1 }; }", &["defined_prop"]),
        ("class A { a = 1; b = this.a; }", &["init_this"]),
        ("function f() { return [1].map((n) => { n += 1; return n; }); }", &["assigned_param"]),
        ("function f() { function g() { return 1; } return g(); }", &["nested_fn", "nested_item"]),
        ("const f = () => { function g() { return 1; } return g(); };", &["fn_constant", "nested_fn", "nested_item"]),
        ("function f() { class C {} return new C(); }", &["nested_item"]),
    ];
    for (src, want) in cases {
        let found = Looks::default().of("look: test", &[module(src)]);
        assert_eq!(&yes(&found[0]), want, "{src}");
    }
}

/// A parameter's default in a signature without a body is an error of the parser or of
/// `call_sigs::check`, by where it is.
#[test]
fn a_signature_with_a_default_is_found() {
    for src in [
        "interface I { f(a: number = 1): void }",
        "interface I { (a: number = 1): void }",
        "type C = { (a: number = 1): void; (a: string): void };",
        "abstract class A { abstract f(a: number = 1): void; }",
        "declare function f(a: number = 1): void;",
    ] {
        let found = Looks::default().of("look: test", &[module(src)]);
        assert!(found[0].bodiless_default, "{src}");
    }
}

/// A tree is walked once however many ask of it, and one that a rewrite made is walked anew.
#[test]
fn a_changed_module_is_looked_at_again() {
    let looks = Looks::default();
    let plain = [module("function f() { return 1; }")];
    let first = looks.of("look: test", &plain);
    assert!(Arc::ptr_eq(&first[0], &looks.of("look: other", &plain)[0]));
    let items = module("function f() { return globalThis; }")
        .ast
        .items
        .clone();
    let changed = [plain[0].with_items(items)];
    assert!(looks.of("look: test", &changed)[0].global_this);
    assert!(!looks.of("look: test", &plain)[0].global_this);
}

/// What the rewrites make of `modules` one after the other, as a check runs them, and what each
/// says besides, told by `looks` where to look.
fn rewritten(modules: &[SourceModule], looks: &Looks) -> Vec<(&'static str, String)> {
    let mut out = vec![];
    let mut now = modules.to_vec();
    let mut step = |what, now: &mut Vec<SourceModule>, new: Option<Vec<SourceModule>>, said| {
        let new = new.unwrap_or_else(|| now.clone());
        let changed = |(n, w): (&SourceModule, &SourceModule)| {
            (!Arc::ptr_eq(&n.ast, &w.ast)).then(|| format!("{:?}", n.ast))
        };
        let trees: Vec<_> = new.iter().zip(&*now).map(changed).collect();
        out.push((what, format!("{said} {trees:?}")));
        *now = new;
    };
    let a = crate::asserted_targets::rewrite(&now, looks);
    let rmw = a.rmw.len();
    step("asserted_targets", &mut now, a.modules, rmw.to_string());
    let errors = crate::call_sigs::check(&now, looks);
    step("call_sigs", &mut now, None, format!("{errors:?}"));
    let l = crate::generic_arrows::lift(&now, looks);
    let fns = l
        .as_ref()
        .map(|l| (l.local_fns.len(), l.all_fns.len(), l.unsafe_fns.len()));
    step(
        "generic_arrows",
        &mut now,
        l.map(|l| l.modules),
        format!("{fns:?}"),
    );
    let (props, errors, new) = crate::global_this::rewrite(&now, looks);
    step(
        "global_this",
        &mut now,
        new,
        format!("{props:?} {errors:?}"),
    );
    let (errors, new) = crate::defined_accessors::rewrite(&now, looks);
    step("defined_accessors", &mut now, new, format!("{errors:?}"));
    let (brands, new) = crate::defined_props::rewrite(&now, looks);
    step("defined_props", &mut now, new, format!("{brands:?}"));
    let new = crate::init_this::rewrite(&now, looks);
    step("init_this", &mut now, new, String::new());
    let c = crate::param_copies::rewrite(&now, looks);
    let renamed = c.as_ref().map(|c| c.renamed.len());
    step(
        "param_copies",
        &mut now,
        c.map(|c| c.modules),
        format!("{renamed:?}"),
    );
    let c = crate::nested_closures::rewrite(&now, looks);
    let said = c
        .as_ref()
        .map(|c| (format!("{:?}", c.diags), c.kept.len(), c.groups.len()));
    step(
        "nested_closures",
        &mut now,
        c.map(|c| c.modules),
        format!("{said:?}"),
    );
    out
}

/// Whoever teaches a rewrite a new form teaches the walk it too: a golden with the form is red here
/// until then.
#[test]
fn no_golden_has_anything_for_a_rewrite_where_the_look_says_no() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden");
    let mut files = vec![];
    let mut dirs = vec![std::path::PathBuf::from(root)];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let path = e.unwrap().path();
            match path.extension() {
                _ if path.is_dir() => dirs.push(path),
                Some(x) if x == "velt" => files.push(path),
                _ => {}
            }
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(vec![]);
    let compare = || {
        while let Some(path) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            // One that isn't text or doesn't parse is never rewritten.
            let Ok(src) = std::fs::read_to_string(path) else {
                continue;
            };
            let (ast, errors) = velt_syntax::parse_file(velt_common::FileId(1), &src);
            if errors.iter().any(|d| d.is_error()) {
                continue;
            }
            let modules = [module("").with_ast(ast)];
            let everywhere = Looks {
                everywhere: true,
                ..Looks::default()
            };
            let told = rewritten(&modules, &Looks::default());
            for (a, b) in told.iter().zip(rewritten(&modules, &everywhere)) {
                if *a != b {
                    wrong
                        .lock()
                        .unwrap()
                        .push(format!("{}: {}", a.0, path.display()));
                    break;
                }
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()) {
            // Some goldens nest very deep.
            let big = std::thread::Builder::new().stack_size(256 << 20);
            big.spawn_scoped(s, compare).unwrap();
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(files.len() > 5000, "{} goldens", files.len());
    assert!(
        wrong.is_empty(),
        "the look missed something for:\n{}",
        wrong.join("\n")
    );
}

/// What a constant's type names may be in another file, which the look doesn't know: it names the
/// type, and the rewrite looks it up.
#[test]
fn a_constant_of_another_files_function_type_is_found() {
    // An arrow is one by itself; the other is only by what `Same` is.
    for value in ["(x) => x", "lib.pick"] {
        let mut types = module("export type Same = <T>(x: T) => T;");
        types.path = "types".into();
        let main = format!("import {{ Same }} from \"./types\"; const same: Same = {value};");
        let mut main = module(&main);
        main.imports = vec![("./types".into(), "types".into())].into();
        let modules = [types, main];
        let looks = Looks::default();
        let lifted = crate::generic_arrows::lift(&modules, &looks);
        let lifted = lifted.unwrap_or_else(|| panic!("{value}: `same` is a function"));
        assert!(Arc::ptr_eq(&lifted.modules[0].ast, &modules[0].ast));
        assert!(!Arc::ptr_eq(&lifted.modules[1].ast, &modules[1].ast));
        let everywhere = Looks {
            everywhere: true,
            ..Looks::default()
        };
        assert_eq!(
            rewritten(&modules, &looks),
            rewritten(&modules, &everywhere)
        );
    }
}
