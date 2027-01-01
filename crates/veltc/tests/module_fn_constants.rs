//! Module constants that hold a function, or a value whose counts are atomic, are read without the
//! module lock (velt_vir `module_state/fixed.rs`, `lasting.rs`): tasks that read them run beside each
//! other.

mod no_window;
mod test_dir;

/// Two tasks on two workers that each read constant `USE` and then wait, within one poll, for the
/// other to have done so: behind the module lock, which a task holds to the end of its poll, neither
/// would see the other. They give up after ten seconds.
const MEET: &str = "DECLARED
const here = new Atomic<i32>(0);

async function meet(): Promise<string> {
  const v = USE;
  here.add(1);
  const end = performance.now() + 10_000;
  while (here.load() < 2) {
    if (performance.now() > end) {
      return `alone ${v}`;
    }
  }
  return `met ${v}`;
}

async function main() {
  const one = spawn(meet(), { worker: 0 });
  const two = spawn(meet(), { worker: 1 });
  console.log(await one, await two);
}
main();
";

/// A task on another worker that reads a constant the root file has not initialized yet: it gets it
/// once it is.
const LATE: &str = "const started = new Atomic<i32>(0);
const reached = new Atomic<i32>(0);

async function reader(): Promise<string> {
  started.store(1);
  const v = late(20);
  return `${v} after ${reached.load()}`;
}

let reading: Promise<string> | undefined;
reading = spawn(reader(), { worker: 1 });
const end = performance.now() + 5_000;
while (started.load() === 0 && performance.now() < end) {}
const wait = performance.now() + 50;
while (performance.now() < wait) {}
reached.store(1);
const late = (n: number): number => n * 2 + 2;

async function main() {
  console.log(await reading!, late(1));
}
main();
";

/// What `source` prints on two workers, built with `args`.
fn said(source: &str, args: &[&str]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), source).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main"])
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = crate::no_window::command(dir.path().join("main"))
        .env("VELT_THREADS", "2")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

fn meets(declared: &str, used: &str, value: &str) {
    let source = MEET.replace("DECLARED", declared).replace("USE", used);
    assert_eq!(said(&source, &[]), format!("met {value} met {value}"));
}

#[test]
fn tasks_that_read_an_arrow_run_beside_each_other() {
    meets("const add = (n: number): number => n + 1;", "add(1)", "2");
}

#[test]
fn tasks_that_read_an_arrow_held_as_any_run_beside_each_other() {
    meets(
        "const add: any = (n: number): number => n + 1;",
        "add(1)",
        "2",
    );
}

#[test]
fn tasks_that_read_a_declared_function_run_beside_each_other() {
    let declared =
        "function twice(n: number): number {\n  return n * 2;\n}\nconst again = twice;\n\
                    const alias = again;";
    meets(declared, "alias(4)", "8");
}

#[test]
fn tasks_that_make_objects_of_a_class_held_as_a_value_run_beside_each_other() {
    let declared = "class Point {\n  x = 3;\n}\nconst Made: new () => Point = Point;";
    meets(declared, "new Made().x", "3");
}

/// The program compares functions, which gives a closure made in a function an identity of its own.
#[test]
fn tasks_that_read_constants_of_a_program_that_compares_functions_run_beside_each_other() {
    let declared = "const add = (n: number): number => n + 1;\n\
                    const less = (n: number): number => n - 1;\n\
                    const known = new Set<(n: number) => number>([add]);\n\
                    class Point {\n  x = 3;\n}\nconst Made: new () => Point = Point;";
    let same = "const told = known.has(add) && !known.has(less) && add !== less;\n\
                async function main() {\n  console.log(told);\n";
    let source = MEET
        .replace("DECLARED", declared)
        .replace("USE", "add(less(1)) + new Made().x")
        .replace("async function main() {\n", same);
    assert_eq!(said(&source, &[]), "true\nmet 4 met 4");
}

/// Constants whose type has no count, or an atomic one, whatever they hold.
#[test]
fn tasks_that_read_a_constant_with_atomic_counts_run_beside_each_other() {
    let rows = "const make = (n: number): string[] => [\"a\", `b${n}`];\n\
                const rows = shared(make(1));";
    meets(rows, "rows[1]", "b1");
    let text = "const name = (n: number): string => `a text longer than a small one ${n}`;\n\
                const title = name(7);";
    meets(text, "title + \"!\"", "a text longer than a small one 7!");
    let maybe =
        "const find = (n: number): string | number | null => (n > 1 ? `found ${n}` : null);\n\
                 const none = find(1);\nconst some = find(2);\nlet never = Number(\"41\") + 1;";
    meets(maybe, "`${none} ${some} ${never}`", "null found 2 42");
    let counter = "const count = shared(new Mutex({ n: 0 }));";
    let source = MEET
        .replace("DECLARED", counter)
        .replace("USE", "count.with((c) => ++c.n) * 0")
        .replace(
            "console.log(await one, await two);",
            "console.log(await one, await two, count.with((c) => c.n));",
        );
    assert_eq!(said(&source, &[]), "met 0 met 0 2");
}

#[test]
fn a_task_waits_for_a_constant_that_is_not_initialized_yet() {
    assert_eq!(said(LATE, &[]), "42 after 1 4");
}

/// Functions a call made, with what they captured: a number, a text, other functions, properties.
#[test]
fn tasks_that_read_a_function_a_call_made_run_beside_each_other() {
    let make = "const plus = (by: number) => (n: number): number => n + by;\n\
                const both = (f: (n: number) => number, name: string) => (n: number): string => \
                `${name} ${f(n)}`;\n";
    meets(&format!("{make}const three = plus(3);"), "three(1)", "4");
    let deep = format!("{make}const named = both(plus(3), `made ${{plus(1)(1)}}`);");
    meets(&deep, "named(1)", "made 2 4");
    // The program gives functions properties: each closure has an identity.
    let line = "interface Line {\n  (n: number): number;\n  readonly by: number;\n}\n\
                function line(by: number): Line {\n  const call = (n: number): number => n * by;\n  \
                return Object.assign(call, { by });\n}\nconst add = line(7);";
    meets(line, "add(3)", "21");
}

/// One whose captured variable changes, or holds a list, takes the lock: the changes of all tasks are
/// kept, and two tasks never run in it at once.
#[test]
fn a_function_with_a_changing_capture_is_read_with_the_lock() {
    let source = "const counter = (): (() => number) => {\n  let n = 0;\n  return () => ++n;\n};\n\
                  const listed = (): ((n: number) => number) => {\n  const all: number[] = [];\n  \
                  return (n) => all.push(n);\n};\n\
                  const count = counter();\nconst list = listed();\n\
                  async function work() {\n  for (let i = 0; i < 1000; i++) {\n    \
                  for (let k = 0; k < 100; k++) {\n      count();\n      list(k);\n    }\n    \
                  await null;\n  }\n}\n\
                  async function main() {\n  \
                  await Promise.all([spawn(work(), { worker: 0 }), spawn(work(), { worker: 1 })]);\n  \
                  console.log(count(), list(0));\n}\nmain();\n";
    assert_eq!(said(source, &[]), "200001 200001");
}

/// With the leak counters on the constants are dropped at the end, and nothing is left.
#[test]
fn functions_a_call_made_are_dropped_with_the_leak_counters_on() {
    let source = "const plus = (by: string) => (n: number): string => `${by}${n}`;\n\
                  const both = (f: (n: number) => string) => (n: number): string => f(n) + f(n);\n\
                  const made = both(plus(`a text of its own ${[1, 2].length}`));\n\
                  async function work(): Promise<number> {\n  return made(1).length;\n}\n\
                  async function main() {\n  console.log(await spawn(work()), await spawn(work()));\n}\n\
                  main();\n";
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), source).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .env("VELT_RC_STATS", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{told}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "40 40");
    let blocks = (told.split_whitespace())
        .find_map(|w| w.strip_prefix("blocks="))
        .expect("the block counts");
    let (made, freed) = blocks.split_once('/').expect("made/freed");
    assert_eq!(made, freed, "{told}");
}
