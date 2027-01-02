//! Module constants that hold a function, or a value whose counts are atomic, are read without the
//! module lock (velt_vir `module_state/fixed.rs`, `lasting.rs`): tasks that read them run beside each
//! other.

mod no_window;
#[path = "module_fn_constants/objects.rs"]
mod objects;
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

/// An `Injectable` as a framework has it: a text and a function or nothing, set in the constructor.
const INJECTABLE: &str = "class Injectable<T> {
  readonly name: string;
  readonly make: (() => T) | null;
  constructor(name: string, make: (() => T) | null) {
    this.name = name;
    this.make = make;
  }
}
";

/// A family of classes as a router has them: an abstract base and two classes that extend it.
const ROUTES: &str = "abstract class Route {
  readonly path: string;
  constructor(path: string) {
    this.path = path;
  }
  abstract to(): string;
}
class Fixed extends Route {
  to(): string {
    return this.path;
  }
}
class With extends Route {
  readonly id: number;
  constructor(path: string, id: number) {
    super(path);
    this.id = id;
  }
  to(): string {
    return `${this.path}/${this.id}`;
  }
}
const home = new Fixed(\"/home\");
const book = new With(\"/books\", 7);
";

/// Objects of a class whose fields never change last when a constant holds them (velt_vir `module_state/lasting_class.rs`):
/// a constant of one is read without the lock, whatever is done with the object.
#[test]
fn tasks_that_read_an_object_that_never_changes_run_beside_each_other() {
    let key = "class Key {}\nconst KEY = new Key();\n\
               function same(k: any): number {\n  return k === KEY ? 1 : 0;\n}";
    meets(key, "same(KEY)", "1");
    let held = "const router = new Injectable<number>(\"router\", () => 7);\n\
                const none = new Injectable<string>(\"none\", null);\n\
                const held = (i: Injectable<number>): Injectable<number> => i;";
    meets(
        &format!("{INJECTABLE}{held}"),
        "held(router).make!() + [router, router][1].name.length + (none.make === null ? 1 : 0)",
        "14",
    );
    let hidden = "class Named {\n  readonly #id: number;\n  constructor(id: number) {\n    this.#id = id;\n  }\n  \
                  id(): number {\n    return this.#id;\n  }\n}\nconst named = new Named(3);\n\
                  const ids = new Map<Named, number>();";
    meets(
        hidden,
        "new Map<Named, number>([[named, 4]]).get(named)! + named.id()",
        "7",
    );
    // A function a call made, with what it captured: it lasts (lasting.rs).
    let made = "const by = (n: number) => (): number => n;\n\
                const made = new Injectable<number>(\"made\", by(5));";
    meets(&format!("{INJECTABLE}{made}"), "made.make!()", "5");
    // One of them in another.
    let inside = "class Pair {\n  readonly first: Injectable<number>;\n  readonly n: number;\n  \
                  constructor(first: Injectable<number>, n: number) {\n    this.first = first;\n    this.n = n;\n  }\n}\n\
                  const one = new Injectable<number>(\"one\", null);\nconst pair = new Pair(one, 2);";
    meets(
        &format!("{INJECTABLE}{inside}"),
        "pair.first.name.length + pair.n",
        "5",
    );
    // A family: each class of it, and one held as its base.
    let all = "const first: Route = book;\n\
               const told = (rs: Route[]): string => rs.map((r) => r.to()).join(\" \");";
    meets(
        &format!("{ROUTES}{all}"),
        "told([home, book, first]) + (first === book)",
        "/home /books/7 /books/7true",
    );
}

/// What the rule can't see, or what may change, keeps the plain count and the lock: two tasks that could be
/// in one at once would both say `met`.
#[test]
fn an_object_that_may_change_is_read_with_the_lock() {
    let each = [
        ("class C {\n  n: number = 0;\n}\nconst c = new C();\nfunction bump(x: C): number {\n  return ++x.n;\n}", "bump(c)", "a field that is assigned"),
        ("class C {\n  readonly all: number[] = [1];\n}\nconst c = new C();\nfunction add(x: C): number {\n  return x.all.push(1) > 0 ? 1 : 0;\n}", "add(c)", "a list some code pushes to"),
        ("class G<T> {\n  readonly v: T;\n  constructor(v: T) {\n    this.v = v;\n  }\n}\nclass M {\n  n = 1;\n}\nconst g = new G<M>(new M());\nfunction bump(m: M): number {\n  return ++m.n;\n}", "bump(g.v)", "a field of a type parameter that is an object that changes"),
        ("class C {\n  readonly what: any;\n  constructor(what: any) {\n    this.what = what;\n  }\n}\nconst c = new C(1);", "c.what === 1 ? 1 : 0", "an any"),
        ("class C {\n  readonly n: number = 1;\n  [Symbol.dispose](): void {}\n}\nconst c = new C();", "c.n", "a dispose"),
        ("class B {\n  readonly a: A;\n  constructor(a: A) {\n    this.a = a;\n  }\n}\nclass A {\n  readonly b: B;\n  readonly n: number = 1;\n  constructor() {\n    this.b = new B(this);\n  }\n}\nconst a = new A();", "a.b.a.n", "a ring its constructor closes"),
        ("class C {\n  readonly f: () => C | null;\n  constructor(f: () => C | null) {\n    this.f = f;\n  }\n}\nfunction ring(): C {\n  let x: C | null = null;\n  const c = new C(() => x);\n  x = c;\n  return c;\n}\nconst c = ring();", "c.f() === c ? 1 : 0", "a ring through a function"),
        ("class N {\n  readonly f: () => number;\n  readonly next: N | null;\n  constructor(f: () => number, next: N | null) {\n    this.f = f;\n    this.next = next;\n  }\n}\nconst count = (): (() => number) => {\n  let n = 0;\n  return () => ++n;\n};\nconst c = new N(() => 1, new N(count(), null));", "c.next!.f()", "a chain with a function that changes what it captured"),
        ("class C {\n  readonly o: { n: number };\n  constructor(n: number) {\n    this.o = { n };\n  }\n}\nconst c = new C(1);\nfunction bump(x: C): number {\n  return ++x.o.n;\n}", "bump(c)", "an object type"),
        ("class F {\n  readonly f: () => number;\n  constructor(f: () => number) {\n    this.f = f;\n  }\n}\nconst count = (): (() => number) => {\n  let n = 0;\n  return () => ++n;\n};\nconst c = new F(count());", "c.f()", "a function that changes what it captured"),
    ];
    for (declared, used, what) in each {
        let source = MEET
            .replace("DECLARED", declared)
            .replace("USE", used)
            .replace("10_000", "300");
        let out = said(&source, &[]);
        assert!(out.contains("alone"), "{what}: {out}");
    }
}

/// Eight tasks on four workers take and give back references to the same objects: boxed into an `any`, compared,
/// kept in lists and as keys of a map. Every count of theirs is atomic: a plain one among them loses updates,
/// and the checking allocator sees the object freed while the constant still holds it.
const COUNTED: &str = "class Key {}
class Offer {
  readonly what: any;
  readonly value: number;
  readonly outer: Offer | null;
  constructor(what: any, value: number, outer: Offer | null) {
    this.what = what;
    this.value = value;
    this.outer = outer;
  }
  static find(from: Offer | null, what: any): Offer | null {
    for (let o = from; o !== null; o = o.outer) {
      if (o.what === what) {
        return o;
      }
    }
    return null;
  }
}
const KEY = new Key();
const router = new Injectable<number>(\"router\", () => 7);
const holder = new Injectable<string>(\"holder\", null);

function keep<T>(x: T): T {
  return x;
}

async function work(k: number): Promise<number> {
  let s = 0;
  for (let i = 0; i < ROUNDS; i++) {
    let offers: Offer | null = new Offer(router, i % 10, null);
    offers = new Offer(holder, 1, offers);
    offers = new Offer(KEY, 2, offers);
    const found = Offer.find(offers, router);
    const byKey = Offer.find(offers, KEY);
    const held = [router, keep(router), router];
    const keys = new Map<Injectable<string>, number>([[holder, i]]);
    const maybe: Injectable<number> | null = i % 2 === 0 ? router : null;
    s += (found === null ? 100000 : found.value) + (byKey === null ? 100000 : byKey.value);
    s += held[1].name.length + held.length + (keys.get(keep(holder)) ?? 100000) - i;
    s += (maybe ?? router).make!() + (keep(KEY) === KEY ? 0 : 100000);
    const routes: Route[] = [home, book, keep<Route>(home)];
    s += routes[1].to().length + routes[2].path.length + (routes[0] === home ? 0 : 100000);
    if (i % 64 === 0) {
      await yieldNow();
    }
  }
  return s + k;
}

async function main() {
  const tasks: Promise<number>[] = [];
  for (let w: i64 = 0; w < 8; w++) {
    tasks.push(spawn(work(w as number), { worker: w % 4 }));
  }
  console.log((await Promise.all(tasks)).join(\" \"));
}
main();
";

/// What `COUNTED` prints on four workers with the checking allocator, and what that says.
fn counted(rounds: u32, stats: bool) -> (String, String) {
    let dir = test_dir::TestDir::new();
    let source = format!("{INJECTABLE}{ROUTES}{COUNTED}").replace("ROUNDS", &rounds.to_string());
    std::fs::write(dir.path().join("main.velt"), source).unwrap();
    let mut run = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    run.args(["run", "main.velt"])
        .env("VELT_THREADS", "4")
        .env("VELT_DEBUG_ALLOC", "1")
        .current_dir(dir.path());
    if stats {
        run.env("VELT_RC_STATS", "1");
    }
    let out = run.output().unwrap();
    let told = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{told}");
    assert!(!told.contains("debug-alloc:"), "{told}");
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        told,
    )
}

#[test]
fn no_count_of_an_object_that_four_workers_hold_is_lost() {
    let each = |rounds: u32| -> String {
        let per = 31 * rounds + (0..rounds).map(|i| i % 10).sum::<u32>();
        (0..8)
            .map(|k| (per + k).to_string())
            .collect::<Vec<_>>()
            .join(" ")
    };
    for _ in 0..5 {
        assert_eq!(counted(20_000, false).0, each(20_000));
    }
    // With the leak counters on the constants are dropped at the end: every block is freed.
    let (said, told) = counted(500, true);
    assert_eq!(said, each(500));
    let blocks = (told.split_whitespace())
        .find_map(|w| w.strip_prefix("blocks="))
        .expect("the block counts");
    let (made, freed) = blocks.split_once('/').expect("made/freed");
    assert_eq!(made, freed, "{told}");
}

/// A module whose code counts objects of its class, and two programs over it: one where each task makes its
/// own object, one that holds the object in a constant.
const COUNTING_MODULE: &str = "export class Offer {
  readonly what: any;
  readonly value: number;
  readonly outer: Offer | null;
  constructor(what: any, value: number, outer: Offer | null) {
    this.what = what;
    this.value = value;
    this.outer = outer;
  }
}

export function find(from: Offer | null, what: any): Offer | null {
  for (let o = from; o !== null; o = o.outer) {
    if (o.what === what) {
      return o;
    }
  }
  return null;
}

export function held(i: Injectable<number>, n: number): number {
  const all = [i, i, i];
  const offers = new Offer(all[1], n, new Offer(i, 1, null));
  const found = find(offers, all[2]);
  return (found === null ? 100000 : found.value) + all.length + i.name.length;
}
";
const OVER_MODULE: &str = "import { held, Injectable } from \"./lib\";
CONSTANT
async function work(k: number): Promise<number> {
LOCAL  let s = 0;
  for (let i = 0; i < 20000; i++) {
    s += held(router, i % 10);
    if (i % 64 === 0) {
      await yieldNow();
    }
  }
  return s + k;
}

async function main() {
  const tasks: Promise<number>[] = [];
  for (let w: i64 = 0; w < 8; w++) {
    tasks.push(spawn(work(w as number), { worker: w % 4 }));
  }
  console.log((await Promise.all(tasks)).join(\" \"));
}
main();
";

/// What a module's code was compiled to for a program that holds no object of its class in a constant is
/// not kept for one that does, nor the other way round: an edit of the program in one folder, with one
/// cache, as a person makes it. Kept with plain counts, four workers would lose counts of the constant's
/// object, which the checking allocator sees.
#[test]
fn an_edit_that_puts_an_object_into_a_constant_compiles_its_module_anew() {
    let made = "const router = new Injectable<number>(\"router\", () => 7);\n";
    let constant = OVER_MODULE.replace("CONSTANT\n", made).replace("LOCAL", "");
    let local = (OVER_MODULE.replace("CONSTANT\n", "")).replace("LOCAL", &format!("  {made}"));
    let lib = format!("export {INJECTABLE}{COUNTING_MODULE}");
    for order in [[&local, &constant], [&constant, &local]] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("lib.velt"), &lib).unwrap();
        for source in order {
            std::fs::write(dir.path().join("main.velt"), source).unwrap();
            let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
                .args(["build", "main.velt", "-o", "main"])
                .env("VELT_HOME", dir.path().join("home"))
                .current_dir(dir.path())
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            for _ in 0..3 {
                let out = crate::no_window::command(dir.path().join("main"))
                    .env("VELT_THREADS", "4")
                    .env("VELT_DEBUG_ALLOC", "1")
                    .output()
                    .unwrap();
                let told = String::from_utf8_lossy(&out.stderr);
                assert!(
                    out.status.success() && !told.contains("debug-alloc:"),
                    "{told}"
                );
                let said = String::from_utf8_lossy(&out.stdout);
                assert!(said.starts_with("270000 270001 270002"), "{said}");
            }
        }
    }
}

/// A chain, and a table of rows with functions in them, as a router has it.
const CHAIN: &str = "class Part {
  readonly text: string;
  readonly next: Part | null;
  constructor(text: string, next: Part | null) {
    this.text = text;
    this.next = next;
  }
}
class Line {
  readonly show: (n: number) => number;
  readonly outer: Line | null;
  constructor(show: (n: number) => number, outer: Line | null) {
    this.show = show;
    this.outer = outer;
  }
}
class Row {
  readonly line: Line;
  readonly next: Row | null;
  constructor(line: Line, next: Row | null) {
    this.line = line;
    this.next = next;
  }
}
class Table {
  readonly #rows: Row | null;
  constructor(rows: Row | null) {
    this.#rows = rows;
  }
  sum(n: number): number {
    let s = 0;
    for (let r = this.#rows; r !== null; r = r.next) {
      s += r.line.show(n) + (r.line.outer === null ? 0 : r.line.outer.show(n));
    }
    return s;
  }
  first(): Line | null {
    return this.#rows === null ? null : this.#rows.line;
  }
}
const by = (k: number) => (n: number): number => n * k;
const words = new Part(\"a\", new Part(\"b\", new Part(\"c\", null)));
const shell = new Line((n) => n + 1, null);
const table = new Table(new Row(new Line(by(2), shell), new Row(new Line(by(3), shell), null)));
";

/// An object that holds the next of its class, set in the constructor, is made after it: no ring closes
/// through such fields, so the cycle collector leaves the class alone and its objects count atomically.
#[test]
fn tasks_that_read_a_chain_run_beside_each_other() {
    meets(CHAIN, "words.next!.next!.text + words.text", "ca");
    meets(CHAIN, "table.sum(2) + shell.show(0)", "17");
    meets(
        CHAIN,
        "[table.first()!, shell][0].outer === shell ? 1 : 0",
        "1",
    );
}

/// Eight tasks on four workers walk the chains, keep their nodes and call their functions, with the
/// checking allocator; with the leak counters on every node is freed at the end.
#[test]
fn no_count_of_a_chain_s_nodes_that_four_workers_hold_is_lost() {
    let work = "function keep<T>(x: T): T {
  return x;
}
async function work(k: number): Promise<number> {
  let s = 0;
  for (let i = 0; i < ROUNDS; i++) {
    const held = [keep(table.first()!), shell, keep(shell)];
    let n = 0;
    for (let p: Part | null = words; p !== null; p = p.next) {
      n += keep(p).text.length;
    }
    s += table.sum(i % 5) + held[0].show(1) + (held[0].outer === held[2] ? n : 100000);
    if (i % 64 === 0) {
      await yieldNow();
    }
  }
  return s + k;
}
async function main() {
  const tasks: Promise<number>[] = [];
  for (let w: i64 = 0; w < 8; w++) {
    tasks.push(spawn(work(w as number), { worker: w % 4 }));
  }
  console.log((await Promise.all(tasks)).join(\" \"));
}
main();
";
    let run = |rounds: u32, stats: bool| -> (String, String) {
        let dir = test_dir::TestDir::new();
        let source = format!("{CHAIN}{work}").replace("ROUNDS", &rounds.to_string());
        std::fs::write(dir.path().join("main.velt"), source).unwrap();
        let mut run = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        run.args(["run", "main.velt"])
            .env("VELT_THREADS", "4")
            .env("VELT_DEBUG_ALLOC", "1")
            .current_dir(dir.path());
        if stats {
            run.env("VELT_RC_STATS", "1");
        }
        let out = run.output().unwrap();
        let told = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(
            out.status.success() && !told.contains("debug-alloc:"),
            "{told}"
        );
        (
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
            told,
        )
    };
    // Each round: sum(n) is 7 n + 2, show(1) of the first line 2, and the three texts.
    let each = |rounds: u32| -> String {
        let per = 7 * rounds + 7 * (0..rounds).map(|i| i % 5).sum::<u32>();
        let all = (0..8).map(|k| (per + k).to_string());
        all.collect::<Vec<_>>().join(" ")
    };
    for _ in 0..3 {
        assert_eq!(run(20_000, false).0, each(20_000));
    }
    let (said, told) = run(500, true);
    assert_eq!(said, each(500));
    let blocks = (told.split_whitespace())
        .find_map(|w| w.strip_prefix("blocks="))
        .expect("the block counts");
    let (made, freed) = blocks.split_once('/').expect("made/freed");
    assert_eq!(made, freed, "{told}");
}

/// A ring that a field's first value closes (`readonly b = new B(this)`): each object in it is met once, and
/// all of it lasts.
#[test]
fn tasks_that_read_a_ring_run_beside_each_other() {
    let declared = "class B {\n  readonly a: A;\n  constructor(a: A) {\n    this.a = a;\n  }\n}\n\
                    class A {\n  readonly n: number = 1;\n  readonly b: B = new B(this);\n}\n\
                    const a = new A();";
    meets(declared, "a.b.a.n", "1");
}

/// An object of the app that changes closes a ring around itself and holds a node of a constant's chain:
/// the collector takes the ring and gives the node's reference back, on four workers at once, and the chain
/// is whole at the end.
#[test]
fn a_ring_around_a_chain_s_node_is_collected_and_the_node_stays() {
    let work = "class Holder {
  node: Part | null = null;
  me: Holder | null = null;
}
function ring(i: number): number {
  const h = new Holder();
  h.node = i % 2 === 0 ? words : words.next;
  h.me = h;
  return h.node!.text.length;
}
async function work(k: number): Promise<number> {
  let s = 0;
  for (let i = 0; i < 20000; i++) {
    s += ring(i);
    if (i % 64 === 0) {
      await yieldNow();
    }
  }
  return s + k;
}
async function main() {
  const tasks: Promise<number>[] = [];
  for (let w: i64 = 0; w < 8; w++) {
    tasks.push(spawn(work(w as number), { worker: w % 4 }));
  }
  console.log((await Promise.all(tasks)).join(\" \"));
  console.log(words.text + words.next!.text + words.next!.next!.text, table.sum(1));
}
main();
";
    for _ in 0..3 {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), format!("{CHAIN}{work}")).unwrap();
        let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "main.velt"])
            .env("VELT_THREADS", "4")
            .env("VELT_DEBUG_ALLOC", "1")
            .current_dir(dir.path())
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && !told.contains("debug-alloc:"),
            "{told}"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "20000 20001 20002 20003 20004 20005 20006 20007\nabc 9"
        );
    }
}
