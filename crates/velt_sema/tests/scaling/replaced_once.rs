//! What the functions used as values may replace (`replaced_holders`) is found once for all the
//! assignments that ask: on sigx's page each of 35 looked at 10,000 functions (#5671).

use super::common::programs::load_src;
use super::{check_work, serial};

/// The functions a check of `src` looks at for what they replace.
fn work(src: &str) -> u64 {
    let loaded = load_src(src);
    let start = check_work();
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
    let end = check_work();
    end.replacing_visits - start.replacing_visits
}

/// `n` assignments into an object inside another, each of what some function value gives.
fn assignments(n: usize) -> String {
    let mut out = "type In = { v: number };\ntype Out = { inner: In };\n".to_string();
    for i in 0..n {
        out += &format!(
            "function set{i}(o: Out, fs: (() => number)[]): void {{ o.inner.v = fs[{i}](); }}\n"
        );
    }
    out += "function main() {\n  const fs = [";
    out += &(0..200).map(|i| format!("() => {i}, ")).collect::<String>();
    out += "];\n  const o: Out = { inner: { v: 1 } };\n";
    out += &(0..n)
        .map(|i| format!("  set{i}(o, fs);\n"))
        .collect::<String>();
    out + "  console.log(o.inner.v);\n}\n"
}

#[test]
fn what_function_values_replace_is_found_once() {
    let _serial = serial();
    let (few, many) = (work(&assignments(4)), work(&assignments(64)));
    eprintln!("{few} functions looked at for 4 assignments, {many} for 64");
    assert!(few > 200, "the function values are looked at: {few}");
    assert!(many < few * 2, "{few} for 4 assignments, {many} for 64");
}
