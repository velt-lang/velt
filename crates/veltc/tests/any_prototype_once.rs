//! `Object.getPrototypeOf(v)` of an `any` tests `v` against every class of the program, the standard
//! library's too. The test is one function's, which every such call calls: written out at each call, it
//! was 160 KB of code apiece in a large program (#7066).

mod no_window;
mod test_dir;

const SRC: &str = r#"class A { x = 1; }
class B extends A { y = 2; }
function plain(v: any): boolean { return Object.getPrototypeOf(v) === Object.prototype; }
function kind(v: unknown): boolean { return Object.getPrototypeOf(v) === B.prototype; }
const values: any[] = [new A(), new B(), { a: 1 }, [1]];
for (const v of values) console.log(plain(v), kind(v), Object.getPrototypeOf(v) === A.prototype);
"#;

/// The functions of `vir` that make the prototype of more than `few` classes.
fn testing_classes(vir: &str, few: usize) -> Vec<&str> {
    let mut found = vec![];
    for f in vir.split("\nfn#").skip(1) {
        let body = f.split("\n}").next().unwrap_or_default();
        let made = body.matches("ObjectPrototypeM11constructor(").count();
        if made > few {
            let head = f.split('(').next().unwrap_or_default();
            found.push(head.split(' ').next_back().unwrap_or_default());
        }
    }
    found
}

#[test]
fn one_function_tests_the_classes_of_a_value() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let vir = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let found = testing_classes(&vir, 10);
    assert_eq!(found.len(), 1, "the classes are tested in {found:?}");
    assert!(found[0].contains("anyPrototypeOf"), "in {found:?}");
}
