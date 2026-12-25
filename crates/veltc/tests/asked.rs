//! What a function asked while it was lowered decides its code (#5249; velt_vir lower/record.rs,
//! driver/std_cache/asked.rs): in two programs that gave a function the same answers it has the
//! same code. Keeping compiled functions from one build for another rests on that.
//!
//! The small programs here differ in what the answers are about: views, proxies, locks, weak
//! references, caught panics, names called through `any`. `every_golden` compares the goldens
//! (`VELT_GOLDEN=<substring>` for some, `VELT_GOLDEN_SHARD=<i>/<n>` for every n-th); it takes
//! minutes and is run by hand.
//!
//! For a compiler that records (`velt_vir::RECORDS_ASKED`).
#![cfg(any(debug_assertions, feature = "asked"))]

mod no_window;
mod test_dir;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// `(symbol, print of the questions)` to the prints of its code, each with a program that has it.
type Codes = HashMap<(String, String), HashMap<String, String>>;

/// Lowers `file` and adds its functions to `codes`: how many were there with the same answers,
/// `None` when it doesn't build (a golden of another target, or one refused).
/// `drop`: a question left out (`VELT_ASKED_DROP`).
fn add(file: &Path, dir: &Path, drop: Option<&str>, codes: &mut Codes) -> Option<usize> {
    let name = file.file_stem().unwrap().to_string_lossy().into_owned();
    let asked = dir.join("asked");
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build")
        .arg(file)
        .args(["--emit", "vir"])
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_ASKED", &asked)
        .env("VELT_ASKED_NAME", &name)
        .env_remove("VELT_ASKED_DROP");
    if let Some(what) = drop {
        c.env("VELT_ASKED_DROP", what);
    }
    let out = c.output().unwrap();
    let Ok(lines) = std::fs::read_to_string(asked.join(format!("{name}.asked"))) else {
        assert!(!out.status.success(), "{name}: built and wrote nothing");
        return None;
    };
    let mut again = 0;
    for line in lines.lines() {
        let [symbol, own, code, asked, told] = line.split(' ').collect::<Vec<_>>()[..] else {
            panic!("{name}: a line of another form: {line}");
        };
        // A pass before the last only finds the counted types, by what functions tell.
        let symbol = match code {
            "-" => format!("{symbol}'"),
            _ => symbol.to_string(),
        };
        if own != "-" {
            continue;
        }
        let known = codes.entry((symbol, asked.into())).or_default();
        again += usize::from(!known.is_empty());
        known
            .entry(format!("{code} {told}"))
            .or_insert_with(|| name.clone());
    }
    Some(again)
}

/// The functions with more than one code for the same answers, with two programs.
fn wrong(codes: &Codes) -> Vec<String> {
    let mut out: Vec<String> = (codes.iter())
        .filter(|(_, c)| c.len() > 1)
        .map(|((symbol, _), c)| {
            let mut programs: Vec<&str> = c.values().map(String::as_str).collect();
            programs.sort_unstable();
            format!("{symbol} differs between {}", programs[..2].join(" and "))
        })
        .collect();
    out.sort();
    out
}

const PROGRAMS: [(&str, &str); 14] = [
    (
        "plain",
        "const xs = [\"b\", \"a\"];\nxs.sort();\nconsole.log(xs.join(), new Map([[1, xs]]).size);\n",
    ),
    (
        "views",
        "const u: any = [\"b\", \"a\"];\nconst xs = u as string[];\nxs.sort();\nconsole.log(xs.join(), u.length, u[\"0\"]);\n",
    ),
    (
        "proxy",
        "const p: any = new Proxy({ a: [\"x\"] }, {});\nconsole.log(p.a.join(), p.b, [\"b\", \"a\"].sort().join());\n",
    ),
    (
        "locks",
        "class Store { names: string[] = [\"b\"]; }\nconst s = new RwLock(new Store());\nconsole.log(s.read((x) => x.names.join()), new Map([[1, [\"a\"]]]).size);\n",
    ),
    (
        "weak",
        "class Node { items: string[] = []; }\nconst n = new Node();\nn.items.push(\"a\");\nconst w = new WeakRef(n);\nconsole.log(w.deref()?.items.join(), new Map([[1, [\"a\"]]]).size);\n",
    ),
    (
        "panics",
        "import { catchPanic } from \"velt/task\";\nconst r = await catchPanic(async () => [\"b\", \"a\"].sort().join());\nconsole.log(r === null, new Map([[1, [\"a\"]]]).size);\n",
    ),
    (
        "names",
        "function f(x: any): any { return x.concat([1]).length; }\nconsole.log(f([\"a\"]), f([1, 2]), [\"b\", \"a\"].sort().join());\n",
    ),
    // Two programs whose shared bodies (lower/shape/) ask their dictionaries for other entries.
    (
        "cast_views",
        "interface Named { name: string; hello(): string; n?: number }\nconst m: Named = { name: \"a\", hello() { return \"x\"; }, n: 1 };\nconst wide = m as { name?: string; n?: number };\nconst log: string[] = [];\nconst p = new Proxy({ n: 1 }, { set(t: any, key: any, value: any) { log.push(String(key)); t[key] = value; return true; } });\nconsole.log(wide.n, p.n);\n",
    ),
    (
        "proxied",
        "const made = new Proxy({}, {});\nconst p: any = Object.create(null);\np.a = 1;\nconsole.log(p.a);\n",
    ),
    // An object of numbers that one program changes and the other doesn't, and another function
    // that asks about it first.
    (
        "changed",
        "function put<T>(raw: T, k: string, v: any): void { raw[k as keyof T] = v as T[keyof T]; }\nclass Store<T> {\n  constructor(public raw: T) {}\n  setAll(ks: string[], v: any): void { ks.forEach((k) => { this.raw[k as keyof T] = v as T[keyof T]; }); }\n}\nclass Holder { constructor(public data: Record<string, number>) {} }\nconst h = new Holder({ a: 1 });\nconsole.log(JSON.stringify(h.data), Object.keys(h.data).length);\nconst r: Record<string, { n: number }> = {};\nconst o = { n: 1 };\nput<Record<string, { n: number }>>(r, \"b\", { n: 2 });\no.n = 5;\n",
    ),
    (
        "unchanged",
        "type Item = { n: number };\nconst item = (n: number): Item => ({ n });\nconst r: Record<string, Item> = { a: null!, b: item(1) };\nconsole.log({ ...r, d: item(4) }, JSON.stringify(r));\n",
    ),
    // A class on a cycle, whose objects the cycle collector follows.
    (
        "cycle",
        "class Part { next: Part | null = null; names: string[] = [\"b\", \"a\"]; }\nconst p = new Part();\np.next = new Part();\np.next.next = p;\nconsole.log(p.names.sort().join(), new Map([[1, [\"a\"]]]).size, `${1.5}`, parseFloat(\"2.5\"));\n",
    ),
    // One type written as JSON by the program's first generated function, and by its second.
    ("json", "console.log(JSON.stringify([[1, 2], [3]]));\n"),
    (
        "json_second",
        "console.log(JSON.stringify([\"a\"]), JSON.stringify([[1, 2], [3]]));\n",
    ),
];

/// [`PROGRAMS`], lowered with question `drop` left out.
fn programs(drop: Option<&str>) -> (Codes, usize) {
    let dir = test_dir::TestDir::new();
    let mut codes = Codes::new();
    let mut again = 0;
    for (name, src) in PROGRAMS {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, src).unwrap();
        let n = add(&file, dir.path(), drop, &mut codes);
        again += n.unwrap_or_else(|| panic!("{name} does not build"));
    }
    (codes, again)
}

#[test]
fn the_answers_a_function_got_decide_its_code() {
    let (codes, again) = programs(None);
    // Most of std is asked the same in all of them: without this the test compares nothing.
    assert!(again > 1000, "only {again} functions had a version already");
    assert_eq!(wrong(&codes), Vec::<String>::new());
}

/// What the program has elsewhere is no question of a function whose types have nothing to do with
/// it: beside a shaped record, the drop of an error asks what it asks in a program without one, so
/// one kept version serves both.
#[test]
fn a_function_asks_nothing_about_a_record_elsewhere() {
    let plain = "const e = new Error(\"a\");\nconst f = e;\nconsole.log(e.message, f.name);\n";
    let record = "const r: Record<string, number> = { a: 1 };\nconsole.log(r.a);\n";
    let dir = test_dir::TestDir::new();
    let mut found = vec![];
    for (name, more) in [("alone", ""), ("record", record)] {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, format!("{plain}{more}")).unwrap();
        let mut codes = Codes::new();
        add(&file, dir.path(), None, &mut codes).expect("it builds");
        let of = |k: &&(String, String)| {
            k.0.starts_with("_Gobjdrop_") && k.0.ends_with("errors_3a_3aError")
        };
        let mut asked: Vec<&String> = codes.keys().filter(of).map(|k| &k.1).collect();
        asked.dedup();
        assert_eq!(asked.len(), 1, "{name}");
        found.push(asked[0].clone());
    }
    assert_eq!(found[0], found[1]);
}

/// The comparison sees a question that isn't noted.
#[test]
fn a_question_left_out_shows() {
    let (codes, _) = programs(Some("unwind_pads"));
    assert!(!wrong(&codes).is_empty());
}

fn goldens(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy();
        if name.starts_with('_') || name == "errors" {
            continue;
        }
        if path.is_dir() {
            goldens(&path, out);
        } else if name.ends_with(".velt") {
            out.push(path);
        }
    }
}

#[test]
#[ignore = "lowers every golden: by hand, for a change of what lowering asks (lower/record.rs)"]
fn every_golden() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut files = vec![];
    goldens(&root, &mut files);
    files.sort();
    if let Ok(part) = std::env::var("VELT_GOLDEN") {
        files.retain(|f| f.to_string_lossy().contains(&part));
    }
    if let Ok(shard) = std::env::var("VELT_GOLDEN_SHARD") {
        let (i, n) = shard.split_once('/').expect("VELT_GOLDEN_SHARD: <i>/<n>");
        let (i, n): (usize, usize) = (i.parse().unwrap(), n.parse().unwrap());
        files = files.into_iter().skip(i - 1).step_by(n).collect();
    }
    let next = AtomicUsize::new(0);
    let dir = test_dir::TestDir::new();
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let other = std::sync::Mutex::new(vec![]);
    let parts: Vec<(Codes, usize)> = std::thread::scope(|s| {
        let all: Vec<_> = (0..workers)
            .map(|w| {
                let (next, files, dir) = (&next, &files, dir.path().join(w.to_string()));
                let other = &other;
                s.spawn(move || {
                    let mut codes = Codes::new();
                    let mut again = 0;
                    while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        again += add(file, &dir, None, &mut codes).unwrap_or(0);
                        if lowered(file, &dir, false) != lowered(file, &dir, true) {
                            other.lock().unwrap().push(file.clone());
                        }
                    }
                    (codes, again)
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let other = other.into_inner().unwrap();
    assert!(other.is_empty(), "other programs when asked: {other:?}");
    let mut codes = Codes::new();
    let mut again = 0;
    for (part, n) in parts {
        again += n;
        for (k, c) in part {
            codes.entry(k).or_default().extend(c);
        }
    }
    eprintln!("{} versions, {again} uses of one a worker had", codes.len());
    let wrong = wrong(&codes);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What `file` is lowered to, kept or not what its functions ask; `None` where it doesn't build.
fn lowered(file: &Path, dir: &Path, asked: bool) -> Option<Vec<u8>> {
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build").arg(file).args(["--emit", "vir"]);
    c.env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_ASKED");
    if asked {
        c.env("VELT_ASKED", dir.join("asked"));
    }
    let out = c.output().unwrap();
    out.status.success().then_some(out.stdout)
}

/// A build that keeps what its functions ask is the build that doesn't.
#[test]
fn keeping_what_is_asked_changes_no_program() {
    let dir = test_dir::TestDir::new();
    for (name, src) in PROGRAMS {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, src).unwrap();
        let plain = lowered(&file, dir.path(), false).expect("it builds");
        assert!(!plain.is_empty(), "{name}");
        assert!(lowered(&file, dir.path(), true) == Some(plain), "{name}");
    }
}

/// Kinds of question no later build can ask (lower/keep/again.rs): a function that asked one is
/// lowered each time. Keep it short: a new question gets its line in the table there.
const NOT_ASKED_AGAIN: [&str; 8] = [
    // Of a place in a body, not of a definition.
    "called_fn",
    "stores_of_rest",
    // In the order the program came to them.
    "generic_slot",
    "proxy_new",
    "shape",
    // Rare.
    "std_fn",
    "value_wrap",
    "wasm_twin",
];

/// Asked again at the end of the pass, a question has the answer it had.
#[test]
fn a_question_asked_again_has_its_answer() {
    let dir = test_dir::TestDir::new();
    let mut all = 0;
    for (name, src) in PROGRAMS {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, src).unwrap();
        let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
        c.arg("build").arg(&file).args(["--emit", "vir"]);
        c.env("VELT_HOME", dir.path().join("home"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_ASKED", dir.path().join("asked"))
            .env("VELT_ASKED_AGAIN", "1");
        let out = c.output().unwrap();
        assert!(out.status.success(), "{name} does not build");
        for line in String::from_utf8_lossy(&out.stderr).lines() {
            assert!(!line.starts_with("again-wrong"), "{name}: {line}");
            let ["again", what, asked, none, _] = line.split(' ').collect::<Vec<_>>()[..] else {
                continue;
            };
            let known = none == "0" || NOT_ASKED_AGAIN.contains(&what);
            assert!(
                known,
                "{name}: `{what}` can't be asked again: {none} of {asked}"
            );
            all += asked.parse::<usize>().unwrap();
        }
    }
    assert!(all > 100_000, "only {all} questions were asked again");
}

/// Reads that once went round the questions: a function kept with one missing would have been
/// wrong. Each with two programs, the function of std it was found in, and the question it is
/// now; without one, the function is the second program's own.
const READS: [(&str, &str, &str, &str, Option<&str>); 5] = [
    (
        "the frame of a called `async` function",
        "setTimeout(() => console.log(1), 1);\n",
        "class N { s = \"a\"; }\nconst m = new WeakMap<object, string>();\nconst n = new N();\nm.set(n, \"x\");\nsetTimeout(() => console.log(m.get(n)), 1);\n",
        "P6timers",
        Some("frame (std/prelude/timers::fireOnce"),
    ),
    (
        "whether a method is called through its class's table",
        "console.log(new Date(0).toISOString());\n",
        "class Day extends Date { toISOString(): string { return \"day \" + super.toISOString(); } }\nconst d: Date = new Day(0);\nconsole.log(d.toISOString(), new Date(0).toISOString());\n",
        "P4dateN4DateM11toISOString",
        Some("has_header std/prelude/date::Date"),
    ),
    (
        "whether a callee is given its caller's place",
        "const o: any = { a: 1 };\nconsole.log(Reflect.has(o, \"a\"));\n",
        "const o: any = { a: 1 };\nconsole.log(Reflect.has(o, \"a\"));\nclass P { get a(): number { return 1; } }\nconst p: any = new Proxy(new P(), { has(): boolean { return true; } });\nconsole.log(Reflect.has(p, \"a\"));\n",
        "P7reflectN7ReflectM3has",
        Some("tracks_caller "),
    ),
    (
        "what a callee throws",
        "const o: any = { a: 1 };\nconsole.log(Reflect.has(o, \"a\"));\n",
        "const p: any = new Proxy({ a: 1 }, { has(t: any, k: any): boolean { throw new Error(\"no\"); } });\ntry { console.log(Reflect.has(p, \"a\")); } catch (e) { console.log(String(e)); }\n",
        "P7reflectN7ReflectM3has",
        Some("def "),
    ),
    (
        "the program's classes an `any` may hold",
        "const u: any = [1, \"a\"];\nconsole.log(`${u}`);\n",
        "class P { toString(): string { return \"P!\"; } }\nconst u: any = [1, new P()];\nconsole.log(`${u}`);\n",
        "P9any__textN9anyString",
        None,
    ),
];

/// What the functions of `src` with `part` in their symbol asked in the last pass, and whether each
/// is the program's own.
fn asked_by(dir: &Path, name: &str, src: &str, part: &str) -> Vec<(bool, String)> {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let asked = dir.join("asked");
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build").arg(&file).args(["--emit", "vir"]);
    c.env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_ASKED", &asked)
        .env("VELT_ASKED_NAME", name)
        .env("VELT_ASKED_TEXTS", "1");
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = std::fs::read_to_string(asked.join(format!("{name}.asked"))).unwrap();
    (lines.lines())
        .map(|l| l.split(' ').collect::<Vec<_>>())
        .filter(|f| f[0].contains(part) && f[2] != "-")
        .map(|f| {
            let asked = std::fs::read_to_string(asked.join("texts").join(f[3])).unwrap();
            (f[1] != "-", asked)
        })
        .collect()
}

#[test]
fn what_once_went_round_the_questions_is_one() {
    let dir = test_dir::TestDir::new();
    for (i, (read, a, b, part, question)) in READS.into_iter().enumerate() {
        let one = asked_by(dir.path(), &format!("r{i}_a"), a, part);
        let other = asked_by(dir.path(), &format!("r{i}_b"), b, part);
        assert!(!one.is_empty() && !other.is_empty(), "{read}: no {part}");
        let Some(question) = question else {
            assert!(other.iter().any(|(own, _)| *own), "{read}: {part} is kept");
            continue;
        };
        let asks = |all: &[(bool, String)]| -> Vec<String> {
            let mut out: Vec<String> = (all.iter())
                .flat_map(|(_, q)| q.lines())
                .filter(|q| q.starts_with(question))
                .map(String::from)
                .collect();
            out.sort();
            out.dedup();
            out
        };
        assert!(
            !asks(&one).is_empty(),
            "{read}: {part} doesn't ask `{question}`"
        );
        // The others have one answer in both: that they are asked is what was missing.
        if ["has_header", "def "]
            .iter()
            .any(|q| question.starts_with(q))
        {
            assert_ne!(
                asks(&one),
                asks(&other),
                "{read}: the same answers to `{question}`"
            );
        }
    }
}
