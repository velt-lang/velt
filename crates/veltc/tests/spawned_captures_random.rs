//! Random functions that change variables which closures share between, before and after `spawn`s
//! (#7455). A `spawn` lets go of what its function is done with, or tells the transfer so (velt_sema
//! `moves::going`), which must hold on every path: loops with `break` and `continue`, `try` with
//! `finally`, `switch`, early returns, closures in closures. Each function is there twice, once with the
//! calls made in place, where a closure shares its variables as in JavaScript. Both must give the same,
//! or the one that spawns is reported. Nothing may be left at the end.
//!
//! `VELT_RANDOM_SEED=<n>` starts from another program, `VELT_RANDOM_PROGRAMS=<n>` runs more of them.

mod no_window;
mod rc_stats;
mod test_dir;

use std::fmt::Write;

/// Functions of a program.
const FUNCTIONS: u32 = 24;

const PRELUDE: &str = r#"import { catchPanic } from "velt/task";
type Counter = { inc: () => number; get: () => number };
function counter(): Counter {
  let count = 0;
  return { inc: () => ++count, get: () => count };
}
function job(): (n: number) => Promise<number> {
  const c = counter();
  return async (n) => c.inc() + n;
}
function calling(...fs: (() => number)[]): (n: number) => Promise<number> {
  return async (n) => fs.reduce((all, f) => (all * 10 + f()) % 9973, 0) + n;
}
async function given(...fs: (() => number)[]): Promise<number> {
  return fs.reduce((all, f) => (all * 10 + f()) % 9973, 0);
}
// Neither is async: they run where they are called.
const start = (n: number): Promise<number> => job()(n);
function begun(...fs: (() => number)[]): Promise<number> {
  return calling(...fs)(1);
}
async function fails(): Promise<number> {
  throw new Error("no");
}
// What was given back too early would be made something else.
function churn(): void {
  const keep: (() => number)[] = [];
  for (let i = 0; i < 20; i++) {
    let n = 40;
    let t = "k" + i;
    const l = [i];
    keep.push(() => ++n, () => (t += "x").length, () => l.push(2));
  }
}
function inPlace(p: Promise<number>): Promise<number> {
  return p;
}
async function same(name: string, wanted: Promise<string>, run: () => Promise<string>): Promise<number> {
  const want = await wanted;
  try {
    const got = await catchPanic(run);
    if (got === want) {
      return 0;
    }
    console.log(name, "gave", got, "and not", want);
  } catch (p) {
    const said = (p as Error).message;
    if (said.includes("went to another task")) {
      return 1;
    }
    console.log(name, "|", said);
  }
  return 1000;
}
"#;

/// What a variable holds.
#[derive(Clone, Copy)]
enum Kind {
    Number,
    Text,
    Counter,
    List,
}

#[derive(Clone)]
struct Var {
    name: String,
    kind: Kind,
}

struct Gen {
    seed: u32,
    names: u32,
    /// Closures over the function's variables are given to tasks too.
    crossing: bool,
}

impl Gen {
    fn below(&mut self, n: u32) -> u32 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (self.seed >> 8) % n
    }

    fn pick(&mut self, of: &[String]) -> String {
        of[self.below(of.len() as u32) as usize].clone()
    }

    fn var(&mut self, vars: &[Var]) -> Var {
        vars[self.below(vars.len() as u32) as usize].clone()
    }

    fn name(&mut self, start: &str) -> String {
        self.names += 1;
        format!("{start}{}", self.names)
    }

    fn declared(&mut self, vars: &mut Vec<Var>) -> String {
        let n = self.below(9);
        let (kind, init) = match self.below(5) {
            0 | 1 => (Kind::Number, n.to_string()),
            2 => (Kind::Text, r#""a" + r"#.to_string()),
            3 => (Kind::Counter, "counter()".to_string()),
            _ => (Kind::List, "[1, r]".to_string()),
        };
        let name = self.name("v");
        let text = format!("let {name} = {init};\n");
        vars.push(Var { name, kind });
        text
    }

    /// A read or change of a variable.
    fn used(&mut self, vars: &[Var]) -> String {
        let (Var { name: v, kind }, n) = (self.var(vars), self.below(9));
        let all = match kind {
            Kind::Number => vec![
                format!("{v} = {n};"),
                format!("{v} += {n};"),
                format!("{v}++;"),
                format!("r = r * 3 % 9973 + {v};"),
                format!("r += {v};"),
            ],
            Kind::Text => vec![
                format!("{v} = \"q{n}\" + r;"),
                format!("{v} += \"z\";"),
                format!("r += {v}.length;"),
            ],
            Kind::Counter => vec![
                format!("{v} = counter();"),
                format!("{v}.inc();"),
                format!("r += {v}.get();"),
                format!("r = r * 3 % 9973 + {v}.inc();"),
            ],
            Kind::List => vec![
                format!("{v} = [{n}, r];"),
                format!("{v}.push({n});"),
                format!("r += {v}.length + ({v}[0] ?? 0);"),
            ],
        };
        self.pick(&all) + "\n"
    }

    /// What a closure over a variable gives.
    fn within(&mut self, vars: &[Var]) -> String {
        let Var { name: v, kind } = self.var(vars);
        let all = match kind {
            Kind::Number => vec![format!("++{v}"), v.clone(), format!("({v} += 3)")],
            Kind::Text => vec![format!("({v} += \"b\").length"), format!("{v}.length")],
            Kind::Counter => vec![
                format!("{v}.inc()"),
                format!("({v} = counter()).inc()"),
                format!("{v}.get()"),
            ],
            Kind::List => vec![
                format!("{v}.push(1)"),
                format!("({v} = [7, 8]).length"),
                format!("{v}.length"),
            ],
        };
        self.pick(&all)
    }

    /// Closures over the variables go to a task.
    fn crosses(&mut self, vars: &[Var]) -> String {
        let n = self.below(5);
        let fs: Vec<String> = (0..=self.below(3))
            .map(|_| format!("() => {}", self.within(vars)))
            .collect();
        let fs = fs.join(", ");
        self.pick(&[
            format!("r += await spawn(calling({fs})({n}));\n"),
            format!("{{ const run = calling({fs}); r += await spawn(run(r % 7)); }}\n"),
            format!("ts.push(spawn(calling({fs})({n})));\n"),
            format!("r += await spawn(given({fs}));\n"),
            format!("r += await spawn(begun({fs}));\n"),
        ])
    }

    fn spawns(&mut self) -> String {
        let n = self.below(5);
        self.pick(&[
            format!("r += await spawn(job()({n}));\n"),
            "{ const t = spawn(job()(r % 7)); churn(); r += await t; }\n".to_string(),
            "r += await spawn(job()(r % 5)); churn();\n".to_string(),
            format!("ts.push(spawn(job()({n})));\n"),
            format!("r += await spawn(start({n}));\n"),
        ])
    }

    fn block(&mut self, vars: &[Var], depth: u32, in_loop: bool) -> String {
        let n = 1 + self.below(4);
        self.stmts(vars, depth - 1, in_loop, n)
    }

    fn stmts(&mut self, vars: &[Var], depth: u32, in_loop: bool, n: u32) -> String {
        let mut own = vars.to_vec();
        (0..n)
            .map(|_| self.stmt(&mut own, depth, in_loop))
            .collect()
    }

    fn stmt(&mut self, vars: &mut Vec<Var>, depth: u32, in_loop: bool) -> String {
        let which = self.below(20);
        match which {
            0..=2 => self.declared(vars),
            3..=5 => format!("fs.push(() => {});\n", self.within(vars)),
            6..=9 => self.used(vars),
            10..=12 if self.crossing && self.below(4) == 0 => self.crosses(vars),
            10..=12 => self.spawns(),
            13 => match self.below(8) {
                0 => format!(
                    "if (r % 11 === {}) return \"early \" + r;\n",
                    self.below(11)
                ),
                1 => {
                    let v = self.within(vars);
                    format!("{{ const g = (): (() => number) => () => {v}; r += g()(); fs.push(g()); }}\n")
                }
                2 => {
                    let (a, b) = (self.within(vars), self.within(vars));
                    format!("{{ const g = async (): Promise<number> => {{ const a = {a}; await null; return a + {b}; }}; r += await g(); }}\n")
                }
                _ => "r = (r + fs.reduce((a, f) => a + f(), 0)) % 9973;\n".to_string(),
            },
            _ if depth == 0 => "churn();\n".to_string(),
            14 => {
                let (a, b) = (
                    self.block(vars, depth, in_loop),
                    self.block(vars, depth, in_loop),
                );
                format!("if (r % 2 === 0) {{\n{a}}} else {{\n{b}}}\n")
            }
            15 => {
                let i = self.name("i");
                let leaves = match self.below(6) {
                    0 => "if (r % 3 === 1) break;\n",
                    1 => "if (r % 3 === 1) continue;\n",
                    _ => "",
                };
                let kept = match self.below(3) {
                    0 => format!("fs.push(() => {i});\n"),
                    _ => String::new(),
                };
                let b = self.block(vars, depth, true);
                format!("for (let {i} = 0; {i} < 3; {i}++) {{\n{leaves}{kept}{b}}}\n")
            }
            16 => {
                let (a, b) = (
                    self.block(vars, depth, in_loop),
                    self.block(vars, depth, in_loop),
                );
                let c = self.block(vars, depth, in_loop);
                let throws = match self.below(2) {
                    0 => "if (r % 2 === 0) r += await spawn(fails());\n",
                    _ => "",
                };
                let last = match self.below(2) {
                    0 => format!(" finally {{\n{}}}", self.block(vars, depth, false)),
                    _ => String::new(),
                };
                format!("try {{\n{a}{throws}{b}}} catch (e) {{\nr += 1;\n{c}}}{last}\n")
            }
            17 => {
                let bs: Vec<String> = (0..3).map(|_| self.block(vars, depth, false)).collect();
                format!(
                    "switch (r % 3) {{\ncase 0: {{\n{}break;\n}}\ncase 1: {{\n{}}}\ndefault: {{\n{}}}\n}}\n",
                    bs[0], bs[1], bs[2]
                )
            }
            18 => {
                let (i, b) = (self.name("i"), self.block(vars, depth, true));
                format!("for (const {i} of [2, 3]) {{\nr += {i};\n{b}}}\n")
            }
            _ => format!("{{\n{}}}\n", self.block(vars, depth, in_loop)),
        }
    }

    fn function(&mut self) -> String {
        let p = Var {
            name: "p".to_string(),
            kind: Kind::Number,
        };
        self.stmts(&[p], 3, false, 9)
    }
}

/// The program of `seed`: it prints what went wrong, and how many functions gave the same.
fn program(seed: u32) -> String {
    let mut g = Gen {
        seed: seed.wrapping_mul(7919).wrapping_add(17),
        names: 0,
        crossing: false,
    };
    let (mut fns, mut calls) = (String::new(), String::new());
    for i in 0..FUNCTIONS {
        g.crossing = i % 2 == 1;
        let body = g.function();
        for (name, body) in [
            ("s", body.clone()),
            ("h", body.replace("spawn(", "inPlace(")),
        ] {
            writeln!(
                fns,
                "async function {name}{i}(p: number): Promise<string> {{\nlet r = p;\nconst fs: (() => number)[] = [];\nconst ts: Promise<number>[] = [];\n{body}for (const t of ts) r += await t;\nreturn r + \":\" + fs.map((g) => g()).join();\n}}"
            )
            .unwrap();
        }
        for p in [i % 4, i % 4 + 5] {
            writeln!(
                calls,
                "all += await same(\"{i}, {p}\", h{i}({p}), () => s{i}({p}));"
            )
            .unwrap();
        }
    }
    format!("{PRELUDE}{fns}async function main(): Promise<void> {{\nlet all = 0;\n{calls}console.log(\"reported\", all);\n}}\n")
}

/// The number that environment variable `name` has.
fn asked(name: &str, unless: u32) -> u32 {
    std::env::var(name).map_or(unless, |n| n.parse().expect("a number"))
}

fn runs(mode: &[&str], salt: u32) {
    let from = asked("VELT_RANDOM_SEED", salt);
    for seed in from..from + asked("VELT_RANDOM_PROGRAMS", 1) {
        let dir = test_dir::TestDir::new();
        let src = program(seed);
        std::fs::write(dir.path().join("main.velt"), &src).unwrap();
        let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "main.velt", "-o", "out"].iter().chain(mode))
            .current_dir(dir.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "program {seed}: {said}\n{src}");
        let out = no_window::command(dir.path().join("out"))
            .env("VELT_THREADS", "4")
            .env("VELT_RC_STATS", "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        // (A compiler without its checks counts nothing.)
        let whole = rc_stats::balance(&err).is_none_or(|(made, freed)| made == freed);
        let said = String::from_utf8_lossy(&out.stdout);
        let reported = said.trim().strip_prefix("reported ");
        let reported = reported.and_then(|n| n.parse::<u32>().ok());
        assert!(
            out.status.success() && whole && reported.is_some_and(|n| n < FUNCTIONS),
            "program {seed} {mode:?}: {}\n{said}\n{err}\n{src}",
            out.status
        );
    }
}

#[test]
fn a_function_that_spawns_gives_the_same_or_is_reported() {
    runs(&[], 1);
}

#[test]
fn a_release_build_does_too() {
    runs(&["--release"], 2);
}
