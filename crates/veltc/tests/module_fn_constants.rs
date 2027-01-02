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

/// Nothing changes the value of a struct, so its constant needs no lock however it is used: compared,
/// which asks for its place, and copied, in one program.
#[test]
fn tasks_that_read_a_struct_run_beside_each_other() {
    let declared = "struct V {\n  readonly x: f64;\n  readonly y: f64;\n}\n\
                    struct Named {\n  readonly at: V;\n  readonly name: string;\n}\n\
                    const ZERO: V = { x: 0.0, y: 0.0 };\n\
                    const HOME: Named = { at: ZERO, name: `home ${process.argv.length}` };\n\
                    const same = (v: V): boolean => v === ZERO;\n\
                    const given = (): V => ZERO;\n\
                    const kept: V[] = [];\nfunction keep() {\n  kept.push(ZERO);\n}\n\
                    function home(n: Named): boolean {\n  const all = [HOME];\n  return n === HOME && all[0].name === n.name;\n}";
    let used =
        "`${same({ x: 0.0, y: 0.0 })} ${same({ x: 1.0, y: 0.0 })} ${given().x} ${home(HOME)}`";
    meets(declared, used, "true false 0 true");
}

/// C code that is given the address of a C struct may change it where it lies.
#[test]
fn a_c_struct_whose_place_is_used_is_read_with_the_lock() {
    let declared = "declare c struct P {\n  x: i32;\n  y: i32;\n}\nconst P0: P = { x: 1, y: 2 };\n\
                    function same(p: P): boolean {\n  return p === P0;\n}\n\
                    const given = (): P => P0;";
    let source = MEET.replace("10_000", "300");
    let used = "given().y + (same(given()) ? 1 : 0)";
    let source = source.replace("DECLARED", declared).replace("USE", used);
    assert_eq!(said(&source, &[]), "alone 3 met 3");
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

/// Each of these keeps something a call changes: the lock lets one task in at a time. Two tasks that could
/// be in one at once would both say `met`.
#[test]
fn a_function_with_something_that_changes_is_read_with_the_lock() {
    let each = [
        ("let n = 0; return () => ++n;", "a variable"),
        ("return () => ++from;", "a parameter"),
        ("let n: number | null = null; return () => (n = (n ?? 0) + 1);", "one that may be null"),
        ("let on = false; let n = 0; return () => { on = !on; return on ? 1 : n; };", "a boolean"),
        ("let n = 0; const step = (by: number): number => (n += by); return () => step(1);", "by a closure it has"),
        ("let n = 0; return () => { const up = () => { n++; }; up(); return n; };", "by a closure it makes"),
        ("let n = 0; return () => { [n] = [n + 1]; return n; };", "by taking a list apart"),
        ("let n = 0; return () => { for (n of [1, 2]) {} return n; };", "by a loop"),
        ("let n = 0; return () => { n ||= 3; return n; };", "if it is zero"),
        ("let f = (): number => 1; return () => { const g = f; f = () => 2; return g(); };", "a function"),
        ("let last = ``; return () => { last += `and more to be on the heap`; return last.length; };", "a text"),
        ("const o = { n: 0 }; return () => ++o.n;", "an object"),
        ("const o = { a: { n: 0 }, b: 1 }; return () => ++o.a.n;", "an object in one"),
        ("const o: [number, number] = [0, 1]; return () => ++o[0];", "a tuple"),
        ("const o = { n: 0, up() { return ++this.n; } }; return () => o.up();", "an object by its method"),
        ("const all: number[] = []; return () => all.push(1);", "a list"),
        ("const all = new Map<number, number>(); return () => all.set(1, 2).size;", "a map"),
    ];
    let alone = |declared: &str, used: &str, what: &str| {
        let source = MEET
            .replace("DECLARED", declared)
            .replace("USE", used)
            .replace("10_000", "300");
        let out = said(&source, &[]);
        assert!(out.contains("alone"), "{what}: {out}");
    };
    for (body, what) in each {
        let make = format!("const make = (from: number): (() => number) => {{ {body} }};\n");
        alone(&format!("{make}const f = make(0);"), "f()", what);
    }
    let counter = "const counter = (): (() => number) => { let n = 0; return () => ++n; };\n\
                   const wrap = (g: () => number): (() => number) => () => g();\n";
    alone(
        &format!("{counter}const f = wrap(counter());"),
        "f()",
        "behind another",
    );
    alone(
        &format!("{counter}const t = {{ f: counter(), k: 1 }};"),
        "t.f()",
        "in a table",
    );
}

/// The changes two tasks make at once are all kept.
#[test]
fn no_change_of_a_function_s_own_variable_is_lost() {
    let source = "const counter = (): (() => number) => {\n  let n = 0;\n  return () => ++n;\n};\n\
                  const texts = (): ((s: string) => number) => {\n  let last = \"\";\n  return (s) => {\n    \
                  last = s + last.slice(0, 40) + \"-and-more-to-be-on-the-heap\";\n    \
                  return last.length;\n  };\n};\nconst count = counter();\nconst text = texts();\n\
                  async function counts() {\n  for (let i = 0; i < 1000; i++) {\n    \
                  for (let k = 0; k < 100; k++) {\n      count();\n    }\n    await null;\n  }\n}\n\
                  async function keeps(w: number) {\n  for (let i = 0; i < 300; i++) {\n    \
                  for (let k = 0; k < 100; k++) {\n      text(`a text of task ${w}, number ${k}`);\n    }\n    \
                  await null;\n  }\n}\n\
                  async function main() {\n  \
                  await Promise.all([spawn(counts(), { worker: 0 }), spawn(counts(), { worker: 1 })]);\n  \
                  await Promise.all([spawn(keeps(1), { worker: 0 }), spawn(keeps(2), { worker: 1 })]);\n  \
                  console.log(count(), text(\"\"));\n}\nmain();\n";
    assert_eq!(said(source, &[]), "200001 67");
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
