//! Which writes through `any` may reach an object is asked for each object type with an optional
//! field, by a walk of where its objects may get to (`element_flow`, #6069). A walk that went back
//! from the container of each store by itself took minutes for sigx: types x stores x places.

use super::common::programs::load_src;
use super::{check_work, serial};

/// `types` object types whose objects are held as `any` and put into one array, under `stores`
/// names, each given by the one before.
fn program(types: usize, stores: usize) -> String {
    let mut out = String::new();
    for t in 0..types {
        out += &format!("type T{t} = {{ a{t}: number; b?: string }};\n");
    }
    out += "function main() {\n  const all0: any[] = [];\n";
    for t in 0..types {
        out += &format!("  const o{t}: T{t} = {{ a{t}: 1 }};\n  const u{t}: any = o{t};\n");
    }
    for s in 0..stores {
        let t = s % types;
        out += &format!(
            "  const all{n} = all{s};\n  all{n}.push(u{t});\n",
            n = s + 1
        );
    }
    out + "  for (const x of all0) { x.b = \"x\"; }\n  console.log(o0, all0.length);\n}\n"
}

#[test]
fn where_objects_held_as_any_get_to_is_found_in_a_walk_a_type() {
    let _serial = serial();
    let work = |types: usize, stores: usize| {
        let loaded = load_src(&program(types, stores));
        let start = check_work().element_flow_steps;
        let (program, diags) = loaded.check();
        assert!(program.is_some(), "{}", loaded.render(&diags));
        check_work().element_flow_steps - start
    };
    let (small, stores, both) = (work(4, 40), work(4, 320), work(32, 320));
    eprintln!("{small} steps; {stores} with 8 times the stores, {both} with 8 times the types too");
    assert!(small > 0);
    assert!(
        stores < small * 10,
        "{small} steps, {stores} with 8 times the stores"
    );
    assert!(
        both < stores * 10,
        "{stores} steps, {both} with 8 times the types"
    );
}
