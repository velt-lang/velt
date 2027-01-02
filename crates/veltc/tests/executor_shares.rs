//! A program that awaits no promise from two places has none of the executor's code for it
//! (std/lang/hooks/sched_share.velt `newHandle` notes `shares`). Wherever such a program could come
//! to share one after all, or share it where nobody saw it, the promise has to settle for each that
//! awaits it: a case missed is a wait without end. So each program here has a time limit.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use std::path::Path;
use std::time::{Duration, Instant};

use reload_support::{Dev, Mark};

/// Turns for ever; `step` is what an edit changes. `held` was started a turn before, by the version
/// that ran then.
fn turns(step: &str) -> String {
    format!(
        "async function later(n: number): Promise<number> {{ await sleep(3); if (n < 0) {{ throw new Error(\"late\"); }} return n; }}
async function twice(p: Promise<number>): Promise<number> {{ return (await p) * 2; }}
async function caught(p: Promise<number>): Promise<string> {{ try {{ return `${{await p}}`; }} catch (e) {{ return (e as Error).message; }} }}
async function step(held: Promise<number>, n: number): Promise<string> {{
  {step}
}}
async function main(): Promise<void> {{
  let last = \"\";
  let held = later(1);
  while (true) {{
    const now = await step(held, 1);
    held = later(1);
    if (now !== last) {{ console.log(now); }}
    last = now;
  }}
}}
"
    )
}

/// An edit brings the program's first promise awaited from two places, one of them running since
/// before it. With std's objects, whose executor has the code, and with the executor compiled into
/// the program, whose running version has not.
#[test]
fn an_edit_that_shares_the_first_promise_goes_on() {
    let once = "return `once ${await held}`;";
    let shared = "const both = Promise.all([twice(held), twice(held), held]);
  const bad = later(-1);
  const errors = await Promise.all([caught(bad), caught(bad)]);
  return `shared ${(await both).join()} ${errors.join()} ${(await Promise.allSettled([held, held])).length}`;";
    for hooks in ["1", "0"] {
        let dir = test_dir::TestDir::new();
        let main = dir.path().join("main.velt");
        std::fs::write(&main, turns(once)).unwrap();
        let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_PREBUILT_HOOKS", hooks)]);
        let said = |mark, line: &str| {
            dev.wait_stdout(mark, line)
                .unwrap_or_else(|e| panic!("objects {hooks}: {e}"))
        };
        said(Mark::default(), "once 1");
        for (to, line) in [
            (shared, "shared 2,2,1 late,late 2"),
            (once, "once 1"),
            (shared, "shared 2,2,1 late,late 2"),
        ] {
            let mark = dev.mark();
            let beside = main.with_extension("tmp");
            std::fs::write(&beside, turns(to)).unwrap();
            std::fs::rename(&beside, &main).unwrap();
            said(mark, line);
        }
    }
}

/// Runs `velt <args> main.velt` in `dir` with `hooks` for `VELT_PREBUILT_HOOKS`; what it printed,
/// within a minute.
fn run(dir: &Path, args: &[&str], hooks: &str) -> String {
    let mut child = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_PREBUILT_HOOKS", hooks)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(120);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > end {
            let _ = child.kill();
            let out = child.wait_with_output().unwrap();
            panic!("{args:?}, objects {hooks}: waits for ever: {out:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}, objects {hooks}: {err}");
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

/// The only promises shared are so through `any`, in a package's code alone, by a copy of an array,
/// and by a closure two tasks run.
const SHARES: [(&str, &str, &str); 4] = [
    (
        "through any",
        "async function f(): Promise<number> { await sleep(2); return 5; }
const box: any = { p: f() };
async function read(o: any): Promise<any> { return await o.p; }
console.log((await Promise.all([read(box), read(box), box.p])).join());
",
        "5,5,5\n",
    ),
    (
        "in a package",
        "import { both } from \"pair\";
console.log((await both()).join());
",
        "4,4\n",
    ),
    (
        "a copied array",
        "async function f(n: number): Promise<number> { await sleep(n as i64); return n; }
const a = [f(3), f(1)];
const b = [...a];
const r = await Promise.allSettled(a);
console.log(r.length, (await Promise.all(b)).join(), await Promise.race(b));
",
        "2 3,1 3\n",
    ),
    (
        "two tasks",
        "async function f(): Promise<string> { await sleep(5); return \"one\"; }
const p = f();
async function wait(p: Promise<string>): Promise<string> { return await p; }
const q = p;
const r = p;
const t = [spawn(wait(q)), spawn(wait(r))];
console.log(await t[0], await t[1], await p);
",
        "one one one\n",
    ),
];

const PAIR: &str = "async function f(): Promise<number> { await sleep(2); return 4; }
async function one(p: Promise<number>): Promise<number> { return await p; }
export async function both(): Promise<number[]> { const p = f(); return await Promise.all([one(p), one(p)]); }
";

#[test]
fn a_promise_shared_out_of_sight_settles_for_each() {
    for (what, source, prints) in SHARES {
        let dir = test_dir::TestDir::new();
        let dir = dir.path();
        std::fs::write(dir.join("main.velt"), source).unwrap();
        std::fs::create_dir_all(dir.join("pair/src")).unwrap();
        let app = "export const pkg: Package = { name: \"app\", version: \"1.0.0\", entry: \"main.velt\", dependencies: { pair: { path: \"pair\" } } };\n";
        std::fs::write(dir.join("package.velt"), app).unwrap();
        let pair = "export const pkg: Package = { name: \"pair\", version: \"1.0.0\" };\n";
        std::fs::write(dir.join("pair/package.velt"), pair).unwrap();
        std::fs::write(dir.join("pair/src/lib.velt"), PAIR).unwrap();
        for hooks in ["0", "fill", "1"] {
            for args in [
                &["run", "main.velt"][..],
                &["run", "--release", "main.velt"],
            ] {
                assert_eq!(
                    run(dir, args, hooks),
                    prints,
                    "{what}, {args:?}, objects {hooks}"
                );
            }
        }
    }
}
