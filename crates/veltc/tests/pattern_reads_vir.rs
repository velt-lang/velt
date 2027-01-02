//! An object without identity taken apart by a pattern is read where it is stored: no copy of the
//! whole, so what the pattern doesn't name is neither counted nor released (velt_vir
//! lower/pattern/in_place.rs). The check: the VIR of the function with the pattern counts no
//! more than that of a twin which reads the same fields by name.

//!
//! Nor is an array literal made that a pattern takes apart at once.

mod no_window;
mod test_dir;

const SRC: &str = "class Box {
  n: number = 0;
  next: Box | null = null;
}
type Context = { props: { k: string; v: number }; box: Box; other: Box };
function call(f: (c: Context) => number, c: Context): number {
  return f(c);
}
const arrowTaken = ({ props }: Context) => props.v;
const arrowNamed = (c: Context) => c.props.v;
function declTaken(c: Context): number {
  const { props: { v } } = c;
  return v;
}
function declNamed(c: Context): number {
  return c.props.v;
}
const taken = ({ props: { k }, box }: Context) => k.length + box.n;
function partTaken(c: Context): number {
  const { k } = c.props;
  return k.length;
}
const kept = ({ props, other }: Context) => () => props.k.length + other.n;
function main() {
  const box = new Box();
  box.next = box;
  const c: Context = { props: { k: 'k', v: 2 }, box, other: box };
  console.log(call(arrowTaken, c), call(arrowNamed, c), declTaken(c), declNamed(c), c.props.k);
  console.log(call(taken, c), partTaken(c), kept(c)());
}
main();
";

fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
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

/// How often the function whose header names `name` calls the code that copies or releases a value.
fn copies(v: &str, name: &str) -> usize {
    let mut lines = v
        .lines()
        .skip_while(|l| !(l.starts_with("fn#") && l.contains(name) && !l.contains("_Gthunk")))
        .take_while(|l| *l != "}")
        .peekable();
    assert!(lines.peek().is_some(), "no function {name} in:\n{v}");
    lines
        .filter(|l| l.contains(" _Gshare_") || l.contains(" _Gdrop_"))
        .count()
}

/// An array literal that a pattern takes apart at once is no array: nothing else sees it. Also one of
/// number literals alone, or of texts.
#[test]
fn a_literal_taken_apart_is_not_made() {
    let src = "function numbers(n: number): number {
  let [a, b] = [0.0, 0.5];
  for (let i = 0; i < n; i++) { a += 1.5; b += a; }
  return a + b;
}
function texts(n: number): string {
  const [a, , c] = [\"first\", \"second\", \"third\"];
  return n > 1 ? a : c;
}
function kept(n: number): number {
  const all = [0.0, 0.5];
  const [a, b] = all;
  all.push(n);
  return a + b + all.length;
}
console.log(numbers(3), numbers(4), texts(1), texts(2), kept(1), kept(2));
";
    let v = vir(src);
    let made = |name: &str| {
        let body = v
            .lines()
            .skip_while(|l| !(l.starts_with("fn#") && l.contains(name)))
            .take_while(|l| *l != "}")
            .collect::<Vec<_>>();
        assert!(!body.is_empty(), "no function {name} in:\n{v}");
        body.iter().filter(|l| l.contains("alloc")).count()
    };
    assert_eq!((made("7numbers"), made("5texts")), (0, 0), "{v}");
    assert!(made("4kept") > 0, "the test sees no array: {v}");
}

#[test]
fn what_a_pattern_leaves_out_is_not_copied() {
    let v = vir(SRC);
    for (taken, named) in [
        ("_V10arrowTaken", "_V10arrowNamed"),
        ("_V9declTaken", "_V9declNamed"),
        ("_V5taken", "_V9declNamed"),
        ("_V9partTaken", "_V9declNamed"),
    ] {
        assert_eq!(copies(&v, named), 0, "{named} copies what it reads:\n{v}");
        assert_eq!(copies(&v, taken), 0, "{taken} copies what it leaves:\n{v}");
    }
}

/// A name that a closure keeps has a share of its own part, and the others none.
#[test]
fn a_kept_part_is_shared_alone() {
    let v = vir(SRC);
    let whole = |l: &&str| l.contains(" _Gshare_") && l.contains("_20box_3a");
    assert_eq!(
        v.lines().filter(whole).count(),
        0,
        "a whole object is copied:\n{v}"
    );
}
