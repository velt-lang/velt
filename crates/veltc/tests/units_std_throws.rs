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
  async read(): Promise<u8[] | null, IoError> {
    this.left -= 1;
    if (this.left > 0) {
      return [104, 105];
    }
    throw $ERR;
  }
  async body(): Promise<u8[], IoError> { return []; }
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
    // Each round's line, not the summary's (which ends in `x<count>`).
    let summary = |l: &str| (l.trim_end().rsplit(' ').next()).is_some_and(|w| w.starts_with('x'));
    let again = (said.lines())
        .filter(|l| l.contains("round: grown throws sets") && !summary(l))
        .count();
    (String::from_utf8_lossy(&out.stdout).into_owned(), again)
}

#[test]
fn an_error_std_s_types_have_already_does_not_check_the_program_again() {
    let src = SOURCE.replace("$ERR", "new IoError(\"EIO\", \"broken\")");
    let (whole, _) = run(&src, "off");
    assert_eq!(whole.replace('\r', ""), "2\nbroken\n");
    assert_eq!(run(&src, "2"), (whole, 0));
}

/// An error of a class of the program's own, below the one std's types have.
#[test]
fn an_error_of_the_program_s_own_class_comes_through_std() {
    let src = SOURCE.replace("$ERR", "new Refused()");
    let (whole, _) = run(&src, "off");
    assert_eq!(whole.replace('\r', ""), "2\nrefused\n");
    assert_eq!(run(&src, "2").0, whole);
}
