//! `velt dev --control` (docs/internals/contracts/cli.md): it builds and runs nothing but what a
//! command asks for, says what happened in lines of JSON, each build with one end, and is gone with
//! the program once its starter is. Every wait is for a line, or for the end of a recorded process.

mod dev_control_support;
mod no_window;
#[allow(dead_code)]
mod processes;
mod test_dir;

use std::time::{Duration, Instant};

use dev_control_support::{gone, Control, ENDS, GUARD};
use serde_json::{json, Value};
use test_dir::TestDir;

/// Counts, and says `word`, the version.
fn counting(word: &str) -> String {
    format!(
        "let n = 0;\nfunction word(): string {{ return \"{word}\"; }}\n\
         setInterval(() => {{ n++; console.log(`${{word()}} ${{n}}`); }}, 20);\n"
    )
}

/// A version of [`counting`] that no running one can take in.
fn other_state(word: &str) -> String {
    counting(word)
        .replace("let n = 0;", "let n = \"\";")
        .replace("n++", "n += \"x\"")
}

fn started(text: &str) -> (TestDir, Control) {
    let dir = TestDir::new();
    std::fs::write(dir.path().join("main.velt"), text).unwrap();
    let mut dev = Control::start(dir.path(), &["main.velt"], &[]);
    dev.say(r#"{"do":"build","id":1}"#);
    dev.end_of(1, "started");
    (dir, dev)
}

fn save(dir: &TestDir, text: &str) {
    std::fs::write(dir.path().join("main.velt"), text).unwrap();
}

#[test]
fn nothing_is_built_or_run_without_a_command() {
    let dir = TestDir::new();
    let put = |file: &str, text: &str| {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |version: &str| {
        put(
            "package.velt",
            &format!("import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"a\", version: \"{version}\" }};\n"),
        )
    };
    manifest("0.1.0");
    // What ran a generator is in the build cache, which begins empty.
    put(
        "src/gen.velt",
        "import { InstanceRequest, Output } from \"velt/generate\";\n\
         export function made(req: InstanceRequest, out: Output): void { out.line(\"return 1;\"); }\n",
    );
    let main = |word: &str| {
        put(
            "src/main.velt",
            &format!(
                "declare generated(\"./gen\") function made<T>(): number;\n\
                 console.log(\"{word}\", made<string>());\nsetInterval(() => {{}}, 1000);\n"
            ),
        )
    };
    main("one");
    let cache = dir.path().join("cache");
    let env = [
        ("VELT_BUILD_CACHE", cache.to_str().unwrap()),
        ("VELT_CACHE_WARM", "off"),
    ];
    let mut dev = Control::start(dir.path(), &[], &env);
    let host = cache.join("generate-host");
    let idle = |dev: &mut Control, what: &str| {
        main(what);
        put("src/more.velt", "export const more = 1;\n");
        manifest("0.2.0");
        let said = dev.within(Duration::from_secs(2));
        assert_eq!(said, None, "{what}");
        assert!(!host.exists(), "{what}");
    };
    idle(&mut dev, "before a build");
    dev.say(r#"{"do":"build","id":1}"#);
    dev.end_of(1, "started");
    std::fs::remove_dir_all(&host).expect("the generator ran in the build");
    idle(&mut dev, "with a program");
    dev.stop();
}

#[test]
fn a_program_that_panicked_is_not_started_again() {
    let panics = "import { existsSync } from \"velt/fs\";\nconst a: number[] = [];\n\
                  setInterval(() => { if (existsSync(\"go\")) { console.log(a[process.argv.length]); } }, 5);\n";
    let (dir, mut dev) = started(panics);
    save(
        &dir,
        "import { writeFileSync } from \"velt/fs\";\nwriteFileSync(\"ran\", \"x\");\n",
    );
    std::fs::write(dir.path().join("go"), "").unwrap();
    let exited = dev.event("exited");
    assert_eq!(
        (&exited["code"], &exited["signal"]),
        (&json!(101), &Value::Null)
    );
    assert_eq!(exited["pid"], dev.program);
    assert_eq!(dev.within(Duration::from_secs(2)), None);
    assert!(!dir.path().join("ran").exists());
    dev.stop();
}

#[test]
fn all_events_in_order() {
    let dir = TestDir::new();
    let put = |file: &str, text: &str| {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |name: &str, more: &str| {
        format!(
            "import type {{ Package }} from \"velt/package\";\n\
             export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", {more} }};\n"
        )
    };
    put(
        "package.velt",
        &manifest("app", "dependencies: { dep: { path: \"./dep\" } }"),
    );
    put("dep/package.velt", &manifest("dep", ""));
    put("dep/src/lib.velt", "export const zero = 0;\n");
    put("lib.velt", "export const by = 1;\n");
    let text = |word: &str| {
        let main = counting(word).replace("n++", "n += by + zero");
        format!("import {{ by }} from \"./lib\";\nimport {{ zero }} from \"dep\";\n{main}")
    };
    save(&dir, &text("one"));
    let mut dev = Control::start(dir.path(), &["main.velt"], &[]);
    let mut build = |id: u32, end: &str| {
        dev.say(&format!("{{\"do\":\"build\",\"id\":{id}}}"));
        let end = dev.end_of(id, end);
        assert!(end["ms"].is_u64(), "{end}");
        end
    };
    let first = build(1, "started")["pid"].clone();
    save(&dir, &text("two"));
    assert_eq!(build(2, "swapped")["functions"], 1);
    assert_eq!(build(3, "swapped")["functions"], 0);
    // Wrong in the entry, in what it imports, and in a package.
    save(&dir, &text("two").replace("\"two\"", "2"));
    put("lib.velt", "export const by: number = \"1\";\n");
    put("dep/src/lib.velt", "export const zero: number = \"0\";\n");
    let failed = build(4, "failed");
    assert_eq!(failed["running"], true);
    let check = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "--json", "main.velt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let check: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(check["diagnostics"].as_array().unwrap().len(), 3, "{check}");
    assert_eq!(
        failed["diagnostics"].to_string(),
        check["diagnostics"].to_string()
    );
    put("lib.velt", "export const by = 1;\n");
    put("dep/src/lib.velt", "export const zero = 0;\n");
    save(&dir, &text("three"));
    build(5, "swapped");
    save(&dir, &text("three").replace("let n = 0;", "let n = \"\";"));
    let restarted = build(6, "restarted");
    assert_eq!(
        restarted["reason"],
        "the type of a module state slot changed"
    );
    assert!(
        restarted["pid"].is_u64() && restarted["pid"] != first,
        "{restarted}"
    );
    dev.stop();
    // Each build said what it is about, and once that its files are read, before its end.
    let events = dev.said();
    assert_eq!(events[0]["event"], "hello");
    assert_eq!(
        (&events[0]["control"], &events[0]["commands"]),
        (&json!(1), &json!(["build", "restart", "stop"]))
    );
    let names: Vec<_> = events[1..]
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();
    for (of, id) in names.chunks(3).zip(1..) {
        assert!(
            of[0] == "building" && of[1] == "read" && ENDS.contains(&of[2]),
            "{id}: {of:?}"
        );
    }
    assert_eq!(names.len(), 18);
}

#[test]
fn each_build_has_one_end() {
    let (dir, mut dev) = started(&counting("one"));
    // The running host takes the first in before it can hear of the second.
    save(&dir, &counting("two"));
    dev.say("{\"do\":\"build\",\"id\":2}\n{\"do\":\"build\",\"id\":3}");
    assert_eq!(dev.end_of(2, "superseded")["swapped"], true);
    assert_eq!(dev.end_of(3, "swapped")["functions"], 0);
    // A new host is ended.
    dev.say("{\"do\":\"restart\",\"id\":4}\n{\"do\":\"build\",\"id\":5}");
    assert_eq!(dev.end_of(4, "superseded")["swapped"], false);
    dev.end_of(5, "swapped");
    dev.stop();
}

/// 100 series of commands, by two of them at once.
#[test]
fn each_of_many_builds_has_one_end() {
    std::thread::scope(|s| {
        for seed in [7u64, 11] {
            s.spawn(move || many_builds(seed));
        }
    });
}

fn many_builds(mut random: u64) {
    let (dir, mut dev) = started(&counting("one"));
    let mut below = |n: u64| {
        random = (random.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
        (random >> 33) % n
    };
    let mut id = 1;
    for _ in 0..50 {
        for _ in 0..1 + below(4) {
            let text = match below(8) {
                0 => other_state("x"),
                1 => counting("\" + 1 as string + \""),
                n => counting(&format!("v{n}")),
            };
            save(&dir, &text);
            id += 1;
            dev.say(&match below(12) {
                0 => format!("{{\"do\":\"restart\",\"id\":{id}}}"),
                n => format!("{{\"do\":\"build\",\"id\":{id},\"restart\":{}}}", n == 1),
            });
        }
        dev.any_end_of(id);
    }
    id += 1;
    dev.say(&format!("{{\"do\":\"build\",\"id\":{id}}}"));
    dev.stop();
    let ends = |id: u32| {
        let of = |e: &&Value| e["id"] == id && ENDS.contains(&e["event"].as_str().unwrap());
        dev.said().iter().filter(of).count()
    };
    let wrong: Vec<_> = (1..=id).filter(|&id| ends(id) != 1).collect();
    assert!(wrong.is_empty(), "without exactly one end: {wrong:?}");
}

#[test]
fn the_output_is_velts_alone() {
    let (_dir, mut dev) = started(
        "import { readAllSync } from \"velt/process\";\nconsole.log('{\"event\":\"swapped\",\"id\":1}');\n\
         console.log(`given ${readAllSync().length}`);\n\
         setInterval(() => {}, 1000);\n",
    );
    dev.wait_err("{\"event\":\"swapped\",\"id\":1}");
    dev.wait_err("given 0");
    dev.stop();
    assert!(dev.said().iter().all(|e| e["event"] != "swapped"));
}

#[test]
fn without_a_restart_the_program_keeps_its_state() {
    let dir = TestDir::new();
    save(&dir, &counting("one"));
    let mut dev = Control::start(dir.path(), &["main.velt"], &[]);
    let mut id = 0;
    let mut build = |dev: &mut Control, text: &str, end: &str| {
        id += 1;
        save(&dir, text);
        dev.say(&format!(
            "{{\"do\":\"build\",\"id\":{id},\"restart\":false}}"
        ));
        dev.end_of(id, end)
    };
    // No program runs: there is no state to lose.
    build(&mut dev, &counting("one"), "started");
    let program = dev.program;
    dev.wait_err("one 3");
    // Asked again, and with another text beside: the running version is what counts.
    for word in ["one", "one", "two"] {
        let said = build(&mut dev, &other_state(word), "needs_restart");
        assert_eq!(said["reason"], "the type of a module state slot changed");
    }
    build(&mut dev, &counting("three"), "swapped");
    let line = dev.wait_err("three ");
    let n: u32 = line.rsplit(' ').next().unwrap().parse().unwrap();
    assert!(n > 3, "{line}");
    assert_eq!(dev.program, program);
    dev.stop();
}

/// The host ends by itself in a reload, with code 0 or as one that crashed.
#[test]
fn a_program_that_ends_while_a_build_runs() {
    for (how, restart, end) in [
        ("exit", false, "needs_restart"),
        ("exit", true, "started"),
        ("crash", false, "started"),
    ] {
        let dir = TestDir::new();
        save(&dir, &counting("one"));
        let mut dev = Control::start(
            dir.path(),
            &["main.velt"],
            &[("VELT_DEV_CRASH_ON_RELOAD", how)],
        );
        dev.say(r#"{"do":"build","id":1}"#);
        dev.end_of(1, "started");
        let program = dev.program;
        save(&dir, &counting("two"));
        dev.say(&format!(
            "{{\"do\":\"build\",\"id\":2,\"restart\":{restart}}}"
        ));
        let exited = dev.event("exited");
        assert_eq!(exited["pid"], program);
        assert_eq!(exited["code"] == 0, how == "exit", "{exited}");
        #[cfg(unix)]
        assert_eq!(exited["signal"] == "SIGABRT", how == "crash", "{exited}");
        let said = dev.end_of(2, end);
        if end == "needs_restart" {
            assert_eq!(said["reason"], "the program has ended");
            assert_eq!(dev.within(Duration::from_millis(500)), None);
        }
        dev.stop();
    }
}

/// Somebody leaves the program (exit code 0) in a build, while another waits that is not to start one.
#[test]
fn a_program_left_in_a_build_is_not_started_by_the_next() {
    let dir = TestDir::new();
    save(&dir, &counting("one"));
    let exits = [("VELT_DEV_CRASH_ON_RELOAD", "exit")];
    let mut dev = Control::start(dir.path(), &["main.velt"], &exits);
    dev.say(r#"{"do":"build","id":1}"#);
    dev.end_of(1, "started");
    save(&dir, &counting("two"));
    dev.say("{\"do\":\"build\",\"id\":2}\n{\"do\":\"build\",\"id\":3,\"restart\":false}");
    // `exited` comes before or after this one, as the two are seen.
    assert_eq!(dev.end_of(2, "superseded")["swapped"], false);
    let said = dev.end_of(3, "needs_restart");
    assert_eq!(said["reason"], "the program has ended");
    let exited = dev.said().iter().filter(|e| e["event"] == "exited");
    assert!(exited.map(|e| &e["code"]).eq([&json!(0)]));
    assert_eq!(dev.within(Duration::from_millis(500)), None);
    dev.stop();
}

/// The program ended by itself before the command: one that was left is started only by a build that may
/// restart, one that failed by any.
#[test]
fn a_program_that_was_left_is_started_when_asked_for() {
    for args in [&["main.velt"][..], &["--exe", "main.velt"]] {
        let dir = TestDir::new();
        let mut dev = Control::start(dir.path(), args, &[]);
        let mut id = 0;
        let mut build = |dev: &mut Control, restart: bool, end: &str| {
            id += 1;
            dev.say(&format!(
                "{{\"do\":\"build\",\"id\":{id},\"restart\":{restart}}}"
            ));
            dev.end_of(id, end)
        };
        save(&dir, "process.exit(0);\n");
        build(&mut dev, false, "started");
        assert_eq!(dev.event("exited")["code"], 0);
        for _ in 0..2 {
            let said = build(&mut dev, false, "needs_restart");
            assert_eq!(said["reason"], "the program has ended");
        }
        save(&dir, "process.exit(3);\n");
        build(&mut dev, true, "started");
        assert_eq!(dev.event("exited")["code"], 3);
        build(&mut dev, false, "started");
        assert_eq!(dev.event("exited")["code"], 3);
        dev.stop();
    }
}

/// A restart that is superseded once the program was asked to end, by a build that fails: no program is
/// left, which only that build's end says. The program is stopped, so the request stays with it.
#[cfg(target_os = "linux")]
#[test]
fn a_build_that_fails_after_a_restart_says_that_nothing_runs() {
    let (dir, mut dev) = started(&counting("one"));
    let pid = i32::try_from(dev.program).expect("a process id");
    assert!(pid > 1 && processes::started_by(dev.id()).contains(&dev.program));
    // SAFETY: a plain system call on the program this test's `velt dev` started, which runs.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGSTOP) }, 0);
    dev.say(r#"{"do":"restart","id":2}"#);
    let asked = || {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        let pending = status.lines().find_map(|l| l.strip_prefix("ShdPnd:"));
        let pending = u64::from_str_radix(pending.unwrap().trim(), 16).unwrap();
        pending & (1 << (libc::SIGTERM - 1)) != 0
    };
    while !asked() {
        std::thread::sleep(Duration::from_millis(5));
    }
    save(&dir, "let n: number = \"\";\n");
    dev.say(r#"{"do":"build","id":3}"#);
    assert_eq!(dev.end_of(2, "superseded")["swapped"], false);
    assert_eq!(dev.end_of(3, "failed")["running"], false);
    dev.stop();
    assert!(dev.said().iter().all(|e| e["event"] != "exited"));
}

/// The compiler in the running host has an internal error, and its program goes on: a build that is to
/// keep the program keeps it, however often it is asked for.
#[test]
fn a_program_whose_host_no_longer_builds_is_kept() {
    let dir = TestDir::new();
    save(&dir, &counting("one"));
    let panics = [("VELT_DEV_CRASH_ON_RELOAD", "panic")];
    let mut dev = Control::start(dir.path(), &["main.velt"], &panics);
    dev.say(r#"{"do":"build","id":1}"#);
    dev.end_of(1, "started");
    let program = dev.program;
    save(&dir, &counting("two"));
    for id in 2..5 {
        dev.say(&format!(
            "{{\"do\":\"build\",\"id\":{id},\"restart\":false}}"
        ));
        let said = dev.end_of(id, "needs_restart");
        assert_eq!(said["reason"], "the running program stopped answering");
    }
    assert!(processes::runs(program));
    dev.say(r#"{"do":"build","id":5}"#);
    let said = dev.end_of(5, "restarted");
    assert_eq!(said["reason"], "the running program stopped answering");
    dev.wait_err("two 3");
    dev.stop();
}

/// A command that comes while a build waits for a host that has gone silent.
#[test]
fn a_build_after_one_whose_host_is_silent_has_an_end() {
    let dir = TestDir::new();
    save(&dir, &counting("one"));
    let panics = [("VELT_DEV_CRASH_ON_RELOAD", "panic")];
    let mut dev = Control::start(dir.path(), &["main.velt"], &panics);
    dev.say(r#"{"do":"build","id":1}"#);
    dev.end_of(1, "started");
    dev.say(r#"{"do":"build","id":2}"#);
    dev.event("building");
    dev.wait_err("ICE: asked for");
    // The host's end of the channel is gone by now, and it has a second to end itself.
    assert_eq!(dev.within(Duration::from_millis(400)), None);
    dev.say(r#"{"do":"build","id":3}"#);
    assert_eq!(dev.end_of(2, "superseded")["swapped"], false);
    dev.end_of(3, "restarted");
    dev.stop();
}

/// An internal error while an executable is built is the build's end, and the next build has its own.
#[test]
fn an_internal_error_of_an_executables_build_is_its_end() {
    let dir = TestDir::new();
    save(&dir, &counting("one"));
    let panics = [("VELT_DEV_CRASH_ON_RELOAD", "panic")];
    let mut dev = Control::start(dir.path(), &["--exe", "main.velt"], &panics);
    for id in 1..3 {
        dev.say(&format!("{{\"do\":\"build\",\"id\":{id}}}"));
        let said = dev.end_of(id, "failed");
        let message = said["diagnostics"][0]["message"].as_str().unwrap();
        assert!(message.contains("ICE: asked for"), "{said}");
        assert_eq!(said["running"], false);
    }
    dev.stop();
}

/// Pipes that don't block, as some starters make them: an input with nothing in it is not at its end,
/// and an output that is full loses nothing.
#[cfg(unix)]
#[test]
fn pipes_that_do_not_block_are_waited_for() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::fd::AsRawFd;
    const LINES: usize = 3000;
    let dir = TestDir::new();
    let (input, mut say) = std::io::pipe().unwrap();
    let (heard, output) = std::io::pipe().unwrap();
    for fd in [input.as_raw_fd(), output.as_raw_fd()] {
        // SAFETY: a plain system call on a descriptor that is open.
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) },
            0
        );
    }
    let mut child = dev_control_support::command(dir.path(), &["main.velt"])
        .stdin(input)
        .stdout(output)
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut heard = BufReader::new(heard);
    let mut line = String::new();
    heard.read_line(&mut line).unwrap();
    assert!(line.contains("hello"), "{line}");
    // Long enough for it to look for a command and find none.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(child.try_wait().unwrap(), None);
    // More than the output's pipe holds, and nobody reads until all is said.
    for _ in 0..LINES {
        writeln!(say, "no command").unwrap();
    }
    std::thread::sleep(Duration::from_millis(300));
    writeln!(say, "{{\"do\":\"stop\"}}").unwrap();
    let bad = heard
        .lines()
        .filter(|l| l.as_ref().unwrap().contains("bad"));
    assert_eq!(bad.count(), LINES);
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(0), "{err}");
}

/// An input that can't be read ends it as one at its end does, and it says why.
#[cfg(unix)]
#[test]
fn an_input_that_cannot_be_read_is_said() {
    let dir = TestDir::new();
    let out = dev_control_support::command(dir.path(), &["main.velt"])
        .stdin(std::fs::File::open(dir.path()).unwrap())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert!(err.contains("velt dev: cannot read the input: "), "{err}");
}

#[test]
fn a_save_after_read_is_the_next_builds() {
    let dir = TestDir::new();
    save(&dir, &counting("one"));
    let mut dev = Control::start(dir.path(), &["main.velt"], &[]);
    let versions = [
        counting("one"),
        counting("two"),
        other_state("three"),
        other_state("four"),
    ];
    for (i, end) in (1..=3).zip(["started", "swapped", "restarted"]) {
        dev.say(&format!("{{\"do\":\"build\",\"id\":{i}}}"));
        dev.event("read");
        save(&dir, &versions[i as usize]);
        dev.end_of(i, end);
        dev.wait_err(["one ", "two ", "three "][i as usize - 1]);
        assert!(!dev
            .err()
            .contains(["two ", "three ", "four "][i as usize - 1]));
    }
    dev.say(r#"{"do":"build","id":4}"#);
    dev.end_of(4, "swapped");
    dev.wait_err("four ");
    dev.stop();
}

#[cfg(unix)]
#[test]
fn a_program_ended_by_a_signal_and_one_velt_ends() {
    let (_dir, mut dev) = started(&counting("one"));
    let first = dev.program;
    dev.say(r#"{"do":"restart","id":2}"#);
    let again = dev.end_of(2, "restarted");
    assert!(again["pid"] == dev.program && dev.program != first);
    assert!(gone(&[first], Duration::ZERO));
    let pid = i32::try_from(dev.program).expect("a process id");
    assert!(pid > 1 && processes::started_by(dev.id()).contains(&dev.program));
    // SAFETY: a plain system call on the program this test's `velt dev` started, which runs.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    let exited = dev.event("exited");
    assert_eq!(exited["pid"], dev.program);
    assert_eq!(
        (&exited["code"], &exited["signal"]),
        (&Value::Null, &json!("SIGKILL"))
    );
    dev.stop();
    let count = dev.said().iter().filter(|e| e["event"] == "exited").count();
    assert_eq!(count, 1);
}

/// `stop`, and a program that ends with code 0, at random moments of a build: nothing is left.
#[test]
fn a_stop_in_a_build_leaves_no_program() {
    let runs = std::sync::atomic::AtomicU64::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let run = runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if run >= 100 {
                    return;
                }
                let dir = TestDir::new();
                let ends = if run.is_multiple_of(2) {
                    "process.exit(0);\n"
                } else {
                    ""
                };
                save(&dir, &format!("{}{ends}", counting("one")));
                let mut dev = Control::start(dir.path(), &["main.velt"], &[]);
                dev.say(r#"{"do":"build","id":1}"#);
                dev.event("building");
                // Some while it checks, some about when it starts.
                let said = dev.within(Duration::from_millis(run * 37 % 1500));
                if said.is_some_and(|e| e["event"] == "read") && run.is_multiple_of(3) {
                    dev.within(Duration::from_millis(run * 13 % 60));
                }
                dev.stop();
            });
        }
    });
}

/// The starter, in a process of its own: this test's binary, told what to do by its environment. It
/// says which process `velt dev` is, and reads none of its lines but where it is to wait.
#[test]
#[ignore = "the starter of `the_starter_is_killed`"]
fn starter() {
    let at = std::env::var("STARTER").expect("told");
    let env: &[(&str, &str)] = match at.as_str() {
        "swap" => &[("VELT_DEV_CRASH_ON_RELOAD", "stay")],
        _ => &[],
    };
    let mut dev = Control::start(&std::env::current_dir().unwrap(), &["main.velt"], env);
    println!("velt {}", dev.id());
    // One that was started later and lives on holds nothing of this one's.
    let _later = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["dev", "--control"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn();
    dev.say(r#"{"do":"build","id":1}"#);
    if at != "build" {
        dev.end_of(1, "started");
        println!("program {}", dev.program);
    }
    match at.as_str() {
        "swap" => {
            dev.say(r#"{"do":"build","id":2}"#);
            dev.wait_err("a reload that stays");
        }
        "writing" => {
            dev.stop_reading();
            for _ in 0..20_000 {
                dev.say("no command");
            }
        }
        "deaf" => drop(dev.wait_err("deaf")),
        "build" => drop(dev.event("building")),
        _ => {}
    }
    println!("now");
    std::thread::sleep(GUARD);
}

/// A program that ignores the request to end.
fn deaf(dir: &TestDir) -> String {
    let manifest = "import type { Package } from \"velt/package\";\n\
                    export const pkg: Package = { name: \"app\", version: \"0.1.0\", \
                    native: { c: { c: { unchecked: true } } } };\n";
    std::fs::write(dir.path().join("package.velt"), manifest).unwrap();
    "declare c(\"c\") function signal(sig: i32, handler: usize): usize;\n\
     // SAFETY: 15 is SIGTERM and 1 SIG_IGN, on Linux and macOS.\n\
     unsafe { signal(15, 1); }\nconsole.log(\"deaf\");\nsetInterval(() => {}, 1000);\n"
        .into()
}

/// The processes `velt dev` started, once there is one: it says `building` before it starts any.
#[cfg(unix)]
fn first_started_by(velt: u32) -> Vec<u32> {
    let since = Instant::now();
    loop {
        let started = processes::started_by(velt);
        if !started.is_empty() || since.elapsed() > GUARD {
            return started;
        }
        // timing: polls for a process of another process, which nothing tells of.
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// However the starter ends, `velt dev` and the program do: a program that is asked and ends within
/// two seconds, one that doesn't listen within seven.
#[test]
fn the_starter_is_killed() {
    use std::io::{BufRead, BufReader};
    std::thread::scope(|s| {
        for at in ["rest", "build", "swap", "writing", "deaf"] {
            if at == "deaf" && !cfg!(unix) {
                continue;
            }
            s.spawn(move || {
                let dir = TestDir::new();
                let text = match at {
                    "deaf" => deaf(&dir),
                    _ => counting("one"),
                };
                save(&dir, &text);
                let mut starter = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["starter", "--exact", "--ignored", "--nocapture"])
                    .env("STARTER", at)
                    .current_dir(dir.path())
                    .stdout(std::process::Stdio::piped())
                    .spawn()
                    .unwrap();
                let mut pids = vec![];
                for line in BufReader::new(starter.stdout.take().unwrap()).lines() {
                    let line = line.unwrap();
                    if line == "now" {
                        break;
                    }
                    // After the name of the test, where the harness has said it.
                    let words: Vec<&str> = line.split_whitespace().collect();
                    if let [.., "velt" | "program", pid] = words[..] {
                        pids.push(pid.parse::<u32>().unwrap());
                    }
                }
                #[cfg(unix)]
                pids.extend(first_started_by(pids[0]));
                assert!(pids.len() > 1 || cfg!(windows), "{at}: {pids:?}");
                starter.kill().unwrap();
                starter.wait().unwrap();
                let limit = Duration::from_secs(if at == "deaf" { 7 } else { 2 });
                assert!(gone(&pids, limit), "{at}: of {pids:?} some are left");
            });
        }
    });
}
