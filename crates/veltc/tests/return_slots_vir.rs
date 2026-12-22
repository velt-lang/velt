//! `return g(x)` in a release build: `g` writes to the caller's return slot, with no temporary
//! and no copy after it (velt_opt `return_slots`), so the call can be a jump.

mod no_window;
mod test_dir;

/// The release VIR of the program `src`.
fn release_vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "--emit", "vir", "main.velt"])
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
fn a_returned_call_writes_to_the_functions_own_slot() {
    let vir = release_vir(
        "function grow(s: string, n: number): string {\n\
           if (n <= 0) return s;\n\
           return grow(s + n + \",\", n - 1);\n\
         }\n\
         function main() { console.log(grow(\"a\", process.argv.length)); }\n",
    );
    let grow = (vir.split("\nfn#").skip(1))
        .find(|f| f.lines().next().is_some_and(|l| l.contains("4grow(")))
        .unwrap_or_else(|| panic!("no `grow` in\n{vir}"));
    // `fn#… _V4grow(ptr, f64, ptr)`: the slot is param 2.
    let call = (grow.lines())
        .find(|l| l.contains("call fn#") && l.contains("4grow("))
        .unwrap_or_else(|| panic!("no call in\n{grow}"));
    let args = &call[call.find('(').unwrap()..call.rfind(')').unwrap()];
    assert_eq!(args.rsplit(", ").next(), Some("_2"), "{grow}");
}
