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
        .map(|e| {
            let r = d.reload(&[("main.velt", e.as_str())]);
            eprintln!("TMPSTEP {r:?} {:?}", d.whole);
            matches!(r, Reload::Warm)
        })
        .collect();
    assert!(warm[0] && !warm[1], "{warm:?}");
}
