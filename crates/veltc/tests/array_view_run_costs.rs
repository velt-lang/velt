//! What the runs of accesses outside loops cost a build (velt_vir `lower/view_unswitch/runs.rs`): a
//! generated function (a shader, a codec) has hundreds of them.

mod no_window;
mod test_dir;

/// The VIR and the lowering profile of a function of `n` statements that each read a view type's
/// arrays four times and write one of them, built with `args`.
fn build(n: usize, args: &[&str]) -> (String, String) {
    let each = |i: usize| {
        let (a, b, c) = (i % 7, i * 3 % 7, (i + 1) % 7);
        format!(
            "  t += a[{a}] * b[{b}] + a[{c}];
  if (t > {i}.5) {{ t = t - 1.0; k += {i}; }}
  b[{a}] = t;
"
        )
    };
    let src = format!(
        "function long(a: f32[], b: f32[]): f32 {{
  let t: f32 = 0.0;
  let k = 0;
{}  return t + (k as f32);
}}
const a: f32[] = [1, 2, 3, 4, 5, 6, 7];
const b: f32[] = [7, 6, 5, 4, 3, 2, 1];
console.log(long(a, b));
const held: any[] = [[1.0 as f32] as f32[]];
console.log((held[0] as f32[])[0]);
",
        (0..n).map(each).collect::<String>()
    );
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .args(args)
        .env("VELT_LOWER_PROFILE", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    (String::from_utf8_lossy(&out.stdout).into_owned(), err)
}

/// The blocks and mentions the last pass went through to make the versions.
fn steps(err: &str) -> usize {
    let line = err
        .lines()
        .rfind(|l| l.contains(" steps through functions"));
    let line = line.unwrap_or_else(|| panic!("no line of steps:\n{err}"));
    let (_, rest) = line.rsplit_once(": ").unwrap();
    rest.split(' ').next().unwrap().parse().unwrap()
}

/// Reading the function again for each run made twice the runs cost four times as much.
#[test]
fn each_run_costs_a_build_the_same() {
    let of = |n| steps(&build(n, &["--release"]).1);
    let (none, some, more) = (of(0), of(60), of(120));
    let (first, second) = (some - none, more - some);
    assert!(first > 1000, "{first} steps for 60 statements");
    assert!(
        second * 10 <= first * 11,
        "{first} steps for 60 statements, {second} for 60 more"
    );
}

/// How many runs of `long`, of `n` statements, have a copy.
fn copies(n: usize, args: &[&str]) -> usize {
    let (vir, _) = build(n, args);
    let long = vir.split("\nfn#").find(|f| {
        let head = f.lines().next().unwrap_or_default();
        head.contains("long(")
    });
    let long = long.unwrap_or_else(|| panic!("no `long`:\n{vir}"));
    let cold = velt_common::std_hook_name!(view_cold);
    let calls = long.lines().filter(|l| l.contains("call fn#"));
    calls.filter(|l| l.contains(cold)).count()
}

/// A run's copy is for the optimizer: in a debug build it would only be more to compile.
#[test]
fn a_debug_build_has_no_copies_of_runs() {
    assert!(copies(20, &["--release"]) > 0, "none in a release build");
    assert_eq!(copies(20, &[]), 0);
}

/// Cranelift compiles a run's copy and the original in full: a large function has a few.
#[test]
fn a_function_has_a_few_copies_of_runs_by_cranelift() {
    let cranelift = ["--release", "--backend", "cranelift"];
    let llvm = ["--release", "--backend", "llvm"];
    let (some, more) = (copies(80, &cranelift), copies(160, &cranelift));
    assert!(some > 0, "none in a function of 80 statements");
    assert_eq!(some, more, "more copies for more statements");
    let (some, more) = (copies(80, &llvm), copies(160, &llvm));
    assert!(more * 10 > some * 18, "{some} and {more} by LLVM");
}
