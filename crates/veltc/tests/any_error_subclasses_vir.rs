//! An `any` made of an `Error` may hold an object of any class that extends it, and reads and calls it
//! by the glue of that class (velt_vir lower/any_subclass.rs). A class that adds nothing to its base
//! has none of its own: std has eleven of them, live wherever an error becomes an `any`.

mod no_window;
mod test_dir;

const SRC: &str = "class Plain extends TypeError {}
class Coded extends Error { code = 7; }
function text(e: Error): string {
  const x: any = e;
  return x.message + x.code + x.toString();
}
console.log(text(new Plain(\"p\")), text(new Coded(\"c\")), text(new RangeError(\"r\")));
";

#[test]
fn a_subclass_that_adds_nothing_has_no_glue_of_its_own() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let vir = String::from_utf8_lossy(&out.stdout);
    let has = |glue: &str, class: &str| {
        (vir.lines())
            .any(|l| l.starts_with("fn#") && l.contains(glue) && l.contains(&format!("{class}(")))
    };
    for glue in [" _Ganyget_", " _Ganycall_"] {
        assert!(has(glue, "3aError"), "{glue}: none of Error");
        assert!(has(glue, "Coded"), "{glue}: none of a class with a field");
        for class in ["Plain", "3aTypeError", "3aRangeError"] {
            assert!(
                !has(glue, class),
                "{glue}: one of {class}, which adds nothing"
            );
        }
    }
}
