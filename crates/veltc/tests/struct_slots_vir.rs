//! A small struct returned by an inlined method stays in registers (#5198): the release VIR of a
//! loop that sums in one has no 16-byte slot left, which Cranelift would write as two lanes and
//! read back as one vector in every iteration.

mod no_window;
mod test_dir;

/// The release VIR of `src`, compiled as `main.velt`.
fn release_vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--release", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The text of the function whose header contains `name`.
fn function<'a>(vir: &'a str, name: &str) -> &'a str {
    let at = vir
        .match_indices("\nfn#")
        .map(|(i, _)| i + 1)
        .find(|&i| vir[i..].lines().next().is_some_and(|l| l.contains(name)))
        .unwrap_or_else(|| panic!("no function {name}"));
    let end = vir[at..].find("\n}").expect("the function's end");
    &vir[at..at + end]
}

/// A program whose `total` sums the elements of an array in a struct of two `ty`s.
fn summed_in_a_struct(ty: &str) -> String {
    format!(
        "import {{ noInline }} from \"velt/compiler\";

struct Two {{
  a: {ty};
  b: {ty};

  add(o: Two): Two {{
    return {{ a: this.a + o.a, b: this.b + o.b }};
  }}

  div(o: Two): Two {{
    return {{ a: this.a / o.a, b: this.b / o.b }};
  }}
}}

@noInline
function total(xs: {ty}[]): {ty} {{
  let sum: Two = {{ a: 0, b: 0 }};
  for (let i = 0; i + 1 < xs.length; i += 2) {{
    const x: Two = {{ a: xs[i], b: xs[i + 1] }};
    sum = sum.add(x.div({{ a: 2, b: 4 }}));
  }}
  return sum.a + sum.b;
}}

console.log(total([8, 8, 16, 16]));
"
    )
}

#[test]
fn a_sum_in_a_returned_struct_has_no_slot() {
    for ty in ["f64", "f32", "i64"] {
        let vir = release_vir(&summed_in_a_struct(ty));
        let total = function(&vir, "5total");
        assert!(!total.contains("v128"), "{ty}:\n{total}");
    }
}
