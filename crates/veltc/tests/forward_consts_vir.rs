//! A closure written before the `const` it uses (#1142, sema `body/forward_consts.rs`), or in
//! that constant's own initializer (#750, `body/late_consts.rs`): when nothing between the
//! closure and the assignment can run code, no closure can read the constant before it is
//! assigned, so the program has no ready flag and no `ReferenceError` check; when something can
//! (a call), it has both.

mod no_window;
mod test_dir;

/// Only closures are created between `f` and `g`'s declaration.
const INERT: &str = "function run(): number {
  const f = (): number => g() + 1;
  const g = (): number => 41;
  let s = 0;
  for (let i = 0; i < 3; i++) s += f();
  return s;
}
console.log(run());
";

/// `call(f)` may run `f` before `g` is assigned.
const CALLED: &str = "function call(h: () => number): number { return 0; }
function run(): number {
  const f = (): number => g() + 1;
  call(f);
  const g = (): number => 41;
  return f();
}
console.log(run());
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

#[test]
fn no_ready_flag_when_nothing_can_run_before_the_declaration() {
    let v = vir(INERT);
    assert!(!v.contains("<ready g>"), "{v}");
    assert!(
        !v.contains("Cannot access 'g' before initialization"),
        "{v}"
    );
}

#[test]
fn a_ready_flag_when_a_call_may_run_the_closure_early() {
    let v = vir(CALLED);
    assert!(v.contains("<ready g>"), "{v}");
    assert!(v.contains("Cannot access 'g' before initialization"), "{v}");
}

/// A closure in the initializer of the `const` it reads (#750, sema `body/late_consts.rs`): an
/// initializer that only creates the closure or an object literal holding it runs none of it
/// before the assignment.
const OWN_INERT: &str = "interface Effect { runs: number; run(): number; }
function run(): number {
  const effect: Effect = { runs: 0, run(): number { effect.runs += 1; return effect.runs; } };
  const again = (n: number): number => (n > 0 ? again(n - 1) : effect.run());
  return again(3);
}
console.log(run());
";

/// `make(…)` runs the closure while `x`'s initializer is still running.
const OWN_CALLED: &str = "function make(f: () => number): number { return f(); }
function run(): number {
  const x: number = make(() => x + 1);
  return x;
}
console.log(run());
";

#[test]
fn no_ready_flag_when_the_initializer_only_creates_values() {
    let v = vir(OWN_INERT);
    assert!(!v.contains("<ready effect>"), "{v}");
    assert!(!v.contains("<ready again>"), "{v}");
    assert!(!v.contains("before initialization"), "{v}");
}

#[test]
fn a_ready_flag_when_the_initializer_calls_the_closure() {
    let v = vir(OWN_CALLED);
    assert!(v.contains("<ready x>"), "{v}");
    assert!(v.contains("Cannot access 'x' before initialization"), "{v}");
}

/// A call between `f` and `g`'s declaration that names neither `f` nor anything holding it
/// cannot run `f`; one through a function holding it can (`h` names `f`).
const UNRELATED: &str = "function run(): number {
  const f = (): number => g() + 1;
  console.log(\"start\");
  const g = (): number => 41;
  return f();
}
console.log(run());
";

const THROUGH_HOLDER: &str = "function call(h: () => number): number { return h(); }
function run(): number {
  const f = (): number => g() + 1;
  const h = (): number => f();
  console.log(call(h));
  const g = (): number => 41;
  return f();
}
console.log(run());
";

const HOISTED: &str = "function run(): number {
  const f = (): number => g() + 1;
  early();
  const g = (): number => 41;
  function early(): void {
    console.log(f());
  }
  return f();
}
console.log(run());
";

#[test]
fn no_ready_flag_when_the_calls_between_cannot_reach_the_closure() {
    let v = vir(UNRELATED);
    assert!(!v.contains("<ready g>"), "{v}");
}

#[test]
fn a_ready_flag_when_a_call_reaches_the_closure_through_another() {
    assert!(vir(THROUGH_HOLDER).contains("<ready g>"));
    assert!(vir(HOISTED).contains("<ready g>"));
}
