//! What the build says of writes through a cast's type that the object can't take
//! (`view_refusal/stops.rs`, `view_refusal/lost.rs`, #7576).

mod common;

use common::programs::load_src;

/// The warnings of `src` about such writes, failing the test on an error.
fn warnings(src: &str) -> Vec<String> {
    let l = load_src(src);
    let (p, d) = l.check();
    assert!(
        p.is_some() && d.iter().all(|d| !d.is_error()),
        "unexpected errors:\n{}",
        l.render(&d)
    );
    let of_writes = |m: &str| m.starts_with("this write stops") || m.contains("may be lost");
    let of_deletes = |m: &str| m.starts_with("this `delete` stops");
    (d.iter().map(|d| d.message.clone()))
        .filter(|m| of_writes(m) || of_deletes(m))
        .collect()
}

const OBJECT: &str = r#"
const o = { x: 1, h: "h", k: true, n: 1 as number | null, q: "a" as "a" | "b" };
const u: unknown = o;
const c = u as { x: number | string; h?: string; k?: boolean; n: number | null; q: string };
"#;

#[test]
fn a_write_the_object_never_holds_is_a_warning() {
    let w = warnings(&format!(
        "{OBJECT}c.x = \"a\";\ndelete c.k;\nconsole.log(o);"
    ));
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(
        w[0].contains("declares `x` as `f64`, which holds no `string`"),
        "{w:?}"
    );
    assert!(w[1].contains("always has `k`"), "{w:?}");
}

#[test]
fn a_write_the_object_holds_is_none() {
    let src =
        format!("{OBJECT}c.x = 5;\nc.h = \"ok\";\nc.n = null;\nc.q = \"b\";\nconsole.log(o);");
    assert_eq!(warnings(&src), Vec::<String>::new());
}

/// A variable assigned again may hold another object, and what a function is given is not known.
#[test]
fn a_write_to_an_object_that_is_not_told_is_none() {
    let again = r#"
type V = { x: number | string };
const o = { x: 1 };
let c = o as unknown as V;
c = { x: 1 };
c.x = "a";
function set(v: V): void { v.x = "b"; }
set({ x: "c" });
console.log(c.x);
"#;
    assert_eq!(warnings(again), Vec::<String>::new());
}

#[test]
fn a_write_to_a_readonly_field_and_a_delete_of_a_classes_field_are_warnings() {
    let w = warnings(
        r#"
class A { x = 1; readonly r: number = 4; y?: number = 1; }
const a = new A() as unknown as { x: number; r: number; y?: number };
a.x = 2;
a.y = undefined;
a.r = 2;
delete a.y;
console.log(a.x);
"#,
    );
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[0].contains("`A` declares `r` `readonly`"), "{w:?}");
    assert!(
        w[1].contains("an instance of `A`, which always has `y`"),
        "{w:?}"
    );
}

/// An object that holds a function with properties of another type is no view: a write to one of them,
/// or to the object, goes to a copy.
#[test]
fn a_write_to_a_functions_property_that_may_be_lost_is_a_warning() {
    let src = |props: &str| {
        format!(
            r#"
interface Q {{ n: number; in: {{ f: {{ (x: number): number; {props} }} }} }}
const o = {{ n: 1, in: {{ f: Object.assign((x: number) => x, {{ tag: "t" }}) }} }};
const c = (o as unknown) as Q;
c.in.f.tag = "w";
c.n = 2;
console.log(o.n);
"#
        )
    };
    let w = warnings(&src("tag?: string"));
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[0].starts_with("the write to `tag` may be lost"), "{w:?}");
    assert!(w[1].starts_with("the write to `n` may be lost"), "{w:?}");
    assert_eq!(warnings(&src("tag: string")), Vec::<String>::new());
}
