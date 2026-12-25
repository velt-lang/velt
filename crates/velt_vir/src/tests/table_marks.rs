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
