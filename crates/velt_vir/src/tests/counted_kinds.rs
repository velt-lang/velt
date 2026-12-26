//! A seed names types, and an edit can change what a name is (lower/boxing/set_kinds.rs). Each set of
//! the counted types then takes only what belongs in it: a class in the set of counted object types
//! was a use after free.

use crate::{lower_seeded, CountedSeed, LowerOptions};

use super::std_src::check_src;

/// Lowers `src`: its VIR and its seed. Every lowering in a test asks
/// whether its sets hold what they are for (`Cx::check_set_kinds`).
fn lower(src: &str, seed: Option<&CountedSeed>) -> (String, CountedSeed) {
    let hir = check_src(src);
    let opts = LowerOptions {
        counted_seed: seed,
        ..Default::default()
    };
    let (program, seed) = lower_seeded(&hir, &opts).expect("lowered");
    crate::verify(&program).expect("verified");
    (program.to_string(), seed)
}

/// What `P` is, and how one is made.
const KINDS: [(&str, &str, &str); 7] = [
    (
        "object type",
        "type P = { n: number; tag: string[] };",
        "{ n: 1, tag: [] }",
    ),
    (
        "class",
        "class P { n: number = 1; tag: string[] = []; }",
        "new P()",
    ),
    (
        "derived class",
        "class Q { n: number = 1; } class P extends Q { tag: string[] = []; }",
        "new P()",
    ),
    (
        "struct",
        "struct P { n: number; tag: string[]; }",
        "{ n: 1, tag: [] }",
    ),
    (
        "interface, its literal a struct",
        "interface P { n: number; tag: string[]; add(): number; }",
        "{ n: 1, tag: [], add() { return 1; } }",
    ),
    (
        "interface, its literal a class",
        "interface P { n: number; tag: string[]; add(): number; }",
        "{ n: 1, tag: [], add() { this.n += 1; return this.n; } }",
    ),
    (
        "class at a type argument",
        "class Of<T> { n: number = 1; tag: T[] = []; } type P = Of<string>;",
        "new Of<string>()",
    ),
];

/// A program that shares a `P`, and keeps some in an array and as an `any`.
fn program(kind: usize) -> String {
    let (_, decl, make) = KINDS[kind];
    format!(
        "{decl}
function main() {{
  const a: P = {make};
  const b = a;
  const bump = () => {{ b.tag.push(\"x\"); }};
  bump();
  const all: P[] = [a, {make}];
  const same = all;
  const add = () => {{ same.push(b); }};
  add();
  const held: any = a;
  console.log(a.n, all.length, held.n, held === b);
}}
"
    )
}

#[test]
fn a_name_that_is_another_kind_after_an_edit_goes_into_no_set_of_the_old_kind() {
    let first: Vec<_> = (0..KINDS.len()).map(|k| lower(&program(k), None)).collect();
    for (from, (_, seed)) in first.iter().enumerate() {
        for to in (0..KINDS.len()).filter(|to| *to != from) {
            let (_, warm) = lower(&program(to), Some(seed));
            // And from there on, as that version's own.
            let (_, again) = lower(&program(to), Some(&warm));
            let (from, to) = (KINDS[from].0, KINDS[to].0);
            assert_eq!(warm.representation_change(&again), None, "{from} to {to}");
        }
    }
}

/// Two literals of one interface, one a struct and one a class: one name for both, and each set takes
/// its own.
#[test]
fn two_types_of_one_name_go_each_into_its_own_set() {
    let src = "interface P { n: number; readonly locals: Record<string, unknown>; add(k: number): number; }
let seen: unknown = null;
function use(p: Partial<P>): number { seen = p; return p.add?.(3) ?? -1; }
function main() {
  const plain: P = { n: 1, locals: {}, add(k) { return k * 2; } };
  console.log(use(plain), seen === plain);
  const own: P = { n: 2, locals: {}, add(k) { this.n += k; return this.n; } };
  console.log(use(own), seen === own, own.n);
}
";
    let (cold, seed) = lower(src, None);
    let (warm, _) = lower(src, Some(&seed));
    assert!(warm == cold, "the same program with and without the seed");
}
