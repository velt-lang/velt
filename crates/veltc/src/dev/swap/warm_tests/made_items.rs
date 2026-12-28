//! Edits in a file to which the parser adds items (`edits.rs`).

use super::*;

/// The parser adds items of its own to a file with `using`, `import.meta` or `export default` before
/// a declaration: a body there reloads warm as elsewhere. Only an edit before the file's first
/// `import.meta`, in the same body, moves the constant it reads and is checked cold.
#[test]
fn a_body_beside_items_of_the_parsers_own_reloads_warm() {
    let part = "export default function part(n: number): number {
  return n + 1;
}
";
    let src = "import part from \"./part\";
class D { n = 1; [Symbol.dispose](): void { console.log(\"end\", this.n); } }
function own(): boolean {
  const named = import.meta.filename.length > 0 && import.meta.main;
  using d = new D();
  console.log(d.n);
  return named;
}
function main() { console.log(own(), part(1)); }
";
    let mut d = Differential::start(&[("main.velt", src), ("part.velt", part)]).expect("it builds");
    for (from, to) in [
        ("console.log(d.n);", "console.log(d.n + 1);"),
        (
            "import.meta.filename.length > 0",
            "import.meta.url.length > 9",
        ),
        ("own(), part(1)", "part(2), own()"),
    ] {
        assert!(src.contains(from), "{from}");
        let out = d.reload(&[("main.velt", &src.replace(from, to))]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
    }
    let out = d.reload(&[("part.velt", &part.replace("n + 1", "n * 3"))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    // The constant moves.
    let (from, to) = ("  const named", "  console.log(3);\n  const named");
    let out = d.reload(&[("main.velt", &src.replace(from, to))]);
    assert!(matches!(out, Reload::Refused(_)), "{out:?}");
}
