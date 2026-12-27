//! The fast paths through the `velt` binary: `velt check` (front end only, text and JSON
//! diagnostics, exit codes) and the link step of debug builds (skipped when nothing
//! changed).

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

fn velt(cwd: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(cwd)
        .env_remove("VELT_SUPPORT_LIB");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn check_reports_diagnostics_without_building() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(
        dir.join("good.velt"),
        "function main() {\n  console.log(1);\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("bad.velt"),
        "function main() {\n  const x: number = \"a\";\n}\n",
    )
    .unwrap();

    let o = velt(dir, &["check", "good.velt"], &[]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert!(
        !dir.join("target").exists(),
        "check must not build anything"
    );

    let o = velt(dir, &["check", "bad.velt"], &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        text(&o.stderr).contains("bad.velt:2:"),
        "{}",
        text(&o.stderr)
    );

    let o = velt(dir, &["check", "bad.velt", "--json"], &[]);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    assert!(out.contains(r#""errors":1"#), "{out}");
    assert!(
        out.contains(r#""line":2"#) && out.contains(r#""severity":"error""#),
        "{out}"
    );

    let o = velt(dir, &["check", "missing.velt", "--json"], &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stdout).contains(r#""location":null"#));
}

#[test]
fn check_accepts_library_modules_without_main() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(
        dir.join("lib.velt"),
        "export function double(x: i64): i64 {\n  return x * 2;\n}\n",
    )
    .unwrap();
    // An exported function nothing calls is still type-checked.
    std::fs::write(
        dir.join("badlib.velt"),
        "export function double(x: i64): i64 {\n  return x * 2;\n}\n\
         export function name(): string {\n  return 1;\n}\n",
    )
    .unwrap();

    let o = velt(dir, &["check", "lib.velt"], &[]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(
        (text(&o.stdout), text(&o.stderr)),
        (String::new(), String::new())
    );

    let o = velt(dir, &["check", "lib.velt", "--json"], &[]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(out.contains(r#""errors":0"#), "{out}");
    assert!(!out.contains("main"), "{out}");

    let o = velt(dir, &["check", "badlib.velt"], &[]);
    assert_eq!(o.status.code(), Some(1));
    let err = text(&o.stderr);
    assert!(err.contains("badlib.velt:5:"), "{err}");
    assert!(!err.contains("`main` function not found"), "{err}");

    let o = velt(dir, &["check", "badlib.velt", "--json"], &[]);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    assert!(out.contains(r#""line":5"#), "{out}");
    assert!(!out.contains("`main` function not found"), "{out}");

    // In a library, `main` may name something other than a function.
    for (file, src) in [
        ("type_main.velt", "export type main = i64;\n"),
        ("const_main.velt", "export const main: i64 = 1;\n"),
    ] {
        std::fs::write(dir.join(file), src).unwrap();
        let o = velt(dir, &["check", file], &[]);
        assert!(o.status.success(), "{file}: {}", text(&o.stderr));
    }

    // Building or running a library is still an error.
    for cmd in ["build", "run"] {
        let o = velt(dir, &[cmd, "lib.velt"], &[]);
        assert_eq!(o.status.code(), Some(1), "velt {cmd}");
        let err = text(&o.stderr);
        assert!(
            err.contains("`main` function not found in the root module"),
            "{err}"
        );
    }
    assert!(!dir.join("target/velt/lib").exists());
}

/// The `link` stage of `velt build -v --timings`, and whether it was skipped.
fn build(dir: &Path, env: &[(&str, &str)]) -> (bool, String) {
    // Links against the runtime libraries: current ones.
    let o = velt(dir, &["build", "hello.velt", "--timings"], env);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    (err.contains("up to date"), err)
}

#[test]
fn debug_links_are_skipped_when_nothing_changed() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let hello = "function main() {\n  console.log(\"hi\");\n}\n";
    std::fs::write(dir.join("hello.velt"), hello).unwrap();
    let exe = dir
        .join("target/velt")
        .join(if cfg!(windows) { "hello.exe" } else { "hello" });

    let (skipped, err) = build(dir, &[]);
    assert!(!skipped, "first build must link:\n{err}");
    let (skipped, err) = build(dir, &[]);
    assert!(skipped, "unchanged rebuild must not link:\n{err}");

    assert_eq!(text(&run_copy(&exe, "hi").stdout), "hi\n");

    // A changed program links again; a deleted executable too.
    std::fs::write(dir.join("hello.velt"), hello.replace("hi", "ho")).unwrap();
    let (skipped, err) = build(dir, &[]);
    assert!(!skipped, "{err}");
    std::fs::remove_file(&exe).unwrap();
    let (skipped, err) = build(dir, &[]);
    assert!(!skipped, "{err}");
    assert_eq!(text(&run_copy(&exe, "ho").stdout), "ho\n");
}

#[test]
fn code_compiled_once_comes_from_the_build_cache() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    let cache = cache.to_str().unwrap();
    let main = "import { greet } from \"./lib\";\nfunction main() {\n  greet();\n}\n";
    std::fs::write(dir.join("hello.velt"), main).unwrap();
    let lib = "export function greet() {\n  console.log(\"hi\");\n}\n";
    std::fs::write(dir.join("lib.velt"), lib).unwrap();
    // `(found, of)` from the codegen line of `-v`.
    let build = || {
        // Without the build stamp, which would skip compiling an unchanged program.
        let env = [("VELT_BUILD_CACHE", cache), ("VELT_BUILD_STAMP", "off")];
        let o = velt(dir, &["build", "hello.velt", "-v"], &env);
        let err = text(&o.stderr);
        assert!(o.status.success(), "{err}");
        let line = err
            .lines()
            .find(|l| l.contains("from the build cache"))
            .unwrap_or_else(|| panic!("no cache counts:\n{err}"));
        let counts: Vec<u32> = line
            .split(['(', ' '])
            .filter_map(|w| w.parse().ok())
            .collect();
        assert_eq!(counts.len(), 2, "{line}");
        (counts[0], counts[1])
    };
    let (found, of) = build();
    assert!(
        found < of,
        "a new cache has not seen the program: {found} of {of}"
    );
    let (found, of) = build();
    assert_eq!(
        found, of,
        "compiling again takes every function from the cache"
    );
    // An edit compiles only the functions whose code changed: here `greet`. (Changing only a
    // string would change none: functions refer to their data by a name the key leaves out.)
    let edited = lib.replace(
        "console.log(\"hi\");",
        "console.log(\"ho\");\n  console.log(\"!\");",
    );
    std::fs::write(dir.join("lib.velt"), edited).unwrap();
    let (found, of) = build();
    assert_eq!(found + 1, of, "{found} of {of}");
    let exe = dir
        .join("target/velt")
        .join(if cfg!(windows) { "hello.exe" } else { "hello" });
    assert_eq!(text(&run_copy(&exe, "cached").stdout), "ho\n!\n");
}

#[test]
fn unchanged_builds_compile_nothing() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let main = "import { greet } from \"./lib\";\nfunction main() {\n  greet();\n}\n";
    std::fs::write(dir.join("hello.velt"), main).unwrap();
    let lib = "export function greet() {\n  console.log(\"hi\");\n}\n";
    std::fs::write(dir.join("lib.velt"), lib).unwrap();
    let unchanged = || {
        let o = velt(dir, &["build", "hello.velt", "-v"], &[]);
        let err = text(&o.stderr);
        assert!(o.status.success(), "{err}");
        (err.contains("nothing to compile"), err)
    };
    assert!(!unchanged().0, "first build");
    let (skipped, err) = unchanged();
    assert!(skipped, "an unchanged build compiles nothing:\n{err}");
    // Saving a file without changing it changes nothing; changing an import does.
    std::fs::write(dir.join("lib.velt"), lib).unwrap();
    assert!(unchanged().0);
    std::fs::write(dir.join("lib.velt"), lib.replace("hi", "ho")).unwrap();
    assert!(!unchanged().0);
    assert!(unchanged().0);
    // A new file where imports look is a change too.
    std::fs::write(dir.join("notes.txt"), "").unwrap();
    assert!(!unchanged().0);
    let off = velt(
        dir,
        &["build", "hello.velt", "-v"],
        &[("VELT_BUILD_STAMP", "off")],
    );
    assert!(!text(&off.stderr).contains("nothing to compile"));
    let exe = dir
        .join("target/velt")
        .join(if cfg!(windows) { "hello.exe" } else { "hello" });
    assert_eq!(text(&run_copy(&exe, "stamped").stdout), "ho\n");
}

#[test]
fn a_package_nearer_the_importer_is_a_change() {
    let tmp = test_dir::TestDir::new();
    let ws = tmp.path();
    let write = |rel: &str, text: &str| {
        let path = ws.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let package = |dir: &str, name: &str, says: &str| {
        write(
            &format!("{dir}/package.json"),
            &format!("{{ \"name\": \"{name}\" }}"),
        );
        let src = format!("export function say(): string {{\n  return \"{says}\";\n}}\n");
        write(&format!("{dir}/index.ts"), &src);
    };
    package("node_modules/b", "b", "outer b");
    write("p/package.json", "{ \"name\": \"p\" }");
    package("p/node_modules/a", "a", "a");
    let main = "import { say as a } from \"a\";\nimport { say as b } from \"b\";\n\nconsole.log(a());\nconsole.log(b());\n";
    write("p/main.ts", main);
    let run = || {
        let o = velt(&ws.join("p"), &["run", "main.ts"], &[]);
        assert!(o.status.success(), "{}", text(&o.stderr));
        text(&o.stdout)
    };
    assert_eq!(run(), "a\nouter b\n");
    // Module resolution looked for `b` in `p/node_modules` before `node_modules`.
    package("p/node_modules/b", "b", "INNER b");
    assert_eq!(run(), "a\nINNER b\n");
}

/// A build that writes the program or its object without a stamp (the stamp off, `--report`,
/// `--emit obj` onto the stamped object) leaves no stamp the next build could trust: the
/// program must always be built from the sources as they are.
#[test]
fn outputs_written_without_a_stamp_are_a_change() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let main = "import { word } from \"./lib\";\nfunction main() {\n  console.log(word());\n}\n";
    std::fs::write(dir.join("main.velt"), main).unwrap();
    let lib = |w: &str| {
        let src = format!("export function word(): string {{\n  return \"{w}\";\n}}\n");
        std::fs::write(dir.join("lib.velt"), src).unwrap();
    };
    let build = |args: &[&str], env: &[(&str, &str)]| {
        let o = velt(dir, args, env);
        assert!(o.status.success(), "{}", text(&o.stderr));
    };
    let exe = dir
        .join("target/velt")
        .join(if cfg!(windows) { "main.exe" } else { "main" });
    let object = || {
        let entries = std::fs::read_dir(dir.join("target/velt")).unwrap();
        (entries.flatten().map(|e| e.path()))
            .find(|p| {
                let ext = p.extension().unwrap_or_default();
                p.file_stem().unwrap_or_default() == "main" && (ext == "o" || ext == "obj")
            })
            .unwrap()
    };
    type Build<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)]);
    let middle: [Build; 2] = [
        (&["build", "main.velt"], &[("VELT_BUILD_STAMP", "off")]),
        (&["build", "main.velt", "--report", "numbers"], &[]),
    ];
    for (i, (args, env)) in middle.iter().enumerate() {
        lib("BBBB");
        build(&["build", "main.velt"], &[]);
        lib("AAAA");
        build(args, env);
        lib("BBBB");
        build(&["build", "main.velt"], &[]);
        let out = run_copy(&exe, &format!("case{i}"));
        assert_eq!(text(&out.stdout), "BBBB\n", "case {i}");
    }
    // An object written by `--emit obj` where the stamped build keeps its own.
    lib("BBBB");
    build(&["build", "main.velt"], &[]);
    let obj = object();
    lib("AAAA");
    let obj_arg = obj.to_str().unwrap();
    build(&["build", "main.velt", "--emit", "obj", "-o", obj_arg], &[]);
    lib("BBBB");
    build(&["build", "main.velt"], &[]);
    assert_eq!(text(&run_copy(&exe, "obj").stdout), "BBBB\n");
}

/// The program is one of those the warm-up builds as a user's is built (`share/velt/warm/server`),
/// for this machine's CPU and for the default one. Of the listed ones it keeps std's objects alone.
#[test]
fn cache_warm_compiles_the_warm_up_programs_once() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let warm = dir.join("share/velt/warm");
    std::fs::create_dir_all(warm.join("server/src")).unwrap();
    let package = |name: &str| {
        format!(
            "import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\" }};\n"
        )
    };
    std::fs::write(warm.join("server/package.velt"), package("warm")).unwrap();
    // Without the package its servers use none of them is built; this one stands in for it.
    let http = dir.join("packages").join("http-server");
    std::fs::create_dir_all(&http).unwrap();
    std::fs::write(http.join("package.velt"), package("http-server")).unwrap();
    let program = "function main() {\n  const m = new Map<string, number>();\n  m.set(\"a\", 1);\n  console.log(m.get(\"a\"));\n}\n";
    std::fs::write(warm.join("server/src/map.velt"), program).unwrap();
    let cache = dir.join("cache");
    let env = [
        (
            "VELT_SHARE",
            dir.join("share/velt").to_str().unwrap().to_string(),
        ),
        ("VELT_BUILD_CACHE", cache.to_str().unwrap().to_string()),
        ("VELT_UNITS", "off".to_string()),
    ];
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let o = velt(dir, &["cache", "warm"], &env);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(
        err.contains("warmed the build cache with 1 programs"),
        "{err}"
    );
    let again = velt(dir, &["cache", "warm"], &env);
    assert!(text(&again.stderr).contains("warm for this velt already"));

    // A build of the same code then takes every function from the cache: as `velt run` builds it,
    // for this machine's CPU and without a debugger's variables, and as `velt build` does.
    std::fs::write(dir.join("app.velt"), program).unwrap();
    let builds: [(&[&str], &str); 2] = [(&["--cpu", "native"], "off"), (&[], "on")];
    for (cpu, vars) in builds {
        let mut build_env = env.clone();
        build_env.push(("VELT_BUILD_STAMP", "off"));
        build_env.extend((vars == "off").then_some(("VELT_DEBUG_VARS", vars)));
        let args = [&["build", "app.velt", "-v"], cpu].concat();
        let o = velt(dir, &args, &build_env);
        let err = text(&o.stderr);
        let line = err.lines().find(|l| l.contains("from the build cache"));
        let counts: Vec<u32> = line
            .unwrap_or_else(|| panic!("{err}"))
            .split(['(', ' '])
            .filter_map(|w| w.parse().ok())
            .collect();
        assert!(
            counts.len() == 2 && counts[0] == counts[1],
            "{cpu:?}: {err}"
        );
    }

    // A program that does not compile is reported; the others warmed the cache, which is marked,
    // so a later run does not build them all again only to fail on it again.
    std::fs::remove_dir_all(&cache).unwrap();
    std::fs::write(
        warm.join("broken.velt"),
        "function main() {\n  nope();\n}\n",
    )
    .unwrap();
    let o = velt(dir, &["cache", "warm"], &env);
    let err = text(&o.stderr);
    assert!(!o.status.success() && err.contains("broken.velt"), "{err}");
    let o = velt(dir, &["cache", "warm"], &env);
    assert!(text(&o.stderr).contains("warm for this velt already"));
}

/// Run a copy of `exe` named after `tag`, beside it (where Windows finds the runtime DLL). The
/// test relinks `exe` afterwards, and on Windows a program that has just exited can keep its file
/// locked for a moment (an antivirus scan), so the relink must never target a file that ran.
fn run_copy(exe: &Path, tag: &str) -> Output {
    let mut name = exe.file_stem().unwrap().to_os_string();
    name.push(format!("-{tag}"));
    let copy = exe
        .with_file_name(name)
        .with_extension(exe.extension().unwrap_or_default());
    std::fs::copy(exe, &copy).unwrap();
    crate::no_window::command(&copy).output().unwrap()
}

/// Debug builds translate and compile their functions on `VELT_JOBS` threads (every core by
/// default): the object is the same bytes on any number of them, `fmod` imports and line
/// tables included.
#[test]
fn debug_objects_are_the_same_on_any_number_of_threads() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let mut src = String::from("class Shape {\n  constructor(public w: number) {}\n}\n");
    for i in 0..40 {
        src.push_str(&format!(
            "function f{i}(xs: number[], s: Shape): string {{\n  let t = s.w % {m};\n  \
             for (const x of xs) {{ t += x % 7; }}\n  return `f{i}=${{t}}`;\n}}\n",
            m = i + 2
        ));
    }
    src.push_str("function main() {\n  const xs = [1, 2, 3];\n");
    for i in 0..40 {
        src.push_str(&format!("  console.log(f{i}(xs, new Shape({i})));\n"));
    }
    src.push_str("}\n");
    std::fs::write(dir.join("p.velt"), src).unwrap();
    let object = |jobs: &str| {
        let out = format!("p{jobs}.o");
        let env = [("VELT_JOBS", jobs), ("VELT_BUILD_CACHE", "off")];
        let o = velt(dir, &["build", "--emit", "obj", "p.velt", "-o", &out], &env);
        assert!(o.status.success(), "{}", text(&o.stderr));
        std::fs::read(dir.join(&out)).unwrap()
    };
    let one = object("1");
    for jobs in ["2", "5", "16"] {
        assert!(object(jobs) == one, "{jobs} threads made another object");
    }
}

/// A chain of `links` interfaces: a value of the first one held as `any`, each one's `next()`
/// giving the one after, so a value of every one of them can reach an `any`. `based`: `next` is
/// inherited from a generic class, and the interface it gives only stands in its type argument.
fn interface_chain(links: usize, based: bool) -> String {
    let mut src = String::new();
    if based {
        src.push_str(
            "abstract class Base<T> { abstract make(): T; next(): T { return this.make(); } }\n",
        );
    }
    for i in 0..links {
        let next = (i + 1) % links;
        let (extends, method) = match based {
            true => (format!(" extends Base<I{next}>"), "make"),
            false => (String::new(), "next"),
        };
        src.push_str(&format!(
            "interface I{i} {{ n: number; next(): I{next}; }}\n\
             class C{i}{extends} implements I{i} {{ n = {i}; {method}(): I{next} {{ return new C{next}(); }} }}\n"
        ));
    }
    src.push_str("const a: any = new C0();\nconsole.log(a.next().next().n);\n");
    src
}

/// The interfaces that reach an `any` one through another are found in one lowering pass
/// (velt_vir `boxing/dyn_to_any.rs`): the passes over the program don't grow with the chain.
/// They took one per link, and a chain of 80 stopped the compiler ("did not converge").
#[test]
fn a_chain_of_interfaces_reaching_any_takes_no_more_passes() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let passes = |links: usize, based: bool| {
        std::fs::write(dir.join("chain.velt"), interface_chain(links, based)).unwrap();
        let args = ["build", "--emit=vir", "chain.velt"];
        let o = velt(dir, &args, &[("VELT_LOWER_PROFILE", "1")]);
        let err = text(&o.stderr);
        assert!(o.status.success(), "{links} links: {err}");
        err.lines().filter(|l| l.contains(": view loops")).count()
    };
    for based in [false, true] {
        let short = passes(3, based);
        assert!(short > 0, "no pass was reported");
        for links in [20, 40, 80, 160] {
            assert_eq!(passes(links, based), short, "{links} links, based: {based}");
        }
    }
}
