//! An object without identity taken apart by a pattern is read where it is stored: no copy of the
//! whole, so what the pattern doesn't name is neither counted nor released (velt_vir
//! lower/pattern/in_place.rs). The check: the VIR of the function with the pattern counts no
//! more than that of a twin which reads the same fields by name.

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
