//! One ordinary type error costs no other check of the program. The check of a program with errors
//! may run again, for errors that come from what it assumed (`velt_sema`'s `rounds`); an error that
//! is the same in every round is reported from the first (`velt_sema`'s `settled_errors`, #6905).

mod no_window;

use std::path::Path;

/// The rounds `velt check` of `file` in `dir` makes, one line for each kind with how many there
/// were, and what it reports.
fn check(dir: &Path, file: &str) -> (Vec<String>, String) {
    let home = tempfile::tempdir().unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", file])
        .current_dir(dir)
        .env("VELT_HOME", home.path())
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_NO_SITE_VARS")
        .env_remove("VELT_SITE_VARS_FIRST")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let (timings, reports): (Vec<&str>, Vec<&str>) =
        err.lines().partition(|l| l.starts_with("velt-sema:"));
    // `velt-sema:   round: first   1.2 ms  x1`: the totals, longest first.
    let mut rounds: Vec<String> = (timings.iter())
        .filter_map(|l| l.strip_prefix("velt-sema:   round: "))
        .filter_map(|l| {
            let (name, times) = l.rsplit_once(" x")?;
            Some(format!("{} x{times}", name.split("  ").next()?))
        })
        .collect();
    rounds.sort();
    (rounds, reports.join("\n"))
}

/// A module with what the rounds look at: functions that throw, function types that say nothing of
/// it, callbacks, calls through `any` and numbers of more than one kind.
const LIB: &str = r#"
export class Signal<T> {
  #v: T;
  #subs: ((v: T) => void)[] = [];
  constructor(v: T) {
    this.#v = v;
  }
  get value(): T {
    return this.#v;
  }
  set value(v: T) {
    this.#v = v;
    for (const s of this.#subs) s(v);
  }
  on(f: (v: T) => void): void {
    this.#subs.push(f);
  }
}

export function signal<T>(v: T): Signal<T> {
  return new Signal(v);
}

export function parse(s: string): number {
  if (s === "") throw new RangeError("empty");
  return Number(s);
}

const readers: ((s: string) => number)[] = [parse, (s) => s.length];

export function read(s: string): number[] {
  const loose: any = parse;
  return [...readers.map((r) => r(s)), loose(s)];
}

const words = (label: string): string => label.split(" ").slice(1, 3).join(" ");

export const shown = (all: string[]): string[] => all.map(words);

export const half = new Float32Array([0.5])[0] * 3;
"#;

/// Each program has the one error it names, and is checked as often as without it.
#[test]
fn an_ordinary_error_starts_no_round() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.velt"), LIB).unwrap();
    let uses = "import { half, read, shown, signal } from \"./lib\";\n\
                try { console.log(read(\"\"), shown([\"a b c\"]), half); } catch (e) { console.log(String(e)); }\n\
                const label = signal(\"a\");\n";
    let with = |line: &str| {
        std::fs::write(dir.path().join("main.velt"), format!("{uses}{line}\n")).unwrap();
        check(dir.path(), "main.velt")
    };
    let (clean, reports) = with("console.log(label.value);");
    assert!(!reports.contains("error: "), "{reports}");
    assert!(!clean.is_empty(), "no rounds in the timings");
    for (line, says) in [
        ("const n: number = \"text\";", "expected f64, found string"),
        ("const n: i64 = label.value;", "expected i64, found string"),
        (
            "const s: string = read(\"1\");",
            "expected string, found f64[]",
        ),
        (
            "const b: boolean = label;",
            "expected boolean, found Signal<string>",
        ),
        (
            "console.log(label.valeu);",
            "no field `valeu` on type `Signal<string>`",
        ),
        (
            "label.off(() => {});",
            "no method named `off` found for type `Signal<string>`",
        ),
        ("console.log(lable);", "cannot find `lable` in this scope"),
    ] {
        let (rounds, reports) = with(line);
        assert!(reports.contains(says), "{line}: {reports}");
        assert_eq!(reports.matches("error: ").count(), 1, "{line}: {reports}");
        assert_eq!(rounds, clean, "{line} is checked again:\n{reports}");
    }
}

/// A valid program whose first round has an error of these kinds: a guard held by a constant
/// narrows what it is given only in the round after an error that asks for it. Reported at once,
/// the program would be refused; with an ordinary error beside it, only that one is told.
#[test]
fn an_error_that_a_guard_takes_away_is_not_reported() {
    let program = r#"
class Animal {
  constructor(public name: string) {}
}
class Dog extends Animal {
  bark(): string {
    return this.name + "!";
  }
  age = 3;
}
const isDog = (a: Animal): a is Dog => a instanceof Dog;
const all: Animal[] = [new Animal("a"), new Dog("d")];
console.log(all.filter(isDog)[0]!.bark());
for (const a of all) {
  if (isDog(a)) {
    console.log(a.age, a.bark());
  }
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let with = |line: &str| {
        std::fs::write(dir.path().join("main.velt"), format!("{program}{line}\n")).unwrap();
        check(dir.path(), "main.velt").1
    };
    let reports = with("");
    assert!(!reports.contains("error: "), "{reports}");
    let reports = with("const n: number = \"text\";");
    assert!(reports.contains("expected f64, found string"), "{reports}");
    assert_eq!(reports.matches("error: ").count(), 1, "{reports}");
}
