//! The version that is built beside the running one, ahead of the answer whether the program restarts
//! (docs/internals/design/hot-reload.md, "Supervisor and host").

use super::*;

/// `velt dev -v`, which starts versions ahead whatever memory the machine has free.
fn ahead(dir: &Path) -> Dev {
    Dev::start_with_env(dir, &["-v"], &[("VELT_DEV_AHEAD", "on")])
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
        assert_eq!(dev.processes().len(), 1, "{what}");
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
