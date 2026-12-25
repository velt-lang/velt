//! Which classes extend one is asked for each `instanceof`, each write through a field and each
//! `Object.keys`: every question went through all of the program's classes (#7066).

use super::common::programs::load_src;
use super::{check_work, counted_work, serial, slopes_within};

/// `n` error classes, half of them below another, each told apart from an interface in a function
/// of its own.
fn told_apart(n: usize) -> String {
    let mut out = String::from("interface Failed { said(): number; }\n");
    for i in 0..n {
        out += &match i % 2 {
            0 => format!(
                "class E{i} extends Error implements Failed {{\n  said(): number {{ return {i}; }}\n}}\n"
            ),
            _ => format!("class E{i} extends E{} {{ more: number = {i}; }}\n", i - 1),
        };
        out += &format!(
            "function f{i}(e: Failed): number {{\n  return e instanceof E{i} ? e.said() : -1;\n}}\n"
        );
    }
    out += "function main() {\n  let sum = 0;\n";
    for i in 0..n {
        out += &format!("  sum += f{i}(new E{i}(\"e\"));\n");
    }
    out + "  console.log(sum);\n}\n"
}

#[test]
fn the_classes_below_one_are_found_in_one_walk() {
    let sizes = [40, 80, 160];
    let _serial = serial();
    let steps = || [check_work().class_steps];
    let cost: Vec<u64> = (sizes.iter())
        .map(|&n| {
            let [c] = counted_work(&load_src(&told_apart(n)), &steps);
            eprintln!("{n} classes told apart: {c} classes looked at");
            c
        })
        .collect();
    if let Err(e) = slopes_within(&sizes, &cost, 1.2) {
        panic!("{e}");
    }
}
