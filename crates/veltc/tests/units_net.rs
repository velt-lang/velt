//! An error a check by units finds after the bodies' check is confirmed by one whole check before
//! it is shown (veltc `driver/units_net.rs`). A right program and a type mistake are checked once.

mod no_window;
mod test_dir;

const RIGHT: &str = "const m = new Map([[\"a\", 1]]);\nconsole.log(m.get(\"a\"));\n";

/// A type mistake, which the program's body has.
const MISTAKE: &str = "const n: number = \"s\";\nconsole.log(n);\n";

/// Two errors of the passes after the bodies: a lock's value read without the lock through a type
/// parameter, and an error a clause doesn't name.
const LATE: &str = "function shown<T>(v: T): string {\n  return `${v}`;\n}\n\
                    class Bad extends Error {}\n\
                    function fails(): number throws never {\n  throw new Bad(\"b\");\n}\n\
                    const lock = shared(new Mutex(1));\n\
                    console.log(shown(lock), fails());\n";

struct Net {
    dir: test_dir::TestDir,
}

struct Said {
    passed: bool,
    out: String,
    err: String,
}

impl Said {
    /// How many times the program was loaded, and so checked.
    fn checks(&self) -> usize {
        let parse = |l: &&str| l.starts_with("velt: parse");
        self.err.lines().filter(parse).count()
    }

    /// The report without the timings and what the units say.
    fn report(&self) -> String {
        let own = |l: &&str| !l.starts_with("velt:") && !l.starts_with("velt-units:");
        self.err.lines().filter(own).collect::<Vec<_>>().join("\n")
    }
}

impl Net {
    /// With std's unit on disk.
    fn new() -> Net {
        let net = Net {
            dir: test_dir::TestDir::new(),
        };
        let made = net.velt(&["check"], RIGHT, "2", &[("VELT_UNITS_MAKE", "1")]);
        assert!(made.passed, "{}", made.err);
        net
    }

    fn velt(&self, args: &[&str], src: &str, units: &str, env: &[(&str, &str)]) -> Said {
        std::fs::write(self.dir.path().join("main.velt"), src).unwrap();
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(args)
            .arg("main.velt")
            .current_dir(self.dir.path())
            .env("VELT_UNITS", units)
            .env("VELT_UNITS_DISK", self.dir.path().join("units"))
            .env("VELT_UNITS_SAY", "1")
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_BUILD_STAMP", "off")
            .env_remove("VELT_UNITS_FREEZE")
            .env_remove("VELT_UNITS_MAKE")
            .env_remove("VELT_UNITS_LATE_ERROR")
            .env_remove("VELT_STD_SUMMARY_EAGER")
            .envs(env.iter().copied());
        let out = cmd.output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        Said {
            passed: out.status.success(),
            out: text(&out.stdout),
            err: text(&out.stderr),
        }
    }

    fn check(&self, src: &str, units: &str) -> Said {
        self.velt(&["check", "-v"], src, units, &[])
    }
}

const AGAIN: &str = "velt: checked again whole for";

#[test]
fn only_an_error_of_a_later_pass_is_checked_again_whole_and_once() {
    let net = Net::new();
    for units in ["always", "2"] {
        for (src, checks) in [(RIGHT, 1), (MISTAKE, 1), (LATE, 2)] {
            let said = net.check(src, units);
            assert!(said.err.contains("std's unit loaded"), "{}", said.err);
            assert_eq!(said.checks(), checks, "{units}: {src}\n{}", said.err);
            assert_eq!(said.err.contains(AGAIN), checks == 2, "{}", said.err);
            assert_eq!(said.passed, src == RIGHT, "{}", said.err);
            // What is shown is the whole check's.
            assert_eq!(said.report(), net.check(src, "off").report());
        }
    }
}

/// An error that only the check by units has never reaches a user.
#[test]
#[cfg(debug_assertions)]
fn an_error_no_whole_check_has_is_not_shown() {
    let net = Net::new();
    let planted = [("VELT_UNITS_LATE_ERROR", "1")];
    let ran = net.velt(&["run"], RIGHT, "always", &planted);
    assert!(ran.passed, "{}", ran.err);
    assert_eq!(ran.out, "1\n");
    let told = "a planted late error; whole it says: no error";
    assert!(ran.err.contains(told), "{}", ran.err);
    // Beside a true one, which is shown alone.
    let both = net.velt(&["check"], LATE, "always", &planted);
    assert_eq!(
        both.report(),
        net.velt(&["check"], LATE, "off", &[]).report()
    );
    assert!(both.err.contains("a planted late error"), "{}", both.err);
    // Not planted to be passed over, it stops a compiler with debug assertions.
    let stops = [("VELT_UNITS_LATE_ERROR", "stop")];
    let stopped = net.velt(&["check"], RIGHT, "always", &stops);
    assert!(!stopped.passed);
    assert!(
        stopped.err.contains("whole it says: no error"),
        "{}",
        stopped.err
    );
}
