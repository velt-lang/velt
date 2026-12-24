//! What a function's check notes goes when that check is undone (velt_sema `body/recheck`). A
//! trial that checks a function of std on demand (here `std/lang/proxy/holes::holeAt`, which reads
//! a `ThreadLocal`) and is then undone left the read in the list of such reads, while the
//! constant that holds the `ThreadLocal` was unchecked again: `velt check` reported an error
//! inside std for a program that is right (#6026).

mod no_window;
mod test_dir;

/// The program of the issue: with a type or a statement less, no trial checks `holeAt` alone.
const PROGRAM: &str = r#"
interface G0<T> { a: T | null; b: T | null; s: string; v: T }
interface G2<T> { a: T; v: T }
const show = (l: string, x: any): void => console.log(l, JSON.stringify(x));
class Keep {
  h: { a: number; b: G0<number> | null; v: number };
  constructor(h: { a: number; b: G0<number> | null; v: number }) { this.h = h; }
  get(): { a: number; b: G0<number> | null; v: number } { return this.h; }
}
const big: { a: number; b: G0<number> | null; v: number } = { a: 1, b: { a: 2, b: null, s: "s3", v: 4 }, v: 5 };
show("k", new Keep(big).get());
const small: { a: number; v: number } = { a: 8, v: 9 };
{ const z: number = small.v; const o: { y: number } = { y: z }; }
const u: any = small; const back = u as { a: number; v: number }
console.log(back.v);
"#;

#[test]
fn a_read_noted_in_a_check_that_is_undone_is_not_reported() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && !text.contains("error"), "{text}");
}
