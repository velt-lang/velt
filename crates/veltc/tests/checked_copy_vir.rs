//! A copy of a tested element (velt_sema `moved_elements.rs`) takes no share of its string where
//! nothing writes the array while the copy is used, and one, however often it is read, where the
//! element is replaced. Where the function the array was handed to only reads it, the element is
//! checked once too, where it is copied, as if it had not been handed over. Where it may put
//! another element there, each read of the copy is checked, in place (velt_vir
//! `checked_place.rs`).

mod no_window;
mod test_dir;

const SRC: &str = "type Q = (string | null)[];
function looks(q: Q): number {
  return q.length & 1;
}
function moves(q: Q): number {
  if (q.length > 9) q[0] = q[1];
  return 1;
}
function afterLook(q: Q): number {
  let t = 0;
  if (q[0] !== null) {
    t += looks(q);
    const v = q[0];
    for (let i = 0; i < v.length; i++) t += v.charCodeAt(i);
  }
  return t;
}
function afterMove(q: Q): number {
  let t = 0;
  if (q[0] !== null) {
    t += moves(q);
    const v = q[0];
    for (let i = 0; i < v.length; i++) t += v.charCodeAt(i);
  }
  return t;
}
function replaced(q: Q): number {
  let t = 0;
  if (q[0] !== null) {
    const v = q[0];
    q[0] = null;
    for (let i = 0; i < v.length; i++) t += v.charCodeAt(i);
  }
  return t;
}
console.log(afterLook(['abc', null]), afterMove(['abc', null]), replaced(['abc', null]));
";

/// The body of the function whose header line contains `name`, through its closing brace.
fn body(v: &str, name: &str) -> String {
    let start = |l: &&str| l.starts_with("fn#") && l.contains(name);
    let mut lines: Vec<&str> = v.lines().skip_while(|l| !start(l)).collect();
    let end = lines.iter().position(|l| *l == "}");
    lines.truncate(end.unwrap_or_else(|| panic!("no function {name} in:\n{v}")));
    lines.join("\n")
}

#[test]
fn a_checked_copy_is_shared_only_where_its_element_is_replaced() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let v = String::from_utf8_lossy(&out.stdout);
    let copies = |f: &str| f.matches("strClone(").count() + f.matches("_Gshare_").count();
    for (name, copied, checked) in [
        ("_V9afterLook(", 0, 1),
        ("_V9afterMove(", 0, 2),
        ("_V8replaced(", 1, 2),
    ] {
        let f = body(&v, name);
        assert_eq!(copies(&f), copied, "{name} copies the string:\n{f}");
        // A failed check throws, or stops the program in a function that gives no error on.
        let fails = f.matches("fillThrownAt(").count() + f.matches("panicExit(").count();
        assert_eq!(fails, checked, "{name} checks its reads:\n{f}");
    }
}
