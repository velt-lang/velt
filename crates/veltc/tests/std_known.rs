//! A check that knows std's functions without their bodies (velt_sema `std_known`, #2501) says
//! what one that looks at every body says. A wrong answer in the table would be an error a
//! program doesn't get, so the goldens' checks are compared: a sample here, all of them in the
//! nightly (`VELT_STD_KNOWN_ALL=1`, in shards by `VELT_GOLDEN_SHARD=<i>/<n>`).

mod no_window;
mod std_copy;
mod test_dir;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, SystemTime};

/// The tests' module of std: `careful` throws what `inner` does, which nothing says.
const PROBE: &str = "\
export class ProbeError extends Error {}
export interface Extra { n: number }
export function careful(n: number): number { return inner(n) + 1; }
function inner(n: number): number { return deep(n); }
function deep(n: number): number { if (n > 3) { throw new ProbeError(\"n\"); } return n; }
";

/// A program that is right only while `careful` throws a `ProbeError` alone.
const USES_PROBE: &str = "\
import { careful, ProbeError } from \"velt/probe\";
function f(): number throws ProbeError { return careful(1); }
function main() { try { console.log(f()); } catch (e) { console.log(e.message); } }
";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A std with the table beside it, as a toolchain has both, and a build cache of its own.
struct Toolchain {
    dir: test_dir::TestDir,
    std: PathBuf,
}

impl Toolchain {
    fn new() -> Toolchain {
        let dir = test_dir::TestDir::new();
        let std = std_copy::with_probe(dir.path(), PROBE);
        let t = Toolchain { dir, std };
        let made = t
            .velt(&["cache", "std-snapshot", "--out"])
            .arg(t.table().parent().unwrap())
            .output()
            .unwrap();
        let said = text(&made.stderr);
        assert!(made.status.success(), "{said}");
        assert!(said.contains("wrote what std's functions throw"), "{said}");
        t
    }

    fn table(&self) -> PathBuf {
        self.dir.path().join("lib/std-snapshot/std.known")
    }

    fn velt(&self, args: &[&str]) -> Command {
        let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
        c.args(args)
            .current_dir(repo())
            .stdin(Stdio::null())
            .env("VELT_STD", &self.std)
            .env("VELT_HOME", self.dir.path().join("home"))
            .env("VELT_BUILD_CACHE", self.dir.path().join("cache"))
            .env("VELT_STD_KNOWN_TRACE", "1")
            .env_remove("VELT_STD_KNOWN")
            .env("VELT_UNITS", "off")
            .env_remove("VELT_STD_SUMMARY_EAGER")
            .env_remove("VELT_CHECK_ALL_STD")
            .env_remove("VELT_EAGER_STD");
        c
    }

    /// `velt check` of `file`: what it says of the table, and its answer.
    fn check(&self, file: &Path) -> (String, Answer) {
        answer(self.velt(&["check"]).arg(file).output().unwrap())
    }

    /// The same without the table.
    fn check_bodies(&self, file: &Path) -> Answer {
        let mut c = self.velt(&["check"]);
        let (trace, answer) = answer(c.env("VELT_STD_KNOWN", "off").arg(file).output().unwrap());
        assert_eq!(trace, "");
        answer
    }

    /// The same with std and the packages in one unit of its own, which keeps what the table tells
    /// (velt_sema `std_known::unit`): whether the unit came from disk, and the answer.
    fn check_by_units(&self, file: &Path) -> (bool, Answer) {
        let mut c = self.velt(&["check"]);
        c.env("VELT_UNITS", "2")
            .env("VELT_UNITS_PACKAGES", "all")
            .env("VELT_UNITS_DISK", self.dir.path().join("units"))
            .env("VELT_UNITS_MAKE", "1")
            .env_remove("VELT_UNITS_FREEZE");
        let (_, (code, out, said)) = answer(c.arg(file).output().unwrap());
        let (units, rest): (Vec<&str>, Vec<&str>) = said
            .split('\n')
            .partition(|l| l.starts_with("velt-units: "));
        let served = units.iter().any(|l| l.contains("loaded from disk"));
        (served, (code, out, rest.join("\n")))
    }

    /// Checks `file` both ways, which must give one answer: what it says of the table, and it.
    fn same(&self, file: &Path) -> (String, Answer) {
        let (trace, with) = self.check(file);
        assert_eq!(with, self.check_bodies(file), "{trace}");
        (trace, with)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

/// A check's exit status, standard output and diagnostics.
type Answer = (Option<i32>, String, String);

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\r', "")
}

/// A check's output with what it says of the table taken out, which comes first.
fn answer(o: Output) -> (String, Answer) {
    let (trace, rest): (Vec<String>, Vec<String>) = (text(&o.stderr).lines())
        .map(str::to_string)
        .partition(|l| l.starts_with("velt-std-known: "));
    (
        trace.join("\n"),
        (o.status.code(), text(&o.stdout), rest.join("\n")),
    )
}

/// The table is taken for the std it was made from alone. Without one, with one that is damaged
/// or another compiler's, and with one of another std, a check looks at the bodies: it is right
/// about the std it has, and says nothing of the table.
#[test]
fn only_the_table_of_this_std_is_used() {
    let t = Toolchain::new();
    let main = t.write("main.velt", USES_PROBE);
    let ok = (Some(0), String::new(), String::new());
    // From the first check on, with a cache that has nothing yet and with one that has.
    for _ in 0..2 {
        let (trace, said) = t.same(&main);
        assert!(trace.ends_with("std.known: used"), "{trace}");
        assert_eq!(said, ok);
    }
    // A build lowers the bodies it checks: it takes no table.
    let built = t
        .velt(&["build", "--emit", "vir", "-o"])
        .arg(t.dir.path().join("out.vir"))
        .arg(&main)
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", text(&built.stderr));
    assert!(!text(&built.stderr).contains("velt-std-known"));

    let whole = std::fs::read(t.table()).unwrap();
    let mut changed = whole.clone();
    let middle = whole.len() / 2;
    changed[middle] ^= 1;
    let mut other_compiler = whole.clone();
    other_compiler[9] ^= 1;
    for bad in [&whole[..middle], &[], &changed, &other_compiler] {
        std::fs::write(t.table(), bad).unwrap();
        let (trace, said) = t.same(&main);
        assert!(trace.contains("damaged, or another compiler's"), "{trace}");
        assert_eq!(said, ok);
    }
    std::fs::remove_file(t.table()).unwrap();
    assert_eq!(t.same(&main), (String::new(), ok.clone()));
    std::fs::write(t.table(), &whole).unwrap();
    assert!(t.same(&main).0.ends_with("used"));

    // A std edited since: what `careful` throws has changed, two calls down.
    let probe = t.std.join("probe/index.velt");
    let edited = PROBE.replace("throw new ProbeError(\"n\")", "throw new RangeError(\"n\")");
    std::fs::write(&probe, edited).unwrap();
    let (trace, (code, _, said)) = t.same(&main);
    assert!(trace.contains("made from another std/probe"), "{trace}");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("RangeError"), "{said}");
    // An edit that says nothing else, of a module the program doesn't name.
    std::fs::write(&probe, PROBE).unwrap();
    assert!(t.same(&main).0.ends_with("used"));
    let prelude = t.std.join("prelude/array.velt");
    let mut more = std::fs::read_to_string(&prelude).unwrap();
    more.push_str("// edited\n");
    std::fs::write(&prelude, more).unwrap();
    let (trace, said) = t.same(&main);
    assert!(
        trace.contains("made from another std/prelude/array"),
        "{trace}"
    );
    assert_eq!(said, ok);
}

/// A std module that comes in while the program is checked and is another than the table's: the
/// check starts again without the table.
#[test]
fn a_demanded_module_of_another_std_gives_the_table_up() {
    let t = Toolchain::new();
    // The walk of a value held as `any` (velt_sema `for_any`), which no import names.
    let main = t.write(
        "main.velt",
        "function main() { const a: any = [1, 2]; for (const x of a) { console.log(x); } }\n",
    );
    let (trace, first) = t.same(&main);
    assert!(trace.ends_with("used"), "{trace}");
    let demanded = t.std.join("lang/hooks/any_walk.velt");
    let mut more = std::fs::read_to_string(&demanded).unwrap();
    more.push_str("// edited\n");
    std::fs::write(&demanded, more).unwrap();
    let (trace, second) = t.same(&main);
    assert!(
        trace.contains("given up: demanded another std/lang/hooks/any_walk"),
        "{trace}"
    );
    assert!(trace.contains("made from another"), "{trace}");
    assert_eq!(first, second);
}

/// What a type's operator throws, and std's functions that use it, is the program's to say: with
/// `velt/ops` loaded, all types' `/` share an error type, `BigInt`'s `RangeError` too, and without
/// it a vector's throws nothing. std's table and its unit are made of every module, for both.
#[test]
fn operators_throw_what_the_program_s_modules_say() {
    let t = Toolchain::new();
    let unit = "function unit(f: f32): Vec2f throws never { return vec2f(f, f).normalize(); }\n\
                console.log(unit(1).x, (BigInt(6) / BigInt(3)).toString());\n";
    let without = format!("import {{ vec2f, Vec2f }} from \"velt/gpu\";\n{unit}");
    let with = format!(
        "import {{ Div }} from \"velt/ops\";\n{without}\
         function over<T extends Div<T, T>>(a: T, b: T): T {{ return a / b; }}\n\
         try {{ console.log(over(BigInt(1), BigInt(0)).toString()); }} catch (e) {{}}\n"
    );
    for (name, src, accepted) in [("without", &without, true), ("with", &with, false)] {
        let file = t.dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, src).unwrap();
        let (trace, whole) = t.same(&file);
        assert_eq!(whole.0 == Some(0), accepted, "{name}: {trace}\n{}", whole.2);
        for _ in 0..2 {
            assert_eq!(t.check_by_units(&file).1, whole, "{name}");
        }
    }
}

/// A program with much of std takes what the table knows of functions that run code of modules it
/// doesn't load, hooks of the language, as long as those are the table's too; a small one doesn't
/// look at them.
#[test]
fn a_hook_of_another_std_that_isnt_loaded_is_noticed() {
    let t = Toolchain::new();
    let beyond = "with what is beyond the loaded modules";
    let small = t.write("small.velt", USES_PROBE);
    assert!(!t.same(&small).0.contains(beyond));
    let main = t.write(
        "main.velt",
        "async function main() {\n  const r = await fetch(\"https://localhost:1/\");\n  \
         console.log(r.status, await r.text());\n}\n",
    );
    let (trace, first) = t.same(&main);
    assert!(trace.contains(beyond) && trace.ends_with("used"), "{trace}");
    let hook = t.std.join("lang/hooks/date_zone_name.velt");
    let whole = std::fs::read_to_string(&hook).unwrap();
    std::fs::write(&hook, format!("{whole}// edited\n")).unwrap();
    let (trace, second) = t.same(&main);
    assert!(
        trace
            .contains("not beyond what is loaded: made from another std/lang/hooks/date_zone_name"),
        "{trace}"
    );
    // The table is still good for the rest.
    assert!(
        !trace.contains(beyond) && trace.ends_with("used"),
        "{trace}"
    );
    assert_eq!(first, second);
    std::fs::write(&hook, whole).unwrap();
    assert!(t.same(&main).0.contains(beyond));
    // One that is gone.
    std::fs::remove_file(&hook).unwrap();
    assert!(!t.check(&main).0.contains(beyond));
}

/// A check that takes the table asks the JSON generators only about types that aren't plain data:
/// those they may refuse, and those whose readers and writers run code of the program's. A build
/// needs the code of every type, so the two keep what was generated apart: each checks once.
#[test]
fn json_of_plain_data_is_checked_without_its_code() {
    let t = Toolchain::new();
    let program = |decl: &str| {
        format!(
            "{decl}\nfunction main() {{\n  const it = JSON.parse<Item>(process.argv[2] ?? \"\");\n  \
             console.log(JSON.stringify(it));\n}}\n"
        )
    };
    let main = t.dir.path().join("main.velt");
    let run = |c: &mut Command| {
        let said = text(&c.output().unwrap().stderr);
        let lines = |start: &str| said.lines().filter(|l| l.starts_with(start)).count();
        (lines("velt: generate") > 0, lines("velt: sema"), said)
    };
    let plain = "enum Kind { A, B }\ninterface Part { n: number; next: Part[]; }\n\
                 type Item = { id: i64; kind: Kind; tags: string[]; part?: Part; at: Record<string, [bool, f64 | null]> };";
    t.write("main.velt", &program(plain));
    let (generated, _, said) = run(t.velt(&["check", "-v"]).arg(&main));
    assert!(!generated, "{said}");
    let (generated, _, said) = run(t
        .velt(&["check", "-v"])
        .arg(&main)
        .env("VELT_STD_KNOWN", "off"));
    assert!(generated, "{said}");
    for (why, decl) in [
        (
            "a class",
            "class Item { id = 0; toJSON(): string { return \"x\"; } }",
        ),
        (
            "a union",
            "type Item = { a: number } | { b: string } | null;",
        ),
        (
            "a value that may be undefined",
            "type Item = { a: number | undefined };",
        ),
        ("a number that can't be read", "type Item = { a: f16 };"),
        (
            "an enum without members",
            "enum None {}\ntype Item = { a: None };",
        ),
        (
            "a class in a field",
            "class Part { n = 0; }\ntype Item = { parts: Part[] };",
        ),
    ] {
        t.write("main.velt", &program(decl));
        let (generated, _, said) = run(t.velt(&["check", "-v"]).arg(&main));
        assert!(generated, "{why}: {said}");
        t.same(&main);
    }
    // Objects that do more than hold their fields: the code that reads them is looked at.
    let accessor = "function made(): Record<string, number> {\n  const o: Record<string, number> = {};\n  Object.defineProperty(o, \"n\", { get: () => 1, configurable: true });\n  return o;\n}";
    let own = "function made(): any { return new Proxy({ n: 1 }, { get: () => 2 }); }";
    for more in [accessor, own] {
        let item = plain.replace("id: i64", &format!("id: i64; of{}: string", more.len()));
        t.write("main.velt", &program(&format!("{item}\n{more}")));
        let (generated, _, said) = run(t.velt(&["check", "-v"]).arg(&main));
        assert!(generated, "{more}: {said}");
        assert!(t.same(&main).0.ends_with("used"), "{more}");
    }
    // An interface with members added from another module: std's turns the table off, with one of
    // the program's all of it is in use.
    t.write(
        "own.velt",
        "export interface Own { n: number }\nexport type { Extra } from \"velt/probe\";\n",
    );
    for (module, name, looked_at) in [
        ("./own", "Own", false),
        ("velt/probe", "Extra", true),
        ("./own", "Extra", true),
    ] {
        let more = format!(
            "import type {{ {name} }} from \"{module}\";\n\
             declare module \"{module}\" {{ interface {name} {{ more?: number }} }}\n\
             function held(x: {name}): number {{ return x.more ?? x.n; }}\nconsole.log(held({{ n: 1 }}));"
        );
        // A type of its own, whose code no earlier check has kept.
        let item = plain.replace("id: i64", &format!("id: i64; of{}: string", more.len()));
        t.write("main.velt", &program(&format!("{more}\n{item}")));
        let (generated, _, said) = run(t.velt(&["check", "-v"]).arg(&main));
        assert_eq!(generated, looked_at, "{more}: {said}");
        assert_eq!(t.same(&main).1 .0, Some(0), "{more}: {said}");
    }
    // A package, whose check and build are of the same modules. A type of each sort: the check
    // keeps the class's code, which is not all a build needs.
    t.write(
        "package.velt",
        "import type { Package } from \"velt/package\";\n\
         export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n",
    );
    std::fs::create_dir(t.dir.path().join("src")).unwrap();
    let both = format!(
        "class Own {{ id = 0; }}\n{}const own = JSON.parse<Own>('{{\"id\":1}}');\n",
        program(plain)
    );
    for (edit, args) in [["check", "-v"], ["build", "-v"]]
        .iter()
        .cycle()
        .take(4)
        .enumerate()
    {
        // An edit, so that a build doesn't find its own output.
        t.write("src/main.velt", &format!("{both}// {edit}\n"));
        let (_, checks, said) = run(t.velt(args).current_dir(t.dir.path()));
        assert!(checks == 1 && !said.contains("error"), "{args:?}: {said}");
    }
}

/// `velt cache warm` makes the build cache's table for a std without one beside it, and again
/// once that std is edited.
#[test]
fn a_warm_cache_has_the_table_of_an_edited_std() {
    let t = Toolchain::new();
    let main = t.write("main.velt", USES_PROBE);
    // No warm-up programs: the rest of the command has nothing to do, and says so.
    let warm = || {
        let mut c = t.velt(&["cache", "warm"]);
        c.env("VELT_UNITS", "off");
        let o = c.env("VELT_SHARE", t.dir.path().join("none")).output();
        text(&o.unwrap().stderr)
    };
    let made = "std's functions are known";
    assert!(!warm().contains(made), "the toolchain's own is of this std");
    let probe = t.std.join("probe/index.velt");
    std::fs::write(&probe, PROBE.replace("n > 3", "n > 4")).unwrap();
    assert!(t.same(&main).0.contains("made from another std/probe"));
    assert!(warm().contains(made));
    let (trace, _) = t.same(&main);
    assert!(
        trace.ends_with("used") && trace.contains("std-known"),
        "{trace}"
    );
    // Each check that takes it marks it used, or the cache drops it as old while it is.
    let table = trace.lines().last().unwrap();
    let table = table.trim_start_matches("velt-std-known: ");
    let table = Path::new(table.trim_end_matches(": used"));
    let time = || std::fs::metadata(table).unwrap().modified().unwrap();
    let week_ago = SystemTime::now() - Duration::from_secs(7 * 24 * 3600);
    let file = std::fs::File::options().write(true).open(table).unwrap();
    file.set_modified(week_ago).unwrap();
    drop(file);
    t.same(&main);
    assert!(time() > week_ago);
    assert!(!warm().contains(made), "it is there");
}

/// A hook's module, which a check that takes the table does without, is still looked at once it, or
/// a module it imports, is another than the table's: a mistake there is the program's check's to
/// report, as with the bodies.
#[test]
fn a_mistake_in_a_hook_s_module_is_reported() {
    let t = Toolchain::new();
    let main = t.write(
        "main.velt",
        "function main() { const o: any = { n: 1, m() { return this.n; } };\n  \
         const f = o.m; console.log(f === o.m); }\n",
    );
    let (trace, right) = t.same(&main);
    assert!(trace.ends_with("used") && right.0 == Some(0), "{trace}");
    let hook = t.std.join("lang/this_fn/literal_method.velt");
    let text = std::fs::read_to_string(&hook).unwrap();
    let wrong = "export function wrong(x: NoSuchType): void {}\n";
    std::fs::write(&hook, format!("{text}{wrong}")).unwrap();
    let (_, (code, _, said)) = t.same(&main);
    assert!(code == Some(1) && said.contains("NoSuchType"), "{said}");

    // In a module it alone brings in.
    let more = t.std.join("lang/this_fn/more_probe.velt");
    std::fs::write(&more, "export function fine(): void {}\n").unwrap();
    std::fs::write(
        &hook,
        format!("import {{ fine }} from \"./more_probe\";\n{text}"),
    )
    .unwrap();
    let made = t
        .velt(&["cache", "std-snapshot", "--out"])
        .arg(t.table().parent().unwrap())
        .output()
        .unwrap();
    let said = self::text(&made.stderr);
    assert!(made.status.success(), "{said}");
    let (trace, right) = t.same(&main);
    assert!(trace.ends_with("used") && right.0 == Some(0), "{trace}");
    std::fs::write(&more, format!("export function fine(): void {{}}\n{wrong}")).unwrap();
    let (_, (code, _, said)) = t.same(&main);
    assert!(code == Some(1) && said.contains("NoSuchType"), "{said}");
}

/// The language server looks at every body: beside a table of the std on disk, a program is
/// checked against the std file open in the editor, and that file's own errors are shown.
#[test]
fn the_language_server_takes_no_table() {
    let t = Toolchain::new();
    let main = t.write("main.velt", USES_PROBE);
    assert!(t.same(&main).0.ends_with("used"));
    let probe = t.std.join("probe/index.velt");
    let throws = PROBE.replace("throw new ProbeError(\"n\")", "throw new RangeError(\"n\")");
    let wrong = PROBE.replace("return deep(n);", "return \"no number\";");
    let said = diagnostics(&t, &[(&probe, &throws), (&main, USES_PROBE)], &main);
    assert!(said.contains("RangeError"), "{said}");
    let said = diagnostics(&t, &[(&probe, &wrong)], &probe);
    assert!(said.contains("string"), "{said}");
}

/// Opens `files` in a language server on `t`'s std, in order, and gives the first diagnostics it
/// shows of `of`, after the last of them is open; it must take no table.
fn diagnostics(t: &Toolchain, files: &[(&Path, &str)], of: &Path) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let uri = |p: &Path| {
        let p = p
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let p = p.trim_start_matches("//?/").to_string();
        format!("file://{}{p}", if p.starts_with('/') { "" } else { "/" })
    };
    let mut server = (t.velt(&["lsp"]).stdin(Stdio::piped()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = server.stdin.take().unwrap();
    let mut send = |body: serde_json::Value| {
        let body = body.to_string();
        write!(to, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        to.flush().unwrap();
    };
    let notify = |method: &str, params: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "method": method, "params": params });
    send(serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "capabilities": {} }
    }));
    send(notify("initialized", serde_json::json!({})));
    for (path, text) in files {
        let doc = serde_json::json!({
            "uri": uri(path), "languageId": "velt", "version": 1, "text": text
        });
        send(notify(
            "textDocument/didOpen",
            serde_json::json!({ "textDocument": doc }),
        ));
    }
    let mut from = BufReader::new(server.stdout.take().unwrap());
    let shown = loop {
        let (mut line, mut length) = (String::new(), 0);
        while from.read_line(&mut line).unwrap() > 0 && !line.trim().is_empty() {
            if let Some(n) = line.trim().strip_prefix("Content-Length: ") {
                length = n.parse().unwrap();
            }
            line.clear();
        }
        assert!(length > 0, "the server ended");
        let mut body = vec![0; length];
        from.read_exact(&mut body).unwrap();
        let m: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let ours = m["method"] == "textDocument/publishDiagnostics"
            && m["params"]["uri"] == serde_json::json!(uri(of));
        if ours && m["params"]["diagnostics"] != serde_json::json!([]) {
            break m["params"]["diagnostics"].to_string();
        }
    };
    server.kill().unwrap();
    let said = text(&server.wait_with_output().unwrap().stderr);
    assert!(!said.contains("velt-std-known"), "{said}");
    shown
}

/// The goldens a check with the table got wrong, while it was made (what a callback of the program
/// throws, a class it extends, a promise it settles, C code that calls back, a proxy, an
/// accessor) or since (a std class's `clone()`, a new value a method gives, a copy std makes with
/// the program's constructor), and every so many others.
fn sample(all: &[PathBuf]) -> Vec<PathBuf> {
    let every = |p: &PathBuf| {
        let rel = p.to_string_lossy().replace('\\', "/");
        let hash = (rel.bytes()).fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        hash % 60 == 0 || KNOWN_HARD.iter().any(|h| rel.ends_with(h))
    };
    all.iter().filter(|p| every(p)).cloned().collect()
}

const KNOWN_HARD: &[&str] = &[
    // Objects that do more than hold their fields.
    "lang/any_literal_this_proxy_reads.velt",
    "lang/copy_proxy_only_printed.velt",
    "lang/define_property_record_hidden.velt",
    "lang/iface_accessor_throws.velt",
    "lang/proxy_throws_generators_plain.velt",
    "std/define_property_brand_params.velt",
    "lang/errors/async_closure_crosses_generic.velt",
    "lang/errors/async_closure_generic_std_result.velt",
    "lang/errors/async_closure_settled_by_spawned_resolve.velt",
    "lang/errors/async_closure_settled_through_any.velt",
    "lang/errors/async_closure_settles_from_closure_result.velt",
    "lang/errors/async_closure_settles_from_field.velt",
    "lang/errors/async_closure_settles_from_spawned_promise.velt",
    "lang/errors/async_closure_settles_from_value_result.velt",
    "lang/errors/async_closure_settles_through_reached_calls.velt",
    "lang/errors/c_function_rules/main.velt",
    "lang/errors/error_message_getter_throws.velt",
    "lang/errors/extended_layouts_keys_parse_base.velt",
    "lang/errors/fetch_json_no_form.velt",
    "lang/errors/http_server/handler_writes_subarray.velt",
    "lang/errors/http_server/http_handler_callback_reach.velt",
    "lang/errors/json_parse_no_form.velt",
    "lang/errors/json_private_fields.velt",
    "lang/errors/json_to_json_member.velt",
    "lang/errors/json_union_errors.velt",
    "lang/errors/c_callback_state/main.velt",
    "lang/errors/c_callback_state_below_std/main.velt",
    "lang/errors/lock_callback_state_below_std.velt",
    "lang/errors/lock_callback_state_of_std.velt",
    "lang/errors/object_copies_dynamic_keys.velt",
    "lang/errors/object_copies_keys.velt",
    "lang/errors/rwlock_read_probe_m10.velt",
    "lang/errors/shared_fn_changes_buffer_view.velt",
    // Functions C calls.
    "lang/c_async/sort.velt",
    "lang/c_callbacks/thread_any.velt",
    "lang/c_callbacks/thread_throw.velt",
    "lang/c_functions/at_exit.velt",
    "lang/c_functions/choose.velt",
    "lang/c_functions/null_argument.velt",
    "lang/c_functions/sort.velt",
    "lang/c_functions/table.velt",
    "lang/c_functions/thread.velt",
    "lang/c_functions/thread_throw.velt",
    "lang/c_functions/throw.velt",
    "lang/errors/c_callback_rules/main.velt",
    "lang/errors/c_handle_rules/main.velt",
    "lang/errors/c_str_rules/main.velt",
    "std/http_server/handler_bigint_capture.velt",
    "std/http_server/handler_new_encoder.velt",
    "std/species_copy_fallback.velt",
];

/// Every golden program, below `tests/golden`.
fn goldens() -> Vec<PathBuf> {
    let (mut out, mut todo) = (vec![], vec![PathBuf::from("tests/golden")]);
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(repo().join(&dir)).unwrap().flatten() {
            let path = dir.join(entry.file_name());
            match entry.file_type().unwrap().is_dir() {
                true => todo.push(path),
                false if is_program(&path) => out.push(path),
                false => {}
            }
        }
    }
    out.sort();
    out
}

/// Is `path` a golden's program, not a module of one? It has what it prints or its errors beside
/// it.
fn is_program(path: &Path) -> bool {
    let beside = |ext: &str| repo().join(path).with_extension(ext).is_file();
    path.extension().is_some_and(|e| e == "velt" || e == "ts")
        && (beside("out") || beside("err") || beside("code"))
}

/// The goldens the tests below check: a sample, or with `VELT_STD_KNOWN_ALL` every one, or a shard
/// of them.
fn programs() -> Vec<PathBuf> {
    let programs = goldens();
    assert!(programs.len() > 3000, "{} goldens", programs.len());
    match std::env::var_os("VELT_STD_KNOWN_ALL") {
        None => sample(&programs),
        Some(_) => {
            let shard = std::env::var("VELT_GOLDEN_SHARD").unwrap_or("1/1".into());
            let (i, n) = shard.split_once('/').expect("a shard <i>/<n>");
            let (i, n): (usize, usize) = (i.parse().unwrap(), n.parse().unwrap());
            programs.into_iter().skip(i - 1).step_by(n).collect()
        }
    }
}

/// Every one of `programs` has the answer of a check that looks at every body in `check` too, which
/// gives it with whether it took what the table knows, as most must.
fn compare(what: &str, t: &Toolchain, check: impl Fn(&Path) -> (bool, Answer) + Sync) {
    let programs = programs();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    let (used, wrong) = std::thread::scope(|s| {
        let run = || {
            let (mut used, mut wrong) = (0, vec![]);
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(p) = programs.get(i) else {
                    return (used, wrong);
                };
                let ((took, with), bodies) = (check(p), t.check_bodies(p));
                used += usize::from(took);
                if with != bodies {
                    let p = p.display();
                    wrong.push(format!(
                        "{p}\n--- with ---\n{with:?}\n--- without ---\n{bodies:?}"
                    ));
                }
            }
        };
        let all: Vec<_> = (0..threads).map(|_| s.spawn(run)).collect();
        (all.into_iter()).fold((0, vec![]), |(n, mut w), t| {
            let (used, wrong) = t.join().unwrap();
            w.extend(wrong);
            (n + used, w)
        })
    });
    let n = programs.len();
    assert!(
        wrong.is_empty(),
        "{} of {n} goldens check otherwise with {what}:\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
    // A table nothing takes would make the comparison one of a check with itself.
    assert!(used * 10 > n * 8, "only {used} of {n} checks took {what}");
    eprintln!("{n} goldens compared, {used} of them with {what}");
}

/// A function under a lock and one C may call on any thread may not use module state, also state of
/// std's that only what std's functions call uses: `velt check` says what a build says (the
/// golden's errors), with the table and with every body.
#[test]
fn state_below_std_is_told_as_a_build_tells_it() {
    let t = Toolchain::new();
    for name in [
        "lock_callback_state_below_std.velt",
        "c_callback_state_below_std/main.velt",
        "c_callback_state/main.velt",
    ] {
        let file = Path::new("tests/golden/lang/errors").join(name);
        let errors = std::fs::read_to_string(repo().join(&file).with_extension("err")).unwrap();
        let (_, (code, _, said)) = t.same(&file);
        assert_eq!(code, Some(1), "{name}: {said}");
        for line in errors.lines() {
            assert!(said.contains(line), "{name}: no `{line}` in\n{said}");
        }
    }
}

#[test]
fn goldens_check_the_same_with_the_table() {
    let t = Toolchain::new();
    compare("the table of std's functions", &t, |p| {
        let (trace, answer) = t.check(p);
        (trace.ends_with("used"), answer)
    });
}

/// The unit of std and the packages keeps the same of its functions, and a check over it does
/// without their bodies by the same rules.
#[test]
fn goldens_check_the_same_over_the_unit() {
    let t = Toolchain::new();
    // Each program's packages are a unit of their own: the first check that has them makes it.
    let made = t.check_by_units(Path::new("tests/golden/m1/hello.velt"));
    assert_eq!(made.1 .0, Some(0), "{made:?}");
    compare("std's unit", &t, |p| t.check_by_units(p));
}

/// The snapshots of std in `t`'s build cache.
fn snapshots(t: &Toolchain) -> usize {
    let versions = std::fs::read_dir(t.dir.path().join("cache")).unwrap();
    (versions.flatten())
        .filter_map(|v| std::fs::read_dir(v.path().join("std-snapshot/own")).ok())
        .flatten()
        .count()
}

/// The first check of a cache keeps which of std's files are the toolchain's, though its process ends
/// without freeing what it loaded: each check after it compared all of them again. So do several at
/// once, and one whose cache can't be written says the same.
#[test]
fn a_check_keeps_its_snapshot_of_std() {
    let t = Toolchain::new();
    let check = |k: usize| {
        let program = t.dir.path().join(format!("a{k}.velt"));
        std::fs::write(&program, format!("console.log([1, {k}].join());\n")).unwrap();
        let mut velt = t.velt(&["check"]);
        velt.arg(&program)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        velt.spawn().unwrap()
    };
    let ends_well = |child: std::process::Child| {
        let out = child.wait_with_output().unwrap();
        let said = text(&out.stderr);
        assert!(out.status.success() && !said.contains("error"), "{said}");
    };
    ends_well(check(0));
    assert_eq!(snapshots(&t), 1);
    let cache = t.dir.path().join("cache");
    std::fs::remove_dir_all(&cache).unwrap();
    let at_once: Vec<_> = (0..4).map(check).collect();
    at_once.into_iter().for_each(ends_well);
    assert_eq!(snapshots(&t), 1);
    ends_well(check(4));

    // A file where its directory would be.
    let version = std::fs::read_dir(&cache).unwrap().flatten();
    let kept = version.map(|v| v.path().join("std-snapshot"));
    let kept: Vec<_> = kept.filter(|d| d.is_dir()).collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    std::fs::remove_dir_all(&kept[0]).unwrap();
    std::fs::write(&kept[0], "").unwrap();
    ends_well(check(5));
    assert_eq!(snapshots(&t), 0);
}
