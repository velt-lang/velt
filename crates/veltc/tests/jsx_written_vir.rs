//! What an element that is a value costs a program that only writes: nothing. A function used as a tag
//! has a definition that gives its element as well (velt_sema `body/expr/jsx/write_later.rs`), and
//! what that one holds of a field may not count as a write to the field, or a text read from one is
//! copied for each call that only reads it.

mod no_window;
mod test_dir;

const PAGE: &str = "/** @jsxImportSource ./out */
import { Out } from \"./out/jsx-runtime\";
type Product = { id: string; name: string };
function Row(props: { product: Product }) {
  const p = props.product;
  return <p>{p.name}</p>;
}
function draw(f: (out: Out) => void): string {
  const out = new Out();
  f(out);
  return out.text.take();
}
function main() {
  const p = { id: \"a\".repeat(3), name: \"n\".repeat(3) };
  console.log(draw(() => <Row product={p} />));
}
main();
";

#[test]
fn a_text_of_a_written_row_is_not_copied() {
    let dir = test_dir::TestDir::new();
    let runtime = "../../bench/jsx_written/_out/jsx-runtime.velt";
    std::fs::create_dir(dir.path().join("out")).unwrap();
    std::fs::copy(runtime, dir.path().join("out/jsx-runtime.velt")).unwrap();
    std::fs::write(dir.path().join("main.velt"), PAGE).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{errors}");
    let vir = String::from_utf8_lossy(&out.stdout);
    let row: Vec<&str> = (vir.lines())
        .skip_while(|l| !(l.starts_with("fn#") && l.contains("Row_20_3cJSX_20out")))
        .take_while(|l| *l != "}")
        .collect();
    let calls = |name: &str| row.iter().filter(|l| l.contains(name)).count();
    assert_eq!(calls("jsxWriteText"), 1, "the row writes its text:\n{vir}");
    assert_eq!(
        calls("strClone"),
        0,
        "its text is copied:\n{}",
        row.join("\n")
    );
}
