//! Counting an object up tells LLVM that its count was not 0 (vir.rs invariant 16, #5633): whoever
//! counts it has or was lent a reference. Once a function that returns a share is inlined, the
//! release of what it returned then can't be the last one, and the count up and down cancel out.
//! Counting down says nothing.

mod no_window;
mod test_dir;

const SRC: &str = "type P = { x: number; y: number };
class H {
  constructor(public p: P) {}
}
function share(h: H): P {
  return h.p;
}
function main() {
  const h = new H({ x: 1, y: 2 });
  const a = share(h);
  h.p = { x: 3, y: 4 };
  console.log(a.x, a === share(h), h.p.y);
}
main();
";

/// The functions of the program's LLVM IR, each as its lines.
fn functions() -> Vec<Vec<String>> {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--release", "--emit", "llvm"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut all = vec![];
    for l in String::from_utf8_lossy(&out.stdout).lines() {
        if l.starts_with("define") {
            all.push(vec![]);
        }
        if let Some(f) = all.last_mut() {
            f.push(l.trim().to_string());
        }
    }
    all
}

#[test]
fn counting_up_says_the_count_was_not_zero() {
    let mut said = 0;
    for f in functions() {
        for (at, _) in (f.iter().enumerate()).filter(|(_, l)| l.contains("@llvm.assume(")) {
            // `%c = load i64, ptr %q`, `%live = icmp ne i64 %c, 0`, `call … assume(i1 %live)`.
            let text = f.join("\n");
            let test = &f[at - 1];
            let count = (test.split("= icmp ne i64 ").nth(1))
                .and_then(|t| t.strip_suffix(", 0"))
                .unwrap_or_else(|| panic!("{test} in:\n{text}"));
            assert!(
                f[at - 2].starts_with(&format!("{count} = load i64, ptr ")),
                "{text}"
            );
            // Counted up right after.
            let up = f[at + 1..].iter().take(3).any(|l| l.contains("= add i64 "));
            assert!(up, "{text}");
            said += usize::from(f[0].contains("velt_main") || f[0].contains("_V4main"));
        }
    }
    // The two shares `main` takes (`share` is inlined).
    assert_eq!(said, 2);
}
