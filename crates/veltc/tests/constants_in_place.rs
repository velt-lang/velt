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
        ("a list of a loop, given another", "const A = [[\"a\"], [\"b\"]];\nfunction up() { for (let r of A) { r.push(\"x\"); r = []; } }".to_string(), "up()", "A[1][0]"),
        ("a list of a pattern, given another", "const A = [[\"a\"], [\"b\"]];\nfunction up() { let [r] = A; r.push(\"x\"); r = []; }".to_string(), "up()", "A[1][0]"),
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
        // Lists of these types are written elsewhere, so none of them lasts (`boxing/lists.rs`).
        let others = "const texts: string[][] = [];\nconst pairs: [string, number][][] = [];\n\
                      const nests: string[][][] = [];\nconst regexps: RegExp[][] = [];\n\
                      function others() {\n  texts[0].push(\"\");\n  pairs[0].push([\"\", 0]);\n  \
                      nests[0].push([]);\n  regexps[0].push(/a/);\n}";
        let declared =
            format!("{declared}\n{others}\nfunction act() {{\n  {act};\n  others();\n}}\n");
        let used = format!("(performance.now() < 0 && act() === undefined ? \"\" : `${{{used}}}`)");
        let out = meet(&declared, &used, "300", &[]);
        assert!(out.contains("alone"), "{what}: {out}");
    }
}

/// Eight tasks on four workers use everything above at once: a count that two of them changed would
/// free a list one of them reads, or never free one.
#[test]
fn nothing_of_a_constant_used_in_place_is_counted() {
    uses_count_nothing(DECLARED, &IN_PLACE);
}

/// The uses `each` of the constants `declared`, by eight tasks on four workers.
fn uses_count_nothing(declared: &str, each: &[(&str, &str)]) {
    let used: Vec<String> = (each.iter())
        .map(|(u, _)| format!("    n += `${{{u}}}`.length;\n"))
        .collect();
    let source = format!(
        "{declared}\nasync function work(): Promise<number> {{\n  let n = 0;\n  \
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

/// Lists that the program hands on, which no code writes once they are made (velt_vir `boxing/lists.rs`):
/// whoever holds one holds the constant's own, and nobody counts it.
const HANDED: &str = "type Product = { id: number; name: string };
const PRODUCTS: readonly Product[] = Array.from({ length: 4 }, (_, i) => ({ id: i, name: `p${i}` }));
class Shelf {
  readonly all: readonly Product[];
  constructor(all: readonly Product[]) {
    this.all = all;
  }
}
const SHELF = new Shelf(PRODUCTS);
async function load(): Promise<readonly Product[]> {
  await null;
  return PRODUCTS;
}
function keep<T>(x: T): T {
  const held = [x];
  return held[0];
}
// Lists of the same type that are made, changed and returned.
function some(from: number): Product[] {
  const out: Product[] = [];
  for (const p of PRODUCTS) {
    if (p.id >= from) {
      out.push(p);
    }
  }
  out.sort((a, b) => b.id - a.id);
  return out;
}
// A record is made and filled in a program where others are views.
async function sends(x: any): Promise<string> {
  const head: Record<string, string> = { one: \"1\" };
  const sent = [head, x as Record<string, string>];
  await null;
  const key = [\"two\"].join();
  head[key] = \"2\";
  return sent[0][\"two\"] + sent[1][\"one\"];
}
function size(x: any): number {
  return x.length;
}";

const HANDED_ON: [(&str, &str); 11] = [
    // Their keys and values lie in lists of the same type, which are their own.
    ("new Set([PRODUCTS, PRODUCTS]).size", "1"),
    (
        "new Map(PRODUCTS.map((p) => [p.name, p])).get(\"p3\")!.id",
        "3",
    ),
    ("(await load())[2].name", "p2"),
    ("(await load()) === PRODUCTS", "true"),
    ("keep(PRODUCTS).length", "4"),
    ("SHELF.all === keep(PRODUCTS)", "true"),
    ("some(2).map((p) => p.id).join()", "3,2"),
    ("PRODUCTS.find((p) => p.id === 1)!.name", "p1"),
    (
        "JSON.stringify(PRODUCTS.slice(3))",
        "[{\"id\":3,\"name\":\"p3\"}]",
    ),
    ("JSON.stringify(PRODUCTS).length", "85"),
    ("(await sends({ one: \"3\" })) + size(PRODUCTS)", "234"),
];

#[test]
fn tasks_that_hand_on_a_list_nobody_writes_run_beside_each_other() {
    let used: Vec<String> = HANDED_ON.iter().map(|u| format!("${{{}}}", u.0)).collect();
    let used = format!("`{}`", used.join(" | "));
    let given: Vec<&str> = HANDED_ON.iter().map(|u| u.1).collect();
    let given = given.join(" | ");
    for args in [&[][..], &["--release"]] {
        let out = meet(HANDED, &used, "10_000", args);
        assert_eq!(out, format!("met {given} met {given}"), "{args:?}");
    }
}

/// A write of any list of the type, or of one held as `any`, and the constant keeps the lock.
#[test]
fn a_list_of_a_type_that_is_written_is_read_with_the_lock() {
    let each = [
        ("returned", "function act() {\n  all().push({ id: 9, name: \"x\" });\n}"),
        ("in a field", "class Cart {\n  items: Product[] = all();\n}\nconst cart = new Cart();\nfunction act() {\n  cart.items.push({ id: 9, name: \"x\" });\n}"),
        ("by an index", "function act() {\n  const mine = all();\n  mine[0] = { id: 9, name: \"x\" };\n}"),
        ("sorted", "function act() {\n  all().sort((a, b) => b.id - a.id);\n}"),
        ("cut", "function act() {\n  all().length = 0;\n}"),
        ("by a function given it", "function add(to: Product[]) {\n  to.push({ id: 9, name: \"x\" });\n}\nfunction act() {\n  add(all());\n}"),
        ("by a closure given it", "const adds = [(to: Product[]) => to.push({ id: 9, name: \"x\" })];\nfunction act() {\n  adds[0](all());\n}"),
        ("by a function made a value", "function add(to: Product[]) {\n  to.push({ id: 9, name: \"x\" });\n}\nconst adds = [add];\nfunction act() {\n  adds[0](all());\n}"),
        ("by a method", "class Adds {\n  add(to: Product[]) {\n    to.push({ id: 9, name: \"x\" });\n  }\n}\nfunction act() {\n  new Adds().add(all());\n}"),
        ("by a closure that captured it", "function act() {\n  const mine = all();\n  const add = () => mine.push({ id: 9, name: \"x\" });\n  add();\n}"),
        ("by a task that goes on", "async function fill(to: Product[]) {\n  await null;\n  to.push({ id: 9, name: \"x\" });\n}\nfunction made(): Product[] {\n  const mine: Product[] = [];\n  void fill(mine);\n  return mine;\n}\nfunction act() {\n  made();\n}"),
        ("by a task that gave it away", "const given: (readonly Product[])[] = [];\nasync function fills() {\n  const mine: Product[] = [];\n  given.push(mine);\n  await null;\n  mine.push({ id: 9, name: \"x\" });\n}\nfunction act() {\n  void fills();\n}"),
        ("as any by a method", "function act() {\n  const a: any = all();\n  a.push({ id: 9, name: \"x\" });\n}"),
        ("as any by an index", "function act() {\n  const a: any = all();\n  a[0] = { id: 9, name: \"x\" };\n}"),
        ("as any by a key", "function act(key = \"0\") {\n  const a: any = all();\n  a[key] = { id: 9, name: \"x\" };\n}"),
        ("as any by its length", "function act() {\n  const a: any = all();\n  a.length = 0;\n}"),
        ("as an any in a generic", "function put<T>(x: T) {\n  const a: any = x;\n  a[0] = null;\n}\nfunction act() {\n  put(all());\n}"),
        ("by a generic class", "class Stack<T> {\n  items: T[];\n  constructor(items: T[]) {\n    this.items = items;\n  }\n  add(x: T) {\n    this.items.push(x);\n  }\n}\nfunction act() {\n  new Stack<Product>(all()).add({ id: 9, name: \"x\" });\n}"),
        ("a param given a new list", "function add(xs: Product[], k: number): Product[] {\n  if (k > 5) {\n    xs = [];\n  }\n  xs.push({ id: 9, name: \"x\" });\n  return xs;\n}\nfunction act() {\n  add(all(), 1);\n}"),
        ("the same kept and a value", "let last: Product[] = [];\nfunction add(xs: Product[], k: number) {\n  if (k > 5) {\n    xs = [];\n  }\n  last = xs;\n  xs.push({ id: 9, name: \"x\" });\n}\nconst adds = [add];\nfunction act() {\n  adds[0](all(), 1);\n}"),
        ("a param with a default", "function add(k: number, xs: Product[] = []) {\n  if (k > 5) {\n    xs = [];\n  }\n  xs.push({ id: 9, name: \"x\" });\n}\nfunction act() {\n  add(1, all());\n}"),
        ("captured and given a new list", "function act(k = 1) {\n  let xs: Product[] = all();\n  const g = () => {\n    if (k > 5) {\n      xs = [];\n    }\n    xs.push({ id: 9, name: \"x\" });\n  };\n  g();\n}"),
        ("given by a closure", "function act() {\n  let xs: Product[] = [];\n  const g = () => {\n    xs = all();\n  };\n  g();\n  xs.push({ id: 9, name: \"x\" });\n}"),
        ("one of two", "function act(k = 1) {\n  const xs = k > 5 ? [] : all();\n  xs.push({ id: 9, name: \"x\" });\n}"),
        ("by another name", "function act() {\n  let a: Product[] = [];\n  let b = a;\n  a = all();\n  b = a;\n  b.push({ id: 9, name: \"x\" });\n}"),
        ("through a view", "function act() {\n  const a: any = all();\n  const seen = a as { id: number }[];\n  seen.push({ id: 9 });\n}"),
        ("through a record", "function act() {\n  const a: any = all();\n  const seen = a as Record<string, any>;\n  seen[\"0\"] = null;\n}"),
        ("through a record by a task", "const given: Record<string, any>[] = [];\nasync function puts() {\n  const a: any = all();\n  const seen = a as Record<string, any>;\n  given.push(seen);\n  await null;\n  seen[\"0\"] = null;\n}\nfunction act() {\n  void puts();\n}"),
        ("by its toJSON", "class Shown {\n  items: Product[] = all();\n  toJSON(): number {\n    this.items.push({ id: 9, name: \"x\" });\n    return 1;\n  }\n}\nfunction act() {\n  JSON.stringify(new Shown());\n}"),
        ("frozen", "function act() {\n  Object.freeze(all());\n}"),
        ("of a loop, given a new list", "const both = [all()];\nfunction act() {\n  for (let xs of both) {\n    xs.push({ id: 9, name: \"x\" });\n    xs = [];\n  }\n}"),
        ("of a pattern, given a new list", "const both = [all()];\nfunction act() {\n  let [xs] = both;\n  xs.push({ id: 9, name: \"x\" });\n  xs = [];\n}"),
        ("of entries, given a new list", "const both = [all()];\nfunction act() {\n  for (let [i, xs] of both.entries()) {\n    xs.push({ id: 9, name: \"x\" });\n    xs = [];\n    i = 0;\n  }\n}"),
        ("of an object pattern, given a new list", "const both = { xs: all() };\nfunction act() {\n  let { xs } = both;\n  xs.push({ id: 9, name: \"x\" });\n  xs = [];\n}"),
    ];
    let declared = "type Product = { id: number; name: string };\n\
                    const P: Product[] = Array.from({ length: 3 }, (_, i) => ({ id: i, name: `p${i}` }));\n\
                    function all(): Product[] {\n  return P;\n}\n";
    for (what, act) in each {
        let used = "(performance.now() < 0 && act() === undefined ? \"\" : all()[1].name)";
        let out = meet(&format!("{declared}{act}"), used, "300", &[]);
        assert!(out.contains("alone"), "{what}: {out}");
    }
}

#[test]
fn nothing_of_a_list_handed_on_is_counted() {
    uses_count_nothing(HANDED, &HANDED_ON);
}

/// Rows that the program compares, so that each is one counted object, and hands on.
const ROWS: &str = "type Row = { id: number; name: string; by: { text: string } };
const TABLE: Row[] = [1, 2, 3].map((id) => ({ id, name: `row ${id}`, by: { text: \"them\" } }));
const pick = (i: number): Row => TABLE[i];
function same(a: unknown, b: unknown): boolean {
  return a === b;
}";

const ROWS_HANDED_ON: [(&str, &str); 6] = [
    ("JSON.stringify(TABLE[2].by)", "{\"text\":\"them\"}"),
    ("pick(1).name", "row 2"),
    ("same(pick(1), TABLE[1])", "true"),
    ("same(pick(1), TABLE[2])", "false"),
    ("same(pick(0).by, TABLE[0].by)", "true"),
    // One that was just made is filled.
    ("filled(7).name + filled(7).by.text", "sevenme"),
];

const FILLS: &str = "
function filled(id: number): Row {
  const row: Row = { id, name: \"\", by: { text: \"\" } };
  row.name = \"seven\";
  row.by = { text: \"me\" };
  return row;
}";

#[test]
fn tasks_that_hand_on_rows_nobody_writes_run_beside_each_other() {
    let used: Vec<String> = ROWS_HANDED_ON
        .iter()
        .map(|u| format!("${{{}}}", u.0))
        .collect();
    let used = format!("`{}`", used.join(" | "));
    let given: Vec<&str> = ROWS_HANDED_ON.iter().map(|u| u.1).collect();
    let given = given.join(" | ");
    for args in [&[][..], &["--release"]] {
        let out = meet(&format!("{ROWS}{FILLS}"), &used, "10_000", args);
        assert_eq!(out, format!("met {given} met {given}"), "{args:?}");
    }
}

#[test]
fn rows_of_a_type_that_is_written_are_read_with_the_lock() {
    let each = [
        ("a field", "pick(0).name = \"x\";"),
        ("a field added to", "pick(0).id += 1;"),
        ("a field counted up", "pick(0).id++;"),
        (
            "in a loop",
            "for (const r of TABLE) {\n    r.name = \"x\";\n  }",
        ),
        ("by another name", "const r = pick(0);\n  r.name = \"x\";"),
        ("in a loop, given another", "for (let r of TABLE) {\n    r.name = \"x\";\n    r = { id: 1, name: \"\", by: { text: \"\" } };\n  }"),
        ("of a pattern, given another", "let [r] = TABLE;\n  r.name = \"x\";\n  r = { id: 1, name: \"\", by: { text: \"\" } };"),
        ("by a function given it", "rename(pick(0));"),
        ("by a method given it", "new Names().rename(pick(0));"),
        ("by a closure given it", "renames[0](pick(0));"),
        ("taken apart into it", "[pick(0).name] = [\"x\"];"),
        (
            "by Object.assign",
            "Object.assign(pick(0), { name: \"x\" });",
        ),
        ("as an any", "const a: any = pick(0);\n  a.name = \"x\";"),
        (
            "as an any by a key",
            "const a: any = pick(0);\n  const key = [\"name\"].join();\n  a[key] = \"x\";",
        ),
        (
            "as an any with a new name",
            "const a: any = pick(0);\n  a.more = 1;",
        ),
        (
            "as an any with an empty name",
            "const a: any = pick(0);\n  a[\"\"] = 1;",
        ),
        (
            "as a record",
            "const a: any = pick(0);\n  (a as Record<string, any>)[\"name\"] = \"x\";",
        ),
        ("frozen", "Object.freeze(pick(0));"),
        ("the list of them", "TABLE.push(filled(4));"),
        ("the one in it", "pick(0).by.text = \"x\";"),
    ];
    for (what, act) in each {
        let declared = format!("{ROWS}{FILLS}\n{}function act() {{\n  {act}\n}}", way(act));
        let used =
            "(performance.now() < 0 && act() === undefined ? \"\" : `${same(pick(1), TABLE[1])}`)";
        let out = meet(&declared, used, "300", &[]);
        assert!(out.contains("alone"), "{what}: {out}");
    }
}

/// The function that `act` calls to write a row, if it calls one.
fn way(act: &str) -> &'static str {
    match act {
        _ if act.starts_with("rename(") => "function rename(r: Row) {\n  r.name = \"x\";\n}\n",
        _ if act.starts_with("new Names") => {
            "class Names {\n  rename(r: Row) {\n    r.name = \"x\";\n  }\n}\n"
        }
        _ if act.starts_with("renames") => {
            "const renames = [(r: Row) => {\n  r.name = \"x\";\n}];\n"
        }
        _ => "",
    }
}

#[test]
fn nothing_of_rows_handed_on_is_counted() {
    uses_count_nothing(&format!("{ROWS}{FILLS}"), &ROWS_HANDED_ON);
}
