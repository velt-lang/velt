//! `@acyclic()` (std/lang/intrinsics/decorators.velt, #3119): a std class whose objects are never
//! in a reference cycle (a copy-on-write tree), which the cycle analysis leaves out. Only std may
//! write it: a program can't import the intrinsics, and a use on anything but a class is an error.

mod common;

/// `src` checked as std code (`std`) or as a program's; the rendered diagnostics (empty when it
/// checks).
fn diagnostics(src: &str, std: bool) -> String {
    let mut l = common::programs::load_src(src);
    let root = l.root;
    l.modules[root].is_std = std;
    let (_, d) = l.check();
    l.render(&d)
}

const IMPORT: &str = "import { acyclic } from \"velt/lang/intrinsics/decorators\";";

fn std_check(body: &str) -> String {
    diagnostics(&format!("{IMPORT}\n{body}"), true)
}

#[test]
fn acyclic_applies_to_a_class_of_std() {
    let d = std_check(
        "@acyclic()\nclass Node {\n  kids: Node[] = [];\n}\nfunction main() { console.log(new Node().kids.length); }",
    );
    assert!(d.is_empty(), "{d}");
}

#[test]
fn acyclic_on_anything_but_a_class_is_an_error() {
    let s = std_check("@acyclic()\nstruct P {\n  x: i64;\n}\nfunction main() {}");
    assert!(
        s.contains("`@acyclic` applies to a class declared in std"),
        "{s}"
    );
    let f = std_check("@acyclic()\nfunction f(): number { return 1; }\nfunction main() {}");
    assert!(
        f.contains("the decorator `acyclic` cannot be applied to a function"),
        "{f}"
    );
}

#[test]
fn a_program_cannot_write_acyclic() {
    let d = diagnostics(
        &format!(
            "{IMPORT}\n@acyclic()\nclass Node {{\n  kids: Node[] = [];\n}}\nfunction main() {{}}"
        ),
        false,
    );
    // The loader refuses the import in a real program; past it, sema refuses the use.
    assert!(
        d.contains("`@acyclic` applies to a class declared in std"),
        "{d}"
    );
}
