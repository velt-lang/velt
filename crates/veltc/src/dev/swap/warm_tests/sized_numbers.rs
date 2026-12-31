//! Warm reloads of a program with a cast of an `any` to a type with sized numbers: whether it needs
//! the objects' members depends on what the program makes an `any` of (velt_sema
//! `view_refusal/early_fills`).

use super::{Differential, Reload};

/// The first object that such a cast is not made as, and the last one: the program is that of a fresh
/// check after each save.
#[test]
fn an_edit_of_the_only_object_of_another_type_is_the_program_of_a_fresh_check() {
    let program = |made: &str| {
        format!(
            "interface Held {{ places: f32[]; name: string }}
const own: Held = {{ places: [1.5], name: \"own\" }};
function made(): any {{ {made} }}
function main(): void {{ const h = made() as Held; h.name = \"x\"; console.log(h.places.length, h.name, own.name); }}
"
        )
    };
    let same = program("return own;");
    let other = program("return { places: [1.5, 2.5], name: \"other\" };");
    let steps = [
        program("console.log(1); return own;"),
        other.clone(),
        program("console.log(1); return { places: [1.5, 2.5], name: \"other\" };"),
        same.clone(),
        other,
    ];
    let mut d = Differential::start(&[("main.velt", same.as_str())]).expect("the program builds");
    let warm: Vec<bool> = (steps.iter())
        .map(|e| matches!(d.reload(&[("main.velt", e.as_str())]), Reload::Warm))
        .collect();
    assert_eq!(warm, [true, false, true, false, false]);
}

/// An object that is viewed as another type, of a literal or a class, is converted to `any` no more though it is
/// made as before: no view is left of it, as in a fresh check, and after a use more it is there again.
#[test]
fn an_object_viewed_as_another_type_that_no_any_holds_any_more_is_viewed_no_more() {
    let program = |made: &str, given: &str| {
        format!(
            "type Named = {{ name: string }};
class Thing {{ constructor(public name: string, public more: number) {{}} }}
function read(v: any): string {{ const s = v as Named; s.name = s.name + \"!\"; return s.name; }}
function part(): string {{ const o = {made}; return {given} + o.more; }}
function main(): void {{ console.log(part(), read({{ name: \"a\" }})); }}
"
        )
    };
    for made in ["{ name: \"b\", more: 2 }", "new Thing(\"b\", 2)"] {
        let (given, kept) = (program(made, "read(o)"), program(made, "o.name"));
        let mut d = Differential::start(&[("main.velt", given.as_str())]).expect("it builds");
        // (Each compares the program with that of a fresh check.)
        let other = given.replace("+ o.more", "+ \"-\" + o.more");
        assert!(
            matches!(d.reload(&[("main.velt", other.as_str())]), Reload::Warm),
            "{made}"
        );
        let out = d.reload(&[("main.velt", kept.as_str())]);
        assert!(
            matches!(&out, Reload::Refused(why) if why.contains("no `any` holds")),
            "{made}: {out:?}"
        );
        d.reload(&[("main.velt", given.as_str())]);
    }
}
