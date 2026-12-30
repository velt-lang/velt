//! The editor query API (`velt_sema::ide`, docs/internals/contracts/sema_ide.md).

mod common;

use common::programs::{load_src, load_src_at, load_src_lenient, load_src_lenient_at, repo_root};
use velt_common::FileId;
use velt_sema::ide::{check_for_ide, Analysis, DefKind};

/// Analysis of an inline program, its root file and source.
fn analyze(src: &str) -> (Analysis, FileId) {
    let l = load_src(src);
    let file = l.modules[l.root].file;
    (check_for_ide(&l.modules, l.root, None), file)
}

/// Byte offset of the `n`th (0-based) occurrence of `needle` in `src`, plus `delta`.
fn at(src: &str, needle: &str, n: usize, delta: u32) -> u32 {
    let mut from = 0;
    for _ in 0..n {
        from += src[from..].find(needle).expect("needle") + needle.len();
    }
    (from + src[from..].find(needle).expect("needle")) as u32 + delta
}

const PROGRAM: &str = "struct Point { x: i64; y: i64; }
class User {
  name: string;
  constructor(name: string) { this.name = name; }
  greet(greeting: string): string { return `${greeting} ${this.name}`; }
  get shout(): string { return this.name; }
}
function make(n: i64): Point { return Point { x: n, y: 2 }; }
function main() {
  const p = make(1);
  let total = p.x + p.y;
  const u = new User(\"ann\");
  console.log(u.greet(\"hi\"), total, u.shout);
  const m = new Map<string, i64>();
  m.set(\"a\", total);
  const f = (z: i64) => `${z}`;
  console.log(f(1), Math.PI, m.size);
}
";

#[test]
fn def_at_resolves_uses_and_declarations() {
    let (a, file) = analyze(PROGRAM);
    let d = a.def_at(file, at(PROGRAM, "make(1)", 0, 1)).expect("make");
    assert_eq!((d.name.as_str(), d.kind), ("make", DefKind::Function));
    assert_eq!(d.span.lo, at(PROGRAM, "make(n", 0, 0));
    assert_eq!(d.detail, "function make(n: i64): Point");
    let x = a.def_at(file, at(PROGRAM, "p.x", 0, 2)).expect("field");
    assert_eq!((x.name.as_str(), x.kind), ("x", DefKind::Field));
    assert_eq!(x.detail, "(field) Point.x: i64");
    let g = a
        .def_at(file, at(PROGRAM, "greet(\"hi\")", 0, 0))
        .expect("method");
    assert_eq!(g.kind, DefKind::Method);
    assert_eq!(g.detail, "(method) User.greet(greeting: string): string");
    let s = a
        .def_at(file, at(PROGRAM, "u.shout", 0, 3))
        .expect("getter");
    assert_eq!(s.kind, DefKind::Getter);
    let t = a
        .def_at(file, at(PROGRAM, "total, u", 0, 0))
        .expect("local");
    assert_eq!(
        (t.kind, t.detail.as_str()),
        (DefKind::Local, "let total: i64")
    );
    assert_eq!(t.span.lo, at(PROGRAM, "total =", 0, 0));
    let own = a
        .def_at(file, at(PROGRAM, "total =", 0, 0))
        .expect("declaration");
    assert!(own.same_def(&t));
    let ty = a
        .def_at(file, at(PROGRAM, "Point {", 1, 0))
        .expect("struct");
    assert_eq!(ty.kind, DefKind::Struct);
    let pi = a.def_at(file, at(PROGRAM, "PI", 0, 0)).expect("static");
    assert_eq!(pi.kind, DefKind::StaticField);
    let prelude = a
        .def_at(file, at(PROGRAM, "set(", 0, 0))
        .expect("prelude method");
    assert_ne!(prelude.module, 0, "declared in the prelude");
}

#[test]
fn type_at_shows_source_names() {
    let (a, file) = analyze(PROGRAM);
    assert_eq!(
        a.type_at(file, at(PROGRAM, "p = ", 0, 0)).as_deref(),
        Some("Point")
    );
    assert_eq!(
        a.type_at(file, at(PROGRAM, "m = ", 0, 0)).as_deref(),
        Some("Map<string, i64>")
    );
    assert_eq!(
        a.type_at(file, at(PROGRAM, "u.greet", 0, 0)).as_deref(),
        Some("User")
    );
    assert_eq!(
        a.type_at(file, at(PROGRAM, "f(1)", 0, 0)).as_deref(),
        Some("(z: i64) => string")
    );
    assert_eq!(
        a.type_at(file, at(PROGRAM, "p.x + p.y", 0, 2)).as_deref(),
        Some("i64")
    );
}

#[test]
fn scope_at_lists_visible_names() {
    let (a, file) = analyze(PROGRAM);
    let names: Vec<String> = a
        .scope_at(file, at(PROGRAM, "console.log(u.greet", 0, 0))
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    for n in [
        "p", "total", "u", "make", "Point", "User", "main", "Map", "Math",
    ] {
        assert!(names.contains(&n.to_string()), "{n} missing: {names:?}");
    }
    assert!(
        !names.contains(&"m".to_string()),
        "declared later in the block"
    );
    let in_make: Vec<String> = a
        .scope_at(file, at(PROGRAM, "Point { x: n", 0, 0))
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(in_make.contains(&"n".to_string()));
    assert!(!in_make.contains(&"total".to_string()));
}

#[test]
fn members_of_values_and_types() {
    let (a, file) = analyze(PROGRAM);
    let ms = a.members_of_type_at(file, at(PROGRAM, "u.greet", 0, 0));
    let names: Vec<&str> = ms.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names, ["name", "greet", "shout"]);
    let greet = ms.iter().find(|(n, _, _)| n == "greet").expect("greet");
    assert_eq!(greet.2, "(greeting: string) => string");
    let map = a.members_of_type_at(file, at(PROGRAM, "m.set", 0, 0));
    let set = map.iter().find(|(n, _, _)| n == "set").expect("Map.set");
    assert_eq!(set.2, "(key: string, value: i64) => Map<string, i64>");
    assert!(map.iter().any(|(n, _, t)| n == "size" && t == "usize"));
    assert!(
        !map.iter().any(|(n, _, _)| n == "slots"),
        "private members are hidden"
    );
    let math = a.members_of_type_at(file, at(PROGRAM, "Math.PI", 0, 0));
    assert!(math.iter().any(|(n, _, t)| n == "PI" && t == "f64"));
    assert!(math.iter().any(|(n, _, _)| n == "sqrt"));
    let local = a.def_at(file, at(PROGRAM, "p = ", 0, 0)).expect("p");
    let fields: Vec<String> = a
        .members_of(&local)
        .into_iter()
        .map(|(n, _, _)| n)
        .collect();
    assert_eq!(fields, ["x", "y"]);
    let arr = analyze("function main() { const xs = [1, 2]; console.log(xs.length); }");
    let off = at(
        "function main() { const xs = [1, 2]; console.log(xs.length); }",
        "xs.length",
        0,
        0,
    );
    let arr_members = arr.0.members_of_type_at(arr.1, off);
    assert!(
        arr_members
            .iter()
            .any(|(n, _, t)| n == "map" && t.starts_with("(f: (arg0: f64, arg1: i64) => U)")),
        "{arr_members:?}"
    );
}

/// The index a callback gets from the standard library, an integer there, is a number in the body. It is one
/// name, shown as the body sees it; so is an integer that a loop takes apart.
#[test]
fn an_index_of_std_is_one_name() {
    let arrow =
        "function main() {\n  [10, 20].forEach((x, i) => { console.log(i, () => i / x); });\n}\n";
    let annotated = arrow.replace("i)", "i: number)");
    let entries = "function main() {\n  for (const [i, x] of [10].entries()) { console.log(i, () => i / x); }\n}\n";
    for (src, first, shown) in [
        (arrow, "i) =>", "(parameter) i: f64"),
        (&*annotated, "i: number", "(parameter) i: f64"),
        (entries, "i, x]", "const i: f64"),
    ] {
        let (a, file) = analyze(src);
        for (needle, delta) in [(first, 0), ("(i, ()", 1), ("i / x", 0)] {
            let def = a.def_at(file, at(src, needle, 0, delta)).expect(needle);
            assert_eq!(def.detail, shown, "{needle} in {src}");
            assert_eq!(a.references(&def).len(), 3, "{needle} in {src}");
        }
    }
}

/// The variable of a `catch` is what its name denotes, whatever type it is given.
#[test]
fn a_catch_variable_with_a_type_is_the_variable() {
    for ty in ["", ": any", ": unknown"] {
        let src = format!("function main() {{\n  try {{ throw new Error(\"a\"); }} catch (err{ty}) {{ console.log(String(err)); }}\n}}\n");
        let (a, file) = analyze(&src);
        for needle in ["err{ty})".replace("{ty}", ty), "err));".into()] {
            let def = a.def_at(file, at(&src, &needle, 0, 0)).expect(&needle);
            assert_eq!(
                (def.name.as_str(), def.kind),
                ("err", DefKind::Local),
                "{src}"
            );
            assert_eq!(a.references(&def).len(), 2, "{src}");
        }
    }
}

/// `typeof x` in a type names the value `x`: a module's, a local and one of a function around.
#[test]
fn a_type_query_is_a_use_of_the_value() {
    let src = "const top = { a: 1 };
type Key = keyof typeof top;
function get(s: string, k: Key, t: typeof top): number { return top[s as keyof typeof top] + t[k]; }
function main() {
  const own = { b: 2 };
  const f = (s: string) => own[s as keyof typeof own];
  console.log(get(\"a\", \"a\", top), f(\"b\"), own.b);
}
";
    let (a, file) = analyze(src);
    for (decl, uses) in [("top =", 6), ("own =", 4)] {
        let def = a.def_at(file, at(src, decl, 0, 0)).expect(decl);
        assert_eq!(a.references(&def).len(), uses, "{decl}");
    }
}

/// The writes that give a function its members, right after its declaration, name it.
#[test]
fn a_member_written_to_a_function_names_it() {
    let src = "interface Runner { (): number; stop: number; go: string; }
function make(): Runner {
  const run = (() => 1) as Runner;
  run.stop = 2;
  run.go = \"a\";
  return run;
}
function main() { console.log(make().stop); }
";
    let (a, file) = analyze(src);
    let run = a.def_at(file, at(src, "run =", 0, 0)).expect("run");
    assert_eq!(a.references(&run).len(), 4);
}

/// A parameter whose default is filled in is one name, also where a later default reads it.
#[test]
fn a_parameter_with_a_default_is_one_parameter() {
    let src = "function f(k: number, u: \"a\" | \"b\" = k > 3 ? \"a\" : \"b\", w: number | string = k > 3 ? 1 : u): string {
  return `${u}${w}`;
}
function main() { const g = (n = 1) => n + n; console.log(f(1), g()); }
";
    let (a, file) = analyze(src);
    for (decl, uses) in [("k: number", 3), ("u: ", 3), ("w: ", 2), ("n = 1", 3)] {
        let def = a.def_at(file, at(src, decl, 0, 0)).expect(decl);
        assert_eq!(def.kind, DefKind::Parameter, "{decl}");
        assert_eq!(a.references(&def).len(), uses, "{decl}");
    }
}

/// The names a pattern at the top of a module declares are the module's in its value too.
#[test]
fn a_destructured_name_is_used_in_its_own_value() {
    let src = "const [even, odd] = [
  (n: number): boolean => (n == 0 ? true : odd(n - 1)),
  (n: number): boolean => (n == 0 ? false : even(n - 1)),
];
function main() { console.log(even(2), odd(2)); }
";
    let (a, file) = analyze(src);
    for (name, decl) in [("even", "even,"), ("odd", "odd]")] {
        let def = a.def_at(file, at(src, decl, 0, 0)).expect(decl);
        assert_eq!(a.references(&def).len(), 3, "{name}");
        let in_value = a
            .def_at(file, at(src, &format!("{name}(n - 1"), 0, 0))
            .expect(name);
        assert!(in_value.same_def(&def), "{in_value:?}");
    }
}

#[test]
fn references_cover_every_use() {
    let (a, file) = analyze(PROGRAM);
    let total = a.def_at(file, at(PROGRAM, "total =", 0, 0)).expect("total");
    let spans = a.references(&total);
    assert_eq!(spans.len(), 3, "declaration + 2 uses");
    assert!(spans
        .iter()
        .all(|s| &PROGRAM[s.lo as usize..s.hi as usize] == "total"));
    let name = a
        .def_at(file, at(PROGRAM, "name: string;", 0, 0))
        .expect("field");
    let uses: Vec<&str> = a
        .references(&name)
        .iter()
        .map(|s| &PROGRAM[s.lo as usize..s.hi as usize])
        .collect();
    assert_eq!(
        uses.len(),
        4,
        "declaration, ctor assignment, greet, shout: {uses:?}"
    );
    let point = a.def_at(file, at(PROGRAM, "Point {", 0, 0)).expect("Point");
    assert_eq!(a.references(&point).len(), 3);
}

#[test]
fn works_with_errors_and_without_main() {
    let src = "function f(a: i64): i64 { return a + \"x\"; }
function g(): i64 { const b = 2; return b; }";
    let (a, file) = analyze(src);
    assert!(a.diagnostics().iter().any(|d| d.is_error()));
    assert!(!a.diagnostics().iter().any(|d| d.message.contains("main")));
    let b = a
        .def_at(file, at(src, "b;", 0, 0))
        .expect("g is checked despite f's error");
    assert_eq!(b.detail, "const b: i64");
    let broken = "function main() { const x = 1; x. }";
    let l = load_src_lenient(broken);
    let an = check_for_ide(&l.modules, l.root, None);
    let names: Vec<String> = an
        .scope_at(l.modules[l.root].file, at(broken, "x.", 0, 0))
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(names.contains(&"main".to_string()));
}

#[test]
fn nested_items_interfaces_and_imports() {
    let src = "interface Named { name: string; hello(): string { return this.name; } }
class Dog implements Named { name: string = \"rex\"; }
function main() {
  function helper(d: Dog): string { return d.hello(); }
  console.log(helper(new Dog()));
}";
    let (a, file) = analyze(src);
    let h = a
        .def_at(file, at(src, "helper(new", 0, 0))
        .expect("nested fn");
    assert_eq!(h.span.lo, at(src, "helper(d", 0, 0));
    let hello = a
        .def_at(file, at(src, "hello()", 1, 0))
        .expect("default method");
    assert_eq!(hello.span.lo, at(src, "hello()", 0, 0));
    let scope: Vec<String> = a
        .scope_at(file, at(src, "console", 0, 0))
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(scope.contains(&"helper".to_string()));
}

#[test]
fn hover_shows_what_a_function_throws() {
    let src = "class NotFound extends Error {}
class Forbidden extends Error {}
function load(id: string): string { if (id == \"\") throw new NotFound(id); throw new Forbidden(id); }
function safe(): i64 { return 1; }
function main() { try { load(\"x\"); } catch (e) { console.log(e.message); } console.log(safe()); }";
    let (a, file) = analyze(src);
    let load = a.def_at(file, at(src, "load(\"x\")", 0, 0)).expect("load");
    assert_eq!(
        load.detail,
        // Sorted by name, as diagnostics show a union of named types (`display_union`).
        "function load(id: string): string throws Forbidden | NotFound"
    );
    let safe = a.def_at(file, at(src, "safe()", 1, 0)).expect("safe");
    assert_eq!(safe.detail, "function safe(): i64");
}

#[test]
fn constructor_detail_shows_its_visibility() {
    let src = "class Token {
  private constructor(readonly id: i64) {}
  static make(): Token { return new Token(1); }
}
class Base { protected constructor() {} }
function main() { console.log(Token.make().id); }
";
    let (a, file) = analyze(src);
    let detail = |needle: &str| {
        let d = a.def_at(file, at(src, needle, 0, 1)).expect("constructor");
        assert_eq!(d.kind, DefKind::Constructor);
        d.detail
    };
    assert_eq!(
        detail("constructor(readonly"),
        "private constructor Token(id: i64)"
    );
    assert_eq!(detail("constructor() {}"), "protected constructor Base()");
}

#[test]
fn jsx_tags_and_attributes() {
    let src = "// @jsxImportSource ./_jsx_test_provider
function main() { const e = <a href=\"/x\">x</a>; }";
    let l = load_src_at(&repo_root().join("tests/golden/lang/main.velt"), src);
    let file = l.modules[l.root].file;
    let a = check_for_ide(&l.modules, l.root, None);
    let tags = a.jsx_intrinsics(file);
    let names: Vec<&str> = tags.iter().map(|(n, _, _)| n.as_str()).collect();
    assert!(
        names.starts_with(&["a", "br", "button", "div"]),
        "{names:?}"
    );
    let (_, anchor, ty) = &tags[0];
    assert_eq!(anchor.kind, DefKind::Field);
    assert_eq!(
        ty,
        "{ href: string | undefined; class: string | undefined; title: string | undefined }"
    );
    // The tag in the source names the same field, and its attributes are the members.
    let used = a.def_at(file, at(src, "<a", 0, 1)).expect("tag");
    assert!(used.same_def(anchor));
    let attrs: Vec<(String, String)> = a
        .members_of(anchor)
        .into_iter()
        .map(|(n, _, t)| (n, t))
        .collect();
    assert_eq!(
        attrs[0],
        ("href".to_string(), "string | undefined".to_string())
    );
    assert_eq!(attrs.len(), 3);
    // A file without JSX has no tags.
    let (plain, plain_file) = analyze("function main() {}");
    assert!(plain.jsx_intrinsics(plain_file).is_empty());
}

#[test]
fn members_of_a_field_are_the_members_of_its_type() {
    let src = "struct Inner { a: i64; b: string; }
struct Outer { inner: Inner; }
function main() { const o = Outer { inner: Inner { a: 1, b: \"x\" } }; console.log(o.inner.a); }";
    let (a, file) = analyze(src);
    let inner = a.def_at(file, at(src, "inner.a", 0, 0)).expect("field");
    let names: Vec<String> = a
        .members_of(&inner)
        .into_iter()
        .map(|(n, _, _)| n)
        .collect();
    assert_eq!(names, ["a", "b"]);
}

#[test]
fn inferred_throws_and_mutation() {
    let src = "class NotFound extends Error {}
class Cart {
  items: string[];
  constructor() { this.items = []; }
  add(item: string) { this.items.push(item); }
  count(): usize { return this.items.length; }
}
function fill(cart: Cart, xs: string[], n: i64) { cart.add(\"a\"); console.log(xs.length, n); }
function find(id: string): string { if (id == \"\") throw new NotFound(id); return id; }
function main() {
  const c = new Cart();
  const tag = (xs: string[]) => { xs.push(\"t\"); };
  const ys: string[] = [];
  fill(c, ys, 1);
  tag(ys);
  try { find(\"x\"); } catch (e) {}
  console.log(c.count());
}";
    let (a, file) = analyze(src);
    let def = |needle: &str, n: usize| a.def_at(file, at(src, needle, n, 0)).expect(needle);
    let add = def("add(item", 0);
    assert_eq!(a.mutation_of(&add).map(|m| m.this), Some(true));
    let count = def("count()", 0);
    assert_eq!(a.mutation_of(&count).map(|m| m.any()), Some(false));
    let fill = def("fill(cart", 0);
    let m = a.mutation_of(&fill).expect("fill");
    assert_eq!(
        (m.this, m.params.clone()),
        (false, vec!["cart".to_string()])
    );
    // Closures take their parameters by the callback convention: nothing is inferred.
    let tag = def("tag =", 0);
    assert!(a.mutation_of(&tag).is_none());
    let find = def("find(id", 0);
    assert_eq!(a.throws_of(&find), Some("NotFound"));
    assert_eq!(a.throws_of(&fill), None);
    let local = def("ys:", 0);
    assert!(a.mutation_of(&local).is_none());
}

#[test]
fn closing_tags_name_what_their_opening_tags_do() {
    let src = "// @jsxImportSource ./_jsx_test_provider
function Card(props: { title: string; children: JSX.Element }): JSX.Element { return <div>{props.title}</div>; }
function main() { const e = <Card title=\"t\"><p>x</p></Card>; }";
    let l = load_src_at(&repo_root().join("tests/golden/lang/main.velt"), src);
    let file = l.modules[l.root].file;
    let a = check_for_ide(&l.modules, l.root, None);
    let card = a
        .def_at(file, at(src, "</Card>", 0, 3))
        .expect("closing component");
    assert_eq!(card.span.lo, at(src, "Card(props", 0, 0));
    let p_open = a.def_at(file, at(src, "<p>", 0, 1)).expect("opening tag");
    let p_close = a.def_at(file, at(src, "</p>", 0, 2)).expect("closing tag");
    assert!(p_open.same_def(&p_close));
    // References (and so rename) include the closing tag.
    let refs: Vec<u32> = a.references(&card).iter().map(|s| s.lo).collect();
    assert!(refs.contains(&at(src, "</Card>", 0, 2)), "{refs:?}");
    assert!(refs.contains(&at(src, "<Card title", 0, 1)), "{refs:?}");
}

#[test]
fn a_mismatched_closing_tag_names_nothing() {
    let src = "// @jsxImportSource ./_jsx_test_provider
function Card(props: { title: string }): JSX.Element { return <div>{props.title}</div>; }
function main() { const e = <Card title=\"t\"></Other>; }";
    let l = load_src_lenient_at(&repo_root().join("tests/golden/lang/main.velt"), src);
    let file = l.modules[l.root].file;
    let a = check_for_ide(&l.modules, l.root, None);
    let card = a.def_at(file, at(src, "<Card", 0, 1)).expect("opening tag");
    let other = at(src, "</Other>", 0, 2);
    let found = a.def_at(file, other);
    assert!(
        !found.as_ref().is_some_and(|d| d.same_def(&card)),
        "{found:?}"
    );
    assert!(!a.references(&card).iter().any(|s| s.lo == other));
}

const INTERSECTION: &str = "type Named = { name: string };
type Person = Named & { age: i64 };
function main() {
  const p: Person = { name: \"a\", age: 3 };
  console.log(p.name, p.age);
}
";

/// A field of an intersection's object type is declared where the first operand that has it
/// writes it.
#[test]
fn def_at_resolves_intersection_fields_to_their_operand() {
    let (a, file) = analyze(INTERSECTION);
    let name = a
        .def_at(file, at(INTERSECTION, "p.name", 0, 2))
        .expect("name");
    assert_eq!((name.name.as_str(), name.kind), ("name", DefKind::Field));
    assert_eq!(name.span.lo, at(INTERSECTION, "name: string", 0, 0));
    let age = a
        .def_at(file, at(INTERSECTION, "p.age", 0, 2))
        .expect("age");
    assert_eq!(age.span.lo, at(INTERSECTION, "age: i64", 0, 0));
}

#[test]
fn extension_methods_on_function_types_hover_with_their_own_parameters() {
    // `() => R` says nothing of what it throws, so neither does the hover.
    let src = "class E { name: string = \"e\"; }
extend<R> (() => R) {
  run(e: E): R { console.log(e.name); return this(); }
  map<U>(g: (r: R) => U): U { return g(this()); }
}
function main() { const f = () => 1; console.log(f.run(new E()), f.map((x: number) => x)); }";
    let (a, file) = analyze(src);
    let run = a.def_at(file, at(src, "run(e", 0, 0)).expect("run");
    assert_eq!(run.detail, "(method) run<R>(e: E): R");
    let map = a.def_at(file, at(src, "map<U>", 0, 0)).expect("map");
    assert!(
        map.detail.starts_with("(method) map<R, U>(g: ") && map.detail.ends_with("): U"),
        "{}",
        map.detail
    );
}

#[test]
fn an_extension_methods_own_parameter_on_a_function_type_keeps_its_name() {
    let src = "extend<R> (() => R) {
  run<E>(x: E): R { return this(); }
}
function main() { const f = () => 1; console.log(f.run(2)); }";
    let (a, file) = analyze(src);
    let run = a.def_at(file, at(src, "run<E>", 0, 0)).expect("run");
    assert_eq!(run.detail, "(method) run<R, E>(x: E): R");
}

/// An array literal of `as const` elements is a `string[]`, and keeps their literal types where
/// the program needs them (`kept_literals`): the editor checks it again as `velt check` does.
#[test]
fn as_const_elements_have_the_type_the_program_needs() {
    let used = "function add(xs: string[]): void { xs.push(\"up\"); }\nfunction main() {\n  const dirs = [\"ltr\" as const, \"rtl\" as const];\n  add(dirs);\n}\n";
    let (a, file) = analyze(used);
    assert!(a.diagnostics().is_empty(), "{:?}", a.diagnostics());
    let t = a.type_at(file, at(used, "dirs", 0, 1)).expect("type");
    assert_eq!(t, "string[]");
    let needed = "function main() {\n  const dirs = [\"ltr\" as const, \"rtl\" as const];\n  const d: \"ltr\" | \"rtl\" = dirs[0];\n  console.log(d);\n}\n";
    let (a, file) = analyze(needed);
    assert!(a.diagnostics().is_empty(), "{:?}", a.diagnostics());
    let t = a.type_at(file, at(needed, "dirs", 0, 1)).expect("type");
    assert!(t.contains("\"ltr\"") && t.contains("\"rtl\""), "{t}");
    // Another error is reported alone, the one the literal types solve is not.
    let wrong = needed.replace(
        "console.log(d)",
        "const n: number = \"x\"; console.log(d, n)",
    );
    let (a, _) = analyze(&wrong);
    assert_eq!(a.diagnostics().len(), 1, "{:?}", a.diagnostics());
}

/// `filter` with a type guard gives the narrowed type where the program needs it
/// (`asked_guards`), in the editor as in `velt check`.
#[test]
fn a_filter_with_a_guard_has_the_type_the_program_needs() {
    let plain = "function main() {\n  const ns: (number | null)[] = [1, null];\n  const known = ns.filter((n) => n !== null);\n  console.log(known.length);\n}\n";
    let (a, file) = analyze(plain);
    assert!(a.diagnostics().is_empty(), "{:?}", a.diagnostics());
    let t = a.type_at(file, at(plain, "known", 0, 1)).expect("type");
    assert!(t.contains("null"), "{t}");
    let needed = plain.replace("known.length", "known.map((k) => k + 1).length");
    let (a, file) = analyze(&needed);
    assert!(a.diagnostics().is_empty(), "{:?}", a.diagnostics());
    let t = a.type_at(file, at(&needed, "known", 0, 1)).expect("type");
    assert!(!t.contains("null"), "{t}");
}

/// A `Math` function of `f32`s gives an `f32` in the editor too, which loads no module for the
/// functions `min` and `max` compile to (`body/expr/math_f32.rs`).
#[test]
fn math_of_f32s_is_an_f32() {
    let src = "function f(x: f32, xs: f32[], n: number): f32 {
  const low = Math.min(x, 0.5);
  const high = Math.max(...xs, 1);
  const root = Math.sqrt(x);
  const sign = Math.sign(x);
  const mixed = Math.max(x, n);
  const all: f32 = low + high + root + sign;
  return mixed > 1 ? all : low;
}
f(1, [2], 3);
";
    let (a, file) = analyze(src);
    let errors: Vec<_> = a.diagnostics().iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:?}");
    for (name, ty) in [
        ("low", "f32"),
        ("high", "f32"),
        ("root", "f32"),
        ("sign", "f32"),
        ("mixed", "f64"),
    ] {
        let d = a.def_at(file, at(src, name, 0, 0)).expect(name);
        assert!(d.detail.ends_with(&format!(": {ty}")), "{}", d.detail);
    }
}

/// A class field without a type has its checked initializer's (#1495), and the rest of the
/// program is analyzed with it.
#[test]
fn a_field_without_a_type_has_its_initializer_s() {
    let src = "class A { stats = { done: 0 }; first = new B().list; }
class B { list = [\"x\"].map((s) => s.length); }
function main() {
  const a = new A();
  const s = a.stats;
  const f = a.first;
  console.log(s, f);
}
";
    let (a, file) = analyze(src);
    assert!(a.diagnostics().is_empty(), "{:?}", a.diagnostics());
    let ty = |needle| a.type_at(file, at(src, needle, 0, 0));
    assert_eq!(ty("s = a").as_deref(), Some("{ done: f64 }"));
    assert_eq!(ty("f = a").as_deref(), Some("f64[]"));
}

/// An initializer that uses `this` is checked as a method (`init_this`): what is in it still has
/// its places and types, and no member shows that the program doesn't declare.
#[test]
fn an_initializer_with_this_is_analyzed_where_it_is() {
    let src = "class A { n = 1; add = (k: number) => this.n + k; twice = this.n * 2; }
function main() { const a = new A(); console.log(a.add(1), a.twice); }
";
    let (a, file) = analyze(src);
    assert!(a.diagnostics().is_empty(), "{:?}", a.diagnostics());
    let ty = |needle, d| a.type_at(file, at(src, needle, 0, d));
    assert_eq!(ty("this.n + k", 5).as_deref(), Some("f64"));
    assert_eq!(ty("a.twice", 2).as_deref(), Some("f64"));
    let members = a.members_of_type_at(file, at(src, "a = new", 0, 0));
    let names: Vec<&str> = members.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names, ["n", "add", "twice"]);
}

/// A namespace's types are found as `velt check` finds them, the program's own, a `declare
/// global` one and std's `NodeJS` (#7031); a private member stays an error.
#[test]
fn namespaces_resolve_in_the_editor() {
    let src = "declare global { namespace NodeJS { interface ProcessEnv { APP: string } } }
namespace Shape { export type Side = number; type Hidden = string; export interface Box { w: Side } }
function area(b: Shape.Box, t: NodeJS.Timeout, e: NodeJS.ProcessEnv): Shape.Side { return b.w; }
function main() { console.log(area.length); }
";
    let (a, file) = analyze(src);
    let errors: Vec<&str> = a.diagnostics().iter().map(|d| d.message.as_str()).collect();
    assert!(errors.is_empty(), "{errors:?}");
    let b = at(src, "b.w", 0, 0);
    assert_eq!(a.type_at(file, b).as_deref(), Some("Shape.Box"));
    let (a, _) = analyze(&src.replace("t: NodeJS.Timeout", "t: Shape.Hidden"));
    let errors: Vec<&str> = a.diagnostics().iter().map(|d| d.message.as_str()).collect();
    assert!(
        errors.len() == 1 && errors[0].contains("Hidden"),
        "{errors:?}"
    );
}
