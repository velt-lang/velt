//! Whether a type holds a resource without `clone()` is found once for a type in the ownership
//! passes, not for each value a callback's body reaches (`Ctx::uncopyable_part`, #7066).

use super::common::programs::load_src;
use super::{check_work, counted_work, serial};

/// A closure that reads `n` values of one type out of what it captured, in a program that puts a
/// function in `shared(...)`.
fn values_reached(n: usize) -> String {
    let reads: String = (0..n)
        .map(|i| format!("    const v{i} = pick(s, k);\n    sum += read(v{i});\n"))
        .collect();
    format!(
        "interface Leaf {{ a: number; b: string[] }}\n\
         interface Tree {{ left: Leaf; right: Leaf; names: Map<string, Leaf> }}\n\
         interface State {{ trees: Tree[]; seen: Map<string, number> }}\n\
         function pick(s: State, k: number): Tree {{\n  return s.trees[k];\n}}\n\
         function read(t: Tree): number {{\n  return t.left.a + t.right.b.length;\n}}\n\
         function main() {{\n  const s: State = {{ trees: [], seen: new Map() }};\n  \
         const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];\n  \
         list.push((k: number) => {{\n    let sum = 0;\n{reads}    return sum;\n  }});\n  \
         console.log(run(1), list.length, s.trees.length);\n}}\n"
    )
}

#[test]
fn a_type_is_walked_once_for_a_resource() {
    let walks = || [check_work().type_walks];
    let _serial = serial();
    let work = |n| counted_work(&load_src(&values_reached(n)), &walks)[0];
    let (few, many) = (work(5), work(100));
    assert!(few > 0, "no type is walked");
    assert!(many < few + 20, "{few} walks for 5 values, {many} for 100");
}
