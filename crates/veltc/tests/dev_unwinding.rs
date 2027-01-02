//! A panic caught under `velt dev` (docs/internals/design/unwinding.md "The JIT"): the program goes on, and what
//! the frames held is let go, with std compiled by the JIT and with std's prebuilt hook library loaded, whose
//! code catches too. The programs of `unwinding.rs` run under `velt dev` there.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

/// Requests that panic every other time, one after another and in tasks of their own.
const REQUESTS: &str = r#"import { catchPanic } from "velt/task";

class Held {
  constructor(readonly name: string) {}
  [Symbol.dispose](): void {
    console.log("let go of", this.name);
  }
}

const seen = shared(new Mutex<number[]>([]));
let answers = 0;

async function handler(n: number): Promise<string> {
  using held = new Held(`request ${n}`);
  await yieldNow();
  // Under a lock, which is free again for the next one.
  const before = seen.with((xs) => {
    xs.push(n);
    if (n % 2 === 1) panic(`request ${n} went wrong`);
    return xs.length - 1;
  });
  return `200 ${held.name} after ${before}`;
}

async function answered(n: number): Promise<string> {
  answers += 1;
  try {
    return await catchPanic(() => handler(n));
  } catch (e) {
    return `500 ${(e as Error).message.split(" at ")[0]}`;
  }
}

async function main() {
  for (let n = 1; n <= 4; n++) {
    console.log(await answered(n));
  }
  for (let n = 5; n <= 7; n++) {
    console.log(await spawn(answered(n)));
  }
  console.log(answers);
}
"#;

fn wanted() -> String {
    let answer = |n: u32| match n % 2 {
        1 => format!("let go of request {n}\n500 request {n} went wrong\n"),
        _ => format!("let go of request {n}\n200 request {n} after {}\n", n - 1),
    };
    (1..=7).map(answer).collect::<String>() + "7\n"
}

/// `velt <args>` in `dir`, with its build cache there.
fn velt(dir: &Path, args: &[&str], fills: bool) -> Output {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off");
    if fills {
        cmd.env("VELT_PREBUILT_HOOKS", "fill");
    }
    cmd.output().unwrap()
}

/// Ends as it should, and says whether std's hooks came from the library: a start that compiles them in says so.
/// On Windows code the JIT made doesn't catch: the first panic ends the program with its text.
fn runs(dir: &Path) -> bool {
    let out = velt(dir, &["dev", "--host", "-v", "main.velt"], false);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stderr.contains("panic: request 1 went wrong"), "{stderr}");
    match cfg!(windows) {
        true => assert_eq!(out.status.code(), Some(101), "{stdout}{stderr}"),
        false => assert_eq!(
            (&*stdout, out.status.code()),
            (&*wanted(), Some(0)),
            "{stderr}"
        ),
    }
    !stderr.contains("std's prebuilt hook modules are compiled in")
}

#[test]
fn a_caught_panic_leaves_the_program_running() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), REQUESTS).unwrap();
    assert!(!runs(dir.path()));
}

/// The library is linked by the first start that finds its objects, for the next one: the link writes to that
/// start's stderr, which ends with it.
#[test]
fn a_caught_panic_does_with_the_prebuilt_library_too() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), REQUESTS).unwrap();
    let built = velt(dir.path(), &["build", "main.velt", "-o", "filled"], true);
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{stderr}");
    assert!(!runs(dir.path()), "the first start had a library");
    // (A link a busy machine stopped is made by the next start.)
    let opened = (0..3).any(|_| runs(dir.path()));
    assert!(opened, "no start had the library");
}
