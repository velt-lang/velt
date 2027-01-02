//! How much code a debug build of two servers compiles, `examples/http_hello.velt` and
//! `examples/apps/chat`, as numbers nobody has to look for: a chat server's doubled between two
//! releases with no pull request that said so. Two numbers each: functions, and statements, which
//! the time to lower and compile follows.
//!
//! Counted is what the program is lowered to (`--emit vir`), before anything is taken from the
//! build cache, std's cached objects or a prebuilt hook module, and with std checked with it, not
//! as a unit: how much of it a build compiles itself depends on what the machine has built before,
//! and this does not. For one target, so that
//! the counts are the same on each system.
//!
//! `function_counts/<program>.txt` holds the two and how they fall to the modules. A build may
//! have 1 % more or fewer of each. A pull request that brings more says in its description what it
//! brings and why, and writes the files again; one that brings fewer writes them too, so that what
//! it saved stays saved:
//!
//!     VELT_FUNCTION_COUNTS=write cargo test -p veltc --test function_counts
//!
//! The counts are those of a compiler with debug assertions, as CI builds it: a release one counts
//! about 84 functions fewer. A function that a prebuilt module's object serves in a real build is
//! counted like the others, so one that is no longer served does not show here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod no_window;
mod test_dir;

const TARGET: &str = "x86_64-unknown-linux-gnu";

/// How many more or fewer than its file says a program may have, in percent.
const ROOM: usize = 1;

/// What a module has in a program: its functions, and the statements in them, the jumps and
/// returns that end their blocks too.
type Count = [usize; 2];

/// What a [`Count`] counts.
const OF: [&str; 2] = ["functions", "statements"];

/// Per module.
type Counts = BTreeMap<String, Count>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The counts of `program` in a debug build.
fn counts(program: &Path) -> Counts {
    let dir = test_dir::TestDir::new();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(program)
        .args(["--emit", "vir", "--target", TARGET])
        .env("VELT_HOME", dir.path())
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_UNITS", "off")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    counts_of(&String::from_utf8_lossy(&out.stdout))
}

/// The counts of a program's VIR: a statement is a line indented by four in a function's body.
fn counts_of(vir: &str) -> Counts {
    let mut counts = Counts::new();
    let mut module: Option<String> = None;
    for line in vir.lines() {
        if let Some(symbol) = line.strip_prefix("fn#").and_then(symbol) {
            let of = module_of(symbol);
            counts.entry(of.clone()).or_default()[0] += 1;
            module = Some(of);
        } else if line.starts_with('}') {
            module = None;
        } else if let (Some(of), true) = (&module, line.starts_with("    ")) {
            counts.entry(of.clone()).or_default()[1] += 1;
        }
    }
    counts
}

/// The symbol in what follows `fn#`: `12 internal _V4main(ptr) -> unit {`.
fn symbol(line: &str) -> Option<&str> {
    let head = &line[..line.find('(')?];
    head.rsplit(' ').next()
}

/// The module, a folder, a symbol's function is of: `std/net/url` of
/// `_V3stdP3netP3urlP5parseN8parseUrl` (velt_vir `mangle`). What the compiler makes for a type is
/// counted by what it does: `drop glue` of `_Gdrop_…`.
fn module_of(symbol: &str) -> String {
    if let Some(glue) = symbol.strip_prefix("_G") {
        let end = glue.find(|c: char| !c.is_ascii_alphabetic());
        return format!("{} glue", &glue[..end.unwrap_or(glue.len())]);
    }
    let Some(mut rest) = symbol.strip_prefix("_V") else {
        return "other".into();
    };
    let mut path: Vec<String> = vec![];
    while let Some((segment, after)) = segment(rest) {
        path.push(unescaped(segment));
        match after.strip_prefix('P') {
            Some(next) => rest = next,
            // A name with no path before it is the program's own.
            None if path.len() == 1 && !after.starts_with('N') => return "the program".into(),
            None => break,
        }
    }
    // The last one is the file.
    if path.len() > 1 {
        path.pop();
    }
    path.join("/")
}

/// A segment as it was: `__` is `_`, and `_2d` the character of that code, `-`.
fn unescaped(segment: &str) -> String {
    let mut out = String::new();
    let mut rest = segment;
    while let Some((plain, after)) = rest.split_once('_') {
        out.push_str(plain);
        let code = after.get(..2).and_then(|c| u8::from_str_radix(c, 16).ok());
        let (c, skip) = match code {
            Some(c) if !after.starts_with('_') => (char::from(c), 2),
            _ => ('_', usize::from(after.starts_with('_'))),
        };
        out.push(c);
        rest = &after[skip..];
    }
    out + rest
}

/// The first segment of `text`, `3std…`, and what follows it.
fn segment(text: &str) -> Option<(&str, &str)> {
    let digits = text.find(|c: char| !c.is_ascii_digit())?;
    let end = digits + text[..digits].parse::<usize>().ok()?;
    Some((text.get(digits..end)?, &text[end..]))
}

fn total(counts: &Counts) -> Count {
    [0, 1].map(|of| counts.values().map(|c| c[of]).sum())
}

/// What to say of `now` when it is outside the bounds that `before` sets.
fn outside(program: &str, before: &Counts, now: &Counts) -> Option<String> {
    let said: Vec<String> = (0..OF.len())
        .filter_map(|of| outside_in(of, program, before, now))
        .collect();
    (!said.is_empty()).then(|| said.join("\n\n"))
}

/// [`outside`] in one of the two numbers.
fn outside_in(of: usize, program: &str, before: &Counts, now: &Counts) -> Option<String> {
    let (was, is, what) = (total(before)[of], total(now)[of], OF[of]);
    let file = format!("crates/veltc/tests/function_counts/{program}.txt");
    let write = "VELT_FUNCTION_COUNTS=write cargo test -p veltc --test function_counts";
    if is * 100 < was * (100 - ROOM) {
        return Some(format!(
            "a debug build of {program} has {is} {what}, {} fewer than the {was} of {file}. Good: \
             write the files, so that they stay away\n  {write}",
            was - is
        ));
    }
    if is * 100 <= was * (100 + ROOM) {
        return None;
    }
    let mut more: Vec<(usize, &str)> = (now.iter())
        .map(|(module, n)| {
            let had = before.get(module).map_or(0, |b| b[of]);
            (n[of].saturating_sub(had), module.as_str())
        })
        .filter(|(n, _)| *n > 0)
        .collect();
    more.sort_by_key(|&(n, module)| (std::cmp::Reverse(n), module));
    let most: String = (more.iter().take(10))
        .map(|(n, module)| format!("  {n:+6}  {module}\n"))
        .collect();
    Some(format!(
        "a debug build of {program} has {is} {what}, {} more than the {was} of {file}, which may \
         grow by {ROOM} %. Most are in\n\
         {most}\
         They are lowered and compiled in every program like it. If the program can't call them, \
         keep them out (an interface only the code that needs them fills in, a fact of the \
         program). If it needs them, say in the pull request what brings them and why, and run\n  \
         {write}",
        is - was
    ))
}

fn file_of(program: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/function_counts/{program}.txt"))
}

/// The first line of a file of counts.
fn sums(counts: &Counts) -> String {
    let [functions, statements] = total(counts);
    format!("{functions} functions, {statements} statements")
}

/// A file of counts: their sums, then `<functions> <statements> <module>` lines.
fn read(program: &str) -> Counts {
    let text = std::fs::read_to_string(file_of(program)).unwrap();
    let counts: Counts = (text.lines().skip(1))
        .map(|l| {
            let mut parts = l.splitn(3, ' ');
            let mut n = || parts.next().unwrap().parse().unwrap();
            let count = [n(), n()];
            (parts.next().unwrap().to_string(), count)
        })
        .collect();
    assert_eq!(
        text.lines().next(),
        Some(&*sums(&counts)),
        "{program}.txt's sums"
    );
    counts
}

fn write(program: &str, counts: &Counts) {
    let mut text = format!("{}\n", sums(counts));
    for (module, [functions, statements]) in counts {
        text.push_str(&format!("{functions} {statements} {module}\n"));
    }
    std::fs::write(file_of(program), text).unwrap();
}

fn stays_within(program: &str, source: &str) {
    let now = counts(&root().join(source));
    if std::env::var("VELT_FUNCTION_COUNTS").is_ok_and(|v| v == "write") {
        return write(program, &now);
    }
    if let Some(why) = outside(program, &read(program), &now) {
        panic!("{why}");
    }
}

#[test]
fn http_hello_has_no_more_functions() {
    stays_within("http_hello", "examples/http_hello.velt");
}

#[test]
fn chat_has_no_more_functions() {
    stays_within("chat", "examples/apps/chat/src/main.velt");
}

/// A program that uses one more module of std is over its bound, and is told which; with one fewer,
/// it is told to write the files.
#[test]
fn one_module_more_or_fewer_is_told() {
    let dir = test_dir::TestDir::new();
    let hello = dir.path().join("hello.velt");
    std::fs::write(&hello, "console.log(1);\n").unwrap();
    let more = dir.path().join("more.velt");
    let url = "console.log(1, new URL(\"https://a.example/b?c=d\").search);\n";
    std::fs::write(&more, url).unwrap();
    let (before, now) = (counts(&hello), counts(&more));
    assert_eq!(outside("hello", &before, &before), None);
    let said = outside("hello", &before, &now).expect("more than 1 % more functions");
    for (of, what) in OF.into_iter().enumerate() {
        let (was, is) = (total(&before)[of], total(&now)[of]);
        let new = format!("{is} {what}, {} more than the {was}", is - was);
        assert!(said.contains(&new), "{said}");
    }
    assert!(said.contains("  std/net/url\n"), "{said}");
    let said = outside("hello", &now, &before).expect("more than 1 % fewer functions");
    assert!(said.contains(" fewer than the "), "{said}");
}

#[test]
fn a_function_s_statements_are_counted() {
    let vir = "static#0 x {\n    1_u8\n}\n\
               fn#0 internal _V3stdP3cliP4argsN3get(ptr) -> unit {\n  param _0: ptr\n  let _1: u8\n  \
               bb0:\n    _1 = 1_u8\n    return\n}\n\
               fn#1 internal _Gdrop_4text(ptr) -> unit {\n  bb0:\n    return\n}\n";
    let of = |module: &str| counts_of(vir).get(module).copied();
    assert_eq!(of("std/cli"), Some([1, 2]));
    assert_eq!(of("drop glue"), Some([1, 1]));
    assert_eq!(total(&counts_of(vir)), [2, 3]);
}

#[test]
fn a_symbol_tells_its_module() {
    let of = [
        ("_V3stdP3netP3urlP5parseN8parseUrl", "std/net/url"),
        ("_V3stdP4langP5hooksP8str__keyN9strEquals", "std/lang/hooks"),
        (
            "_V4veltP3netP4httpP6serverP5serveN5serve_T3u32$poll",
            "velt/net/http/server",
        ),
        ("_V13_3cmade_3e__aP1bN1c", "<made>_a"),
        ("_Gdrop_53Option_3cfn_28_29", "drop glue"),
        ("_V4main$poll", "the program"),
        ("velt_main", "other"),
    ];
    for (symbol, module) in of {
        assert_eq!(module_of(symbol), module, "{symbol}");
    }
    assert_eq!(
        symbol("12 internal _V4main$poll(ptr) -> u32 {"),
        Some("_V4main$poll")
    );
}
