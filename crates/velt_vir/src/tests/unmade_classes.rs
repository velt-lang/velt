//! The `any` table of a class of the program is built where code allocates an object of the class or
//! of one that extends it (`Cx::note_made`). Code that puts a value of a class nobody makes into an
//! `any` (what a map gives for a key, a member of a union) holds the table's mark, and none of the
//! functions its slots would name are lowered.

/// The program of `src`: which of `classes` have `any` slots, and what it prints.
fn slots(src: &str, classes: &[&str]) -> (Vec<bool>, String) {
    let p = super::std_src::check_src(src);
    let v = super::lower_ok(&p);
    let has = |c: &str| {
        let end = format!("_{}{c}", c.len());
        (v.funcs.iter()).any(|f| f.symbol.starts_with("_Gany") && f.symbol.ends_with(&end))
    };
    let out = super::run(&p);
    assert_eq!((out.stderr.as_str(), out.code), ("", 0));
    (classes.iter().map(|c| has(c)).collect(), out.stdout)
}

const CLASSES: &str = "class Never { n: number = 1; name: string = \"x\"; tags: string[] = []; }
class Made { m: number = 2; }
";

#[test]
fn a_class_nobody_makes_has_no_any_glue_for_what_a_map_gives() {
    let src = format!(
        "{CLASSES}const m = new Map<string, Never>();
function get(k: string): any {{ return m.get(k); }}
const v: any = get(\"a\");
console.log(v === undefined, v?.name);
"
    );
    let (has, out) = slots(&src, &["Never"]);
    assert_eq!(out, "true undefined\n");
    assert_eq!(has, [false], "the `any` slots of a class nobody makes");
}

#[test]
fn a_union_member_nobody_makes_has_no_any_glue() {
    let src = format!(
        "{CLASSES}function pick(k: number): Never | Made | null {{ return k > 0 ? new Made() : null; }}
const v: any = pick(1);
console.log(v.m, v instanceof Made, v instanceof Never);
"
    );
    let (has, out) = slots(&src, &["Never", "Made"]);
    assert_eq!(out, "2 true false\n");
    assert_eq!(has, [false, true]);
}

/// `fill` holds a `Made` as `any` before its own code makes one.
#[test]
fn a_class_made_after_it_was_held_has_its_table() {
    let src = format!(
        "{CLASSES}const all: any[] = [];
function fill(old: Made[]): void {{
  for (const o of old) {{ all.push(o); }}
  old.push(new Made());
}}
const old: Made[] = [];
fill(old);
fill(old);
console.log(all.length, all[0].m, all[0] instanceof Made, Object.keys(all[0]));
"
    );
    let (has, out) = slots(&src, &["Never", "Made"]);
    assert_eq!(out, "1 2 true [ 'm' ]\n");
    assert_eq!(has, [false, true]);
}

/// A value's table is its static type's: `Base`'s, of which only objects of `Sub` are made.
#[test]
fn a_base_held_as_any_has_its_table_where_a_subclass_is_made() {
    let src = "class Base { n: number = 1; who(): string { return \"base\"; } }
class Sub extends Base { override who(): string { return \"sub\"; } }
function hold(b: Base): any { return b; }
function make(): Base { return new Sub(); }
const v: any = hold(make());
console.log(v.n, v.who(), v instanceof Base, v instanceof Sub, Object.keys(v));
";
    let (has, out) = slots(src, &["Base"]);
    assert_eq!(out, "1 sub true true [ 'n' ]\n");
    assert_eq!(has, [true]);
}

/// Shared code allocates the class at a placeholder: every instance of the class counts as made.
#[test]
fn a_generic_class_made_by_generic_code_has_its_tables() {
    let src = "class Box<T> { v: T; constructor(v: T) { this.v = v; } }
class Named { name: string = \"named\"; }
function hold<T>(b: Box<T>): any { return b; }
function make<T>(v: T): Box<T> { return new Box<T>(v); }
const all: any[] = [hold(make(1)), hold(make(\"s\")), hold(make(new Named())), hold(make([1, 2]))];
for (const x of all) { console.log(x.v, x instanceof Box); }
";
    let (_, out) = slots(src, &[]);
    assert_eq!(
        out,
        "1 true\ns true\nNamed { name: 'named' } true\n[ 1, 2 ] true\n"
    );
}

/// The `any` slots of the object type whose spelling holds `field`.
fn object_slots(src: &str, fields: &[&str]) -> (Vec<bool>, String) {
    let p = super::std_src::check_src(src);
    let v = super::lower_ok(&p);
    let has = |field: &str| {
        let named = format!("_20{field}_3a_20");
        (v.funcs.iter()).any(|f| f.symbol.starts_with("_Ganykeys_") && f.symbol.contains(&named))
    };
    let out = super::run(&p);
    assert_eq!((out.stderr.as_str(), out.code), ("", 0));
    (fields.iter().map(|f| has(f)).collect(), out.stdout)
}

/// A part takes its props as an `any`. `Unshown` is a value of the program, so its code is
/// lowered; `shown` shows it or doesn't.
fn parts(shown: &str) -> String {
    format!(
        "type Toasts = {{ all: string[]; shown: number }};
function part<P>(name: string): (p: P) => string {{
  return (p: P): string => {{ const given: any = p; return `${{name}}: ${{Object.keys(given).join(\",\")}}`; }};
}}
const Shown = part<{{ title: string }}>(\"shown\");
const Unshown = part<{{ toasts: Toasts; at: number }}>(\"unshown\");
function same(a: any, b: any): boolean {{ return a === b; }}
const all = [Unshown];
const one: any = {{ title: \"one\" }};
console.log(Shown({{ title: \"hello\" }}), all.length, same(one, one));
{shown}
"
    )
}

/// Nobody makes the props of `Unshown`: the program has none of their helpers.
#[test]
fn an_object_type_nobody_makes_has_no_any_glue() {
    let (has, out) = object_slots(&parts(""), &["toasts", "title"]);
    assert_eq!(out, "shown: title 1 true\n");
    assert_eq!(has, [false, true]);
}

/// The code that holds the props of `Unshown` is lowered before the code that makes them: by a
/// literal, by a spread, and in a function that is called later.
#[test]
fn an_object_type_made_after_it_was_held_has_its_table() {
    for make in [
        "console.log(all[0]({ toasts: { all: [], shown: 0 }, at: 1 }));",
        "const from = { toasts: { all: [\"a\"], shown: 1 }, at: 2 };\nconsole.log(all[0]({ ...from }));",
        "function show(at: number): string { return Unshown({ toasts: { all: [], shown: 0 }, at }); }\nconsole.log(show(3));",
    ] {
        let (has, out) = object_slots(&parts(make), &["toasts", "title"]);
        assert_eq!(out, "shown: title 1 true\nunshown: toasts,at\n", "{make}");
        assert_eq!(has, [true, true], "{make}");
    }
}

/// An object made at one type and seen at another, whose table code then puts it into an `any`
/// with: as one whose functions take `never`, as one it extends in an array of those, as one whose
/// fields are `readonly`.
#[test]
fn an_object_seen_at_a_type_nobody_makes_has_its_table() {
    for (src, want) in [
        (
            "interface Arms<T> { idle?: () => string; ready?: (v: T) => string }
interface Match<T> { run(arms: Arms<T>): string }
let seen: any = null;
const NONE: Match<never> = { run(arms) { seen = [arms]; return \"none\"; } };
const text: Match<string> = NONE;
text.run({ idle: () => \"idle\", ready: (v) => v });
console.log(seen[0].idle(), Object.keys(seen[0]).join());
",
            "idle idle,ready\n",
        ),
        (
            "interface Base { a: number }
interface Ext extends Base { b?: string }
function first(xs: Base[]): any { return xs[0]; }
const xs: Ext[] = [{ a: 1, b: \"x\" }];
const v: any = first(xs);
console.log(v.a, Object.keys(v).join());
",
            "1 a,b\n",
        ),
        (
            "interface Item { readonly id: number; readonly tags: readonly string[] }
function see(i: Item): any { return i; }
const w: { id: number; tags: string[] } = { id: 1, tags: [\"a\"] };
const v: any = see(w);
console.log(v.id, v.tags.length);
",
            "1 1\n",
        ),
    ] {
        let (_, out) = slots(src, &[]);
        assert_eq!(out, want, "{src}");
    }
}

/// A value held as `any` of a type the compiler found nobody to make, which is a fault of its own, stops the
/// program with a text that says so at its first use; the program that has none keeps its tables.
#[test]
fn a_value_whose_table_is_not_built_stops_the_program() {
    let src = "interface Arms<T> { idle?: () => string; ready?: (v: T) => string }
interface Match<T> { run(arms: Arms<T>): string }
let seen: any = null;
const NONE: Match<never> = { run(arms) { seen = [arms]; return \"none\"; } };
const text: Match<string> = NONE;
console.log(text.run({ idle: () => \"idle\", ready: (v) => v }));
console.log(seen[0].idle());
";
    let p = super::std_src::check_src(src);
    let stops =
        |v: &crate::vir::Program| v.funcs.iter().any(|f| f.symbol.starts_with("_Ganyunbuilt"));
    assert!(!stops(&super::lower_ok(&p)), "each table is built");
    crate::lower::SEEN_UNNOTED.with(|n| n.set(true));
    let (v, out) = (super::lower_ok(&p), super::run(&p));
    crate::lower::SEEN_UNNOTED.with(|n| n.set(false));
    assert!(stops(&v), "{v}");
    assert_eq!(
        (out.stdout.as_str(), out.code),
        ("none\n", 101),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("a fault of the compiler"),
        "{}",
        out.stderr
    );
}
