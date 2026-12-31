//! What a program makes std's functions throw, in a build from std's unit (`VELT_UNITS=2`): a
//! std function whose types have the program's errors already keeps its body, and the program is
//! checked once (`throws::std_callers`). Every HTTP server implements `RequestSource`, whose
//! `read()` says it rejects with an `IoError`: checking the program again for it was half of the
//! check of a server (#5249).

mod no_window;
mod test_dir;

/// A `RequestSource` whose body fails with `$ERR`, read through std's `receivedChunks`.
const SOURCE: &str = r#"import { IoError } from "velt/io";
import { AbortSignal } from "velt/task";
import { RequestSource, serverRequest } from "velt/net/http";

class Refused extends IoError {
  constructor() {
    super("EREFUSED", "refused");
  }
}

class Source implements RequestSource {
  private left = 2;
  method(): string { return "POST"; }
  url(): string { return "http://localhost/"; }
  header(name: string): string | null { return null; }
  hasHeader(name: string): bool { return false; }
  headers(): [string, string][] { return []; }
  hasBody(): bool { return true; }
  async read(): Promise<u8[] | null> {
    this.left -= 1;
    if (this.left > 0) {
      return [104, 105];
    }
    throw $ERR;
  }
  async body(): Promise<u8[]> { return []; }
  signal(): AbortSignal | null { return null; }
}

const req = new Request(serverRequest(new Source()));
const body = req.body;
if (body != null) {
  try {
    for await (const chunk of body) {
      console.log(chunk.length);
    }
  } catch (e) {
    console.log(e instanceof Error ? e.message : "?");
  }
}
"#;

/// `velt run` of `src`: what it printed, and how many rounds checked it again for the errors
/// of functions.
fn run(src: &str, units: &str) -> (String, usize) {
    let (out, said) = output(src, units);
    // Each round's line, not the summary's (which ends in `x<count>`).
    let summary = |l: &str| (l.trim_end().rsplit(' ').next()).is_some_and(|w| w.starts_with('x'));
    let again = (said.lines())
        .filter(|l| l.contains("round: grown throws sets") && !summary(l))
        .count();
    (out, again)
}

/// `velt run` of `src`: what it printed, and what the compiler said.
fn output(src: &str, units: &str) -> (String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", units)
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "VELT_UNITS={units}:\n{said}");
    (String::from_utf8_lossy(&out.stdout).into_owned(), said)
}

#[test]
fn an_error_std_s_types_have_already_does_not_check_the_program_again() {
    let src = SOURCE.replace("$ERR", "new IoError(\"EIO\", \"broken\")");
    let (whole, _) = run(&src, "off");
    assert_eq!(whole.replace('\r', ""), "2\nbroken\n");
    assert_eq!(run(&src, "2"), (whole, 0));
}

const PROXY: &str = r#"const target: any = { a: 1 };
const p: any = new Proxy(target, { get: (t: any, k: string | symbol): any => (k === "a" ? 2 : t[k]) });
console.log(p.a);
"#;

const THROWN: &str = r#"function fails(value: any): void {
  throw value;
}

try {
  fails("text");
} catch (e) {
  console.log(String(e));
}
"#;

/// A text that std asks of any value in a `catch` without a name: a program with a `Proxy` makes that throw
/// what its handlers may. Which error it is, nothing reads. Nor is one with either alone checked again.
#[test]
fn a_thrown_value_beside_a_proxy_does_not_check_the_program_again() {
    for (src, prints) in [
        (format!("{PROXY}{THROWN}"), "2\ntext\n"),
        (PROXY.to_string(), "2\n"),
        (THROWN.to_string(), "text\n"),
    ] {
        let (whole, _) = run(&src, "off");
        assert_eq!(whole.replace('\r', ""), prints);
        assert_eq!(run(&src, "2"), (whole, 0), "{src}");
    }
}

/// An error of a class of the program's own, below the one std's types have.
#[test]
fn an_error_of_the_program_s_own_class_comes_through_std() {
    let src = SOURCE.replace("$ERR", "new Refused()");
    let (whole, _) = run(&src, "off");
    assert_eq!(whole.replace('\r', ""), "2\nrefused\n");
    assert_eq!(run(&src, "2").0, whole);
}

/// A function by its name, stored in a type std wrote (a `Proxy`'s handler), throws there what it
/// throws: as one written in the literal does. std's unit has the type from before any program
/// stored into it.
#[test]
fn a_named_function_that_throws_is_a_proxy_s_trap() {
    let src = r#"function hasIn(t: any, key: string | symbol): boolean {
  if (key === "z") {
    throw new RangeError("has");
  }
  return key === "a";
}

function read(t: any, key: string | symbol): any {
  if (key === "z") {
    throw new TypeError("get");
  }
  return "read";
}

function write(t: any, key: string | symbol, value: any): boolean {
  if (key === "z") {
    throw new RangeError("set");
  }
  return true;
}

function drop(t: any, key: string | symbol): boolean {
  if (key === "z") {
    throw new TypeError("deleteProperty");
  }
  return true;
}

function call(t: any, self: any, args: any[]): any {
  if (args.length > 1) {
    throw new RangeError("apply");
  }
  return args.length;
}

function tried(what: () => unknown): void {
  try {
    console.log(what());
  } catch (e) {
    console.log((e as Error).name, (e as Error).message);
  }
}

const all: any = {};
const p: any = new Proxy(all, { has: hasIn, get: read, set: write, deleteProperty: drop });
const written: ProxyHandler<any> = { get: read };
const q: any = new Proxy(all, written);
const target: any = () => 0;
const f: any = new Proxy(target, { apply: call });
tried(() => "a" in p);
tried(() => "z" in p);
tried(() => p.x);
tried(() => p.z);
tried(() => q.z);
tried(() => {
  p.x = 1;
  return "set";
});
tried(() => {
  p.z = 1;
  return "set";
});
tried(() => delete p.x);
tried(() => delete p.z);
tried(() => f(1));
tried(() => f(1, 2));
"#;
    let (whole, _) = run(src, "off");
    let want = "true\nRangeError has\nread\nTypeError get\nTypeError get\nset\nRangeError set\n\
                true\nTypeError deleteProperty\n1\nRangeError apply\n";
    assert_eq!(whole.replace('\r', ""), want);
    let (by_units, said) = output(src, "2");
    assert_eq!(by_units, whole);
    // A build from the unit that lost an error on the way is built again without it.
    assert!(!said.contains("built whole-program"), "{said}");
}
