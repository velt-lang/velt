//! Which top-level variables of a program stay in its module, and which become locals of the generated `main`
//! (`parser/script.rs`).

use velt_common::FileId;
use velt_syntax::ast::{ItemKind, PatternKind};

/// The variables `src` keeps in the module, in order.
fn kept(src: &str) -> Vec<String> {
    let (module, diags) = velt_syntax::parse_file(FileId(0), src);
    assert!(diags.is_empty(), "{diags:?}");
    let name = |v: &velt_syntax::ast::VarDecl| match &v.pattern.kind {
        PatternKind::Ident(i) => i.name.clone(),
        _ => String::new(),
    };
    let items = module.items.iter();
    let vars = items.filter_map(|it| match &it.kind {
        ItemKind::Var(v) => Some(name(v)),
        _ => None,
    });
    vars.collect()
}

const NAMES: &str = "const list = [1];
const same = list;
const third = same;
const holder = { list, n: 1 };
const apart = { n: 1 };
const wide: any = list;
const show = () => `${third} ${holder.n} ${apart.n} ${wide} ${list}`;
console.log(show());
";

/// A closure's other names for an object that stays are locals, which code reaches with fewer instructions ...
#[test]
fn a_closures_names_of_an_object_are_locals() {
    assert_eq!(kept(NAMES), ["list"]);
}

/// ... but where the closure may go to a worker, which has a copy of the module: with the object, and what is
/// named on the way to it (#7147).
#[test]
fn where_workers_are_installed_they_stay_with_the_object() {
    for import in [
        "import { installOnWorkers } from \"velt/task\";",
        "import { spawn, installOnWorkers as put } from \"velt/task\";",
        "import * as task from \"velt/task\";",
    ] {
        let kept = kept(&format!("{import}\n{NAMES}"));
        assert_eq!(kept, ["list", "same", "third", "holder"], "{import}");
    }
}

/// One whose written type is not the class it is made as is narrowed by checks, which a local alone is.
#[test]
fn what_a_check_may_narrow_stays_a_local() {
    let with = |vars: &str, name: &str| {
        let src = format!(
            "import {{ installOnWorkers }} from \"velt/task\";\nclass B {{}}\nclass S extends B {{}}\n{vars}\n\
             const show = () => [{name}];\nconsole.log(show());\n"
        );
        kept(&src).contains(&name.to_string())
    };
    for vars in [
        "const a = new S(); const b = a;",
        "const a: S = new S(); const b = a;",
        "const a = new S(); const b: S = a;",
        "const a: number[] = [1]; const b = a;",
        "const a = (new S()); const b = { of: { a } };",
        "const a = new Map<string, number>(); const c = { a }; const b = { c };",
    ] {
        assert!(
            with(&format!("{vars} const read = () => a;"), "b"),
            "{vars}"
        );
    }
    for vars in [
        "const a: B = new S(); const b = a;",
        "const a = new S(); const b: B = a;",
        "const a = new S(); const c: B = a; const b = c;",
        "const a = new S() as B; const b = a;",
        "const a = new S(); const b = a as B;",
        "const a: B = new S(); const b = { a };",
        "const a: Iterable<number> = [1]; const b = a;",
        "const a = [1]; const b: any = a;",
        "const a = [1]; const b: { a: number[] } = { a };",
    ] {
        assert!(
            !with(&format!("{vars} const read = () => a;"), "b"),
            "{vars}"
        );
    }
}
