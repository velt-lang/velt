//! Object types compared by identity and kept inside each other (#5602): the pass that counts one
//! counts every part read out of it, so the passes don't grow with the depth of a chain. One layer
//! a pass stopped the compiler (`the counted types did not converge`) at a chain of eight.

use std::fmt::Write;

use super::lower_src;

/// How the parts of the chain are read.
#[derive(Clone, Copy, Debug)]
enum Read {
    /// `const a1 = a0.c`.
    Field,
    /// `const { c: a1 } = a0`.
    Destructured,
    /// `const a1 = get1(a0)`, a function returning `x.c`.
    Returned,
}

/// A chain of `n` object types, `{ v0: number; c: C1 | null }` in each other (`text`: with a
/// string too), kept in a variable, each part read twice and compared: prints whether
/// all `n + 1` were the same.
fn chain(n: usize, read: Read, text: bool) -> String {
    let (ty, val) = if text {
        (" s: string;", " s: \"x\",")
    } else {
        ("", "")
    };
    let mut src = String::new();
    for i in 0..n {
        let k = i + 1;
        let _ = writeln!(src, "type C{i} = {{ v{i}: number;{ty} c: C{k} | null }};");
        let _ = writeln!(
            src,
            "function m{i}(): C{i} {{ return {{ v{i}: {i},{val} c: m{k}() }}; }}"
        );
        let _ = writeln!(
            src,
            "function get{k}(x: C{i}): C{k} | null {{ return x.c; }}"
        );
    }
    let _ = writeln!(src, "type C{n} = {{ v{n}: number;{ty} }};");
    let _ = writeln!(
        src,
        "function m{n}(): C{n} {{ return {{ v{n}: 1,{val} }}; }}"
    );
    src.push_str("let kept: C0 | null = null;\nfunction first(): C0 { return (kept ??= m0()); }\n");
    src.push_str("function main() {\n  const a0 = first();\n  const b0 = first();\n");
    src.push_str("  let same = a0 === b0 ? 1 : 0;\n");
    for k in 1..=n {
        let i = k - 1;
        let some = if i == 0 { "" } else { "!" };
        for x in ["a", "b"] {
            let _ = match read {
                Read::Field => writeln!(src, "  const {x}{k} = {x}{i}{some}.c;"),
                Read::Destructured => writeln!(src, "  const {{ c: {x}{k} }} = {x}{i}{some};"),
                Read::Returned => writeln!(src, "  const {x}{k} = get{k}({x}{i}{some});"),
            };
        }
        let _ = writeln!(src, "  if (a{k} === b{k}) same++;");
    }
    let _ = writeln!(src, "  console.log(same === {});\n}}", n + 1);
    src
}

#[test]
fn a_chain_of_compared_types_is_counted_whatever_its_depth() {
    for (n, read, text) in [
        (5, Read::Field, false),
        (40, Read::Field, false),
        (40, Read::Field, true),
        (40, Read::Destructured, false),
        (40, Read::Returned, false),
        (200, Read::Field, false),
    ] {
        // Lowering ends: it stops the compiler when the passes run out. (What such programs
        // print: tests/golden/lang/object_kept_identity*.)
        eprintln!("{n} {read:?} {text}");
        lower_src(&chain(n, read, text));
    }
}
