//! A write to a record counts as refused by the object the record views where the program may have
//! such a view (`velt_sema`'s `throws::record_views`). One that nothing in the source tells of is
//! found once the bodies are checked, and starts one more round, in which a `catch` around a call
//! takes the `TypeError`.

mod no_window;

/// The kinds of rounds `velt check` of `program` makes.
fn rounds(program: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.velt"), program).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_HOME", dir.path().join("home"))
        .env("VELT_SEMA_TIMINGS", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{program}\n{err}");
    (err.lines())
        .filter_map(|l| l.strip_prefix("velt-sema:   round: "))
        .filter(|l| l.contains(" x"))
        .filter_map(|l| l.split_once("  ").map(|(name, _)| name.to_string()))
        .collect()
}

const PROGRAM: &str = r#"
class Box {
  constructor(public name: string) {}
}

class Holder {
  r: Record<string, string> = {};
  keep(r: Record<string, string>): void {
    this.r = r;
  }
  put(r: Record<string, string>): void {
    r["name"] = "y";
  }
}

function write(r: Record<string, string>): number {
  r["name"] = "x";
  return 1;
}

const box = new Box("b");
const list: Record<string, string>[] = [];
const holder = new Holder();
"#;

#[test]
fn a_view_made_through_an_any_counts_the_writes() {
    for uses in [
        "const f: any = write; f(box);",
        "const f: any = write; (f as (x: any) => void)(box);",
        "const f: any = (r: Record<string, string>) => write(r); f(box);",
        "const a: any = holder; a.put(box);",
        "const a: any = holder; a.keep(box); write(holder.r);",
        "const a: any = holder; a.r = box; write(holder.r);",
        "const a: any = list; a.push(box); write(list[0]);",
        "const u: unknown = holder; (u as any).keep(box); write(holder.r);",
        "const v: any = box; write(v);",
    ] {
        let found = rounds(&format!("{PROGRAM}{uses}\n"));
        assert!(
            found.iter().any(|r| r == "record refusals"),
            "{uses}: {found:?}"
        );
    }
}

/// The same program with no view, and with an `any` no record comes out of.
#[test]
fn a_program_without_a_view_is_checked_once() {
    for uses in [
        "write(holder.r);",
        "const a: any = box; console.log(a.name); write({});",
        "const n: any = [1, 2]; n.push(3); write({});",
    ] {
        let found = rounds(&format!("{PROGRAM}{uses}\n"));
        assert_eq!(found, ["first"], "{uses}");
    }
}
