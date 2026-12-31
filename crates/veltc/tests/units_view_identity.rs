//! Objects and views by units (std a unit of its own, `VELT_UNITS=2`) as in a whole-program run:
//! an object held for a comparison by identity is the object (#5063), a cast that makes a view
//! makes it, and an error naming a held type names the one a whole-program check names. Its own
//! file, apart from `units_goldens.rs`, whose many goldens are slow to repeat under load.

mod no_window;
mod test_dir;

use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// How long one `velt` run here may take, and (on Linux) how much memory it may hold: a check
/// whose rounds never end grows by hundreds of megabytes a second, and one took the memory of
/// the CI runner it ran on (#4710). The goldens here take a few seconds and under 1 GB.
const LIMIT: Duration = Duration::from_secs(300);
const LIMIT_RSS_MB: u64 = 4096;

trait Bounded {
    /// The command's output, as `output()` gives it; it is stopped, failing the test, past
    /// [`LIMIT`] or [`LIMIT_RSS_MB`].
    fn bounded(&mut self, what: &str) -> Output;
}

impl Bounded for Command {
    fn bounded(&mut self, what: &str) -> Output {
        use std::io::Read;
        let mut child = (self.stdout(Stdio::piped()).stderr(Stdio::piped()))
            .spawn()
            .unwrap();
        let drain = |mut r: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut b = vec![];
                r.read_to_end(&mut b).map(|_| b).unwrap_or_default()
            })
        };
        let out = drain(Box::new(child.stdout.take().unwrap()));
        let err = drain(Box::new(child.stderr.take().unwrap()));
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            let rss = rss_mb(child.id());
            if start.elapsed() > LIMIT || rss.is_some_and(|mb| mb > LIMIT_RSS_MB) {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "{what}: stopped after {:.1} s holding {} MB",
                    start.elapsed().as_secs_f64(),
                    rss.unwrap_or(0)
                );
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        let (stdout, stderr) = (out.join().unwrap(), err.join().unwrap());
        Output {
            status,
            stdout,
            stderr,
        }
    }
}

/// The resident memory of process `pid` in MB: Linux's `/proc`, `ps` on the other Unixes, none
/// on Windows.
fn rss_mb(pid: u32) -> Option<u64> {
    let kb = match std::fs::read_to_string(format!("/proc/{pid}/status")) {
        Ok(status) => {
            let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
            line.split_whitespace().nth(1)?.to_owned()
        }
        Err(_) if cfg!(unix) => {
            let ps = Command::new("ps")
                .args(["-o", "rss=", "-p", &pid.to_string()])
                .output()
                .ok()?;
            String::from_utf8_lossy(&ps.stdout).trim().to_owned()
        }
        Err(_) => return None,
    };
    Some(kb.parse::<u64>().ok()? / 1024)
}

/// The repository.
fn root() -> std::path::PathBuf {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    crates.and_then(|c| c.parent()).unwrap().to_path_buf()
}

/// Runs each of `goldens` (paths below tests/golden, without `.velt`) by units, std's unit kept
/// on disk between them, and compares its output and exit status with the golden's.
fn run_by_units(goldens: &[&str]) {
    let dir = test_dir::TestDir::new();
    let mut failed = String::new();
    for g in goldens {
        let path = root().join("tests/golden").join(g);
        let read = |ext: &str| std::fs::read_to_string(path.with_extension(ext)).ok();
        let ran = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("run")
            .arg(path.with_extension("velt"))
            .current_dir(root())
            .stdin(std::process::Stdio::null())
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", dir.path())
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_DEBUG_ALLOC", "1")
            .env_remove("VELT_UNITS_FREEZE")
            .env_remove("VELT_STD_SUMMARY_EAGER")
            .bounded(g);
        let code = read("code").map_or(0, |c| c.trim().parse::<i32>().unwrap());
        let out = String::from_utf8_lossy(&ran.stdout).replace('\r', "");
        let want = read("out").unwrap_or_default().replace('\r', "");
        if out != want || ran.status.code() != Some(code) {
            failed += &format!(
                "{g}: {}\n--- stdout ---\n{out}--- stderr ---\n{}\n",
                ran.status,
                String::from_utf8_lossy(&ran.stderr)
            );
        }
        // Nothing is said of writes to std's frozen unit: there are none (#4275).
        let err = String::from_utf8_lossy(&ran.stderr).into_owned();
        if err.contains("writes to frozen definitions") {
            failed += &format!("{g}: writes std's frozen unit:\n{err}\n");
        }
    }
    assert!(failed.is_empty(), "{failed}");
}

/// `velt run` of `src` by units (std's unit kept in `disk`) or as a whole program: its stdout.
fn run_src(src: &str, units: Option<&std::path::Path>) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "main.velt"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::null())
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_UNITS", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    if let Some(disk) = units {
        cmd.env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", disk)
            .env("VELT_UNITS_MAKE", "1");
    }
    let ran = cmd.bounded("main.velt");
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "units={}: {err}", units.is_some());
    String::from_utf8_lossy(&ran.stdout).replace('\r', "")
}

/// A field's object read through an interface's getter (`r.mid.leaf`), compared with another
/// read of it whose getter runs after the first is held, is one object: the hold shares it
/// rather than copying it (velt_vir `expr_held_compared`), by units as in a whole-program run.
/// A whole-program build counted the object's type for glue it builds besides, and so answered
/// `true`; by units it held a copy and answered `false` (#5063).
#[test]
fn an_object_held_for_a_comparison_by_identity_is_the_object() {
    run_by_units(&["lang/any_object_iface_part_write_view"]);
    let src = "interface Leaf {\n  n: number;\n}\n\ninterface Mid {\n  tag: string;\n  leaf: Leaf;\n}\n\ninterface Root {\n  mid: Mid;\n  go(): void;\n}\n\nfunction main(): void {\n  const lit = { mid: { tag: \"m\", leaf: { n: 1 } }, go: () => {} };\n  const r = lit as unknown as Root;\n  r.mid.leaf.n = 7;\n  console.log(r.mid === r.mid, r.mid.leaf === r.mid.leaf);\n  console.log(lit.mid.leaf.n);\n}\n";
    // `Object.is` holds its first operand too.
    let is = src.replace(
        "r.mid.leaf === r.mid.leaf",
        "Object.is(r.mid.leaf, r.mid.leaf)",
    );
    let disk = test_dir::TestDir::new();
    for src in [src.to_string(), is] {
        // Node 22 prints this.
        let want = "true true\n7\n";
        assert_eq!(run_src(&src, None), want, "whole program:\n{src}");
        assert_eq!(run_src(&src, Some(disk.path())), want, "by units:\n{src}");
    }
}

/// The errors of each of `goldens` (paths below tests/golden) by units are a whole-program
/// check's, with their notes and in their order.
fn errors_by_units(goldens: &[&str]) {
    let dir = test_dir::TestDir::new();
    for g in goldens {
        let file = root().join("tests/golden").join(g);
        let check = |units: bool| {
            let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
            cmd.arg("check")
                .arg(file.file_name().unwrap())
                .current_dir(file.parent().unwrap())
                .env("VELT_UNITS", "off")
                .env("VELT_BUILD_CACHE", "off");
            if units {
                cmd.env("VELT_UNITS", "2")
                    .env("VELT_UNITS_DISK", dir.path())
                    .env("VELT_UNITS_MAKE", "1");
            }
            let ran = cmd.bounded(g);
            let err = String::from_utf8_lossy(&ran.stderr).into_owned();
            let lines = err.lines().filter(|l| !l.starts_with("velt-units"));
            (ran.status.code(), lines.collect::<Vec<_>>().join("\n"))
        };
        let whole = check(false);
        assert_ne!(whole.0, Some(0), "{g} has errors");
        assert_eq!(check(true), whole, "{g}");
    }
}

/// The type an `Object.defineProperty` error names as held by the program is the first by name
/// of those that aren't plain data, not the first interned: by units std's types are interned
/// first, and the error named `Map<string, f64>` where a whole-program check named
/// `Promise<f64>` (the nightly's units leg).
#[test]
fn a_define_property_error_names_the_same_held_type() {
    errors_by_units(&["lang/errors/define_property_any_builtin.velt"]);
}

/// A class instance cast to an object type through `unknown` is a view of it (velt_vir
/// `any_view.rs`). By units, std's unit had only a stub of `Proxy`, so the build lowered the
/// cast without the view maker and the run stopped with `TypeError: the value is not a V`;
/// such a build is refused and built whole-program (velt_vir `refusing`).
#[test]
fn a_cast_that_makes_a_view_makes_it_by_units() {
    run_by_units(&["lang/object_view_concat_hint"]);
}

/// A cast that can't make a view stops, as in a whole-program run: std's unit has `JSON`, and the
/// record a `JSON.parse` returns made a view of a program that parses nothing, whose other casts
/// were copies then (velt_sema `record_cast_views/held.rs`).
#[test]
fn a_cast_refused_as_a_view_stops_by_units() {
    run_by_units(&["lang/object_view_refused_class_throws"]);
}

/// A class instance cast to an object type through `unknown` is a view of it (velt_vir
/// `any_view.rs`), and a build by units makes it as a whole-program build does: its walk loads
/// `Proxy`'s global module where the check expects views, so the view maker (`[PROXY_VIEW]`)
/// and the traps lowering calls (`[PROXY_GET]`, read by `v.x`) are the program's. It didn't, and
/// such a build was refused and built again whole-program (or, before that, threw
/// `TypeError: the value is not a V`). The app's bodies are checked with `Proxy` loaded too, so
/// `Object.keys` and `JSON.stringify` of a view ask the object it views (`z` too).
///
/// Two programs: the first only casts, prints and writes a field, so nothing but the walk loads
/// `Proxy` (without the walk's change it was built whole-program); the second lists a view's
/// keys, whose std code reaches `Proxy` by itself (without the app's stage change it printed the
/// view type's keys alone).
#[test]
fn a_build_by_units_that_makes_views_stays_by_units() {
    let class = "class A {\n  x = 1;\n  toString(): string {\n    return \"str\" + this.x;\n  }\n  valueOf(): number {\n    return 40 + this.x;\n  }\n}\ntype V = { x: number };\n";
    let casts = format!("{class}function opt(flag: boolean): V | undefined {{\n  return flag ? (new A() as unknown as V) : undefined;\n}}\nconst o = opt(true);\nconsole.log(o + \"\", `${{o}}`);\nconst v = new A() as unknown as V;\nv.x = 5;\nconsole.log(v.x, String(v));\n");
    let keys = "type V = { x: number };\nconst w = { x: 1, z: 2 } as unknown as V;\nconsole.log(Object.keys(w).join(), JSON.stringify(w));\n";
    // Node 22 prints these.
    let programs = [
        (casts.as_str(), "41 str1\n5 str5\n"),
        (keys, "x,z {\"x\":1,\"z\":2}\n"),
    ];
    let disk = test_dir::TestDir::new();
    for (src, want) in programs {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let ran = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "main.velt"])
            .current_dir(dir.path())
            .stdin(std::process::Stdio::null())
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", disk.path())
            .env("VELT_UNITS_MAKE", "1")
            .env_remove("VELT_UNITS_FREEZE")
            .env_remove("VELT_STD_SUMMARY_EAGER")
            .bounded("main.velt");
        let err = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{src}\n{err}");
        assert!(!err.contains("built whole-program"), "{src}\n{err}");
        let out = String::from_utf8_lossy(&ran.stdout).replace('\r', "");
        assert_eq!(out, want, "by units:\n{src}\n{err}");
        assert_eq!(run_src(src, None), want, "whole program:\n{src}");
    }
}

/// A new key written to an object that is cast to a record is the object's by units too: whether the
/// program's objects keep one is asked of the program's walk (velt_sema `live_extra_keys.rs`
/// `keeps_keys`). By units nothing was live there, and the write was refused (#7852).
#[test]
fn a_key_added_through_a_record_is_the_object_s_by_units() {
    run_by_units(&["lang/record_view_refused_typed"]);
}

/// Whether an `Error` is held as what was thrown, by nobody's code, is asked of the program's walk
/// (velt_sema `view_refusal/added.rs` `std_sources`): with all of std live in its unit, every program
/// that writes a field through a cast had one, and a wrong value was refused at another place. And a
/// field added to an object of a class of std's stays on it by units too.
#[test]
fn what_std_holds_as_any_is_the_program_s_by_units() {
    run_by_units(&[
        "lang/any_view_wrong_value",
        "lang/class_std_added_field",
        "lang/class_std_added_field_sent",
        "lang/class_std_added_field_thrown",
        "lang/class_std_added_field_within",
    ]);
}
