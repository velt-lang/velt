//! `push` of several items holds the array, a counted reference, only where an item may put
//! another array in its place (#5506): plain values cost what they did.

mod no_window;
mod test_dir;

/// How many arrays the VIR of a method pushing `items` onto a field holds.
fn held(items: &str) -> usize {
    held_by("this.a", items)
}

/// How many the VIR of a method pushing `items` onto `array` holds.
fn held_by(array: &str, items: &str) -> usize {
    let dir = test_dir::TestDir::new();
    let src = format!(
        "class Path {{
  a: number[] = [1, 2, 3];
  b: number[] = [4, 5, 6];
  other(i: number): number {{
    this.a = [7, 8, 9];
    return i;
  }}
  rows: number[][] = [[1], [2]];
  line(x: number, y: number, out: number[]): void {{
    {array}.push({items});
  }}
}}

const p = new Path();
p.line(1, 2, []);
console.log(p.a.length + p.other(1));
"
    );
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let vir = String::from_utf8_lossy(&out.stdout);
    let line = (vir.split("\nfn#"))
        .find(|f| f.lines().next().is_some_and(|l| l.contains("4line(")))
        .expect("no method `line` in the VIR");
    (line.lines())
        .filter(|l| l.contains(": ptr // <array>"))
        .count()
}

#[test]
fn only_an_item_that_may_replace_the_array_holds_it() {
    for items in [
        "x, y",
        "x + 1, y * 2",
        "this.b[0], -this.b[1]",
        "Math.abs(x), Math.max(x, y)",
        "x > 1 ? x : y, `${x}`.length",
        "...this.b",
        "x, ...this.b, y",
    ] {
        assert_eq!(held(items), 0, "`{items}` holds the array");
    }
    assert_eq!(held("this.other(x), y"), 1);
    assert_eq!(held("x, Math.abs(this.other(y))"), 1);
    // An array changed in place, which a receiver read by index may be part of.
    assert_eq!(held_by("this.rows[1]", "this.rows.pop()!.length, y"), 1);
    assert_eq!(held_by("this.rows[1]", "this.rows[0].length, y"), 0);
    // A parameter nothing assigns is one array, whatever the items call.
    assert_eq!(held_by("out", "this.other(x), y"), 0);
    assert_eq!(held_by("out", "this.other(x), ((out = this.b), y)"), 1);
}
