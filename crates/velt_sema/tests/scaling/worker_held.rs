//! What the workers' code may find, by the types of what it holds
//! (`velt_sema` `ownership::local_async::holds`, #7053). The classes that extend each were looked
//! for among all the program's definitions, once for each class held: 8 of the 20 seconds of a user
//! interface's check with 200 components.

use super::common::programs::load_src;
use super::{check_work, counted_work, serial, slopes_within};

/// `n` classes, each with one that extends it, and values of them in module variables that code
/// installed on the workers reads.
fn held(n: usize) -> String {
    let mut out = String::from("import { installOnWorkers } from \"velt/task\";\n");
    for i in 0..n {
        out += &format!(
            "class B{i} {{ size: number = {i}; run: (n: number) => number = (n) => n + {i}; }}\n\
             class C{i} extends B{i} {{ wide: number = 1; }}\n\
             const b{i}: B{i} = new C{i}();\n"
        );
    }
    out += "async function main() {\n  const inst = installOnWorkers((n: number): number => {\n    let sum = n;\n";
    for i in 0..n {
        out += &format!("    sum += b{i}.run(b{i}.size);\n");
    }
    out + "    return sum;\n  });\n  \
           console.log(await inst.spawnOn(0, async (f: (n: number) => number) => f(1)));\n}\n"
}

/// The definitions looked at for each class more: some for each walk over all of them, of which
/// there are as many however many classes there are.
#[test]
fn the_classes_that_extend_one_are_found_in_one_walk() {
    let _serial = serial();
    let steps = || [check_work().class_steps];
    let [few, more] = [50, 100].map(|n| counted_work(&load_src(&held(n)), &steps)[0]);
    assert!(few > 0, "nothing was looked at");
    let each = (more - few) / 50;
    // One walk for each class held is more than all of std's definitions (over 10,000).
    assert!(
        each < 1_000,
        "{each} definitions for each class more ({few}, {more})"
    );
}

/// `n` classes, each with a closure of the type all have, which captured another object, and a
/// field of a function type of its own that holds none.
fn functions(n: usize) -> String {
    let mut out = String::from("import { installOnWorkers } from \"velt/task\";\n");
    for i in 0..n {
        out += &format!(
            "class A{i} {{ size: number = {i}; }}\n\
             class F{i} {{\n  readonly run: (n: number) => number;\n  \
             other: ((a: A{i}) => number) | null = null;\n  constructor(by: A{i}) {{\n    \
             this.run = (n) => n + by.size;\n  }}\n}}\n\
             const f{i}: F{i} = new F{i}(new A{i}());\n"
        );
    }
    out += "async function main() {\n  const inst = installOnWorkers((n: number): number => {\n    let sum = n;\n";
    for i in 0..n {
        out += &format!("    sum += f{i}.run(f{i}.other == null ? 1 : 2);\n");
    }
    out + "    return sum;\n  });\n  \
           console.log(await inst.spawnOn(0, async (f: (n: number) => number) => f(1)));\n}\n"
}

/// A function type of a set is compared with each type a function is made as once, not with each
/// function; and what a type holds is asked once, whichever of the sets it is in.
#[test]
fn a_function_type_is_compared_once_with_each_type_made() {
    let sizes = [40, 80, 160];
    let _serial = serial();
    let steps = || [check_work().held_steps];
    let cost: Vec<u64> = (sizes.iter())
        .map(|&n| {
            let [c] = counted_work(&load_src(&functions(n)), &steps);
            eprintln!("{n} classes with a closure each: {c} types looked at");
            c
        })
        .collect();
    if let Err(e) = slopes_within(&sizes, &cost, 1.2) {
        panic!("{e}");
    }
}
