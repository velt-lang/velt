//! `xs.length` and `xs[i]` on a union of arrays (`number[] | string[]`, #5142) read the member's
//! own array in a match on the member the union holds: no read-only array of the union's
//! elements is made for them, so an indexed loop over the union stays linear.
//!
//! The check: in the release VIR of a function reading `length` and an element of such a union,
//! no call goes to std's array view hooks (`array__view`) or unboxes the array (`_Ganyunbox_`),
//! which a conversion to `readonly (number | string)[]` per read calls.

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

/// The VIR text of the function whose header names `name`.
fn function<'a>(vir: &'a str, name: &str) -> &'a str {
    let f = (vir.split("\nfn#").skip(1))
        .find(|f| f.lines().next().is_some_and(|h| h.contains(name)))
        .unwrap_or_else(|| panic!("no function {name} in the VIR"));
    f.split("\n}").next().unwrap_or_default()
}

#[test]
fn length_and_element_reads_of_a_union_of_arrays_make_no_array() {
    let vir = release_vir(
        r#"
function pick(xs: number[] | string[], i: number): string {
  let n = 0;
  for (let k = 0; k < xs.length; k++) n += String(xs[k]).length;
  return n + ":" + xs[i];
}
console.log(pick([1, 2], 1), pick(["a"], 0));
"#,
    );
    let body = function(&vir, "_V4pick");
    for made in ["array__view", "_Ganyunbox_"] {
        assert!(
            !body.contains(made),
            "`pick` calls `{made}`: a read of the union converts the whole array\n{body}"
        );
    }
}

/// Rows pushed onto an array held as `any` become view types only where an array of another type
/// is held as `any` (item_views.rs in velt_vir): rows of the element's own type are read as in a
/// program without `any`.
#[test]
fn rows_of_the_own_type_pushed_through_any_are_read_without_a_view() {
    let sum = |row: &str| {
        let vir = release_vir(&format!(
            r#"
const g: i32[][] = [];
const a: any = g;
for (let i: i32 = 0; i < 9; i++) {{
  {row}
  a.push(r);
}}
function sum(m: i32[][]): number {{
  let s = 0;
  for (let i = 0; i < m.length; i++) for (let j = 0; j < 3; j++) s += m[i][j];
  return s;
}}
console.log(sum(g), sum(g));
"#
        ));
        function(&vir, "_V3sum").contains("array__view")
    };
    assert!(!sum("const r: i32[] = [i, 1, 2];"));
    assert!(sum("const r: any = [1, 2, 3];"));
}
