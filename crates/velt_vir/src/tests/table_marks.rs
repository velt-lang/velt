//! The `any` table of a type the program only casts to (`Cx::table_mark`): code compares a value's
//! descriptor with its address, so it is an empty static, and the glue its slots would hold is not
//! lowered. A value of the type held as `any` anywhere makes it the table.

/// `c` is cast to `View`; `held` makes a `View` of its own an `any` or doesn't.
fn src(held: &str) -> String {
    format!(
        "type Src = {{ left: number; right: string }};
type View = {{ left: number }};
function make(): Src {{ return {{ left: 1, right: \"r\" }}; }}
const c = make();
const own: View = {{ left: 3 }};
{held}
console.log(c.left, (c as unknown as View).left, own.left);
"
    )
}

/// Are the `any` slots of `View` lowered in the program of `src`, and what it prints.
fn lowered(src: &str) -> (bool, String) {
    let p = super::std_src::check_src(src);
    let v = super::lower_ok(&p);
    // `{ left: number }`, mangled.
    let glue = |g: &str| format!("_G{g}_25_7b_20left_3a_20f64_20_7d");
    let has = |g: &str| v.funcs.iter().any(|f| f.symbol == glue(g));
    assert!(
        has("drop"),
        "no `View` in the program: the test looks for another name"
    );
    let slots = has("dyndrop");
    assert_eq!(slots, has("anysame"));
    (slots, super::run(&p).stdout)
}

#[test]
fn a_type_only_cast_to_has_no_any_glue() {
    let (slots, out) = lowered(&src(""));
    assert_eq!(out, "1 1 3\n");
    assert!(!slots, "the `any` slots of a type no `any` holds");
}

#[test]
fn a_type_held_as_any_after_a_cast_to_it_has_its_table() {
    let (slots, out) = lowered(&src(
        "const held: any = own;\nconsole.log(held.left, (held as View) === own);",
    ));
    assert_eq!(out, "3 true\n1 1 3\n");
    assert!(slots, "a value held as `any` without its type's slots");
}

/// A program with arrays of `f32`; `made`: what it does with an `any` beside.
fn arrays(made: &str) -> String {
    format!(
        r#"interface Mesh {{ positions: f32[]; name: string }}
class Shape {{
  n: number;
  constructor(n: number) {{ this.n = n; }}
}}
type Make = (xs: f32[]) => Shape;
function sum(xs: f32[]): number {{
  let s = 0;
  for (let i = 0; i < xs.length; i++) s += xs[i];
  return s;
}}
const mesh: Mesh = {{ positions: [1, 2, 3], name: "m" }};
const table: any = {{ a: () => 1 }};
{made}
console.log(sum(mesh.positions));
"#
    )
}

/// May a `f32[]` of the program of `src` be a view of another array (lower/array_view.rs)? Each read
/// of one asks then. And what it prints.
fn views(src: &str) -> (bool, String) {
    let p = super::std_src::check_src(src);
    let v = super::lower_ok(&p);
    let of_f32 = |s: &str| s.contains("arrayViewSyncAt") && s.contains("f32");
    let made = v.funcs.iter().any(|f| of_f32(&f.symbol));
    (made, super::run(&p).stdout)
}

/// A cast to a function type compares: no call through `any` of such a function converts its
/// arguments, as no `any` holds one.
#[test]
fn a_function_type_only_cast_to_converts_no_arguments() {
    let (made, out) = views(&arrays(
        r#"if (typeof table.b === "function") {
  const make = table.b as Make;
  console.log(make([1]).n);
}
console.log(table.a());"#,
    ));
    assert_eq!(out, "1\n6\n");
    assert!(
        !made,
        "a `f32[]` may be a view, though nothing converts one"
    );
}

/// One that is held converts what it is called with.
#[test]
fn a_function_held_as_any_converts_its_arguments() {
    let (made, out) = views(&arrays(
        "const size: any = (xs: f32[]) => xs.length;\nconst ns: number[] = [1, 2];\nconsole.log(size(ns));",
    ));
    assert_eq!(out, "2\n6\n");
    assert!(made, "another array is given as a `f32[]`");
}
