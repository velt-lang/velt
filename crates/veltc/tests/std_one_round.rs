//! std never makes the check of a program start over, nor does a program that asks for nothing found
//! late. The check runs again when it finds late
//! what a function throws (`velt_sema`'s `rounds`: "grown throws sets"), which doubles the check
//! of every program that reaches the function. In std, a function in a recursion through an
//! interface (a TLS connection over a transport that may be one) says what it throws instead
//! (#5249).

mod no_window;

use std::path::Path;

/// The rounds of the check of whole programs `velt check` runs with `args` in `dir`, by name (the
/// source generators' own check has its rounds too), and what it printed.
fn rounds(dir: &Path, args: &[&str]) -> (Vec<String>, String) {
    rounds_of(dir, "check", args)
}

/// [`rounds`] of `velt <command>`.
fn rounds_of(dir: &Path, command: &str, args: &[&str]) -> (Vec<String>, String) {
    let home = tempfile::tempdir().unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg(command)
        .args(args)
        .current_dir(dir)
        .env("VELT_HOME", home.path())
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_NO_SITE_VARS")
        .env_remove("VELT_SITE_VARS_FIRST")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "velt {command} {args:?} failed:\n{err}"
    );
    // `velt-sema:   round: first   1.2 ms  x1`: the totals, one line per kind of round.
    let names = (err.lines())
        .filter_map(|l| l.strip_prefix("velt-sema:   round: "))
        .filter(|l| l.contains(" x"))
        .filter_map(|l| l.split_once("  ").map(|(name, _)| name.to_string()))
        .collect();
    (names, err)
}

fn checked_once(dir: &Path, args: &[&str]) {
    let (names, err) = rounds(dir, args);
    assert!(
        !names.is_empty(),
        "no round in the timings of {args:?}:\n{err}"
    );
    let again: Vec<&String> = names.iter().filter(|n| *n != "first").collect();
    assert!(
        again.is_empty(),
        "velt check {args:?} checked the program again: {again:?}. A std function's errors were \
         found late: give the functions of the recursion a `throws` clause (std/net/tls/record_writer.velt)"
    );
}

/// All of std: whatever a program reaches of it.
#[test]
fn all_of_std_is_checked_once() {
    let dir = tempfile::tempdir().unwrap();
    checked_once(dir.path(), &["--std"]);
}

/// Programs with an HTTPS client, which reach the TLS code in different orders.
#[test]
fn a_program_with_an_https_client_is_checked_once() {
    let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/apps");
    for app in ["chat", "hono-ssr"] {
        checked_once(&apps.join(app), &["demo.velt"]);
    }
}

/// A large program with a function type that `throws` one error of its own, held by functions that
/// write records: no view of an object is made, so no write counts as refused (velt_sema
/// `throws::record_views`).
#[test]
fn the_velt_command_is_checked_once() {
    let packages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages");
    checked_once(&packages.join("velt-cli/src"), &["main.velt"]);
}

/// The same in a small program.
#[test]
fn a_program_that_fills_a_record_is_checked_once() {
    let dir = tempfile::tempdir().unwrap();
    let program = r#"
class Refused extends Error {}

function answer(name: string): Record<string, string> {
  const headers: Record<string, string> = {};
  headers[name] = "yes";
  return headers;
}

function handler(): (name: string) => Record<string, string> throws Refused {
  return (name) => {
    if (name === "") throw new Refused("no name");
    return answer(name);
  };
}

console.log(handler()("accept"));
"#;
    std::fs::write(dir.path().join("fills.velt"), program).unwrap();
    checked_once(dir.path(), &["fills.velt"]);
}

/// The same where a generic function puts a value of its type parameter into an `any`, and the
/// program gives it no type that reaches a record: a `Proxy` around an object of its state.
#[test]
fn a_program_with_a_generic_any_that_fills_a_record_is_checked_once() {
    let dir = tempfile::tempdir().unwrap();
    let program = r#"
interface State {
  open: boolean;
}

function held<T extends object>(target: T): any {
  return target;
}

class Keys {
  private runs: Record<string, () => void> = {};
  readonly state: State = { open: true };

  constructor() {
    this.runs["Escape"] = () => {
      this.state.open = false;
    };
  }

  press(name: string): boolean {
    const run = this.runs[name];
    if (run === undefined) return false;
    run();
    return this.state.open;
  }
}

const keys = new Keys();
console.log(keys.press("Escape"), keys.press("Enter"), held(keys.state).open);
"#;
    std::fs::write(dir.path().join("generic.velt"), program).unwrap();
    checked_once(dir.path(), &["generic.velt"]);
}

/// A build looks for the cycle collector too, which `velt check` has no use for: a method called
/// through an `any` with a callback needs it, which is known before the closures made for such calls
/// are. (Its other rounds are for what the calls throw.)
#[test]
fn a_build_finds_the_collector_a_callback_through_any_needs_in_time() {
    let dir = tempfile::tempdir().unwrap();
    let program = |callback: &str| {
        format!(
            "class P {{
  load<T>({callback}): Promise<T> | null {{
    return f ? f() : null;
  }}
}}
async function main() {{
  const r: any = new P();
  await r.load(async () => {{}});
}}
main();
"
        )
    };
    for callback in [
        "f: () => Promise<T>",
        "f?: () => Promise<T>",
        "f: (() => Promise<T>) | null",
    ] {
        std::fs::write(dir.path().join("main.velt"), program(callback)).unwrap();
        let args = ["main.velt", "--emit", "obj", "-o", "main.o"];
        let (names, err) = rounds_of(dir.path(), "build", &args);
        assert!(!names.is_empty(), "no round in the timings:\n{err}");
        let late = names.iter().any(|n| n == "known too late");
        assert!(!late, "{callback}: {names:?}");
    }
}
