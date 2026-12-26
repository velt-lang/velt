//! With one error type every function type and every slot of an interface may throw by its type;
//! lowering finds which do (velt_vir `can_throw`). A step of an array's iterator has a plain result
//! unless a generator of the program throws: they share `Iterator`'s slot, and a `Result` in it cost
//! a loop over an `Iterable` nearly three times its instructions (#7066).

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

/// The size of what `ArrayIterator<i64>`'s `next` gives, in a program that loops over an array as an
/// `Iterable` and over a generator with the body `steps`.
fn step_size(steps: &str) -> u32 {
    let vir = release_vir(&format!(
        "function sum(src: Iterable<i64>): i64 {{
  let n: i64 = 0;
  for (const x of src) {{ n += x; }}
  return n;
}}
function* steps(end: i64): Generator<i64> {{ {steps} }}
function main() {{
  const xs: i64[] = [1, 2, process.argv.length as i64];
  console.log(sum(xs));
  try {{ console.log(sum(steps(3))); }} catch (e) {{ console.log(\"caught\"); }}
}}
"
    ));
    let next = (vir.split("\nfn#").skip(1))
        .find(|f| (f.lines().next()).is_some_and(|l| l.contains("ArrayIteratorM4next")))
        .expect("the array's iterator is stepped through the interface");
    let out = (next.lines())
        .find(|l| l.contains("// ret.out"))
        .expect("its result goes to the caller's place");
    let size = out.split("dereferenceable(").nth(1).expect("a size");
    size[..size.find(')').expect("a number")].parse().unwrap()
}

#[test]
fn a_step_is_plain_unless_a_generator_throws() {
    let plain = step_size("for (let i: i64 = 0; i < end; i++) { yield i; }");
    let throwing = step_size("yield 1; if (end > 2) { throw new Error(\"no\"); } yield 2;");
    assert_eq!(plain, 16);
    assert!(throwing > plain, "{throwing}");
}
