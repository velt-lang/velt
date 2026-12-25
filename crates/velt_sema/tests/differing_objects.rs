//! Array literals of object literals that differ (#5854).

mod common;

use common::programs::{err_src, ok_src};

#[test]
fn an_element_with_an_error_of_its_own_reports_only_that() {
    for (src, says) in [
        ("[{ x: 1, y: 2 }, { x: 1, z: nope }]", "cannot find `nope`"),
        ("[{ x: nope }, { y: 2 }]", "cannot find `nope`"),
        (
            "[{ k: [{ a: 1 }, { b: nope }] }, { c: 1 }]",
            "cannot find `nope`",
        ),
    ] {
        let e = err_src(&format!("const a = {src};\nconsole.log(a.length);\n"));
        assert_eq!(e.matches("error:").count(), 1, "`{src}`:\n{e}");
        assert!(e.contains(says), "`{src}`:\n{e}");
    }
}

#[test]
fn nested_differing_literals_are_checked_in_time_that_grows_slowly() {
    // Each level differs from the next: checked again at every level, the work would double each
    // time (2^24 here).
    let mut inner = String::from("{ v: 1 }");
    for i in 0..24 {
        inner = format!("{{ k: [{inner}, {{ v: 2, w{i}: 1 }}] }}");
    }
    ok_src(&format!(
        "const a = [{inner}, {{ z: 1 }}];\nconsole.log(a.length);\n"
    ));
}

#[test]
fn functions_in_differing_literals_are_checked_in_time_that_grows_slowly() {
    // The type of `f` is found by checking its body, and the body is checked for real after that:
    // at every level, the work would double each time.
    let mut inner = String::from("{ v: 1 }");
    for i in 0..24 {
        inner = format!(
            "{{ k: 1, f: () => {{ const q = [{inner}, {{ v: 2, w{i}: 1 }}]; return q.length; }} }}"
        );
    }
    ok_src(&format!(
        "const a = [{inner}, {{ z: 1 }}];\nconsole.log(a.length);\n"
    ));
}
