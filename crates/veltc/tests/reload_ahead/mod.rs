//! The version that is built beside the running one, ahead of the answer whether the program restarts
//! (docs/internals/design/hot-reload.md, "Supervisor and host").

use super::*;

/// `velt dev -v`, which starts versions ahead whatever memory the machine has free, as nothing is handed
/// over to them (`reload_handed`).
fn ahead(dir: &Path) -> Dev {
    let env = [("VELT_DEV_AHEAD", "on"), ("VELT_DEV_HANDS", "off")];
    Dev::start_with_env(dir, &["-v"], &env)
}

/// After a restart, the next reload starts a spare host beside the running one (Linux): a
/// failed build's diagnostics appear once, and the spare is killed when the running host fails
/// the build or swaps the change in.
#[cfg(target_os = "linux")]
#[test]
fn spare_host_is_discarded() {
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let write = |text: String| save(&dir.path().join("main.velt"), text);
    let dev = ahead(dir.path());
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    // `main` changed: a restart, so the next reload gets a spare.
    let mark = dev.mark();
    write(main.replace("1000000000", "1000000001"));
    ok(dev.wait_stderr(mark, "velt dev: restarted"));
    let one_program = |what: &str| {
        // A hang guard: the spare is gone at once, but a loaded machine may take its time.
        let deadline = Instant::now() + Duration::from_secs(60);
        while dev.children().len() != 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            dev.children().len(),
            1,
            "{what}: the spare host is still running"
        );
    };
    one_program("after the restart");
    // A failed build: one diagnostic, and the spare is gone.
    let mark = dev.mark();
    write(
        main.replace("1000000000", "1000000001")
            .replace("new Response(", "Response.txt("),
    );
    ok(dev.wait_stderr(mark, "velt dev: build failed"));
    std::thread::sleep(Duration::from_millis(300));
    let errors = dev.stderr_since(mark);
    let count = errors
        .iter()
        .filter(|l| l.contains("error: `Response.txt`"))
        .count();
    assert_eq!(count, 1, "{errors:?}");
    one_program("after the failed build");
    // A body edit swaps (still with a spare: the last finished reload restarted); the spare
    // is killed.
    let mark = dev.mark();
    write(main.replace("1000000000", "1000000001").replace("v1", "v2"));
    ok(dev.wait_stderr(mark, "velt dev: hot-swapped"));
    one_program("after the swap");
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(get(port, "/"), Ok("v2".to_string()));
}

/// A save that changes what `main` did at the start, and something beside it, restarts the program: the
/// next version starts while the running one still builds the change, not after it. One that changes the
/// code of a handler written in `main` starts none, and is swapped in; nor does one of `main` alone, which
/// the running one tells at once.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn the_version_after_an_edit_of_main_starts_beside_the_running_one() {
    const BESIDE: &str = "velt dev: main changed: the next version starts beside this one";
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let write = |text: &str| save(&dir.path().join("main.velt"), text);
    let dev = ahead(dir.path());
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    let beside = |mark| dev.stderr_since(mark).iter().any(|l| l.contains(BESIDE));
    let mark = dev.mark();
    let handler = main.replace("v1", "v2");
    write(&handler);
    ok(dev.wait_stderr(mark, "velt dev: hot-swapped"));
    assert!(!beside(mark), "{:?}", dev.stderr_since(mark));
    let mark = dev.mark();
    let more = handler.replace(
        "async function main",
        "class Added {}\n\nasync function main",
    );
    write(&more.replace("1000000000", "1000000001"));
    ok(dev.wait_stderr(mark, "velt dev: restarted (main changed"));
    assert!(beside(mark), "{:?}", dev.stderr_since(mark));
    let mark = dev.mark();
    write(&more.replace("1000000000", "1000000002"));
    ok(dev.wait_stderr(mark, "velt dev: restarted (main changed"));
    assert!(!beside(mark), "{:?}", dev.stderr_since(mark));
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(get(port, "/"), Ok("v2".to_string()));
}

/// The code generated for a type's JSON is among what a build reads, and no file: a version built ahead is
/// not taken for one of a file that changed since, and built once more.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn a_version_with_generated_code_is_built_ahead_once() {
    let dir = TestDir::new();
    let program = |n: u32| {
        format!(
            "type Row = {{ n: number; name?: string }};\nclass Added{n} {{}}\nasync function main() {{\n  const row = JSON.parse<Row>(`{{\"n\":{n}}}`);\n  console.log(\"row\", row.n, JSON.stringify(row));\n  await sleep(1000000000);\n}}\n"
        )
    };
    let write = |text: &str| save(&dir.path().join("main.velt"), text);
    write(&program(1));
    let dev = ahead(dir.path());
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    for n in [2, 3, 4] {
        let mark = dev.mark();
        write(&program(n));
        ok(dev.wait_stderr(mark, "velt dev: restarted (main changed"));
        let said = dev.stderr_since(mark);
        let has = |text: &str| said.iter().any(|l| l.contains(text));
        // On Windows each is built ahead for this; elsewhere the later ones are for the restart before.
        let told = has("the next version starts beside this one");
        assert!(told || (n > 2 && !cfg!(windows)), "{said:?}");
        assert!(!has("read a file that changed"), "{said:?}");
    }
}

/// Saves while the next version starts beside the running one: one that breaks the program ends it without
/// a word and leaves the running one, and of two in a row the last is what runs.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn a_save_while_the_next_version_starts_ends_it() {
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let write = |text: &str| save(&dir.path().join("main.velt"), text);
    let dev = ahead(dir.path());
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    // One host, and nothing that another one left.
    #[cfg(not(any(target_os = "linux", windows)))]
    let one_program = |_: &str| {};
    #[cfg(any(target_os = "linux", windows))]
    let one_program = |what: &str| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while dev.processes().len() != 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let described = dev.described();
        println!("{what}, `velt dev` is {}:\n{described}", dev.id());
        assert_eq!(dev.processes().len(), 1, "{what}:\n{described}");
    };
    const BESIDE: &str = "the next version starts beside this one";
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));

    let mark = dev.mark();
    let second = (main.replace("1000000000", "1000000001")).replace(
        "async function main",
        "class Added {}\n\nasync function main",
    );
    write(&second);
    ok(dev.wait_stderr(mark, BESIDE));
    write(&second.replace("new Response(", "Response.txt("));
    ok(dev.wait_stderr(
        mark,
        "velt dev: build failed (the previous version keeps running)",
    ));
    let said = dev.stderr_since(mark);
    let errors = said.iter().filter(|l| l.contains("error: `Response.txt`"));
    assert_eq!(errors.count(), 1, "{said:?}");
    one_program("after the broken save");
    assert_eq!(get(port, "/"), Ok("v1".to_string()));

    let mark = dev.mark();
    write(&second);
    ok(dev.wait_stderr(mark, BESIDE));
    write(&second.replace("v1", "v2"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while get(port, "/") != Ok("v2".to_string()) {
        assert!(Instant::now() < deadline, "{:?}", dev.stderr_since(mark));
        std::thread::sleep(Duration::from_millis(5));
    }
    one_program("after two saves in a row");
}

/// What velt warns of when it opens the package: once for each version that runs, and never for one that was
/// built ahead and given up.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn a_version_built_ahead_warns_when_it_runs() {
    let dir = TestDir::new();
    let program = |n: u32, text: &str| {
        format!(
            "import {{ at }} from \"#at\";\nclass Added{n} {{}}\nfunction text(): string {{ return \"{text}\"; }}\nasync function main() {{\n  console.log(\"at\", at, text(), {n});\n  await sleep(1000000000);\n}}\n"
        )
    };
    let write = |name: &str, text: &str| save(&dir.path().join(name), text);
    write(
        "package.velt",
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"warns\",\n  version: \"0.1.0\",\n  imports: { \"#at\": { nowhere: \"./src/at.velt\", default: \"./src/at.velt\" } },\n};\n",
    );
    std::fs::create_dir(dir.path().join("src")).unwrap();
    write("src/at.velt", "export const at = 1;\n");
    write("main.velt", &program(1, "a"));
    let dev = ahead(dir.path());
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    let warned = |mark| {
        let said = dev.stderr_since(mark);
        let warnings = said
            .iter()
            .filter(|l| l.contains("the condition `nowhere`"));
        (warnings.count(), said)
    };
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    let (count, said) = warned(Mark::default());
    // (The supervisor opens the package too.)
    assert_eq!(count, 1, "{said:?}");
    // The next version starts beside the running one, and takes its place.
    let mark = dev.mark();
    write("main.velt", &program(2, "a"));
    ok(dev.wait_stderr(mark, "velt dev: restarted (main changed"));
    let (count, said) = warned(mark);
    assert!(
        said.iter().any(|l| l.contains("starts beside this one")),
        "{said:?}"
    );
    assert_eq!(count, 1, "{said:?}");
    // One starts for the restart before (not on Windows), and the running one swaps the change in.
    let mark = dev.mark();
    write("main.velt", &program(2, "b"));
    ok(dev.wait_stderr(mark, "velt dev: hot-swapped"));
    let (count, said) = warned(mark);
    assert_eq!(count, 0, "{said:?}");
}

/// An edit of `main` after a version that was built ahead, one that brings an item of the parser's own (the
/// imports of `using` and `import.meta`): what runs is that edit, and the next one too.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn an_edit_that_brings_a_hidden_item_runs_after_a_version_built_ahead() {
    let dir = TestDir::new();
    let program = |classes: &str, own: &str| {
        format!(
            "class D {{ [Symbol.dispose](): void {{ console.log(\"disposed\"); }} }}\n{classes}async function main() {{\n{own}  await sleep(1000000000);\n}}\n"
        )
    };
    let write = |text: &str| save(&dir.path().join("main.velt"), text);
    write(&program("", "  console.log(\"one\");\n"));
    let dev = ahead(dir.path());
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    let using = "  {\n    using d = new D();\n    console.log(\"three\");\n  }\n";
    // (The save, what the program says, and whether its version is expected to restart.)
    for (classes, own, lines, beside) in [
        (
            "class A {}\n",
            "  console.log(\"two\");\n",
            ["two"].as_slice(),
            true,
        ),
        ("class A {}\n", using, &["three", "disposed"], true),
        (
            "class A {}\n",
            &using.replace("three", "four"),
            &["four", "disposed"],
            false,
        ),
        (
            "class A {}\n",
            "  console.log(\"five\", import.meta.main);\n",
            &["five true"],
            true,
        ),
    ] {
        let mark = dev.mark();
        write(&program(classes, own));
        ok(dev.wait_stderr(mark, "velt dev: restarted (main changed"));
        for line in lines {
            (dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{e}"));
        }
        let said = dev.stderr_since(mark);
        let told =
            (said.iter()).any(|l| l.contains("main changed: the next version starts beside"));
        assert_eq!(told, beside, "{lines:?}: {said:?}");
        assert!(
            !said.iter().any(|l| l.contains("did not build")),
            "{said:?}"
        );
    }
}
