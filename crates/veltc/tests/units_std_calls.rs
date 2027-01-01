//! What std's own code does is the program's only where the program has that code. std's unit is
//! made of all of std, so a check that asks "does the program do this?" may not take std's answer
//! for it (`VELT_UNITS=2`): a program was refused for a call somewhere in std.

mod no_window;
mod test_dir;

/// `velt run` of `src`: its exit status, what it printed, and the errors.
fn run(src: &str, units: &str) -> (Option<i32>, String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", units)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER")
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace('\r', "");
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

/// A list of functions in object literals, read by a key, beside a class whose method of that name
/// uses `this`. std calls a `run` of its own as a method (an HTTP connection's), the program none
/// of a literal's.
const JOBS: &str = r#"class Counter {
  count = 0;
  run(): Promise<void> {
    this.count += 1;
    return Promise.resolve();
  }
}

type Job = { name: string; run: () => Promise<void> };
const jobs: Job[] = [];

function add(name: string, run: () => Promise<void>): void {
  jobs.push({ name, run });
}

add("a", async () => {
  console.log("ran");
});
const counter = new Counter();
await counter.run();
const key: "run" | "name" = "run";
for (const job of jobs) {
  const run = job[key];
  console.log(typeof run);$CALL
}
console.log(counter.count, jobs.length);
"#;

#[test]
fn a_method_std_calls_is_none_the_program_calls() {
    let src = JOBS.replace("$CALL", "");
    let whole = run(&src, "off");
    assert_eq!(whole.1, "function\n1 1\n", "{}", whole.2);
    assert_eq!(run(&src, "2"), whole);
}

/// One the program calls so itself is refused both ways where the class's method may be the function: a key
/// that isn't written reads a member of an `any` that holds a `Counter`. Node passes it the literal.
#[test]
fn a_method_the_program_calls_is_still_refused() {
    let read = "const counter = new Counter();
const held: any = counter;
const part: string = \"count\";
console.log(held[part]);";
    let src = JOBS.replace("const counter = new Counter();", read);
    assert_eq!(
        run(&src.replace("$CALL", ""), "off").1,
        "0\nfunction\n1 1\n"
    );
    let src = src.replace("$CALL", "\n  await job.run();");
    let whole = run(&src, "off");
    assert!(
        whole.2.contains("a method named `run` may use `this`"),
        "{}",
        whole.2
    );
    assert_eq!(run(&src, "2"), whole);
}

/// The same call without that read: the key is read of the literals alone, whose functions are none of the
/// class's (#8408).
#[test]
fn a_method_nothing_takes_as_a_value_refuses_no_call() {
    let src = JOBS.replace("$CALL", "\n  await job.run();");
    let whole = run(&src, "off");
    assert_eq!(whole.1, "function\nran\n1 1\n", "{}", whole.2);
    assert_eq!(run(&src, "2"), whole);
}

/// The same of many names std calls as methods: the program calls none of them on a literal. Those
/// that std's code the program has calls (`set`) are refused both ways, and no other.
#[test]
fn of_the_names_std_calls_the_same_are_refused() {
    let names = [
        "add", "clear", "close", "delete", "entries", "fill", "forEach", "get", "has", "header",
        "next", "open", "read", "run", "set", "write",
    ];
    let mut src = String::from(
        "interface G { n: number; hit(): number }\n\
         const g: G = { n: 5, hit(): number { return this.n; } };\n\
         const seven = (): number => 7;\n\
         const given = seven;\n",
    );
    for (i, name) in names.iter().enumerate() {
        src += &format!(
            "type P{i} = {{ {name}: () => number }};\n\
             const p{i}: P{i} = {{ {name}: given }};\n\
             const {{ {name}: f{i} }} = p{i};\n\
             console.log(f{i}());\n"
        );
    }
    src += "const { hit } = g;\nconsole.log(g.hit(), typeof hit);\n";
    // A program with an error in it has the class `Error`, whose `cause` it doesn't name.
    let throws = "try {\n  throw new Error(\"x\");\n} catch (e) {\n  console.log(\"caught\");\n}\n";
    for src in [src.clone(), src + throws] {
        let whole = run(&src, "off");
        let refused = whole.2.matches("error: the value of property").count();
        assert!(refused < names.len() / 2, "{}", whole.2);
        assert_eq!(run(&src, "2"), whole);
    }
}

/// The `cause` of an error in programs that don't name it: one std gives (`e as Mine` that fails), one
/// of options that came as text, and an `AbortError`, whose class has a `cause` of its own. The code the
/// walk by units leaves out is not needed for any.
#[test]
fn a_cause_the_program_does_not_name_is_there() {
    let given = r#"class Mine extends Error { extra = 1; }
class Other extends Error {}
function pick(n: number): Error { return n > 0 ? new Mine("m") : new Other("o"); }
const key = "ca" + "use";
try {
  const m = pick(0) as Mine;
  console.log(m.extra);
} catch (e) {
  console.log(e);
  const a: any = e;
  console.log(a[key]);
}
"#;
    let options = r#"const options = JSON.parse('{"ca' + 'use":{"code":7}}') as ErrorOptions;
const e = new Error("x", options);
console.log(e);
const a: any = e;
console.log(a["ca" + "use"]);
"#;
    let abort = r#"const c = new AbortController();
c.abort();
console.log(c.signal.reason, c.signal.aborted);
const d = new AbortController();
d.abort("mine");
console.log(d.signal.reason);
try { c.signal.throwIfAborted(); } catch (e) { console.log(e.name, e.message); }
const a: any = c.signal.reason;
console.log(a["ca" + "use"]);
"#;
    for (src, prints) in [
        (given, "Other [Error]: o\n"),
        (options, "Error: x\n{ code: 7 }\n"),
        (abort, "AbortError This operation was aborted\nundefined\n"),
    ] {
        let whole = run(src, "off");
        assert!(whole.0 == Some(0) && whole.1.ends_with(prints), "{whole:?}");
        assert_eq!(run(src, "2"), whole);
    }
}

/// A type is named as the program writes it: no body of std's makes an `unknown` one with `any`, which
/// every program would have by units then, with a walk more over all its types.
#[test]
fn an_unknown_is_named_as_it_is_written() {
    let src = r#"const made = new Proxy({}, {});
function disposer<T>(x: T) { return (x as { dispose?: unknown } | null)?.dispose; }
console.log(disposer(null));
console.log(disposer(5));
"#;
    let whole = run(src, "off");
    assert!(whole.2.contains("{ dispose?: unknown }"), "{whole:?}");
    assert_eq!(run(src, "2"), whole);
}

/// Options given on through an `any`, in a program whose types have optional fields only: any object
/// std converts to an `any` would do for one, so the casts seemed to make views, and the program
/// was refused for a spread that only then reads a possible proxy.
const OPTIONS: &str = r#"interface Options {
  vertex?: string;
  name?: string;
  format?: number;
}
type Given = Omit<Options, "vertex">;

class Pixels<F> {
  #options: Options;

  constructor(code: F, options: Given) {
    const given: any = options;
    const o = given as Given;
    this.#options = { ...o, vertex: "corners" };
  }

  shown(): string {
    return `${this.#options.vertex} ${this.#options.name} ${this.#options.format}`;
  }
}

function plain(options: Options = {}): Options {
  return { vertex: "plain", format: 1, ...options };
}

const how = { format: 2, name: "tinted" };
console.log(new Pixels(1, how).shown());
console.log(plain({ name: "own" }).vertex);
"#;

#[test]
fn an_object_std_converts_to_any_is_none_the_program_converts() {
    let whole = run(OPTIONS, "off");
    assert_eq!(whole.1, "corners tinted 2\nplain\n", "{}", whole.2);
    assert_eq!(run(OPTIONS, "2"), whole);
}

/// The other way round: an object that only std's code converts to an `any`, which the program has
/// through a map, an error's cause, a rejection, a task's store, a replacer or a callback. A cast of
/// it is a view: a write through that is one to the object itself.
const THROUGH_STD: &str = r#"import { AsyncLocalStorage } from "velt/async_context";

interface Options {
  name?: string;
  format?: number;
  extra?: string;
}

function rename(v: unknown, to: string): void {
  const o = v as Options;
  o.name = to;
}

const how = { format: 2, name: "own" };
const held = new Map<string, unknown>([["how", how]]);
rename(held.get("how"), "map");
console.log(how.name);

rename(new Error("e", { cause: how }).cause, "cause");
console.log(how.name);

await Promise.reject(how).catch((reason: unknown) => rename(reason, "reason"));
console.log(how.name);

const store = new AsyncLocalStorage<unknown>();
store.run(how, () => rename(store.getStore(), "store"));
console.log(how.name);

rename(Object.values({ how })[0], "values");
console.log(how.name);

JSON.stringify(how, (key: string, value: unknown) => {
  if (key === "") {
    rename(value, "replacer");
  }
  return value;
});
console.log(how.name);

const same: any = (x: any) => x;
[0].forEach(() => rename(same(how), "callback"));
console.log(how.name);
"#;

#[test]
fn an_object_the_program_converts_through_std_is_its_own() {
    let whole = run(THROUGH_STD, "off");
    let want = "map\ncause\nreason\nstore\nvalues\nreplacer\ncallback\n";
    assert_eq!(whole.1, want, "{}", whole.2);
    assert_eq!(run(THROUGH_STD, "2"), whole);
}

/// An object of a type that only std's code converts to an `any` (a performance entry's
/// `toJSON()`), which the program calls from a callback: a cast of it is a view, too.
const MADE_BY_STD: &str = r#"interface Entry {
  name?: string;
  entryType?: string;
  extra?: string;
}

const later: (() => unknown)[] = [];
later.push(() => performance.mark("start").toJSON());
for (const make of later) {
  const entry = make();
  const seen = entry as Entry;
  seen.name = "renamed";
  console.log((entry as Entry).name, seen.entryType);
}
"#;

#[test]
fn an_object_std_s_reached_code_converts_is_a_source_of_views() {
    let whole = run(MADE_BY_STD, "off");
    assert_eq!(whole.1, "renamed mark\n", "{}", whole.2);
    assert_eq!(run(MADE_BY_STD, "2"), whole);
}

/// The code of the program `src` (`velt build --emit vir`), by units or whole.
fn code(src: &str, units: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .env("VELT_UNITS", units)
        .env_remove("VELT_UNITS_DISK")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{units}: {said}");
    String::from_utf8_lossy(&out.stdout).replace('\r', "")
}

/// The lines of the function of `code` whose symbol is `symbol`.
fn function<'a>(code: &'a str, symbol: &str) -> Vec<&'a str> {
    let named = format!(" {symbol}(");
    let of = |l: &&str| !(l.starts_with("fn#") && l.contains(&named) && l.ends_with('{'));
    let lines: Vec<&str> = (code.lines().skip_while(of))
        .take_while(|l| *l != "}")
        .collect();
    assert!(lines.len() > 3, "no function `{symbol}`");
    lines
}

/// Casts of an `any` to an object type and to a promise. std's own types made the first a view, whose
/// code writes through `any`.
const CASTS: &str = r#"interface Item {
  n: number;
}
const api: any = {
  find: (k: string) => ({ n: k.length }),
  load: async (x: number) => x * 10,
};
function found(cache: Map<string, Item>, k: string): number {
  let it = cache.get(k);
  if (!it) {
    it = api.find(k) as Item;
    cache.set(k, it);
  }
  it.n++;
  return cache.get(k)!.n;
}
async function main(): Promise<void> {
  console.log(found(new Map<string, Item>(), "four"), await (api.load(2) as Promise<number>));
  $WRITE
}
await main();
"#;

/// Has the program code that writes a property through `any` (the write entries of its types' tables)?
fn writes_through_any(code: &str) -> bool {
    assert!(code.contains(" velt_main("), "a program's code");
    code.lines()
        .any(|l| l.starts_with("fn#") && l.contains(" _Ganyset_"))
}

/// The arguments `velt_main` gives the executor: the root task and its state, nothing that says where
/// the program's tasks run.
fn block_on_args(code: &str) -> usize {
    let main = function(code, "velt_main").join("\n");
    let (_, call) = main
        .split_once("schedBlockOn(")
        .expect("a program of tasks");
    call.split_once(')').unwrap().0.split(", ").count()
}

/// No write through `any` keeps a program's tasks on one worker, neither its own nor one of std's
/// (`tests/std_scheduler_any.rs` runs them on several).
#[test]
fn a_write_through_any_leaves_the_program_its_workers() {
    for write in ["", "api.find.used = true;"] {
        let src = CASTS.replace("$WRITE", write);
        for units in ["off", "2"] {
            assert_eq!(block_on_args(&code(&src, units)), 2, "{units}: {write}");
        }
    }
}

/// Types have the code of a write through `any`, and functions room for properties, only where the
/// program may make such a write: one of std's own that the program doesn't have gave it both.
#[test]
fn a_write_of_std_is_none_the_program_makes_through_any() {
    let src = CASTS.replace("$WRITE", "");
    for units in ["off", "2"] {
        assert!(!writes_through_any(&code(&src, units)), "{units}");
    }
    let src = CASTS.replace("$WRITE", "api.find.used = true;");
    for units in ["off", "2"] {
        assert!(writes_through_any(&code(&src, units)), "{units}");
    }
}

/// A list of functions, each called with the object that holds the list.
const LISTENERS: &str = r#"class Emitter {
  ls: ((e: Emitter) => number)[] = [];
  fire(): number {
    let sum = 0;
    for (let i = 0; i < this.ls.length; i++) {
      sum += this.ls[i](this);
    }
    return sum;
  }
}
const e = new Emitter();
for (let i = 0; i < 3; i++) {
  e.ls.push((x) => $BODY);
}
console.log(e.fire(), e.ls.length);
"#;

/// A function is held while it runs only where some function of the program writes such a list: one
/// of std's that the program doesn't have made every such call count.
#[test]
fn a_list_std_writes_is_none_the_program_s_listeners_write() {
    let lines = |src: &str, units| function(&code(src, units), "_V7EmitterM4fire").len();
    let kept = LISTENERS.replace("$BODY", "x.ls.length + i");
    let whole = lines(&kept, "off");
    assert_eq!(lines(&kept, "2"), whole);
    // One that replaces itself in the list runs to its end, both ways.
    let body = "{ x.ls[i] = () => 7; return x.ls.length + i; }";
    let writes = LISTENERS.replace("$BODY", body);
    assert!(lines(&writes, "off") > whole);
    assert!(lines(&writes, "2") > whole);
    let ran = run(&writes, "off");
    assert_eq!(ran.1, "12 3\n", "{}", ran.2);
    assert_eq!(run(&writes, "2"), ran);
}
