//! The graph of the libraries' functions that a save goes on from (velt_sema `ownership/local_async/graph/build.rs`).
//! `Differential` compares each version with a cold build; a debug compiler compares the graph with one made anew.

use super::differential::{Differential, Reload};

/// The program's closures go to std and back, on this task and to others.
const SRC: &str = "class Item { constructor(public name: string, public on: () => void) {} }
let seen = 0;
function kept(): Map<string, () => void> { const m = new Map<string, () => void>(); m.set(\"a\", () => { seen += 1; }); return m; }
function twice(n: number): number { return n * 2; }
async function later(xs: number[]): Promise<number> {
  const got = await Promise.all(xs.map(async (x) => { await sleep(1); return twice(x); }));
  return got.length;
}
async function main() {
  const m = kept();
  const on = m.get(\"a\");
  if (on !== undefined) on();
  const i = new Item(\"i\", () => { seen += 1; });
  i.on();
  const p = spawn(async () => twice(4));
  console.log(seen, await later([1, 2]), await p, i.name);
}
";

/// Why the libraries were walked again in a save that makes `from` of [`SRC`] `to`.
fn walked(from: &str, to: &str) -> Option<&'static str> {
    assert!(SRC.contains(from), "{from}");
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    // (Whether the running program takes the version or starts anew is not asked here.)
    d.reload(&[("main.velt", &SRC.replacen(from, to, 1))]);
    d.kept.as_ref().expect("kept").libraries_walked_again()
}

#[test]
fn a_save_goes_on_from_the_graph_of_the_libraries() {
    let edits = [
        ("return n * 2;", "return n + n;"),
        // Another way for a closure through std, and one that crosses.
        (
            "if (on !== undefined) on();",
            "if (on !== undefined) { m.set(\"b\", on); on(); }",
        ),
        ("await sleep(1); return twice(x);", "return twice(x) + 1;"),
        ("return n * 2;", "const k = n; return k + n;"),
    ];
    for (from, to) in edits {
        assert_eq!(walked(from, to), None, "{to}");
    }
}

/// What the walk of the libraries goes by beside their code: which of it runs, and what is used as a value.
#[test]
fn what_the_libraries_are_walked_by_has_them_walked_again() {
    let edits = [
        // Nothing called `map` of a list of numbers before.
        (
            "return [n].map((x) => x * 2)[0];",
            "other functions of the libraries run",
        ),
        (
            "const f = Number; return f(\"3\") * n;",
            "other implementations or function values",
        ),
    ];
    for (to, why) in edits {
        assert_eq!(walked("return n * 2;", to), Some(why), "{to}");
    }
}

/// A package shares functions in its constants: outside of every function, so not in the graph kept of the
/// libraries, but in the program's each time.
#[test]
fn what_a_package_s_constants_share_is_there_after_a_save() {
    let main = "import { counted, read } from \"kit\";
function twice(n: number): number { return n * 2; }
async function main() { console.log(counted(), counted(), read(), twice(3), await spawn(async () => counted())); }
";
    let files = [
        ("main.velt", main),
        (
            "package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"app\", version: \"0.1.0\", dependencies: { kit: { path: \"_kit\" } } };
",
        ),
        (
            "_kit/package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"kit\", version: \"0.1.0\" };
",
        ),
        (
            "_kit/src/lib.velt",
            "type F = () => i64;
function counts(): F { const n = shared(new Atomic<i64>(0)); return () => { n.add(1); return n.load(); }; }
export const counted = shared(counts());
export const read = shared(() => 7 as i64);
",
        ),
    ];
    let mut d = Differential::start(&files).expect("the program builds");
    for to in ["return n + n;", "const k = n; return k * 2;"] {
        let edited = main.replacen("return n * 2;", to, 1);
        let out = d.reload(&[("main.velt", &edited)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        let kept = d.kept.as_ref().expect("kept");
        assert_eq!(kept.libraries_walked_again(), None, "{to}");
    }
}

/// A constant of the program's module with a closure in it, in a program with a proxy that refuses a write in a
/// `try`: the function of std that throws there is left out of the walk, with what it alone calls (`twins.rs`).
#[test]
fn an_edit_of_a_module_constant_is_none_of_the_libraries() {
    let src = "const page = { show: (n: number): string => `at ${n}`, wide: 2 };
const refuses: any = new Proxy({ x: 0 } as any, { set: () => false });
function put(a: any, k: string): string { try { a[k] = 1; return \"put\"; } catch (e) { return \"refused\"; } }
async function main() {
  await sleep(1);
  console.log(page.show(page.wide), put(refuses, \"x\"), put({ x: 0 }, \"x\"));
}
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let mut now = src.to_string();
    for (from, to) in [
        ("`at ${n}`", "`at ${n + 1}`"),
        ("`at ${n + 1}`", "`${n}`"),
        ("a[k] = 1;", "a[k] = k;"),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        let kept = d.kept.as_ref().expect("kept");
        assert_eq!(kept.libraries_walked_again(), None, "{to}");
    }
}
