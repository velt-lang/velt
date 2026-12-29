//! A start from what an earlier version of the program left, after an edit that gives the
//! implementations of interfaces other numbers: the program a first build gives, whichever table the
//! trace glue compares an interface value's with (lower/boxing/seed/tables.rs).

use crate::{CountedSeed, KeptLowering, LowerOptions};

use super::counted_start::build;
use super::std_src::check_src;

/// Rings through fields of classes, for which the program has the collector, and through values of two interfaces. `more`: classes that implement them, before the ring's, each
/// used; `both`: what the first class of the ring implements, in the order it says so.
fn program(more: usize, both: &str) -> String {
    let class = |n: usize| {
        format!(
            "class More{n} implements Shown {{ to: Shown | null = null; show(): string {{ return \"{n}\"; }} }}\n"
        )
    };
    let used = |n: usize| {
        format!("  const m{n} = new More{n}(); m{n}.to = m{n}; console.log(m{n}.to?.show());\n")
    };
    let classes: String = (0..more).map(class).collect();
    let uses: String = (0..more).map(used).collect();
    format!(
        "interface Shown {{ show(): string }}
interface Named {{ name(): string }}
{classes}class A implements {both} {{
  shown: Shown | null = null;
  named: Named | null = null;
  peer: B | null = null;
  show(): string {{ return \"A\"; }}
  name(): string {{ return \"a\"; }}
}}
class B implements Named {{
  named: Named | null = null;
  peer: A | null = null;
  name(): string {{ return \"b\"; }}
}}
function main() {{
{uses}  const a = new A();
  const b = new B();
  a.shown = a;
  a.named = b;
  b.named = a;
  a.peer = b;
  b.peer = a;
  console.log(a.shown?.show(), a.named?.name(), b.named?.name());
}}
"
    )
}

/// What an edit goes from and to: fewer implementations than the number of one that was kept, some
/// added before, and a class whose two change places.
fn edits() -> Vec<(String, String)> {
    let [plain, swapped] = ["Shown, Named", "Named, Shown"].map(|both| program(0, both));
    let [one, many] = [1, 40].map(|n| program(n, "Shown, Named"));
    vec![
        (many.clone(), plain.clone()),
        (plain.clone(), one.clone()),
        (one, plain.clone()),
        (plain.clone(), many),
        (plain.clone(), swapped.clone()),
        (swapped, plain),
    ]
}

#[test]
fn a_build_after_an_edit_looks_for_its_own_implementations() {
    for (from, to) in edits() {
        let (first, ..) = build(&to, None);
        let (_, left, _) = build(&from, None);
        assert!(left.contains("\nJ"), "tables are left: {from}");
        let (second, ..) = build(&to, Some(&left));
        assert!(second == first, "the program of a first build: {to}");
    }
}

/// The same between two versions of a running program, and in the seed as another process reads it.
#[test]
fn a_version_after_an_edit_looks_for_its_own_implementations() {
    let version = |src: &str, before: &CountedSeed| {
        let opts = LowerOptions {
            counted_seed: Some(before),
            ..Default::default()
        };
        let (program, seed, _) =
            KeptLowering::lower(Box::new(check_src(src)), &opts).expect("lowered");
        (program.to_string(), seed)
    };
    for (from, to) in edits() {
        let (first, _) = version(&to, &CountedSeed::default());
        let (_, left) = version(&from, &CountedSeed::default());
        let read = CountedSeed::read(&left.written()).expect("a seed");
        assert!(read == left, "the seed as it was written");
        let (second, _) = version(&to, &read);
        assert!(second == first, "the program of a new start: {to}");
    }
}
