//! The checks of a lock's callback read what each function it may run does with its arguments
//! (`ownership::locked::summary`, #7066). That followed every store through all the variables of
//! the body it is linked to, and looked at every function of the program for each call that may
//! run any method of a name.

use super::common::programs::load_src;
use super::{check_work, counted_work, serial, slopes_within};

const HEAD: &str = "import { Mutex } from \"velt/sync\";\nclass Row { v: number = 1; }\n";
const MAIN: &str = r#"function main() {
  const m = new Mutex<Row[]>([]);
  m.with((rows) => { rows.push(new Row()); console.log(f(rows)); });
}
main();
"#;

/// `n` lists, each the one before, and a row stored into each: one of the function's own, or a
/// part of its argument.
fn stores(n: usize, row: &str) -> String {
    let mut out = format!("{HEAD}function f(rows: Row[]): number {{\n  const l0: Row[] = [];\n");
    for i in 1..=n {
        out += &format!("  const l{i} = l{};\n  l{i}.push({row});\n", i - 1);
    }
    out + "  return l0.length;\n}\n" + MAIN
}

/// `n` classes, and `n` calls of a method of an interface that an `any` is converted to.
fn calls(n: usize) -> String {
    let mut out = format!("{HEAD}interface Job {{ run(rows: Row[]): number; }}\n");
    for i in 0..n {
        out += &format!("class J{i} {{ go{i}(): number {{ return {i}; }} }}\n");
    }
    out += "class Own { run(rows: Row[]): number { return rows.length; } }\n";
    out += "function f(rows: Row[]): number {\n  const a: any = new Own();\n";
    out += "  const j = a as Job;\n  let n = 0;\n";
    for _ in 0..n {
        out += "  n += j.run(rows);\n";
    }
    out + "  return n;\n}\n" + MAIN
}

#[test]
fn what_functions_store_is_found_in_steps_that_grow_with_the_program() {
    let _serial = serial();
    let sizes = [20, 40, 80, 160];
    let programs: [(&str, &dyn Fn(usize) -> String); 3] = [
        ("stores of new values", &|n| stores(n, "new Row()")),
        ("stores of the argument's", &|n| stores(n, "rows[0]")),
        ("calls by name", &calls),
    ];
    for (name, program) in programs {
        let steps: Vec<u64> = (sizes.iter())
            .map(|&n| {
                let loaded = load_src(&program(n));
                let [s] = counted_work(&loaded, &|| [check_work().lock_steps]);
                eprintln!("{name}, {n:>3}: {s} steps");
                s
            })
            .collect();
        assert!(steps[0] > 0, "{name}: nothing was counted");
        if let Err(e) = slopes_within(&sizes, &steps, 1.1) {
            panic!("{name}: {e}");
        }
    }
}
