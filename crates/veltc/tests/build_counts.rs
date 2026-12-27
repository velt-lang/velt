//! How much the compiler does for a set of programs that look like what people write, as whole
//! numbers nobody has to look for (#7816): the check of a large program came to walk its source more
//! than twice as often between two releases, and to start over 20 times instead of a few, with no
//! pull request that said so. An answer may stay right while the work for it doubles, and a time on a
//! shared machine doesn't tell.
//!
//! Counted by the compiler itself (`VELT_COUNTS=1`, `velt_common::work_counts`):
//! - `rounds`: how often the check of the whole program started;
//! - `std lines` and `std functions`: what it loaded of std, and the bodies of std it checked, each as
//!   often as it did;
//! - `items`, `blocks` and `exprs` of the source, and `checked` blocks and `chk exprs`: how many its
//!   walks came by. A walk more over the program adds what the program has, a question more that is
//!   asked of each expression and looks at what is in it adds expressions alone;
//! - `lowered`: the functions lowered, each as often as it was;
//! - `to clang`: lines of LLVM's text, in a release build.
//!
//! `build_counts/table.txt` holds them. Rounds are what it says; of the others a command may have 1 %
//! more or fewer. A pull request that brings more says in its description what it brings and why, and
//! writes the table again; one that brings fewer writes it too, so that what it saved stays saved:
//!
//!     VELT_BUILD_COUNTS=write cargo test --workspace --test build_counts
//!
//! They are the same on every machine: the compiler is an installed one with nothing in its build
//! cache, and all is for one target. Building a program's own source generator is counted with the
//! program (`generator`); std's come built with a toolchain. `whole` is a command that checks std with the program; `first`
//! one that starts from the unit of std a toolchain has, the first command after the installation;
//! `edited` the same again after one, with a function more in the program. A unit is for one target and
//! a release build needs a clang for it, so all but `whole` checks and debug builds are counted on x86-64
//! Linux only.
//!
//! Only a debug build of the compiler counts, as CI has. A program somebody finds slow to build gets a
//! row here with the change that mends it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

mod installed;
mod no_window;
mod test_dir;

const TARGET: &str = "x86_64-unknown-linux-gnu";

/// How many more or fewer than the table says a command may have, in percent.
const ROOM: usize = 1;

/// The counters, as the compiler names them, and the table's columns.
const COUNTERS: [(&str, &str); 10] = [
    ("rounds", "rounds"),
    ("std lines loaded", "std lines"),
    ("std functions checked", "std functions"),
    ("source items walked", "items"),
    ("source blocks walked", "blocks"),
    ("source expressions walked", "exprs"),
    ("checked blocks walked", "checked"),
    ("checked expressions walked", "chk exprs"),
    ("functions lowered", "lowered"),
    ("lines to clang", "to clang"),
];

type Counts = [usize; COUNTERS.len()];

/// The programs, by name: a file of the repository, or `None` for one of [`generated`].
const PROGRAMS: [(&str, Option<&str>); 9] = [
    ("hello", None),
    ("read_file", None),
    ("regex", None),
    ("json_service", None),
    ("classes", None),
    ("generator", None),
    ("wordfreq", Some("examples/wordfreq.velt")),
    ("http_hello", Some("examples/http_hello.velt")),
    ("chat", Some("examples/apps/chat/src/main.velt")),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A copy of program `name` in `dir`, with what it is made of beside it as in the repository.
fn put(dir: &Path, name: &str, file: Option<&str>) -> PathBuf {
    let program = dir.join(file.unwrap_or("main.velt"));
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    if name == "generator" {
        std::fs::write(dir.join("fields.velt"), FIELDS).unwrap();
    }
    let Some(file) = file else {
        std::fs::write(&program, generated(name)).unwrap();
        return program;
    };
    if let Some(app) = file.strip_suffix("/src/main.velt") {
        installed::copy_tree(&root().join(app), &dir.join(app));
    } else {
        for f in [file, "examples/package.velt", "examples/velt.lock.json"] {
            std::fs::copy(root().join(f), dir.join(f)).unwrap();
        }
    }
    let package = "packages/http-server";
    installed::copy_tree(&root().join(package), &dir.join(package));
    program
}

fn generated(name: &str) -> String {
    match name {
        "hello" => "console.log(\"hello\");\n".into(),
        "read_file" => "import { readFile } from \"velt/fs\";\n\
                        const text = await readFile(\"a.txt\");\n\
                        console.log(text.split(\"\\n\").length);\n"
            .into(),
        "regex" => "console.log(/a(b+)/.exec(\"abb\")?.[1] ?? \"\");\n".into(),
        "json_service" => json_service(40),
        "classes" => classes(400),
        "generator" => "export declare generated(\"./fields\") function fields<T>(): string;\n\
                        class Point {\n  x = 1;\n  y = 2;\n}\n\
                        console.log(fields<Point>());\n"
            .into(),
        _ => panic!("no program {name}"),
    }
}

/// The source generator of the program `generator`.
const FIELDS: &str = "import { InstanceRequest, Output } from \"velt/generate\";\n\
                      export function fields(req: InstanceRequest, out: Output): void {\n\
                      \x20 const names = req.model.type(req.args[0]).fields.map((f) => f.name);\n\
                      \x20 out.line(`return ${out.literal(names.join())};`);\n}\n";

/// `n` kinds of records that are read from JSON, changed and written.
fn json_service(n: usize) -> String {
    let mut s = String::new();
    for i in 0..n {
        write!(
            s,
            "interface Order{i} {{ id: number; name: string; lines: {{ sku: string; count: number }}[]; note?: string }}\n\
             class Orders{i} {{\n  private byId = new Map<number, Order{i}>();\n\
             \x20 add(text: string): string {{\n    const o = JSON.parse<Order{i}>(text);\n    \
             if (o.lines.length === 0) throw new Error(`order ${{o.id}} is empty`);\n    \
             this.byId.set(o.id, o);\n    return JSON.stringify(o);\n  }}\n\
             \x20 total(): number {{\n    let sum = 0;\n    \
             for (const o of this.byId.values()) for (const l of o.lines) sum += l.count;\n    \
             return sum + {i};\n  }}\n}}\n"
        )
        .unwrap();
    }
    s.push_str("let all = 0;\n");
    for i in 0..n {
        write!(
            s,
            "const orders{i} = new Orders{i}();\n\
             orders{i}.add('{{\"id\":{i},\"name\":\"a\",\"lines\":[{{\"sku\":\"x\",\"count\":2}}]}}');\n\
             all += orders{i}.total();\n"
        )
        .unwrap();
    }
    s.push_str("console.log(all);\n");
    s
}

/// `n` plain classes of ten lines, each used by the next one: 4,000 lines with nothing else in them.
fn classes(n: usize) -> String {
    let mut s = String::from("class Part0 {\n  value(): number {\n    return 1;\n  }\n}\n");
    for i in 1..=n {
        let before = i - 1;
        write!(
            s,
            "class Part{i} {{\n  count = {i};\n  names: string[] = [];\n  \
             constructor(private before: Part{before}) {{}}\n\
             \x20 value(): number {{\n    \
             if (this.count > 2) this.names.push(\"n\" + this.count);\n    \
             return this.before.value() + this.names.length;\n  }}\n}}\n"
        )
        .unwrap();
    }
    s.push_str("const part0 = new Part0();\n");
    for i in 1..=n {
        writeln!(s, "const part{i} = new Part{i}(part{});", i - 1).unwrap();
    }
    writeln!(s, "console.log(part{n}.value());").unwrap();
    s
}

/// Where a command starts from (module docs).
#[derive(Clone, Copy, PartialEq)]
enum From {
    Whole,
    First,
    Edited,
}

/// One command: its name in the table and its arguments.
struct Command {
    name: &'static str,
    args: &'static [&'static str],
    from: From,
}

const fn command(name: &'static str, args: &'static [&'static str], from: From) -> Command {
    Command { name, args, from }
}

const BUILD: &[&str] = &["build", "--emit", "vir"];

const COMMANDS: [Command; 7] = [
    command("check whole", &["check"], From::Whole),
    command("check first", &["check"], From::First),
    command("check edited", &["check"], From::Edited),
    command("build whole", BUILD, From::Whole),
    command("build first", BUILD, From::First),
    command("build edited", BUILD, From::Edited),
    command(
        "release whole",
        &["build", "--release", "--emit", "obj"],
        From::Whole,
    ),
];

/// What an edit adds to a program.
const MORE: &str = "\nfunction addedByTheEdit(n: number): number {\n  return n + 1;\n}\n";

impl Command {
    /// Any system can check and lower for [`TARGET`]; the rest needs to be it (module docs).
    fn runs_here(&self) -> bool {
        let release = self.args.contains(&"--release");
        !(self.from != From::Whole || release)
            || cfg!(all(target_os = "linux", target_arch = "x86_64"))
    }

    /// Is `program` counted with it? Clang takes a minute for a release build of the chat server.
    fn counts_program(&self, program: &str) -> bool {
        !self.args.contains(&"--release") || program != "chat"
    }

    /// What the compiler of the toolchain in `prefix` counts for it with `program`, in directory
    /// `dir`, which has a copy of the program's own.
    fn counts(&self, program: &Path, dir: &Path, prefix: &Path) -> Result<Counts, String> {
        let first = self.run(program, dir, prefix);
        if self.from != From::Edited {
            return first;
        }
        first?;
        let text = std::fs::read_to_string(program).unwrap();
        std::fs::write(program, text + MORE).unwrap();
        self.run(program, dir, prefix)
    }

    fn run(&self, program: &Path, dir: &Path, prefix: &Path) -> Result<Counts, String> {
        let program = program.to_string_lossy();
        let object = dir.join("out.o");
        let object = object.to_string_lossy();
        let cache = dir.join("cache");
        let cache = cache.to_string_lossy();
        let mut args = self.args.to_vec();
        args.extend([&*program, "--target", TARGET]);
        if self.args.contains(&"obj") {
            args.extend(["-o", &object]);
        }
        let by_unit = self.from != From::Whole;
        let env = [
            // Its own, with nothing in it.
            ("VELT_BUILD_CACHE", &*cache),
            // Nothing goes on in the background.
            ("VELT_CACHE_WARM", "off"),
            ("VELT_UNITS", if by_unit { "always" } else { "off" }),
            ("VELT_UNITS_SAY", "1"),
            ("VELT_COUNTS", "1"),
        ];
        let out = installed::velt_with(prefix, dir, &dir.join("home"), &args, &env);
        let err = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            return Err(format!("it failed:\n{err}"));
        }
        if by_unit && !err.contains("std's unit loaded from disk") {
            return Err(format!("it didn't start from std's unit:\n{err}"));
        }
        counts_in(&err)
    }
}

/// The counts in what a command said. One that is missing is an error, not nothing.
fn counts_in(said: &str) -> Result<Counts, String> {
    let mut counts = Counts::default();
    for (n, (name, _)) in counts.iter_mut().zip(COUNTERS) {
        let mut found = said.lines().filter_map(|l| {
            let (number, what) = l.strip_prefix("velt-counts: ")?.split_once(' ')?;
            (what == name).then(|| number.parse::<usize>().ok())?
        });
        *n = (found.next()).ok_or_else(|| format!("no count of {name} in:\n{said}"))?;
    }
    Ok(counts)
}

fn table_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/build_counts/table.txt")
}

/// The rows of the table: a program, a command, and its counts.
type Rows = Vec<(String, String, Counts)>;

fn written(rows: &Rows) -> String {
    let mut s = format!("{:<13} {:<14}", "program", "command");
    for (_, column) in COUNTERS {
        write!(s, " {column:>13}").unwrap();
    }
    s.push('\n');
    for (program, command, counts) in rows {
        write!(s, "{program:<13} {command:<14}").unwrap();
        for n in counts {
            write!(s, " {n:>13}").unwrap();
        }
        s.push('\n');
    }
    s
}

fn read(table: &str) -> Rows {
    let row = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (names, numbers) = words.split_at(words.len().checked_sub(COUNTERS.len())?);
        let [program, command @ ..] = names else {
            return None;
        };
        let numbers: Vec<usize> = (numbers.iter())
            .map(|n| n.parse().ok())
            .collect::<Option<_>>()?;
        let counts = Counts::try_from(numbers).ok()?;
        Some((program.to_string(), command.join(" "), counts))
    };
    (table.lines().skip(1))
        .map(|l| row(l).unwrap_or_else(|| panic!("no row of the table: {l}")))
        .collect()
}

/// What of `now` is not what the table says: `None` when all of it is.
fn differs(was: &Counts, now: &Counts) -> Option<String> {
    let off = |i: usize| {
        let room = if i == 0 { 0 } else { was[i] * ROOM / 100 };
        now[i].abs_diff(was[i]) > room
    };
    let said: Vec<String> = (0..COUNTERS.len())
        .filter(|&i| off(i))
        .map(|i| format!("{} {} (the table: {})", now[i], COUNTERS[i].1, was[i]))
        .collect();
    (!said.is_empty()).then(|| said.join(", "))
}

#[test]
fn the_compiler_does_no_more_for_a_program_than_the_table_says() {
    let tmp = test_dir::TestDir::new();
    let prefix = installed::install(tmp.path()).expect("cargo build -p velt_support");
    // What a toolchain is packaged with (scripts/package.sh).
    for (what, dir) in [
        ("generator-host", "generate-host"),
        ("std-snapshot", "std-snapshot"),
        ("std-unit", "std-unit"),
    ] {
        let out = prefix.join("lib").join(dir);
        let args = ["cache", what, "--out", &*out.to_string_lossy()];
        let env = [("VELT_BUILD_CACHE", "off")];
        let home = tmp.path().join("home");
        let made = installed::velt_with(&prefix, tmp.path(), &home, &args, &env);
        let said = String::from_utf8_lossy(&made.stderr);
        assert!(made.status.success(), "{what}: {said}");
    }

    let jobs: Vec<(&str, Option<&str>, &Command)> = (PROGRAMS.iter())
        .flat_map(|(name, file)| COMMANDS.iter().map(move |c| (*name, *file, c)))
        .filter(|(name, _, c)| c.runs_here() && c.counts_program(name))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((name, file, command)) = jobs.get(i) else {
                    break;
                };
                let dir = tmp.path().join(format!("job{i}"));
                let program = put(&dir, name, *file);
                let counts = command.counts(&program, &dir, &prefix);
                done.lock().unwrap()[i] = Some(counts);
            });
        }
    });
    let (mut rows, mut wrong): (Rows, Vec<String>) = (vec![], vec![]);
    for ((name, _, command), counts) in jobs.iter().zip(done.into_inner().unwrap()) {
        match counts.expect("counted") {
            Ok(counts) => rows.push((name.to_string(), command.name.to_string(), counts)),
            Err(e) => wrong.push(format!("{name}, {}: {e}", command.name)),
        }
    }
    let write = std::env::var_os("VELT_BUILD_COUNTS").is_some_and(|v| v == "write");
    if write && wrong.is_empty() {
        assert!(
            COMMANDS.iter().all(Command::runs_here),
            "written on x86-64 Linux, which has every row"
        );
        std::fs::write(table_path(), written(&rows)).unwrap();
        return;
    }
    let table = read(&std::fs::read_to_string(table_path()).unwrap_or_default());
    for (name, command, now) in &rows {
        match table.iter().find(|(n, c, _)| n == name && c == command) {
            Some((_, _, was)) => {
                if let Some(what) = differs(was, now) {
                    wrong.push(format!("{name}, {command}: {what}"));
                }
            }
            None => wrong.push(format!("{name}, {command}: the table has no row for it")),
        }
    }
    let known = |name: &str, command: &str| {
        let counted = |c: &Command| c.name == command && c.counts_program(name);
        PROGRAMS.iter().any(|(n, _)| *n == name) && COMMANDS.iter().any(counted)
    };
    for (name, command, _) in table.iter().filter(|(n, c, _)| !known(n, c)) {
        wrong.push(format!(
            "{name}, {command}: a row of the table that nothing counts"
        ));
    }
    assert!(
        wrong.is_empty(),
        "the compiler does more or less than build_counts/table.txt says. If that is what the change \
         is for, say so in its description and write the table again (VELT_BUILD_COUNTS=write cargo \
         test --workspace --test build_counts). If the change has nothing to do with it, the table may \
         be behind main, by changes that each stayed within the {ROOM} %: write it again on main:\n{}",
        wrong.join("\n")
    );
}

/// The test finds what it is for: one round more, a walk more, a count that is gone.
#[test]
fn a_count_that_grows_is_found() {
    let was: Counts = [
        2, 30_000, 1_000, 5_000, 8_000, 40_000, 9_000, 60_000, 700, 0,
    ];
    assert_eq!(differs(&was, &was), None);
    let with = |i: usize, n: usize| {
        let mut now = was;
        now[i] = n;
        differs(&was, &now)
    };
    assert_eq!(with(0, 3).unwrap(), "3 rounds (the table: 2)");
    assert!(with(0, 1).is_some(), "fewer is written too");
    assert_eq!(with(1, 30_300), None, "within the room");
    assert!(with(1, 30_301).is_some());
    assert!(with(3, 5_051).is_some());
    assert!(with(5, 40_401).is_some());
    assert!(with(9, 1).is_some());

    let rows: Rows = vec![("hello".into(), "check whole".into(), was)];
    assert_eq!(read(&written(&rows)), rows);

    let said: String = (COUNTERS.iter().zip(1..))
        .map(|((name, _), n)| format!("velt-counts: {n} {name}\n"))
        .collect();
    assert_eq!(counts_in(&said).unwrap(), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    let less = said.replace("functions lowered", "functions");
    assert!(counts_in(&less).unwrap_err().contains("functions lowered"));
}
