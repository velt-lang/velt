//! `Object.keys` of a struct or object type whose literals write its keys out of declaration
//! order, with no key that may be absent (#1593): one constant array of the keys in the literals'
//! order, the code main builds for a type in declaration order, not an array built key by key
//! on every call.
//!
//! The check: the VIR of a function returning `Object.keys(m).length` for such a type is as long
//! as for the same type written in declaration order, grows no array, and its static strings
//! list the keys in the literal's order.

mod no_window;
mod test_dir;

/// The VIR of a program whose `keys` builds `M` with `literal` and returns `Object.keys(m).length`.
fn vir(literal: &str) -> String {
    let dir = test_dir::TestDir::new();
    let src = format!(
        "interface M {{
  id: number;
  name: string;
  tags: string[];
}}

function keys(i: number): number {{
  const m: M = {literal};
  return Object.keys(m).length;
}}

function main() {{
  console.log(keys(1));
}}
"
    );
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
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

/// The text of function `keys` in `vir`: from its header (`fn#N internal _V4keys(f64) -> f64 {`;
/// a call of it in `main` names it too) to its closing brace.
fn keys_fn(vir: &str) -> &str {
    let start = (vir.split_inclusive('\n'))
        .scan(0, |at, l| {
            let here = *at;
            *at += l.len();
            Some((here, l))
        })
        .find(|(_, l)| l.starts_with("fn#") && l.contains(" _V4keys("))
        .map(|(at, _)| at)
        .expect("no function `keys` in the VIR");
    let end = vir[start..].find("\n}").map_or(vir.len(), |e| start + e);
    &vir[start..end]
}

/// The static strings of `vir`, in order.
fn statics(vir: &str) -> Vec<&str> {
    (vir.lines())
        .filter(|l| l.starts_with("static#"))
        .filter_map(|l| l.split_once(" \"").map(|(_, s)| s.trim_end_matches('"')))
        .collect()
}

#[test]
fn object_keys_of_a_reordered_type_is_a_constant_array() {
    let moved = vir(r#"{ name: "x", tags: [], id: i }"#);
    let kept = vir(r#"{ id: i, name: "x", tags: [] }"#);
    let (m, k) = (keys_fn(&moved), keys_fn(&kept));
    assert_eq!(
        m.lines().count(),
        k.lines().count(),
        "reordered:\n{m}\n\ndeclaration order:\n{k}"
    );
    for grow in ["_Garray_grow(", "velt_heap_realloc("] {
        assert!(!m.contains(grow), "{grow} in\n{m}");
    }
    let names = |v: &str| -> Vec<String> {
        (statics(v).into_iter())
            .filter(|s| ["id", "name", "tags"].contains(s))
            .map(str::to_string)
            .collect()
    };
    assert_eq!(names(&moved), ["name", "tags", "id"]);
    assert_eq!(names(&kept), ["id", "name", "tags"]);
}
