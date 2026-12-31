//! What a running program has put in its module-level values stays over a save that has nothing to do
//! with them, whatever more of std the save brings in and however else the unchanged code is compiled
//! then; and a save of what a value is made of makes that one again, and only it.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::Dev;
use test_dir::TestDir;

/// `part` is what most saves edit. `main` fills the values, and then tells of each change: `kept` is a
/// count both it and the module have.
const PROGRAM: &str = r#"const GAP = 3;
type Size = { wide: number };
class Box { n = 1; add(): void { this.n += 1; } }
const names = new Map<string, any>();
const list: string[] = [];
const room: Size = { wide: 4 };
let count = 0;
const box = new Box();
const on = cell(1);
let made = { gap: scaled(2) };
const title = ["a", "b"].map((x) => x + "1").join("");
function cell(first: number) {
  let now = first;
  return { get: () => now, set: (next: number) => { now = next; } };
}
function scaled(n: number): number {
  return n * GAP;
}
function shown(size: Size): string {
  return `${size.wide}`;
}
function part(): string {
  return "p0";
}
function main() {
  names.set("k", { o: box, list: [1, "s"] });
  list.push("one");
  box.add();
  on.set(5);
  let turns = 0;
  let last = "";
  setInterval(() => {
    turns++;
    count++;
    const k: any = names.get("k");
    const held = k === undefined ? "gone" : `${k.o.n}${k.list[1]}`;
    const now = `${held} ${list.length} ${box.n} ${on.get()} ${made.gap} ${title} ${shown(room)} ${part()} ${count === turns ? "kept" : "lost"}`;
    if (now !== last) {
      last = now;
      console.log(now);
    }
  }, 5);
}
"#;

struct Running {
    // (Dropped first: Windows removes no directory that a program runs in.)
    dev: Dev,
    dir: TestDir,
    text: String,
}

impl Running {
    fn start(env: &[(&str, &str)]) -> Running {
        Running::start_with(&[], env)
    }

    /// The program with each of `edits` made in it, which shows the same.
    fn start_with(edits: &[(&str, &str)], env: &[(&str, &str)]) -> Running {
        let dir = TestDir::new();
        let text = (edits.iter()).fold(PROGRAM.to_string(), |text, (from, to)| {
            assert!(text.contains(from), "{from}");
            text.replacen(from, to, 1)
        });
        std::fs::write(dir.path().join("main.velt"), &text).expect("written");
        let dev = Dev::start_with_env(dir.path(), &["-v"], env);
        dev.wait_stdout(dev.mark(), "2s 1 2 5 6 a1b1 4 p0 kept")
            .expect("starts");
        Running { dir, dev, text }
    }

    /// Saves the program with `from` made `to`, and waits for the line it shows then; for the swap
    /// alone where it shows the same ("").
    fn save(&mut self, from: &str, to: &str, line: &str) {
        assert!(self.text.contains(from), "{from}");
        self.text = self.text.replacen(from, to, 1);
        let mark = self.dev.mark();
        let beside = self.dir.path().join("t.tmp");
        std::fs::write(&beside, &self.text).expect("written");
        std::fs::rename(&beside, self.dir.path().join("main.velt")).expect("renamed");
        // A restart is told after the first line of the program that runs then.
        let words = ["velt dev: hot-swapped", "velt dev: restarted"];
        let told = self.dev.wait_stderr_any(mark, &words);
        told.unwrap_or_else(|e| panic!("{from:?} made {to:?}: {e}"));
        let said = self.dev.stderr_since(mark);
        let restarts: Vec<_> = said.iter().filter(|l| l.contains("restarted")).collect();
        assert!(restarts.is_empty(), "{from:?} made {to:?}: {restarts:?}");
        if !line.is_empty() {
            let seen = self.dev.wait_stdout(mark, line);
            seen.unwrap_or_else(|e| panic!("{from:?} made {to:?}: {e}"));
        }
        let lost = self.dev.stdout_since(mark);
        let lost: Vec<_> = lost.iter().filter(|l| l.ends_with("lost")).collect();
        assert!(lost.is_empty(), "{from:?} made {to:?}: {lost:?}");
    }
}

const FIRST: &str = r#"return "p0";"#;

/// Bodies of `part`, and what each gives. The first ones bring in something of std the program did not
/// have, with which unchanged code is compiled otherwise.
const UNRELATED: [(&str, &str); 7] = [
    (
        r#"return new Date(0).toISOString();"#,
        "1970-01-01T00:00:00.000Z",
    ),
    (
        r#"return [1.5, 2, 3].map((x) => x + 1).join("|");"#,
        "2.5|3|4",
    ),
    (
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
  let n = 0;
  m.forEach((v) => { n += v; });
  return "sum" + n;"#,
        "sum3",
    ),
    (
        r#"return "x".repeat(2).toUpperCase().padStart(4, "-");"#,
        "--XX",
    ),
    (
        r#"return [3, 7, 2].sort((a, b) => a - b).join(",");"#,
        "2,3,7",
    ),
    ("// A comment.\n  return \"comment\";", "comment"),
    (r#"return "n" + 12;"#, "n12"),
];

/// Each of [`UNRELATED`] saved into a program of its own.
fn unrelated(env: &[(&str, &str)]) {
    let each = |(body, shown): (&str, &str)| {
        let line = format!("2s 1 2 5 6 a1b1 4 {shown} kept");
        Running::start(env).save(FIRST, body, &line);
    };
    let (a, b) = UNRELATED.split_at(3);
    std::thread::scope(|s| {
        s.spawn(|| a.iter().copied().for_each(each));
        b.iter().copied().for_each(each);
    });
}

#[test]
fn a_save_that_brings_in_more_of_std_leaves_every_value() {
    unrelated(&[]);
}

#[test]
fn a_save_that_is_checked_cold_leaves_every_value() {
    unrelated(&[("VELT_DEV_WARM", "off")]);
}

/// A constant that a function of the program names, an initializer, a function literal it ran; and
/// one of each beside an edit that brings in more of std.
#[test]
fn a_value_is_made_again_by_what_it_is_made_of() {
    let mut running = Running::start(&[]);
    running.save("GAP = 3", "GAP = 4", "2s 1 2 5 8 a1b1 4 p0 kept");
    running.save(
        r#"["a", "b"]"#,
        r#"["a", "c"]"#,
        "2s 1 2 5 8 a1c1 4 p0 kept",
    );
    running.save(r#"x + "1""#, r#"x + "2""#, "2s 1 2 5 8 a2c2 4 p0 kept");
    let (date, shown) = UNRELATED[0];
    running.save(FIRST, date, &format!("2s 1 2 5 8 a2c2 4 {shown} kept"));
    // What `scaled` made before stays, as every other object it made.
    running.save("n * GAP;", "n * GAP * 10;", "");
    running.save(
        "GAP = 4",
        "GAP = 5",
        &format!("2s 1 2 5 100 a2c2 4 {shown} kept"),
    );
}

/// A parameter's default is in the code of whoever calls without it: an initializer, or a function it ran.
#[test]
fn a_value_made_with_a_default_is_made_again_with_it() {
    let own = [
        ("let made = { gap: scaled(2) };", "let made = { gap: viaDefault() };"),
        (
            "function shown(",
            "function twice(n = GAP, by = 2): number {\n  return n * by;\n}\nfunction viaDefault(): number {\n  \
             return twice();\n}\nfunction shown(",
        ),
    ];
    let mut running = Running::start_with(&own, &[]);
    running.save("GAP = 3", "GAP = 4", "2s 1 2 5 8 a1b1 4 p0 kept");
    running.save("by = 2", "by = 3", "2s 1 2 5 12 a1b1 4 p0 kept");
}

/// A class whose field starts as something else: a value of it is made again, the others stay.
#[test]
fn a_value_of_a_class_with_an_edited_field_is_made_again() {
    let mut running = Running::start(&[]);
    let mark = running.dev.mark();
    running.save("n = 1;", "n = 7;", "2s 1 7 5 6 a1b1 4 p0 kept");
    let said = running.dev.wait_stderr(mark, "made again: box");
    said.expect("-v names it, and it alone");
}

/// A type with a field more is another layout: no value is moved over, the program restarts and says
/// so.
#[test]
fn a_value_of_a_type_with_a_field_more_restarts() {
    let running = Running::start(&[]);
    let text = PROGRAM.replace("{ wide: number }", "{ wide: number; high?: number }");
    let mark = running.dev.mark();
    std::fs::write(running.dir.path().join("main.velt"), text).expect("written");
    let restarted = "velt dev: restarted (";
    running.dev.wait_stderr(mark, restarted).expect("says so");
}

/// Saves `text` to `file` of the program of `dev`, in one step.
fn put(dir: &TestDir, file: &str, text: &str) {
    std::fs::write(dir.path().join("t.tmp"), text).expect("written");
    std::fs::rename(dir.path().join("t.tmp"), dir.path().join(file)).expect("renamed");
}

/// A program of top-level statements, `change` among them, whose variable `w` is made of a constant of another
/// module. It shows `w` whenever that is another. (The program is the last of the two, so that it ends before its
/// directory goes.)
fn top_level(change: &str) -> (TestDir, Dev) {
    let dir = TestDir::new();
    put(&dir, "lib.velt", "export const K = 6;\n");
    let program = format!(
        "import {{ K }} from \"./lib\";
let w = K;
const all = [K];
{change}
let last = \"\";
const show = () => {{
  const now = `shows ${{w}} ${{all.length}}`;
  if (now !== last) {{ last = now; console.log(now); }}
}};
show();
setInterval(show, 5);
"
    );
    put(&dir, "main.velt", &program);
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[]);
    (dir, dev)
}

/// What top-level statements did to a variable they don't do again to one that is made again: the program
/// restarts, and shows what a fresh run does (#7377).
#[test]
fn a_variable_that_top_level_statements_changed_restarts_the_program() {
    let each = |(change, was, is): (&str, &str, &str)| {
        let (dir, dev) = top_level(change);
        dev.wait_stdout(dev.mark(), was).expect("starts");
        let mark = dev.mark();
        put(&dir, "lib.velt", "export const K = 7;\n");
        let told = "velt dev: restarted (";
        (dev.wait_stderr(mark, told)).unwrap_or_else(|e| panic!("{change}: {e}"));
        (dev.wait_stdout(mark, is)).unwrap_or_else(|e| panic!("{change}: {e}"));
    };
    let changes = [
        ("w += 1;", "shows 7 1", "shows 8 1"),
        ("if (K > 1) { w++; }", "shows 7 1", "shows 8 1"),
        (
            "for (let i = 0; i < 2; i++) { w = w + 1; }",
            "shows 8 1",
            "shows 9 1",
        ),
        ("all.push(1);", "shows 6 2", "shows 7 2"),
        ("K > 1 && all.push(1);", "shows 6 2", "shows 7 2"),
        (
            "class U { static n = [K]; }
U.n.push(1);
setTimeout(() => { w = U.n.length * 10 + U.n[0]; }, 1);",
            "shows 26 1",
            "shows 27 1",
        ),
        (
            "class App { constructor(public r: number[]) {} get(p: number): App { this.r.push(p); return this; } }
const app = new App([K]);
app.get(1).get(2);
setTimeout(() => { w = app.r.length * 10 + app.r[0]; }, 1);",
            "shows 36 1",
            "shows 37 1",
        ),
    ];
    let (a, b) = changes.split_at(4);
    std::thread::scope(|s| {
        s.spawn(|| a.iter().copied().for_each(each));
        b.iter().copied().for_each(each);
    });
}

/// One that only functions change is the program's state: made again where its constant is edited, in the program
/// that runs.
#[test]
fn a_variable_that_only_functions_change_is_made_again() {
    let (dir, dev) = top_level("function more(): void { w += 10; }\nsetTimeout(more, 1);");
    dev.wait_stdout(dev.mark(), "shows 16 1").expect("starts");
    let mark = dev.mark();
    put(&dir, "lib.velt", "export const K = 7;\n");
    dev.wait_stdout(mark, "shows 7 1").expect("made again");
    let said = dev.stderr_since(mark);
    assert!(!said.iter().any(|l| l.contains("restarted")), "{said:?}");
}

/// Types that only the version before counted ask for hooks of std that this one's check has not loaded: an array
/// held by a proxied object, what a generator gives as an `any` (#6962). Swapped in or restarted with a reason,
/// and never an internal error.
#[test]
fn what_only_the_version_before_had_ends_no_reload() {
    const PROXY: &str = "class PS { leaf: number[] = [1]; }
const s = new Proxy(new PS(), {}) as any as PS;
console.log(s.leaf[0]);
const j = JSON.parse(\"[1]\");
console.log(j[0]);
";
    const GENERATOR: &str =
        "function* gg(): Generator<number> { let i = 0; while (i < 3) yield i++; }
const a: any = gg();
console.log(\"gn2\", a.next().value, [...a].length);
";
    const LOCK: &str = "const j = JSON.parse(\"[1]\");
console.log(j);
const rw = shared(new RwLock<{ n: number }>({ n: 1 }));
rw.write((v) => { v.n++; });
console.log(\"lock\", rw.read((v) => v.n));
";
    let series = |texts: &[&str]| {
        let dir = TestDir::new();
        let mut running: Option<Dev> = None;
        for (i, text) in texts.iter().enumerate() {
            let text =
                format!("{text}console.log(\"version {i}\");\nsetInterval(() => {{}}, 1000);\n");
            put(&dir, "main.velt", &text);
            let dev = running
                .take()
                .unwrap_or_else(|| Dev::start_with_env(dir.path(), &["-v"], &[]));
            let line = format!("version {i}");
            (dev.wait_stdout(Default::default(), &line)).unwrap_or_else(|e| panic!("{text}: {e}"));
            let said = dev.transcript();
            assert!(!said.contains("ICE"), "{text}: {said}");
            running = Some(dev);
        }
    };
    std::thread::scope(|s| {
        s.spawn(|| series(&[PROXY, "", PROXY]));
        series(&[
            "console.log(\"a1b22\".replace(/\\d+/g, \"#\"));\n",
            GENERATOR,
            LOCK,
        ]);
    });
}
