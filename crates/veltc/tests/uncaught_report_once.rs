//! The report of an error nothing catches (`Uncaught RangeError: …`) is one function of the program,
//! which every place such an error may arrive calls: written out at each, it was half of a large
//! program (#7066).

mod no_window;
mod test_dir;

/// Reads and writes of an `any` run accessors that may throw, in std code that hands nothing on.
const SRC: &str = r#"class Shape { get area(): number { throw new RangeError("no area"); } n = 1; }
const o: any = new Shape();
const list: any[] = [o, 1, "a"];
let n = 0;
for (const v of list) { n += v.n === undefined ? 0 : v.n; }
o.n = 4;
console.log(n, "area" in o, Object.keys(o).length, JSON.stringify([1]));
"#;

/// The functions of std in `vir` that call a function whose symbol has `name` in it.
fn std_calling<'a>(vir: &'a str, name: &str) -> Vec<&'a str> {
    let mut at = "";
    let mut found = vec![];
    for line in vir.lines() {
        if line.starts_with("fn#") {
            let head = line.split('(').next().unwrap_or_default();
            at = head.split(' ').next_back().unwrap_or_default();
        } else if line.contains("call ") && line.contains(name) && at.starts_with("_V3std") {
            found.push(at);
        }
    }
    found.dedup();
    found
}

#[test]
fn no_std_function_writes_the_report_itself() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let vir = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let calling = std_calling(&vir, "_Guncaught");
    assert!(!calling.is_empty(), "no std function here gets an error");
    let writing = std_calling(&vir, "uncaughtReport(");
    assert!(writing.is_empty(), "written out in {writing:?}");
}
