//! The conversions of an `any` to an interface (lower/any_iface.rs) ask, for each interface and
//! each type an `any` holds, which impl converts it. The impls are found by the type
//! (lower/impl_index.rs) and the types are spelled once a pass (lower/held_types.rs): going
//! through all of them each time took a tenth of a large program's debug lowering (#7196).

use crate::lower::IFACE_WORK;

use super::std_src::check_src;

/// `n` classes held as `any`, each implementing `ifaces` interfaces an `any` is converted to.
fn shapes(n: usize, ifaces: usize) -> String {
    let mut s = String::from("const held: any[] = [];\n");
    let mut names = vec![];
    for i in 0..ifaces {
        s += &format!("interface I{i} {{ m{i}(): number; }}\n");
        names.push(format!("I{i}"));
    }
    for c in 0..n {
        s += &format!("class C{c} implements {} {{\n", names.join(", "));
        for i in 0..ifaces {
            s += &format!("  m{i}(): number {{ return {c} + {i}; }}\n");
        }
        s += &format!("}}\nheld.push(new C{c}());\n");
    }
    s += "for (const h of held) {\n";
    for i in 0..ifaces {
        s += &format!("  console.log((h as I{i}).m{i}());\n");
    }
    s + "}\n"
}

/// The impls looked at and the types spelled in a lowering of [`shapes`].
fn work(n: usize, ifaces: usize) -> [usize; 2] {
    let hir = check_src(&shapes(n, ifaces));
    IFACE_WORK.set([0; 2]);
    let program = crate::lower(&hir);
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    IFACE_WORK.get()
}

#[test]
fn an_impl_is_found_by_the_type_held() {
    let ([few, _], [many, _]) = (work(10, 2), work(40, 2));
    // Each class is asked about for each interface at all.
    assert!(few >= 20, "{few} impls looked at for 10 classes");
    // Four times the classes: about four times the work, not sixteen times.
    assert!(
        many <= 5 * few,
        "{few} impls looked at for 10 classes, {many} for 40"
    );
}

#[test]
fn a_type_held_is_spelled_once_for_all_interfaces() {
    let ([_, one], [_, eight]) = (work(10, 1), work(10, 8));
    assert!(one >= 10, "{one} types spelled for 10 classes");
    // More interfaces: the same types.
    assert!(
        eight <= 2 * one,
        "{one} types spelled for an interface, {eight} for 8"
    );
}
