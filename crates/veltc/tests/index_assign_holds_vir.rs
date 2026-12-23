//! An index assignment used as a value (`m += (this.a[j] = v)`) holds the array, a counted
//! reference, only where a call, a getter or the like in the value may put another array in its
//! place (#5488): a held one costs about 12 instructions per assignment, 69% of the time of a
//! short loop.

mod no_window;
mod test_dir;

/// How many arrays the VIR of a method assigning `value` to an element of a field holds.
fn held(value: &str) -> usize {
    let dir = test_dir::TestDir::new();
    let src = format!(
        "class Grid {{
  a: number[] = [1, 2, 3];
  b: number[] = [4, 5, 6];
  other(i: number): number {{
    this.a = [7, 8, 9];
    return i;
  }}
  n = 0;
  get next(): number {{
    return this.other(0);
  }}
  fill(j: number): number {{
    return (this.a[j] = {value});
  }}
}}

console.log(new Grid().fill(1));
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
    let fill = (vir.split("\nfn#"))
        .find(|f| f.lines().next().is_some_and(|l| l.contains("4fill(")))
        .expect("no method `fill` in the VIR");
    (fill.lines())
        .filter(|l| l.contains(": ptr // <iface hoisted"))
        .count()
}

#[test]
fn only_a_value_that_may_replace_the_array_holds_it() {
    for value in [
        "this.b[j] + 1",
        "(this.b[j] + 1) * 0.5",
        "this.a[(j + 1) % 3] % 97 + 1",
        "Math.abs(this.b[j] - (j + 1))",
        "j > 1 ? -(this.b[0]) : Math.max(j, (this.b[1]))",
        "(this.b[j] = (j + 1) * 2)",
        "this.n + this.b.length",
    ] {
        assert_eq!(held(value), 0, "`{value}` holds the array");
    }
    assert_eq!(held("this.other(j)"), 1);
    assert_eq!(held("Math.abs(this.other(j))"), 1);
    assert_eq!(held("this.next + 1"), 1);
}
