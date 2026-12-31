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
    ] {
        let kept = kept(&format!("{import}\n{NAMES}"));
        assert_eq!(kept, ["list", "same", "third", "holder"], "{import}");
    }
}
