//! A class field without a written type, in a program whose calls through `any` throw, checked by
//! units (velt_sema `field_inference`): the type is found again once those calls turn out to
//! throw. Std's unit said of them what std's own check had found, so each round found it again,
//! and the check took all the memory there was.

mod no_window;
mod test_dir;

const PROGRAM: &str = r#"class Row {
  constructor(readonly id: number) {}
  onClick = (n: number) => {
    if (n < 0) throw new RangeError("below");
    return n + this.id;
  };
}

const row: any = new Row(1);
const click: any = row.onClick;
try {
  console.log(click(2));
  console.log(click(-1));
} catch (e) {
  console.log(String(e));
}
await sleep(0);
"#;

/// What `velt check` of the program says of its rounds and units, with std's unit kept in `disk`,
/// in 4 GB of memory where the shell can say so.
fn check(units: &str, disk: &std::path::Path) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let exe = env!("CARGO_BIN_EXE_velt");
    let mut cmd = match cfg!(target_os = "linux") {
        true => {
            let mut sh = no_window::command("sh");
            sh.args(["-c", "ulimit -v 4000000; exec \"$0\" \"$@\"", exe]);
            sh
        }
        false => no_window::command(exe),
    };
    let out = (cmd.args(["check", "main.velt"]))
        .current_dir(dir.path())
        .env("VELT_UNITS", units)
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let ok = out.status.success();
    assert!(ok, "velt check, VELT_UNITS={units}:\n{said}");
    said
}

#[test]
fn a_field_s_type_is_found_again_once() {
    let disk = test_dir::TestDir::new();
    check("2", disk.path());
    // From the unit the first made.
    for units in ["2", "always"] {
        let said = check(units, disk.path());
        assert!(said.contains("std's unit loaded from disk"), "{said}");
        // Each round's line, not the summary's (which ends in `x<count>`).
        let summary =
            |l: &str| (l.trim_end().rsplit(' ').next()).is_some_and(|w| w.starts_with('x'));
        let rounds = (said.lines())
            .filter(|l| l.contains("round: field types") && !summary(l))
            .count();
        assert!((1..=2).contains(&rounds), "{rounds} rounds:\n{said}");
    }
}

/// A field's inferred type names types of std's, and the round that uses it finds them by those
/// names: without reading the unit's other definitions, of which most were decoded for it, in each
/// round. The same program with its types written says what the rest of a check reads.
#[test]
fn an_inferred_field_reads_only_the_std_types_it_names() {
    let inferred = "class Row {\n  constructor(readonly id: number) {}\n}\n\
                    function rows(n: number): Map<string, Row> {\n  return new Map([[\"a\", new Row(n)]]);\n}\n\
                    class Table {\n  ROWS = rows(1);\n  FIRST = this.rows.get(\"a\");\n}\n\
                    const t = new Table();\nconsole.log(t.rows.size, t.first?.id);\n";
    let written = (inferred.replace("ROWS", "rows: Map<string, Row>"))
        .replace("FIRST", "first: Row | undefined");
    let inferred = inferred.replace("ROWS", "rows").replace("FIRST", "first");
    let disk = test_dir::TestDir::new();
    check("2", disk.path());
    let decoded = |src: &str| {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["check", "main.velt"])
            .current_dir(dir.path())
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", disk.path())
            .env("VELT_UNITS_DECODE_TRACE", "count")
            .env("VELT_BUILD_CACHE", "off")
            .env_remove("VELT_UNITS_FREEZE")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        assert!(said.contains("std's unit loaded from disk"), "{said}");
        (said.lines())
            .find_map(|l| l.strip_prefix("velt-decode: total "))
            .and_then(|l| l.split(' ').next()?.parse::<usize>().ok())
            .unwrap_or_else(|| panic!("no decode count: {said}"))
    };
    let (inferred, written) = (decoded(&inferred), decoded(&written));
    assert!(
        inferred < written + MORE_FOR_INFERRED,
        "{inferred} entries decoded, {written} with the fields' types written"
    );
}

/// The bound for the test above: the second round reads some 2,000 again, and some 22,000 where a
/// name is looked for among all definitions.
const MORE_FOR_INFERRED: usize = 6_000;
