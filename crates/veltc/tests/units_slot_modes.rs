//! What a call through an interface of std's changes, by the unit as whole. Std's unit is made with
//! every class of std, so the mode of an interface's method is joined over all that implement it,
//! also those a program hasn't (velt_sema `local_async::targets::may_change`): a program that reads a
//! captured `Iterable` in code that workers run was refused for a class it didn't have.
//!
//! A new interface of std, or a class that changes itself where an interface's others don't, belongs
//! in the table.

mod no_window;
mod test_dir;

use std::path::Path;

/// The type and value of a variable `v`, and what code that runs on every worker does with it.
const CAPTURED: &[(&str, &str)] = &[
    (
        "Iterable<number> = [1]",
        "[...v].length + Array.from(v).length + new Set(v).size + Math.max(...v)",
    ),
    (
        "Iterable<number> = new Set([1])",
        "Uint8Array.from(v).length",
    ),
    (
        r#"Iterable<[string, number]> = new Map([["a", 1]])"#,
        "new Map(v).size",
    ),
    (
        r#"Iterable<[string, number]> = [["a", 1]]"#,
        "Object.fromEntries(v)",
    ),
    ("Iterable<number> = [1]", "Promise.all(v)"),
    (
        r#"Iterable<Error> = [new Error("a")]"#,
        r#"new AggregateError(v, "x").errors.length"#,
    ),
    ("IterableIterator<number> = [1].values()", "[...v].length"),
    (
        "ReadonlySetLike<number> = new Set([1])",
        "new Set([1]).union(v).size",
    ),
    ("ArrayLike<number> = [1]", "Array.from(v).length"),
    ("Iterator<number> = new Numbers()", "v.next()"),
    ("Iterator<number> = new Numbers()", "v.return?.()"),
    ("AsyncIterator<number> = new Later()", "v.next()"),
    ("AsyncIterator<number> = new Later()", "v.return?.()"),
    (
        "EventTarget = new EventTarget()",
        r#"v.dispatchEvent(new Event("a"))"#,
    ),
    (
        "EventTarget = new EventTarget()",
        r#"v.addEventListener("a", () => {})"#,
    ),
    (
        r#"Map<string, number> = new Map([["a", 1]])"#,
        "[...v.keys()].length",
    ),
    (
        r#"URLSearchParams = new URLSearchParams("a=1")"#,
        "[...v].length",
    ),
];

/// Implementations of the program's own, which change nothing.
const OWN: &str = "class Numbers implements Iterator<number> {
  next(): IteratorResult<number> { return { done: true, value: undefined }; }
  return(): IteratorResult<number> { return { done: true, value: undefined }; }
}
class Later implements AsyncIterator<number> {
  async next(): Promise<IteratorResult<number>> { return { done: true, value: undefined }; }
  async return(): Promise<IteratorResult<number>> { return { done: true, value: undefined }; }
}
";

fn program((value, call): (&str, &str)) -> String {
    format!(
        "import {{ installOnWorkers }} from \"velt/task\";
{OWN}async function main() {{
  const v: {value};
  const i = installOnWorkers((n: number) => {{
    const r = {call};
    return typeof r + n;
  }});
  console.log(await i.spawnOn(0, async (f: (n: number) => string) => f(2)));
}}
main();
"
    )
}

/// `velt check` of `src` by units as `units` says, with std's unit kept in `disk`.
fn check(dir: &Path, disk: &Path, src: &str, units: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "main.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", units)
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_SAY");
    match units {
        "2" => cmd.env("VELT_UNITS_MAKE", "1"),
        _ => cmd.env_remove("VELT_UNITS_MAKE"),
    };
    let out = cmd.output().unwrap();
    format!("{}\n{}", out.status, String::from_utf8_lossy(&out.stderr))
}

#[test]
fn a_call_through_an_interface_changes_what_the_programs_classes_do() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    check(&dir.path().join("made"), &disk, "console.log(1);\n", "2");
    let differ: Vec<String> = std::thread::scope(|s| {
        let parts: Vec<_> = (CAPTURED.chunks(CAPTURED.len().div_ceil(4)).enumerate())
            .map(|(i, part)| {
                let (app, disk) = (dir.path().join(format!("app{i}")), &disk);
                s.spawn(move || {
                    let mut out = vec![];
                    for &row in part {
                        let src = program(row);
                        let unit = check(&app, disk, &src, "always");
                        let whole = check(&app, disk, &src, "off");
                        if unit != whole {
                            out.push(format!("{row:?}\nby the unit: {unit}\nwhole: {whole}"));
                        }
                    }
                    out
                })
            })
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}
