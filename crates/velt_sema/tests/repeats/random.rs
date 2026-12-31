//! Programs made at random, run in Node with every read noted, against what the analysis says of
//! them: a value that differs after a change must have been named for it, and what it read must
//! be on its list. Needs Node and esbuild: `VELT_REPEATS_NODE=<folder with node_modules>`.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;

use velt_common::Span;
use velt_sema::repeats::Deps;

use super::*;

pub(crate) const LIB: &str = r#"
import type { Element } from "velt/jsx";
export class Signal<T> {
  private now: T;
  constructor(now: T) {
    this.now = now;
  }
  get value(): T {
    return this.now;
  }
  set value(next: T) {
    this.now = next;
  }
}
export function signal<T>(now: T): Signal<T> {
  return new Signal<T>(now);
}
export function component<P>(setup: (props: P) => () => Element): (props: P) => Element {
  return (props: P) => setup(props)();
}
export function acts(all: [string, () => void][]): void {}
"#;

/// The place where a value starts and ends in a text that becomes both programs.
const OPEN: char = '\u{1}';
const CLOSE: char = '\u{2}';

struct Gen {
    seed: u64,
    /// The component's number, and the next name's.
    c: usize,
    n: usize,
    module: String,
    decls: String,
    acts: Vec<(String, String)>,
    names: Vec<(String, String)>,
    nums: Vec<String>,
    texts: Vec<String>,
    lists: Vec<String>,
    signals: Vec<String>,
    /// Arrays of objects: `(array, its elements' fields as numbers, as texts)`.
    objects: Vec<(String, Vec<String>, Vec<String>)>,
}

impl Gen {
    fn rnd(&mut self, n: usize) -> usize {
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.seed >> 33) as usize) % n
    }

    fn name(&mut self, p: &str) -> String {
        self.n += 1;
        format!("{p}{}", self.n)
    }

    fn one(&mut self, from: &[String]) -> String {
        let i = self.rnd(from.len());
        from[i].clone()
    }

    fn value(e: String) -> String {
        format!("{OPEN}{e}{CLOSE}")
    }

    fn num(&mut self, depth: usize) -> String {
        let nums = self.nums.clone();
        if depth == 0 || self.rnd(3) == 0 {
            return match self.rnd(6) {
                0 => format!("{}", self.rnd(9)),
                _ => self.one(&nums),
            };
        }
        let d = depth - 1;
        match self.rnd(8) {
            0 => format!("({} + {})", self.num(d), self.num(d)),
            1 => format!("({} ? {} : {})", self.cond(d), self.num(d), self.num(d)),
            2 => format!("{}.length", self.list(d)),
            3 => format!("{}.reduce((a, b) => a + b, 0)", self.list(d)),
            4 => format!(
                "{}.filter((x) => x % 2 === {}).length",
                self.list(d),
                self.rnd(2)
            ),
            5 if self.signals.len() > 1 => {
                let all = self.signals.clone();
                format!(
                    "pick({}, {}, {}).value",
                    self.one(&all),
                    self.one(&all),
                    self.cond(d)
                )
            }
            6 if !self.signals.is_empty() => {
                let all = self.signals.clone();
                format!("dbl({})", self.one(&all))
            }
            _ => format!("({} * 2)", self.num(d)),
        }
    }

    fn list(&mut self, depth: usize) -> String {
        let lists = self.lists.clone();
        let l = self.one(&lists);
        match self.rnd(3) {
            0 if depth > 0 => format!("{l}.map((x) => x + {})", self.num(depth - 1)),
            _ => l,
        }
    }

    fn text(&mut self, depth: usize) -> String {
        let texts = self.texts.clone();
        match self.rnd(5) {
            0 => format!("`${{{}}}-${{{}}}`", self.num(depth), self.one(&texts)),
            1 if depth > 0 => {
                format!(
                    "({} ? {} : \"no\")",
                    self.cond(depth - 1),
                    self.text(depth - 1)
                )
            }
            2 => format!("{}.join(\",\")", self.list(depth)),
            3 => format!("{}.toUpperCase()", self.one(&texts)),
            _ => self.one(&texts),
        }
    }

    fn cond(&mut self, depth: usize) -> String {
        let texts = self.texts.clone();
        match self.rnd(4) {
            0 => format!("({}.length > 2)", self.one(&texts)),
            1 => format!("({} > {})", self.num(depth), self.rnd(9)),
            2 if depth > 0 => format!("({} && {})", self.cond(depth - 1), self.cond(depth - 1)),
            _ => format!("({} % 2 === 0)", self.num(depth)),
        }
    }

    fn act(&mut self, place: &str, code: String) {
        self.acts.push((place.to_string(), code));
    }

    fn decl(&mut self) {
        match self.rnd(9) {
            0 | 1 => {
                let s = self.name("s");
                let k = self.rnd(5);
                let _ = writeln!(self.decls, "  const {s} = signal({k});");
                self.act(&format!("{s}.value"), format!("{s}.value += 1;"));
                self.names.push((format!("{s}.value"), s.clone()));
                self.nums.push(format!("{s}.value"));
                self.signals.push(s);
            }
            2 => {
                let s = self.name("t");
                let _ = writeln!(self.decls, "  const {s} = signal(\"a\");");
                self.act(&format!("{s}.value"), format!("{s}.value += \"x\";"));
                self.names.push((format!("{s}.value"), s.clone()));
                self.texts.push(format!("{s}.value"));
            }
            3 => {
                let v = self.name("v");
                let k = self.rnd(5);
                let _ = writeln!(self.decls, "  let {v} = {k};");
                if self.rnd(4) > 0 {
                    self.act("", format!("{v} += 1;"));
                }
                self.nums.push(v);
            }
            4 => {
                let h = self.name("h");
                let body = self.num(1);
                if self.rnd(2) == 0 {
                    let _ = writeln!(self.decls, "  const {h} = () => {body};");
                    self.nums.push(format!("{h}()"));
                } else {
                    let _ = writeln!(self.decls, "  const {h} = (x: number) => x + {body};");
                    let arg = self.num(0);
                    self.nums.push(format!("{h}({arg})"));
                }
            }
            5 => {
                let (class, st) = (self.name("Store"), self.name("st"));
                let _ = writeln!(
                    self.module,
                    "class {class} {{\n  readonly count = signal(1);\n  hits: number = 0;\n  label: string = \"n\";\n  bump(): void {{\n    this.hits += 1;\n  }}\n}}"
                );
                let _ = writeln!(self.decls, "  const {st} = new {class}();");
                let place = format!("{st}.count.value");
                self.act(&place, format!("{place} += 1;"));
                self.names.push((place.clone(), format!("{st}.count")));
                match self.rnd(3) {
                    0 => self.act("", format!("{st}.hits += 1;")),
                    1 => self.act("", format!("{st}.bump();")),
                    _ => {}
                }
                self.nums.extend([place, format!("{st}.hits")]);
                self.texts.push(format!("{st}.label"));
                self.signals.push(format!("{st}.count"));
            }
            6 => {
                let (r, f) = (self.name("r"), self.name("f"));
                let _ = writeln!(
                    self.decls,
                    "  const {r} = {{ {f}: 1, in{f}: {{ sig{f}: signal(2) }} }};"
                );
                let place = format!("{r}.in{f}.sig{f}.value");
                self.act(&place, format!("{place} += 1;"));
                self.names
                    .push((place.clone(), format!("{r}.in{f}.sig{f}")));
                if self.rnd(2) == 0 {
                    // By another name.
                    let other = self.name("o");
                    let _ = writeln!(self.decls, "  const {other} = {r};");
                    self.act("", format!("{other}.{f} += 1;"));
                }
                self.nums.extend([place, format!("{r}.{f}")]);
            }
            7 => {
                let l = self.name("l");
                let _ = writeln!(self.decls, "  const {l} = signal<number[]>([1, 2]);");
                let place = format!("{l}.value");
                self.act(&place, format!("{place} = [...{place}, 3];"));
                if self.rnd(6) == 0 {
                    self.act("", format!("{place}.push(9);"));
                }
                self.names.push((place.clone(), l));
                self.lists.push(place);
            }
            _ => {
                let (class, xs) = (self.name("Item"), self.name("xs"));
                let _ = writeln!(
                    self.module,
                    "class {class} {{\n  readonly done = signal(0);\n  title: string;\n  constructor(title: string) {{\n    this.title = title;\n  }}\n}}"
                );
                let _ = writeln!(
                    self.decls,
                    "  const {xs} = [new {class}(\"a\"), new {class}(\"b\")];"
                );
                self.act(
                    &format!("{xs}[].done.value"),
                    format!("{xs}[1].done.value += 1;"),
                );
                for i in 0..2 {
                    self.names
                        .push((format!("{xs}[].done.value"), format!("{xs}[{i}].done")));
                }
                match self.rnd(5) {
                    0 => self.act("", format!("{xs}[0].title += \"!\";")),
                    1 => self.act("", format!("{xs}.push(new {class}(\"c\"));")),
                    _ => {}
                }
                let _ = writeln!(self.decls, "  // {xs}");
                self.nums.push(format!("{xs}.length"));
                self.objects
                    .push((xs, vec!["done.value".into()], vec!["title".into()]));
            }
        }
    }

    fn stmt(&mut self) -> String {
        match self.rnd(8) {
            0 => {
                let q = self.name("q");
                let e = self.num(2);
                self.nums.push(q.clone());
                format!("    const {q} = {e};\n")
            }
            1 => {
                let z = self.name("z");
                let s = format!(
                    "    let {z} = {};\n    if ({}) {{\n      {z} += {};\n    }}\n",
                    self.num(1),
                    self.cond(1),
                    self.num(1)
                );
                self.nums.push(z);
                s
            }
            2 => format!(
                "    if ({}) {{\n      return <i>{{{}}}</i>;\n    }}\n",
                self.cond(1),
                Self::value(self.num(1))
            ),
            3 => {
                let a = self.name("a");
                let s = format!(
                    "    let {a} = 0;\n    for (const x of {}) {{\n      {a} += x * {};\n    }}\n",
                    self.list(0),
                    self.num(1)
                );
                self.nums.push(a);
                s
            }
            4 => {
                let o = self.name("o");
                let s = format!(
                    "    const {o}: number[] = [];\n    for (const x of {}) {{\n      if ({}) {{\n        {o}.push(x + {});\n      }}\n    }}\n",
                    self.list(0),
                    self.cond(0),
                    self.num(0)
                );
                self.lists.push(o);
                s
            }
            5 => {
                let w = self.name("w");
                let s = format!(
                    "    let {w} = 0;\n    while ({w} < {} % 4) {{\n      {w} += 1;\n    }}\n",
                    self.num(1)
                );
                self.nums.push(w);
                s
            }
            6 if self.signals.len() > 1 => {
                let m = self.name("m");
                let all = self.signals.clone();
                let s = format!(
                    "    const {m} = {} ? {} : {};\n",
                    self.cond(1),
                    self.one(&all),
                    self.one(&all)
                );
                self.nums.push(format!("{m}.value"));
                s
            }
            _ => {
                let t = self.name("title");
                self.texts.push(t.clone());
                format!("    const {{ title: {t} }} = props;\n")
            }
        }
    }

    fn child(&mut self) -> String {
        match self.rnd(6) {
            0 => {
                let c = Self::value(self.cond(1));
                format!(
                    "{{{c} ? <b>{{{}}}</b> : <u>{{{}}}</u>}}",
                    Self::value(self.num(1)),
                    Self::value(self.text(1))
                )
            }
            1 => {
                let l = Self::value(self.list(1));
                let kept = self.nums.len();
                self.nums.push("x".to_string());
                let inner = Self::value(self.num(1));
                self.nums.truncate(kept);
                format!("{{{l}.map((x) => <b>{{{inner}}}</b>)}}")
            }
            2 if !self.objects.is_empty() => {
                let i = self.rnd(self.objects.len());
                let (xs, nums, texts) = self.objects[i].clone();
                format!(
                    "{{{}.map((o) => <b class={{{}}}>{{{}}}</b>)}}",
                    Self::value(xs),
                    Self::value(format!("`${{o.{}}}-${{{}}}`", texts[0], self.num(0))),
                    Self::value(format!("o.{}", nums[0]))
                )
            }
            3 => format!(
                "<i class={{{}}}>{{{}}}</i>",
                Self::value(self.text(1)),
                Self::value(self.num(2))
            ),
            _ => format!("{{{}}} ", Self::value(self.num(2))),
        }
    }

    fn component(&mut self, c: usize) -> String {
        self.c = c;
        self.decls.clear();
        self.acts.clear();
        self.names.clear();
        self.objects.clear();
        self.signals = vec!["props.mark".to_string()];
        self.nums = vec!["props.n".to_string(), "props.mark.value".to_string()];
        self.texts = vec!["props.title".to_string()];
        self.lists = vec!["props.list".to_string(), "[1, 2]".to_string()];
        for _ in 0..3 + self.rnd(5) {
            self.decl();
        }
        let decls = self.decls.clone();
        let stmts: String = (0..self.rnd(4)).map(|_| self.stmt()).collect();
        let children: String = (0..2 + self.rnd(3)).map(|_| self.child()).collect();
        let class = Self::value(self.text(1));
        let acts: Vec<String> = (self.acts.iter())
            .map(|(p, code)| format!("[\"{p}\", () => {{ {code} }}]"))
            .collect();
        let names: Vec<String> = (self.names.iter())
            .map(|(p, s)| format!("[\"{p}\", {s}]"))
            .collect();
        format!(
            "const C{c} = component<Props>((props) => {{\n{decls}  acts([{}]);\n#names([{}]);\n  return () => {{\n{stmts}    return <p class={{{class}}}>{children}</p>;\n  }};\n}});\n",
            acts.join(", "),
            names.join(", ")
        )
    }
}

/// The program to check, with where each value stands in it, and the program to run.
fn both(text: &str) -> (String, Vec<(u32, u32)>, String) {
    let (mut check, mut run, mut at, mut open) = (String::new(), String::new(), vec![], vec![]);
    for line in text.split_inclusive('\n') {
        if let Some(names) = line.strip_prefix('#') {
            run += names;
            continue;
        }
        for ch in line.chars() {
            match ch {
                OPEN => {
                    open.push(at.len());
                    let _ = write!(run, "H({}, () => ", at.len());
                    at.push((check.len() as u32, 0));
                }
                CLOSE => {
                    let i: usize = open.pop().expect("an open value");
                    at[i].1 = check.len() as u32;
                    run.push(')');
                }
                _ => {
                    check.push(ch);
                    run.push(ch);
                }
            }
        }
    }
    (check, at, run)
}

const WITH_LIB: &str = "// @jsxImportSource velt/jsx\nimport { acts, component, Signal, signal } from \"./lib\";                                  \n";
const WITH_UI: &str = "// @jsxImportSource ./ui    \nimport { component, Signal, signal } from \"./ui/lib\"; import { acts } from \"./acts\";      \n";
const PER_PROGRAM: usize = 10;

fn program(seed: u64) -> (String, Vec<(u32, u32)>, String) {
    let mut g = Gen {
        seed: seed.wrapping_mul(0x9E3779B97F4A7C15) | 1,
        c: 0,
        n: 0,
        module: String::new(),
        decls: String::new(),
        acts: vec![],
        names: vec![],
        nums: vec![],
        texts: vec![],
        lists: vec![],
        signals: vec![],
        objects: vec![],
    };
    for _ in 0..8 {
        g.rnd(2);
    }
    let all: String = (0..PER_PROGRAM).map(|c| g.component(c)).collect();
    let head = format!("{WITH_LIB}type Props = {{ title: string; n: number; list: number[]; mark: Signal<number> }};\n\
        function dbl(s: Signal<number>): number {{\n  return s.value * 2;\n}}\n\
        function pick(a: Signal<number>, b: Signal<number>, first: boolean): Signal<number> {{\n  return first ? a : b;\n}}\n");
    let names: Vec<String> = (0..PER_PROGRAM).map(|c| format!("C{c}")).collect();
    let (mut check, at, mut run) = both(&format!("{head}{}{all}", g.module));
    check += "function main() {}\n";
    let _ = writeln!(run, "const all = [{}];", names.join(", "));
    (check, at, run)
}

/// What Node saw: for each component, for each step, the change and each value with its reads.
type Seen = Vec<Vec<(String, Vec<(usize, String, Vec<String>)>)>>;

fn seen(out: &str) -> Seen {
    let mut all: Seen = vec![];
    for line in out.lines() {
        let mut parts = line.split('\t');
        match parts.next() {
            Some("C") => all.push(vec![]),
            Some("S") => {
                let act = parts.next().unwrap_or("").to_string();
                all.last_mut().expect("a component").push((act, vec![]));
            }
            Some("V") => {
                let id = parts.next().expect("a number").parse().expect("a number");
                let value = parts.next().unwrap_or("").to_string();
                let read = parts.next().unwrap_or("");
                let read = read
                    .split(' ')
                    .filter(|r| !r.is_empty())
                    .map(String::from)
                    .collect();
                let step = all.last_mut().and_then(|c| c.last_mut()).expect("a step");
                step.1.push((id, value, read));
            }
            _ => panic!("{line}"),
        }
    }
    all
}

#[derive(Default)]
struct Count {
    values: usize,
    known: usize,
    unknown: usize,
    functions: usize,
    whole: usize,
    changes: usize,
}

/// What is wrong with what `all` says of a program Node saw this of.
fn faults(all: &[Repeated], at: &[(u32, u32)], seen: &Seen, count: &mut Count) -> Vec<String> {
    let mut out = vec![];
    assert_eq!(all.len(), PER_PROGRAM, "every component is found");
    assert_eq!(seen.len(), PER_PROGRAM);
    for (c, (r, steps)) in all.iter().zip(seen).enumerate() {
        count.functions += 1;
        count.whole += usize::from(!r.whole.is_empty());
        let deps = |id: usize| -> &Deps {
            // Without the parentheses around it, so the longest that stands there.
            let there = |s: &Span| at[id].0 <= s.lo && s.hi <= at[id].1;
            let of = r
                .values
                .iter()
                .filter(|(s, _)| there(s))
                .max_by_key(|(s, _)| s.hi - s.lo);
            &of.unwrap_or_else(|| panic!("value {id} of C{c}")).1
        };
        for (_, d) in &r.values {
            count.values += 1;
            count.unknown += usize::from(!d.unknown.is_empty());
            count.known += usize::from(d.unknown.is_empty() && d.loose.is_empty());
        }
        if !r.whole.is_empty() {
            continue;
        }
        for w in steps.windows(2) {
            let (act, after) = &w[1];
            for (id, value, read) in after {
                let d = deps(*id);
                if !d.unknown.is_empty() {
                    continue;
                }
                for place in read {
                    if !d.places.contains(place) {
                        out.push(format!("C{c} value {id} read {place}, not in {}", say(d)));
                    }
                }
                // Not there before, behind an early return or a condition, is a change too.
                let before = w[0].1.iter().find(|(i, ..)| i == id).map(|(_, v, _)| v);
                if before != Some(value) {
                    count.changes += 1;
                    if d.loose.is_empty() && !d.places.contains(act) {
                        out.push(format!(
                            "C{c} value {id} changed by `{act}`, not in {}",
                            say(d)
                        ));
                    }
                }
            }
            for (id, ..) in &w[0].1 {
                let d = deps(*id);
                let gone = !after.iter().any(|(i, ..)| i == id);
                if gone && d.unknown.is_empty() && d.loose.is_empty() && !d.places.contains(act) {
                    out.push(format!(
                        "C{c} value {id} gone by `{act}`, not in {}",
                        say(d)
                    ));
                }
            }
        }
    }
    out
}

#[test]
fn programs_at_random() {
    let Ok(node) = std::env::var("VELT_REPEATS_NODE") else {
        eprintln!("skipped: VELT_REPEATS_NODE names no folder with esbuild");
        return;
    };
    let programs: u64 = std::env::var("VELT_REPEATS_PROGRAMS").map_or(40, |n| n.parse().unwrap());
    let from: u64 = std::env::var("VELT_REPEATS_FROM").map_or(0, |n| n.parse().unwrap());
    let dir = std::env::temp_dir().join(format!("velt-repeats-random-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.velt"), LIB).unwrap();
    let runner = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/repeats/run.mjs");
    let (mut count, mut bad) = (Count::default(), 0);
    let of_lib = promises(&[("component", 0, true)], &[("Signal", &["value"])]);
    // The same programs with the study's library, whose TSX is written straight to its output.
    std::fs::create_dir_all(dir.join("ui")).unwrap();
    for f in std::fs::read_dir(repo_root().join("poc/ui-ssr/b/ui/src"))
        .unwrap()
        .flatten()
    {
        std::fs::copy(f.path(), dir.join("ui").join(f.file_name())).unwrap();
    }
    std::fs::write(
        dir.join("acts.velt"),
        "// (Loads RegExp, for the literals.)\nexport function acts(all: [string, () => void][]): void {}\n",
    )
    .unwrap();
    for seed in from..from + programs {
        let (check, at, run) = program(seed);
        let file = dir.join(format!("p{seed}.tsx"));
        std::fs::write(&file, &run).unwrap();
        let ran = Command::new("node")
            .arg(&runner)
            .arg(&node)
            .arg(&file)
            .output()
            .expect("node");
        let err = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "seed {seed}: {err}\n{run}");
        let ran = seen(&String::from_utf8_lossy(&ran.stdout));
        let l = load_src_at(&dir.join("main.velt"), &check);
        let mut found = faults(&repeated(&l, &of_lib), &at, &ran, &mut count);
        let (own, theirs) = (WITH_LIB, WITH_UI);
        let written = check.replacen(own, theirs, 1);
        assert_eq!(
            written.len(),
            check.len(),
            "every value stands where it stood"
        );
        let l = load_src_at(&dir.join("main.velt"), &written);
        found.extend(faults(&repeated(&l, &of_the_app()), &at, &ran, &mut count));
        if !found.is_empty() {
            bad += 1;
            if bad <= 3 {
                let (lo, hi): (Vec<u32>, Vec<u32>) = at.iter().copied().unzip();
                let id: usize = found[0].split(' ').nth(2).unwrap().parse().unwrap();
                eprintln!(
                    "seed {seed}: {}\n  value: {}",
                    found[0],
                    &check[lo[id] as usize..hi[id] as usize]
                );
                // The component it stands in.
                let c = format!("const {} = ", found[0].split(' ').next().unwrap());
                let from = check.find(&c).unwrap();
                eprintln!(
                    "{}",
                    &check[from..from + check[from..].find("\n});").unwrap()]
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!(
        "{} functions, {} whole; {} values, {} known, {} unknown; {} changed values seen",
        count.functions, count.whole, count.values, count.known, count.unknown, count.changes
    );
    assert_eq!(bad, 0, "programs of which something wrong is said");
    assert!(count.changes > 0, "nothing changed");
}
