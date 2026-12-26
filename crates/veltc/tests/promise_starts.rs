//! A promise handed on through a conversion between two types that turn out the same is started
//! once (#7271; velt_vir lower/async_fn/widen.rs): by the function that returns it, or, where that
//! one leaves it unstarted (lazy_return.rs), by its caller.

mod no_window;
mod test_dir;

/// Awaits a promise that may reject with anything, and calls what it rejects with.
const USE: &str = "async function use(p: Promise<number, any>): Promise<void> {\n  try { await p; } catch (e) { await (e as any)(); }\n}\n";

/// How often `caller` in the VIR of `src` calls std's `schedStart`, and `callee` does.
fn starts(src: &str, caller: &str, callee: &str) -> [usize; 2] {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("main.velt");
    std::fs::write(&file, format!("{USE}{src}")).unwrap();
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build").arg(&file).args(["--emit", "vir"]);
    c.env("VELT_HOME", dir.path().join("home"));
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    [caller, callee].map(|name| {
        let head = format!(" {name}(");
        let mut lines = text.lines();
        lines
            .find(|l| l.starts_with("fn#") && l.contains(&head))
            .unwrap_or_else(|| panic!("no {name}"));
        (lines.take_while(|l| *l != "}"))
            .filter(|l| l.contains("N10schedStart("))
            .count()
    })
}

#[test]
fn a_promise_its_function_started_is_not_started_again() {
    let src = "function reject(o: { n: number }): Promise<number> {\n  return Promise.reject<number>((async (): Promise<void> => { o.n += 1; }) as any);\n}\nasync function main(): Promise<void> {\n  const o = { n: 0 };\n  await spawn(use(reject(o)));\n  console.log(o.n);\n}\nawait main();\n";
    assert_eq!(starts(src, "_V4main$poll", "_V6reject"), [0, 1]);
}

#[test]
fn a_promise_its_function_left_unstarted_is_started_once() {
    let src = "async function fail(n: number): Promise<number> {\n  if (n > 0) { throw (async (): Promise<void> => { console.log(n); }) as any; }\n  return n;\n}\nfunction get(n: number): Promise<number> { return fail(n); }\nasync function main(): Promise<void> {\n  await spawn(use(get(1)));\n}\nawait main();\n";
    assert_eq!(starts(src, "_V4main$poll", "_V3get"), [1, 0]);
}
