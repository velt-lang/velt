//! `(x as Sub).field`, `(x as Sub).method()` and `f(x as Sub)` of a variable that nothing assigns,
//! moves or captures count nothing (velt_vir class_test/cast_lent.rs): the VIR of each such function
//! increments no count, and a twin whose variable may get another object while it is used does.

mod no_window;
mod test_dir;

const SRC: &str = "class Base {
  next: Base | null = null;
}
class Part {
  constructor(public n: number) {}
  add(k: number): void {
    this.n += k;
  }
}
class Sub extends Base {
  part: Part = new Part(1);
  n: number = 2;
  twice(k: number): number {
    return this.n * 2 + k;
  }
}
class Other extends Base {}
function read(s: Sub): number {
  return s.n + s.part.n;
}
function field(x: Base): void {
  (x as Sub).part.add(1);
}
function number(x: Base): number {
  return (x as Sub).n;
}
function method(x: Base): number {
  return (x as Sub).twice(3);
}
function passed(x: Base): number {
  return read(x as Sub);
}
function assigned(x: Base, y: Base): number {
  const next = (): number => {
    x = y;
    return 1;
  };
  return (x as Sub).twice(next());
}
function main() {
  const all: Base[] = [new Sub(), new Sub(), new Other()];
  all[0].next = all[1];
  field(all[0]);
  console.log(number(all[0]), method(all[0]), passed(all[1]), assigned(all[0], all[1]), all.length);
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

/// How often function `name` raises a count: the word before the object by one.
fn increments(v: &str, name: &str) -> usize {
    let f: Vec<&str> = (v.lines())
        .skip_while(|l| !(l.starts_with("fn#") && l.contains(name)))
        .take_while(|l| *l != "}")
        .collect();
    assert!(!f.is_empty(), "no function {name} in:\n{v}");
    let raises = |l: &&&str| l.contains("= add (*") && l.contains(" as u64), 1_u64");
    f.iter().filter(raises).count()
}

#[test]
fn a_cast_of_a_variable_that_stays_counts_nothing() {
    let v = vir(SRC);
    for name in ["_V5field(", "_V6number(", "_V6method(", "_V6passed("] {
        assert_eq!(increments(&v, name), 0, "{name} counts:\n{v}");
    }
    assert!(
        increments(&v, "_V8assigned(") > 0,
        "the object in use is not kept:\n{v}"
    );
}
