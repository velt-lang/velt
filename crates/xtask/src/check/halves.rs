//! The two halves of `--part nextest`: `--part unit` (the tests inside the crates' libraries and
//! programs) and `--part integration` (the files in their `tests/`). Each half builds only its own
//! test binaries. A crate's unit tests compile the whole crate a second time, and while
//! `velt_sema`'s did that beside `velt_sema` itself, everything that depends on it waited: on a
//! 3-core macOS runner the build of both took 20 minutes, the integration tests' alone 10, and
//! the unit tests are a tenth of the test time. So the queue runs them in a job of their own there
//! ([`crate::queue_checks::UNIT_APART`]).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Half {
    #[default]
    Both,
    Unit,
    Integration,
}

impl Half {
    /// cargo's arguments that choose the targets to build, for `cargo nextest`.
    pub(super) fn targets(self) -> &'static [&'static str] {
        match self {
            Half::Both => &[],
            Half::Unit => &["--lib", "--bins"],
            Half::Integration => &["--test", "*"],
        }
    }

    /// The tests of `filterset` that are in this half: a test is in exactly one of the two.
    pub(super) fn filter(self, filterset: &str) -> String {
        match self {
            Half::Both => filterset.to_string(),
            Half::Unit => format!("({filterset}) - kind(test)"),
            Half::Integration => format!("({filterset}) & kind(test)"),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Half::Both => "unit + integration tests",
            Half::Unit => "unit tests",
            Half::Integration => "integration tests",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_is_in_exactly_one_half() {
        assert_eq!(Half::Both.filter("all()"), "all()");
        assert_eq!(Half::Unit.filter("a() - b()"), "(a() - b()) - kind(test)");
        assert_eq!(
            Half::Integration.filter("a() - b()"),
            "(a() - b()) & kind(test)"
        );
    }

    /// The halves build libraries, programs and `tests/`. Cargo runs no tests in an example or a
    /// benchmark unless its manifest says `test = true`: such a test would run in neither half.
    #[test]
    fn no_other_target_has_tests() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut manifests = 0;
        for dir in std::fs::read_dir(crates).unwrap() {
            let path = dir.unwrap().path().join("Cargo.toml");
            let Ok(manifest) = std::fs::read_to_string(&path) else {
                continue;
            };
            manifests += 1;
            for table in manifest.split("\n[").skip(1) {
                let other = table.starts_with("[example]]") || table.starts_with("[bench]]");
                let tests = table.lines().any(|l| l.replace(' ', "") == "test=true");
                assert!(!(other && tests), "{}: [{table}", path.display());
            }
        }
        assert!(manifests > 10, "{manifests} manifests");
    }
}
