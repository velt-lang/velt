//! `velt dev` leaves out the module constants that nothing reads (velt_vir `module_state/unread.rs`),
//! and makes one when an edit reads it, in the running program: with the value a fresh start gives it,
//! and once.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::Dev;

const KIT: &str = "type Options = { name?: string };
export function part(run: () => string, _options: Options = {}): () => string { return run; }
export function loud(text: string): string { console.log(\"made \" + text); return text; }
export const first = part(() => \"first\");
const base = part(() => \"base\");
export const second = part(() => base() + \" and second\");
export const seen: string[] = [];
export function lists(own: string[]): string { if (own.length === 0) { own.push(\"b\"); } return `${own.length} of ${level}`; }
export let level = 1;
export const levels = [{ at: level }];
export function raise(): void { level = 9; }
export const late = part(() => \"late\");
";

/// The program, whose `show` is `body`: it says what that gives when it changes, and whether it runs
/// since before the edit. What an edit uses of std the program has used before: with a part that is new
/// to it the module's values start anew, whatever constants there are.
fn main_file(body: &str) -> String {
    format!(
        "import * as kit from \"./kit\";
let ticks = 0;
let shown = \"\";
function show(): string {{
  {body}
}}
function main() {{
  setInterval(() => {{
    ticks++;
    kit.lists([]);
    const now = show();
    if (now !== shown) {{
      shown = now;
      console.log(`shows ${{now}}, ${{ticks > 1 ? \"kept\" : \"started\"}}`);
    }}
  }}, 5);
}}
"
    )
}

fn saves(env: &[(&str, &str)]) {
    let dir = test_dir::TestDir::new();
    let write = |file: &str, text: &str| std::fs::write(dir.path().join(file), text).unwrap();
    write("kit.velt", KIT);
    write("main.velt", &main_file("return kit.first();"));
    let dev = Dev::start_with_env(dir.path(), &["-v"], env);
    let start = dev.mark();
    let wait = |mark, line: &str| {
        (dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{env:?}, {line}: {e}"));
    };
    wait(start, "shows first, started");
    for (body, shows) in [
        // One that reads another when it is called.
        ("return kit.second();", "base and second"),
        // What it holds stays, also while no version reads it.
        (
            "if (kit.seen.length === 0) { kit.seen.push(\"a\"); } return `${kit.seen.length} seen`;",
            "1 seen",
        ),
        ("return kit.first();", "first"),
        ("return `still ${kit.seen.length} seen`;", "still 1 seen"),
        // Made at the start, as it reads what has changed since.
        (
            "kit.raise(); return `level ${kit.levels[0].at} of ${kit.level}`;",
            "level 1 of 9",
        ),
    ] {
        let mark = dev.mark();
        write("main.velt", &main_file(body));
        wait(mark, &format!("shows {shows}, kept"));
    }
    // Its making does something now, though nobody reads it: that is seen, once.
    let mark = dev.mark();
    write(
        "kit.velt",
        &KIT.replace(
            "part(() => \"late\")",
            "part(((s: string) => () => s)(loud(\"late\")))",
        ),
    );
    wait(mark, "made late");
    let read = dev.mark();
    write("main.velt", &main_file("return kit.late();"));
    wait(read, "shows late, kept");
    let made = dev.stdout_since(mark);
    let made = made.iter().filter(|l| *l == "made late").count();
    assert_eq!(made, 1, "{env:?}\n{}", dev.transcript());
}

#[test]
fn a_save_that_reads_a_constant_makes_it() {
    saves(&[]);
}

/// The same with each version lowered whole.
#[test]
fn a_version_lowered_whole_keeps_the_constants_there_are() {
    saves(&[("VELT_DEV_WARM", "0")]);
}

/// Workers with a copy of module state each: a save whose code is the first to read a constant there runs in
/// them as they are.
#[test]
fn a_save_that_reads_a_constant_runs_on_workers() {
    let program = |body: &str| {
        format!(
            "import {{ installOnWorkers }} from \"velt/task\";
import * as kit from \"./kit\";
function show(): string {{
  {body}
}}
async function main() {{
  const code = installOnWorkers(async (): Promise<string> => show());
  console.log(\"begins\");
  let shown = \"\";
  while (true) {{
    const now = await code.spawnOn(0, async (f: () => Promise<string>) => await f());
    if (now !== shown) {{
      shown = now;
      console.log(`shows ${{now}}`);
    }}
    await sleep(5);
  }}
}}
"
        )
    };
    let dir = test_dir::TestDir::new();
    let write = |file: &str, text: &str| std::fs::write(dir.path().join(file), text).unwrap();
    write("kit.velt", KIT);
    write("main.velt", &program("return kit.first();"));
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_THREADS", "2")]);
    let wait = |mark, line: &str| {
        (dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{line}: {e}"));
    };
    wait(dev.mark(), "shows first");
    let mark = dev.mark();
    write("main.velt", &program("return kit.second();"));
    wait(mark, "shows base and second");
    assert!(
        !dev.stdout_since(mark).iter().any(|l| l == "begins"),
        "{}",
        dev.transcript()
    );
}

/// A constant left out whose making may throw after an edit isn't made in the running program, where nothing
/// would be in its place: a new start says what it throws.
#[test]
fn a_constant_that_may_throw_now_restarts_the_program() {
    let dir = test_dir::TestDir::new();
    let write = |file: &str, text: &str| std::fs::write(dir.path().join(file), text).unwrap();
    write("kit.velt", KIT);
    write("main.velt", &main_file("return kit.first();"));
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[]);
    let wait = |mark, line: &str| {
        (dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{line}: {e}"));
    };
    wait(dev.mark(), "shows first, started");
    let mark = dev.mark();
    let throws = "export function never(n: number): () => string { if (n > 0) { throw new Error(\"no late one\"); } return () => \"late\"; }\n";
    let kit = KIT.replace("part(() => \"late\")", "never(1)");
    write("kit.velt", &format!("{kit}{throws}"));
    (dev.wait_stderr(mark, "Error: no late one")).unwrap_or_else(|e| panic!("{e}"));
    let mark = dev.mark();
    write("kit.velt", KIT);
    wait(mark, "shows first, started");
}

/// The other way round: the save that is the first to install code on workers, which read a constant that
/// was left out until then.
#[test]
fn a_save_that_first_installs_code_on_workers_has_every_constant() {
    let program = |import: &str, body: &str| {
        format!(
            "{import}import * as kit from \"./kit\";
async function shows(): Promise<string> {{
  {body}
}}
async function main() {{
  let shown = \"\";
  while (true) {{
    const now = await shows();
    if (now !== shown) {{
      shown = now;
      console.log(`shows ${{now}}`);
    }}
    await sleep(5);
  }}
}}
"
        )
    };
    let dir = test_dir::TestDir::new();
    let write = |file: &str, text: &str| std::fs::write(dir.path().join(file), text).unwrap();
    write("kit.velt", KIT);
    write("main.velt", &program("", "return kit.first();"));
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_THREADS", "2")]);
    let wait = |mark, line: &str| {
        (dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{line}: {e}"));
    };
    wait(dev.mark(), "shows first");
    let mark = dev.mark();
    let install = "import { installOnWorkers } from \"velt/task\";\n";
    let body = "const code = installOnWorkers(async (): Promise<string> => kit.second());
  return await code.spawnOn(0, async (f: () => Promise<string>) => await f());";
    write("main.velt", &program(install, body));
    wait(mark, "shows base and second");
}
