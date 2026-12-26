//! `return g(x)` in a release build: `g` writes to the caller's return slot, with no temporary
//! and no copy after it (velt_opt `return_slots`), so the call can be a jump. The same where `g`
//! may throw and its error is only passed on (#7066).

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

/// The function of `vir` whose symbol contains `name`.
fn function<'v>(vir: &'v str, name: &str) -> &'v str {
    (vir.split("\nfn#").skip(1))
        .find(|f| f.lines().next().is_some_and(|l| l.contains(name)))
        .unwrap_or_else(|| panic!("no `{name}` in\n{vir}"))
}

/// The slot of `f` (`param _2: ptr [...] // ret.out`).
fn slot(f: &str) -> &str {
    let line = f.lines().find(|l| l.ends_with("// ret.out"));
    let line = line.unwrap_or_else(|| panic!("no slot in\n{f}"));
    let name = line.trim().strip_prefix("param ").unwrap_or(line);
    name.split(':').next().unwrap_or(name)
}

/// In user code the place of the throw is noted after the call, so the tag is tested; nothing is copied.
#[test]
fn a_returned_call_that_may_throw_writes_to_the_functions_own_slot() {
    let vir = release_vir(
        "class Bad extends Error {}\n\
         function work(s: string, n: number): string {\n\
           if (n > 90) { throw new Bad(\"no\"); }\n\
           if (n <= 0) return s;\n\
           return work(s + n + \",\", n - 1);\n\
         }\n\
         function main() { console.log(work(\"a\", process.argv.length)); }\n",
    );
    let work = function(&vir, "4work(");
    let slot = slot(work);
    let at = work
        .find("call fn#")
        .and(work.find("4work(_"))
        .expect("calls itself");
    let args = &work[at..at + work[at..].find(')').expect("arguments")];
    assert_eq!(args.rsplit(", ").next(), Some(slot), "{work}");
    // The error's way after the call writes nothing to the slot, nor does the value's.
    let after = &work[at..];
    let writes = |l: &&str| l.trim_start().starts_with(&format!("(*{slot} as"));
    let ways: Vec<&str> = after.lines().take_while(|l| !l.contains("goto")).collect();
    assert_eq!(ways.iter().filter(|l| writes(l)).count(), 0, "{work}");
}

/// std's code notes no place, so there the test goes with the copies: the call is the last act.
#[test]
fn a_call_std_hands_on_is_its_last_act() {
    let vir = release_vir(
        "const kept: Record<string, any> = { a: 1 };\n\
         const open: Record<string, any> = new Proxy(kept, { get: (t, k) => {\n\
           if (k === \"stop\") throw new Error(\"stop\");\n\
           return Reflect.get(t, k);\n\
         } });\n\
         const read = (r: Record<string, any>, k: string): any => r[k];\n\
         const k = \"a\" + process.argv.slice(9).join();\n\
         console.log(read(open, k), read(kept, k + \"b\"), read(kept, k));\n",
    );
    let get = function(&vir, "_28recordGet_29");
    let call = (get.lines().find(|l| l.contains("recordShapedGet"))).expect("a call");
    let (_, next) = call.rsplit_once(") -> ").expect("a call");
    let block = get.split(&format!("\n  {next}:\n")).nth(1);
    let first = block.expect("the next block").lines().next();
    assert_eq!(first.map(str::trim), Some("return ()"), "{get}");
}
