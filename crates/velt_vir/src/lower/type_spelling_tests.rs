//! One spelling per type (`type_spelling.rs`): every two types of a program are spelled alike
//! exactly when they are one type, which [`Same`] decides without the spelling.

use std::fmt::Write as _;

use rustc_hash::FxHashSet;
use velt_sema::hir::{AdtKind, Def, TyId, TyKind};

use super::parts_of;
use crate::lower::whole::Whole;
use crate::lower::Cx;
use crate::tests::std_src::check_src;

/// Compares types by what they hold, going around cycles: a pair being compared is assumed equal.
struct Same<'a, 'h> {
    cx: &'a mut Cx<'h>,
    known: FxHashSet<(TyId, TyId)>,
}

impl Same<'_, '_> {
    fn check(&mut self, a: TyId, b: TyId) -> bool {
        if a == b {
            return true;
        }
        let before = self.known.clone();
        if !self.known.insert((a, b)) {
            return true;
        }
        let same = self.differs_nowhere(a, b);
        if !same {
            self.known = before;
        }
        same
    }

    fn all(&mut self, a: &[TyId], b: &[TyId]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| self.check(x, y))
    }

    fn differs_nowhere(&mut self, a: TyId, b: TyId) -> bool {
        let (ka, kb) = (self.cx.raw_kind(a).clone(), self.cx.raw_kind(b).clone());
        let (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) = (&ka, &kb) else {
            // Alike but for their parts: with the parts taken out, one text.
            let shape = |k: &TyKind| {
                let mut text = format!("{k:?}");
                for t in parts_of(k) {
                    text = text.replacen(&format!("{t:?}"), "_", 1);
                }
                text
            };
            return shape(&ka) == shape(&kb) && self.all(&parts_of(&ka), &parts_of(&kb));
        };
        let hir = self.cx.hir;
        let nominal = |cx: &Cx, d| match hir.def(d) {
            Def::Adt(a) if a.kind == AdtKind::Anon => reaches(cx, d),
            Def::Enum(e) if e.is_union => reaches(cx, d),
            _ => true,
        };
        if nominal(self.cx, *d) || nominal(self.cx, *e) {
            return d == e && self.all(xs, ys);
        }
        match (hir.def(*d), hir.def(*e)) {
            (Def::Adt(f), Def::Adt(g)) => {
                f.fields.len() == g.fields.len()
                    && f.fields.iter().zip(&g.fields).all(|(f, g)| {
                        let (s, t) = (self.cx.subst_raw(f.ty, xs), self.cx.subst_raw(g.ty, ys));
                        let flags = |f: &velt_sema::hir::FieldDef| {
                            (f.name.clone(), f.optional || f.presence, f.presence)
                        };
                        flags(f) == flags(g) && self.check(s, t)
                    })
            }
            (Def::Enum(f), Def::Enum(g)) => {
                let (f, g) = (&f.variants, &g.variants);
                let mut left: Vec<TyId> = (g.iter())
                    .map(|v| self.cx.subst_raw(v.payload[0], ys))
                    .collect();
                f.len() == g.len()
                    && f.iter().all(|v| {
                        let m = self.cx.subst_raw(v.payload[0], xs);
                        let at = left.iter().position(|&n| self.check(m, n));
                        at.map(|i| left.swap_remove(i)).is_some()
                    })
            }
            _ => false,
        }
    }
}

/// Does object type or union `d` reach itself, by a walk of its own (one path at a time)?
fn reaches(cx: &Cx, d: velt_sema::hir::DefId) -> bool {
    let mut seen = FxHashSet::default();
    let mut todo = cx.members(d);
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            if let TyKind::Adt(x, _) = cx.raw_kind(t) {
                if *x == d {
                    return true;
                }
                todo.extend(cx.members(*x));
            }
            todo.extend(parts_of(cx.raw_kind(t)));
        }
    }
    false
}

/// Numbers that look random, the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = (self.0.wrapping_mul(6_364_136_223_846_793_005))
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }
}

/// A type over the named types `N0…`, the aliases `A0…` below `depth` and the generic `Box`.
fn written(dice: &mut Dice, depth: usize) -> String {
    let leaves = [
        "number", "string", "boolean", "null", "\"a\"", "\"b\"", "N0", "N1", "N2", "N3",
    ];
    if depth == 0 {
        return leaves[dice.roll(leaves.len())].into();
    }
    let a = written(dice, depth - 1);
    match dice.roll(9) {
        0 => format!("({a})[]"),
        1 => format!("[{a}, {}]", written(dice, depth - 1)),
        2 => format!("{{ x: {a}; y: {} }}", written(dice, depth - 1)),
        3 => format!("{{ x: {a}; y?: {a} }}"),
        4 => format!(
            "({a}) | {{ z: {} }} | {{ z: number; w: {a} }}",
            written(dice, depth - 1)
        ),
        5 => format!("Map<string, {a}>"),
        6 => format!("((p: {a}) => {a})"),
        7 => format!("Box<{a}>"),
        _ => format!("{{ \"a: b\": {a} }}"),
    }
}

/// The types of `src`, as lowering has them, with their spellings.
fn spelled<R>(src: &str, use_them: impl FnOnce(&mut Cx, Vec<(TyId, String)>) -> R) -> R {
    let hir = check_src(&format!("{src}function main() {{}}\n"));
    let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
    let mut all: Vec<TyId> = (0..hir.types.len() as u32)
        .map(TyId)
        .filter(|&t| !cx.mentions_params(t))
        .collect();
    all.iter_mut().for_each(|t| *t = cx.canon(*t));
    all.sort_by_key(|t| t.0);
    all.dedup();
    let texts = all.iter().map(|&t| (t, cx.type_key(t))).collect();
    use_them(&mut cx, texts)
}

/// Checks every pair of types of `src`; how many pairs are one type under two ids.
fn check_pairs(src: &str) -> usize {
    spelled(src, |cx, all| {
        let mut twins = 0;
        for (i, (a, x)) in all.iter().enumerate() {
            for (b, y) in &all[i + 1..] {
                let mut same = Same {
                    cx,
                    known: FxHashSet::default(),
                };
                let one = same.check(*a, *b);
                assert_eq!(one, x == y, "{x}\n{y}\n{src}");
                twins += usize::from(one);
            }
        }
        twins
    })
}

const NAMED: &str = "interface N0 { a: N1 | null; b: N2 | null }
interface N1 { a: N1 | null; b: N3 | null }
interface N2 { a: N1 | null; b: N3 | null }
interface N3 { k: N0[]; v: { a: N0 | null; b: N3 | null } }
interface Box<T> { x: T; y: T }
type R0 = string | R0[]; type R1 = string | R1[]; type R2 = string | R1[];
";

#[test]
fn two_types_are_spelled_alike_only_when_they_are_one() {
    let mut twins = 0;
    for seed in 0..12 {
        let mut dice = Dice(seed);
        let mut src = NAMED.to_string();
        for i in 0..14 {
            let t = written(&mut dice, 1 + i % 4);
            let _ = writeln!(src, "function f{i}(x: {t}): void {{}}");
            // The same type but for one place, or none.
            let places: Vec<usize> = t.match_indices("N").map(|(i, _)| i).collect();
            if !places.is_empty() {
                let mut u = t.clone().into_bytes();
                u[places[dice.roll(places.len())] + 1] = b'0' + dice.roll(4) as u8;
                let u = String::from_utf8(u).unwrap();
                let _ = writeln!(src, "function g{i}(x: {u}): void {{}}");
            }
        }
        src.push_str("function r(a: R0, b: R1, c: R2, d: { r: R0 }, e: { r: R1 }): void {}\n");
        twins += check_pairs(&src);
    }
    // `R1` and `R2` are two definitions of one union, which `Cx::canon` maps to one type
    // (`union_twin`), as it does every other pair here.
    assert_eq!(twins, 0);
}

#[test]
fn texts_that_ran_together_are_told_apart() {
    let src = "function f(a: (number | string)[], b: number | string[], c: (() => number) | string,
  d: () => number | string, e: { a: number; b: string }, g: { \"a: f64; b\": string },
  h: (() => number)[], i: () => number[]): void {}
";
    check_pairs(src);
    spelled(src, |_, all| {
        let texts: Vec<&str> = all.iter().map(|(_, t)| t.as_str()).collect();
        for t in [
            "(f64 | string)[]",
            "f64 | string[]",
            "{ a: f64; b: string }",
            "{ \"a: f64; b\": string }",
        ] {
            assert!(texts.contains(&t), "{t} in {texts:#?}");
        }
    });
}

/// A generic function type is an interface named by its text: an array of such functions was
/// spelled as a function that gives an array.
#[test]
fn an_array_of_generic_functions_is_no_function_that_gives_an_array() {
    let src = "type Id = <T>(x: T) => T;
type Wrap = <T>(x: T) => T[];
function f(a: Id[], b: Wrap, c: Id | string, d: { f: Id }): void {}
";
    check_pairs(src);
    spelled(src, |_, all| {
        let texts: Vec<&str> = all.iter().map(|(_, t)| t.as_str()).collect();
        // Between them the digest of what the text leaves out.
        for (start, end) in [("dyn (<T>(T) => T@", ")[]"), ("dyn (<T>(T) => T[]@", ")")] {
            let one = |t: &&str| t.starts_with(start) && t.ends_with(end);
            assert!(texts.iter().any(one), "{start}…{end} in {texts:#?}");
        }
    });
}

/// The text of a generic function type says nothing of what its type parameters extend.
#[test]
fn generic_functions_are_told_apart_by_what_their_type_parameters_extend() {
    let src = "interface Named { name: string }
type Kind<T> = T extends string ? number : T[];
type Any = <T>(x: T) => T;
type Obj = <T extends object>(x: T) => T;
type Key = <T extends string | number>(x: T) => T;
type Has = <T extends Named>(x: T) => T;
type Pair = <T extends object, U extends T>(x: T, y: U) => T;
type Loose = <T extends object, U>(x: T, y: U) => T;
type Gives = <T>(x: T) => Kind<T>;
type Holds = <T>(x: T, f: <U extends object>(y: U) => U) => T;
type Keeps = <T>(x: T, f: <U>(y: U) => U) => T;
function f(a: Any, b: Obj[], c: Key, d: Has, e: Pair, f: Loose, g: Gives, h: Holds, i: Keeps): void {}
function g(a: Any | string, b: { f: Obj }, c: Map<string, Key>): void {}
";
    check_pairs(src);
    let names = |src: &str| {
        spelled(src, |_, all| {
            let mut of: Vec<String> = (all.into_iter().map(|(_, t)| t))
                .filter(|t| t.starts_with("dyn (<T") && t.ends_with(')'))
                .collect();
            of.sort();
            of
        })
    };
    let all = names(src);
    assert_eq!(all.len(), 9, "{all:#?}");
    // The same in a program that declares others before them.
    let more = "type First<T> = T extends number ? string : T[];
type Early = <T extends { n: number }>(x: T) => First<T>;
function early(a: Early): void {}
";
    let with = names(&format!("{more}{src}"));
    assert!(all.iter().all(|n| with.contains(n)), "{all:#?}\n{with:#?}");
    assert_eq!(with.len(), 10, "{with:#?}");
    // Each alone in a program, where no number tells it from the others: the digest it has beside them.
    // (The text has the letters the program wrote first: `<T>(x: T) => T` and `<U>(y: U) => U` are one
    // type.)
    let digests = |names: Vec<String>| {
        let mut of: Vec<String> = (names.iter())
            .map(|n| {
                n.rsplit_once('@')
                    .map_or(n.as_str(), |(_, d)| d)
                    .to_string()
            })
            .collect();
        of.sort();
        of
    };
    let declared = src.split_once("function f(").unwrap().0;
    let types = [
        "Any", "Obj", "Key", "Has", "Pair", "Loose", "Gives", "Holds", "Keeps",
    ];
    let alone = (types.iter())
        .flat_map(|t| names(&format!("{declared}function f(a: {t}): void {{}}\n")))
        .collect();
    assert_eq!(digests(alone), digests(all));
}

/// Two types alike in all that makes a type, as two bounds with a function type in them are (each has a
/// set of its own for what it throws), are told apart by a number, as are those made of them.
#[test]
fn types_that_no_text_tells_apart_have_a_number() {
    let src = "interface Shape { area(): number; name: string }
interface Named { name: string; tell(): string }
type A = <F extends () => void>(f: F) => F;
type B = <F extends () => void>(f: F) => F;
type C = <F extends { on: () => number }>(f: F) => F;
type D = <F extends { on: () => number }>(f: F) => F;
type E = Shape & { on: () => number };
type F = Shape & { on: () => number };
type G = Pick<Shape, \"area\">;
type H = Omit<Shape, \"name\">;
type I = Shape & Named;
function f(a: A, b: B[], c: C, d: D | string, e: E, f: F, g: G, h: H, i: I): void {}
";
    check_pairs(src);
}

/// A label stands in front of a whole part, and what follows it doesn't belong to the part.
#[test]
fn a_label_says_which_part_it_names() {
    let mut src = "interface X { a: number; b: string; c: { d: number; e: string; f: boolean } }
interface T { up: T | null; x: X }
"
    .to_string();
    let parts = [
        "X",
        "X[]",
        "X | null",
        "X | string",
        "(X | string)[]",
        "X[] | string",
        "() => X",
        "(() => X)[]",
    ];
    for x in ["X", "T"] {
        for (i, p) in parts.iter().enumerate() {
            for (j, q) in parts.iter().enumerate() {
                let t = format!("{{ p: {p}; q: {q}; r: [{q}, {p}] }}").replace('X', x);
                let _ = writeln!(src, "function {x}{i}_{j}(x: {t}): void {{}}");
            }
        }
    }
    check_pairs(&src);
}

#[test]
fn a_larger_part_is_written_once() {
    let src = "interface Tree { kids: Tree[]; next: Tree | null; at: { x: number } }
type P = { a: number; b: string; c: { d: number; e: string; f: boolean } };
function f(t: Tree, p: { p: P; q: P; r: { a: number }; s: { a: number } }): void {}
";
    spelled(src, |_, all| {
        // Without the hash of its name.
        let texts: Vec<&str> = (all.iter())
            .map(|(_, t)| t.split_once('@').map_or(t.as_str(), |x| x.0))
            .collect();
        for t in [
            "#0=({ kids: #0[]; next: Option<#0>; at: { x: f64 } })",
            "{ p: #0={ a: f64; b: string; c: { d: f64; e: string; f: bool } }; q: #0; r: { a: f64 }; s: { a: f64 } }",
        ] {
            assert!(texts.contains(&t), "{t} in {texts:#?}");
        }
    });
}

/// `n` types that each refer to two others.
fn ring(n: usize) -> String {
    let mut src = String::new();
    for i in 0..n {
        let (a, b) = ((i + 1) % n, (i * 7 + 3) % n);
        let _ = writeln!(src, "interface I{i} {{ t: {i}; to: C{a} | null; g: C{b} | null }}\ninterface E{i} {{ end: C{i} | null }}\ntype C{i} = I{i} | E{i};");
    }
    src + "function f(c: C0): void {}\n"
}

/// `n` types that each mention the one before five times, none of them recursive.
fn ladder(n: usize) -> String {
    let mut src = "interface L0 { a: number; b: string }\n".to_string();
    for i in 1..n {
        let j = i - 1;
        let _ = writeln!(
            src,
            "interface L{i} {{ l: L{j}; r: [L{j}, L{j}[]]; f: (x: L{j}) => L{j} }}"
        );
    }
    let _ = writeln!(src, "function f(x: L{}): void {{}}", n - 1);
    src
}

#[test]
fn a_spelling_grows_with_the_types_it_mentions() {
    for make in [ring, ladder] {
        let longest = |n: usize| {
            spelled(&make(n), |_, all| {
                all.iter().map(|(_, t)| t.len()).max().unwrap()
            })
        };
        let (small, large) = (longest(20), longest(80));
        assert!(
            large < 5 * small,
            "{small} bytes for 20 types, {large} for 80"
        );
        assert!(small < 20 * 200, "{small} bytes for 20 types");
    }
}

/// A type whose fields never end, which only a declaration has, is spelled by its name at its
/// arguments: reading its members, as those of any other that reaches itself, didn't end.
#[test]
fn a_type_that_never_ends_is_spelled_without_its_members() {
    let src = "type Grown<X> = { v: X; next: Grown<{ x: X }> | null };\n\
               type List<X> = { v: X; next: List<X> | null };\n\
               interface Holder { held: Grown<number>; list: List<number> }\n\
               function main() {}\n";
    let hir = check_src(src);
    let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
    cx.lay.endless = Some(velt_sema::expansive_types::unused_endless(&hir));
    let texts: Vec<String> = (0..hir.types.len() as u32)
        .map(|i| cx.type_key(TyId(i)))
        .collect();
    assert!(texts.iter().any(|t| t.starts_with("()<")), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("next: ")), "{texts:?}");
}
