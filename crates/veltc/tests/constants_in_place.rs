//! Module constants that the program only uses in place are read without the module lock (velt_vir
//! `module_state/used_in_place.rs`): tasks that read them run beside each other, and no count of them is
//! touched. Any other use keeps the lock.

mod no_window;
mod test_dir;

/// Two tasks on two workers that each read a constant (`USE`) and then wait, within one poll, for the
/// other to have done so: behind the module lock, which a task holds to the end of its poll, neither
/// would see the other. They give up after `WAIT` milliseconds.
const MEET: &str = "DECLARED
const here = new Atomic<i32>(0);

async function meet(): Promise<string> {
  const v = USE;
  here.add(1);
  const end = performance.now() + WAIT;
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

/// What the program `source` prints, built with `args` and run with `env`, and what it reports.
fn said(source: &str, args: &[&str], env: &[(&str, &str)]) -> (String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), source).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main"])
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let out = crate::no_window::command(dir.path().join("main"))
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    (text(&out.stdout), text(&out.stderr))
}

/// What the two tasks of [`MEET`] say.
fn meet(declared: &str, used: &str, wait: &str, args: &[&str]) -> String {
    let source = MEET
        .replace("DECLARED", declared)
        .replace("USE", used)
        .replace("WAIT", wait);
    said(&source, args, &[("VELT_THREADS", "2")]).0
}

/// The constants, and each way to use one in place with what it gives.
const DECLARED: &str = "const WORDS = [\"one\", \"two\", \"three\"];
const MENU: readonly [string, string][] = [[\"/\", \"Home\"], [\"/help\", \"Help\"]];
const ROWS = [{ id: 1, name: \"lamp\" }, { id: 2, name: \"chair\" }];
const DEEP = [[\"a\", \"b\"], [\"c\"]];
const MADE = Array.from({ length: 3 }, (_, i) => ({ id: i, name: `row ${i}` }));
const PLAIN = /^[a-z]+$/;
const DATE = /^(?<year>\\d{4})-(\\d\\d)$/i;
function total(words: readonly string[]): number {
  let n = 0;
  for (const w of words) {
    n += w.length;
  }
  return n;
}
function twice(words: readonly string[]): number {
  return total(words) + total(words);
}
function each(): string {
  let s = \"\";
  for (const [to, text] of MENU) {
    s += `${to}=${text};`;
  }
  for (const row of ROWS) {
    s += row.name;
  }
  for (const list of DEEP) {
    for (const x of list) {
      s += x + \"!\";
    }
  }
  return s;
}
// A row is a value of its own where it goes.
function row(id: number): { id: number; name: string } | undefined {
  return ROWS.find((r) => r.id === id);
}";

const IN_PLACE: [(&str, &str); 16] = [
    ("WORDS[1]", "two"),
    ("WORDS.length", "3"),
    ("WORDS.includes(\"two\")", "true"),
    ("WORDS.indexOf(\"three\")", "2"),
    ("WORDS.join(\"-\")", "one-two-three"),
    ("WORDS.map((w) => w.length).join()", "3,3,5"),
    ("WORDS.some((w) => w === \"two\")", "true"),
    ("twice(WORDS)", "22"),
    ("MENU[1][1] + MENU.length", "Help2"),
    (
        "MENU.map(([to, text]) => to + text).join()",
        "/Home,/helpHelp",
    ),
    ("each()", "/=Home;/help=Help;lampchaira!b!c!"),
    ("row(2)!.name + (row(3) === undefined)", "chairtrue"),
    (
        "MADE.filter((m) => m.id > 0).map((m) => m.name).join()",
        "row 1,row 2",
    ),
    ("PLAIN.test(\"abc\")", "true"),
    ("DATE.exec(\"2027-01\")!.groups!.year", "2027"),
    ("DATE.exec(\"2027-01\")![2]", "01"),
];

#[test]
fn tasks_that_use_a_constant_in_place_run_beside_each_other() {
    // In one program: one for each would take minutes.
    let used: Vec<String> = IN_PLACE.iter().map(|u| format!("${{{}}}", u.0)).collect();
    let used = format!("`{}`", used.join(" | "));
    let given: Vec<&str> = IN_PLACE.iter().map(|u| u.1).collect();
    let given = given.join(" | ");
    for args in [&[][..], &["--release"]] {
        let out = meet(DECLARED, &used, "10_000", args);
        assert_eq!(out, format!("met {given} met {given}"), "{args:?}");
    }
}

/// Each of these changes the constant, hands it on or may have been given it by somebody: behind the
/// lock one task is in at a time.
#[test]
fn a_constant_used_any_other_way_is_read_with_the_lock() {
    let words = "const W = [\"one\", \"two\"];\n";
    let list = "class Keeps {\n  list: string[] = [];\n}\n";
    let pairs = "const P: [string, number][] = [[\"a\", 1], [\"b\", 2]];\nlet last: [string, number] = P[0];\n";
    let each = [
        ("written by a method", format!("{words}function more() {{ W.push(\"x\"); }}"), "more()", "W[0]"),
        ("written by an index", format!("{words}function more() {{ W[0] = \"x\"; }}"), "more()", "W[1]"),
        ("sorted", words.to_string(), "", "W.sort()[0]"),
        ("given another length", format!("{words}function none() {{ W.length = 0; }}"), "none()", "W[1]"),
        ("returned", format!("{words}function all(): string[] {{ return W; }}"), "", "all()[0]"),
        ("in a variable", format!("{words}function all(): number {{ const w = W; w.push(\"x\"); return w.length; }}"), "all()", "W[1]"),
        ("in a field", format!("{words}{list}const k = new Keeps();\nfunction keep() {{ k.list = W; }}"), "keep()", "W[1]"),
        ("in another list", format!("{words}const both = [W, W];"), "", "both[1][0]"),
        ("held as any", format!("{words}const a: any = W;"), "", "a[0]"),
        ("given to a function value", format!("{words}const f: ((w: string[]) => number)[] = [(w) => w.push(\"x\")];"), "f[0](W)", "W[1]"),
        ("given to a function that keeps it", format!("{words}{list}const k = new Keeps();\nfunction keep(w: string[]) {{ k.list = w; }}"), "keep(W)", "W[1]"),
        ("given to one that writes it", format!("{words}function put(w: string[]) {{ w.push(\"x\"); }}"), "put(W)", "W[1]"),
        ("given to an async function", format!("{words}async function wait(w: string[]): Promise<number> {{ await null; return w.length; }}"), "void wait(W)", "W[1]"),
        ("a pair of it kept", format!("{pairs}function keep(i: number) {{ last = P[i]; last[1]++; }}"), "keep(1)", "P[1][0]"),
        ("a pair of it written", format!("{pairs}function up() {{ for (const p of P) {{ p[1]++; }} }}"), "up()", "P[1][0]"),
        ("a pair given by find", "const P: [string, number][] = [[\"a\", 1], [\"b\", 2]];\nfunction up() { const p = P.find((p) => p[1] === 1)!; p[1]++; }".to_string(), "up()", "P[1][0]"),
        ("made of another list", "const A = [[\"a\"], [\"b\"]];\nconst B = A.slice(0);\nfunction up() { A[0].push(\"x\"); }".to_string(), "up()", "B[1][0]"),
        ("made by a function that keeps it", format!("{list}const k = new Keeps();\nfunction make(): string[] {{ const w = [\"one\"]; k.list = w; return w; }}\nconst W = make();"), "", "W[0]"),
        ("a search that moves", "const R = /a/g;".to_string(), "", "R.test(\"xa\")"),
        ("a search from where it is", "const R = /a/y;".to_string(), "", "R.test(\"ax\")"),
        ("given another lastIndex", "const R = /a/;\nfunction up() { R.lastIndex = 3; }".to_string(), "up()", "R.test(\"xa\")"),
        ("given another lastIndex as any value", "const R = /a/;\nfunction up(x: unknown) { R.lastIndex = x; }".to_string(), "up(\"3\")", "R.test(\"xa\")"),
        ("flags made somewhere", "const flag = [\"g\"].join();\nconst R = new RegExp(\"a\", flag);".to_string(), "", "R.test(\"xa\")"),
        ("a RegExp handed on", "const R = /a/;\nconst all: RegExp[] = [R];".to_string(), "", "all[0].test(\"xa\")"),
    ];
    for (what, declared, act, used) in each {
        // The act is code of the program that never runs.
        let declared = format!("{declared}\nfunction act() {{\n  {act};\n}}\n");
        let used = format!("(performance.now() < 0 && act() === undefined ? \"\" : `${{{used}}}`)");
        let out = meet(&declared, &used, "300", &[]);
        assert!(out.contains("alone"), "{what}: {out}");
    }
}

/// Eight tasks on four workers use everything above at once: a count that two of them changed would
/// free a list one of them reads, or never free one.
#[test]
fn nothing_of_a_constant_used_in_place_is_counted() {
    let used: Vec<String> = (IN_PLACE.iter())
        .map(|(u, _)| format!("    n += `${{{u}}}`.length;\n"))
        .collect();
    let source = format!(
        "{DECLARED}\nasync function work(): Promise<number> {{\n  let n = 0;\n  \
         for (let i = 0; i < ROUNDS; i++) {{\n{}    if (i % 50 === 0) {{\n      await null;\n    }}\n  \
         }}\n  return n;\n}}\nasync function main() {{\n  const all: Promise<number>[] = [];\n  \
         for (let t = 0; t < 8; t++) {{\n    all.push(spawn(work(), {{ worker: t % 4 }}));\n  }}\n  \
         console.log(new Set(await Promise.all(all)).size);\n}}\nmain();\n",
        used.concat()
    );
    let checked = [("VELT_THREADS", "4"), ("VELT_DEBUG_ALLOC", "1")];
    let (out, told) = said(&source.replace("ROUNDS", "1000"), &[], &checked);
    assert_eq!(out, "1", "{told}");
    assert!(!told.contains("debug-alloc:"), "{told}");
    let counted = [("VELT_THREADS", "4"), ("VELT_RC_STATS", "1")];
    let (out, told) = said(&source.replace("ROUNDS", "200"), &[], &counted);
    assert_eq!(out, "1", "{told}");
    let blocks = (told.split_whitespace()).find_map(|w| w.strip_prefix("blocks="));
    let (made, freed) = blocks.and_then(|b| b.split_once('/')).expect("made/freed");
    assert_eq!(made, freed, "{told}");
}
