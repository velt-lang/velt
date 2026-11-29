//! `new Array<T>(n).fill(v)` (std's `arrayFilled`) of plain elements: the length is set once and
//! each element stored, with no `push` (a capacity test and a store of the length per element,
//! which the backend cannot make a `memset` or vector stores). Elements that are dropped are
//! still shared one by one.
//!
//! The check: in the release VIR of a program whose only array is such a one, no function grows
//! an array for `i32` and for a struct of numbers; for `string` one does.

mod no_window;
mod test_dir;

fn release_vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The function bodies of the program's own code and of `arrayFilled`'s instances that call
/// `_Garray_grow`.
fn growing(vir: &str) -> Vec<String> {
    let mut found = vec![];
    for f in vir.split("\nfn#").skip(1) {
        let head = f.lines().next().unwrap_or_default();
        let body = f.split("\n}").next().unwrap_or_default();
        let ours = ["velt_main", "_V4main", "_V4make", "arrayFilled"];
        if ours.iter().any(|o| head.contains(o)) && body.contains("_Garray_grow(") {
            found.push(head.to_string());
        }
    }
    found
}

fn program(elem: &str, value: &str) -> String {
    format!(
        "struct P {{ x: f64; y: f64; }}
function make(n: number, v: {elem}): {elem}[] {{
  return new Array<{elem}>(n).fill(v);
}}
const xs = make(process.argv.length * 7, {value});
console.log(xs.length);
"
    )
}

#[test]
fn plain_elements_are_stored_without_a_push() {
    for (elem, value) in [("i32", "3"), ("u8", "0"), ("P", "{ x: 1, y: 2 }")] {
        let vir = release_vir(&program(elem, value));
        assert!(vir.contains("velt_main"), "{elem}: the program's code");
        assert_eq!(growing(&vir), Vec::<String>::new(), "{elem}");
    }
}

#[test]
fn elements_that_are_dropped_are_pushed() {
    let vir = release_vir(&program(
        "string",
        "\"a string on the heap, of 24 bytes or more\"",
    ));
    assert!(!growing(&vir).is_empty());
}
