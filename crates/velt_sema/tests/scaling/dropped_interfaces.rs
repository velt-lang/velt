//! What a dropped value runs (`replaced_holders::implicit`) is looked for in every type it may
//! hold: at an interface, in the types that implement it. The walk went through the implementations
//! of all interfaces at each, those of the program and of std (#7066).

use super::common::programs::load_src;
use super::{check_work, serial};

/// `n` interfaces, each implemented by a class that holds the next one, and an assignment whose
/// right-hand side may drop any of them.
fn chain(n: usize) -> String {
    let mut out = "type In = { v: number };\ntype Out = { inner: In };\n".to_string();
    for i in 0..n {
        let next = (i + 1) % n;
        out += &format!(
            "interface I{i} {{\n  at{i}(): number;\n}}\n\
             class C{i} implements I{i} {{\n  next: I{next} | null = null;\n  at{i}(): number {{\n    return {i};\n  }}\n}}\n\
             function ask{i}(o: Out, f: () => number): number {{\n  const x: I{i} = new C{i}();\n  o.inner.v = f();\n  return x.at{i}();\n}}\n"
        );
    }
    out += "function main() {\n  const o: Out = { inner: { v: 1 } };\n";
    for i in 0..n {
        out += &format!("  console.log(ask{i}(o, () => {i}));\n");
    }
    out + "}\n"
}

/// The implementations a check of `src` looks at.
fn work(src: &str) -> u64 {
    let loaded = load_src(src);
    let start = check_work();
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
    check_work().impls_walked - start.impls_walked
}

#[test]
fn a_walk_looks_only_at_the_implementations_of_the_interface_it_meets() {
    let _serial = serial();
    let looked = work(&chain(64));
    eprintln!("{looked} implementations looked at for 64 interfaces");
    assert!(looked >= 64, "the interfaces are looked into: {looked}");
    // Each has one, met from a few types: 265 in all, and 29,318 through those of all interfaces.
    assert!(looked < 64 * 10, "{looked} for 64 interfaces");
}
