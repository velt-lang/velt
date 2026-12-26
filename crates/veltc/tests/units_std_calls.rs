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

/// One the program calls so itself is refused both ways: Node passes it the literal.
#[test]
fn a_method_the_program_calls_is_still_refused() {
    let src = JOBS.replace("$CALL", "\n  await job.run();");
    let whole = run(&src, "off");
    assert!(
        whole.2.contains("a method named `run` may use `this`"),
        "{}",
        whole.2
    );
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
    let whole = run(&src, "off");
    let refused = whole.2.matches("error: the value of property").count();
    assert!(refused < names.len() / 2, "{}", whole.2);
    assert_eq!(run(&src, "2"), whole);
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
