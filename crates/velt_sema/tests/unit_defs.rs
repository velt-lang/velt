//! A check by units asks for the definitions that aren't std's at each call through an interface
//! that it follows a value into (`element_flow`). Std's unit alone has none of a package, so none
//! of its 25,000 is looked at for that (#7066). A test of its own process, which checks by units.

mod common;

use common::programs::load_src;
use velt_sema::{check_work, CheckOptions};

/// `calls` calls through an interface that are given an object also held as `any`, which a write by
/// a name may change.
fn program(calls: usize) -> String {
    let mut out = String::from(
        "type Row = { a: number; b?: string };\n\
         interface Keeper {\n  keep(x: any): void;\n}\n\
         class List implements Keeper {\n  all: any[] = [];\n\
         \x20 keep(x: any): void {\n    this.all.push(x);\n  }\n}\n\
         function main() {\n  const row: Row = { a: 1 };\n  const held: any = row;\n\
         \x20 const list = new List();\n  const keeper: Keeper = list;\n",
    );
    out += &"  keeper.keep(held);\n".repeat(calls);
    out + "  for (const x of list.all) { x.b = \"x\"; }\n  console.log(row, list.all.length);\n}\n"
}

#[test]
fn a_program_without_packages_asks_none_of_std_s_unit_for_theirs() {
    // Std's unit is checked first and the program from it, kept nowhere.
    velt_sema::units_auto(None);
    let work = |calls: usize| {
        let loaded = load_src(&program(calls));
        let opts = CheckOptions {
            units: true,
            eager_std: true,
            ..Default::default()
        };
        let start = check_work();
        let (program, diags) = velt_sema::check_with(&loaded.modules, loaded.root, opts);
        assert!(program.is_some(), "{}", loaded.render(&diags));
        let end = check_work();
        // The calls are followed: a program that asks nothing would show nothing.
        assert!(end.element_flow_steps > start.element_flow_steps);
        end.unit_defs - start.unit_defs
    };
    let (few, many) = (work(1), work(20));
    assert_eq!((few, many), (0, 0), "definitions of std's unit looked at");
}
