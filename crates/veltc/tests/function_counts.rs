//! How many functions a debug build of two servers compiles, `examples/http_hello.velt` and
//! `examples/apps/chat`, as a count nobody has to look for: a chat server's doubled between two
//! releases with no pull request that said so.
//!
//! Counted are the functions the program is lowered to (`--emit vir`), before any is taken from the
//! build cache, std's cached objects or a prebuilt hook module: how many of them a build compiles
//! itself depends on what the machine has built before, and this does not. For one target, so that
//! the count is the same on each system.
//!
//! `function_counts/<program>.txt` holds the count and how it falls to the modules. A build may have
//! 1 % more. A pull request that brings more says in its description what it brings and why, and
//! writes the files again; one that brings fewer writes them too, so that what it saved stays saved:
//!
//!     VELT_FUNCTION_COUNTS=write cargo test -p veltc --test function_counts

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod no_window;
mod test_dir;

const TARGET: &str = "x86_64-unknown-linux-gnu";

/// How much more than its file says a program may have, in percent.
const ROOM: usize = 1;

/// Functions per module.
type Counts = BTreeMap<String, usize>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The functions of `program` in a debug build.
fn functions(program: &Path) -> Counts {
    let dir = test_dir::TestDir::new();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(program)
        .args(["--emit", "vir", "--target", TARGET])
        .env("VELT_HOME", dir.path())
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let mut counts = Counts::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(symbol) = line.strip_prefix("fn#").and_then(symbol) {
            *counts.entry(module_of(symbol)).or_default() += 1;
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
/// `_V3stdP3netP3urlP5parseN8parseUrl` (velt_vir `mangle`). What the compiler makes for a type is counted by what it does:
/// `drop glue` of `_Gdrop_…`.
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
        path.push(segment.replace("__", "_").replace("_2d", "-"));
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

/// The first segment of `text`, `3std…`, and what follows it.
fn segment(text: &str) -> Option<(&str, &str)> {
    let digits = text.find(|c: char| !c.is_ascii_digit())?;
    let end = digits + text[..digits].parse::<usize>().ok()?;
    Some((text.get(digits..end)?, &text[end..]))
}

fn total(counts: &Counts) -> usize {
    counts.values().sum()
}

/// What to say of `now` when it is over the bound that `before` sets.
fn over(program: &str, before: &Counts, now: &Counts) -> Option<String> {
    let (was, is) = (total(before), total(now));
    if is * 100 <= was * (100 + ROOM) {
        return None;
    }
    let mut more: Vec<(usize, &str)> = (now.iter())
        .map(|(module, n)| {
            let had = before.get(module).copied().unwrap_or(0);
            (n.saturating_sub(had), module.as_str())
        })
        .filter(|(n, _)| *n > 0)
        .collect();
    more.sort_by_key(|&(n, module)| (std::cmp::Reverse(n), module));
    let most: String = (more.iter().take(10))
        .map(|(n, module)| format!("  {n:+5}  {module}\n"))
        .collect();
    Some(format!(
        "a debug build of {program} has {is} functions, {} more than the {was} of \
         crates/veltc/tests/function_counts/{program}.txt, which may grow by {ROOM} %. Most are in\n\
         {most}\
         Each is lowered and compiled in every program like it. If the program can't call them, \
         keep them out (an interface only the code that needs them fills in, a fact of the \
         program). If it needs them, say in the pull request what brings them and why, and run\n  \
         VELT_FUNCTION_COUNTS=write cargo test -p veltc --test function_counts",
        is - was
    ))
}

fn file_of(program: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/function_counts/{program}.txt"))
}

/// A file of counts: `<n> <module>` lines, their sum first.
fn read(program: &str) -> Counts {
    let text = std::fs::read_to_string(file_of(program)).unwrap();
    let counts: Counts = (text.lines().skip(1))
        .map(|l| {
            let (n, module) = l.trim_start().split_once(' ').unwrap();
            (module.to_string(), n.parse().unwrap())
        })
        .collect();
    let sum = format!("{} functions", total(&counts));
    assert_eq!(text.lines().next(), Some(&*sum), "{program}.txt's sum");
    counts
}

fn write(program: &str, counts: &Counts) {
    let mut text = format!("{} functions\n", total(counts));
    for (module, n) in counts {
        text.push_str(&format!("{n} {module}\n"));
    }
    std::fs::write(file_of(program), text).unwrap();
}

fn stays_within(program: &str, source: &str) {
    let now = functions(&root().join(source));
    if std::env::var("VELT_FUNCTION_COUNTS").is_ok_and(|v| v == "write") {
        return write(program, &now);
    }
    if let Some(why) = over(program, &read(program), &now) {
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

/// A program that uses one more module of std is over, and is told which.
#[test]
fn one_more_module_is_told() {
    let dir = test_dir::TestDir::new();
    let hello = dir.path().join("hello.velt");
    std::fs::write(&hello, "console.log(1);\n").unwrap();
    let more = dir.path().join("more.velt");
    let url = "console.log(1, new URL(\"https://a.example/b?c=d\").search);\n";
    std::fs::write(&more, url).unwrap();
    let (before, now) = (functions(&hello), functions(&more));
    assert_eq!(over("hello", &before, &before), None);
    let said = over("hello", &before, &now).expect("more than 1 % more functions");
    let new = format!(
        "{} more than the {}",
        total(&now) - total(&before),
        total(&before)
    );
    assert!(said.contains(&new), "{said}");
    assert!(said.contains("  std/net/url\n"), "{said}");
}

#[test]
fn a_symbol_tells_its_module() {
    let of = [
        ("_V3stdP3netP3urlP5parseN8parseUrl", "std/net/url"),
        ("_V3stdP4langP5hooksP8str__keyN9strEquals", "std/lang/hooks"),
        ("_V13http_2dserverP5serveN5serve_T3u32$poll", "http-server"),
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
