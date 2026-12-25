//! The end-to-end goldens' test, and the run by units of the goldens a change adds or edits.

use std::path::Path;
use std::process::Command;

use super::{cargo, Gate};

/// veltc's golden test: through cargo, or the binary `test` (relative to `root`) from an archive.
/// `VELT_GOLDEN_SHARD` passes through from the environment.
pub(super) fn golden_test(root: &Path, ws: &[String], test: Option<&str>) -> Command {
    let mut c = match test {
        Some(test) => Command::new(root.join(test)),
        None => {
            // `--workspace` resolves like the build above (`-p veltc` would compile velt_opt and
            // veltc again); `--exact golden` leaves velt_syntax's parser goldens to the tests.
            let mut c = cargo(&["test"]);
            c.args(ws).args(["--test", "golden", "--"]);
            c
        }
    };
    c.args(["--nocapture", "--exact", "golden"]);
    c
}

/// The goldens `list` names (`changed_tests` of `cargo xtask affected --github`,
/// crates/xtask/src/changed_first.rs, whose other entries name tests), as `VELT_GOLDEN` takes them.
fn named(list: &str) -> Option<String> {
    let golden = |e: &&str| !e.is_empty() && !e.contains(':');
    let named: Vec<&str> = list.split(',').map(str::trim).filter(golden).collect();
    (!named.is_empty()).then(|| named.join(","))
}

/// Makes the golden test `goldens` check those of `list` by units, in debug mode; false when the
/// list names none.
fn by_units(goldens: &mut Command, list: &str) -> bool {
    let Some(named) = named(list) else {
        return false;
    };
    // The order, the keys and the subset of the run before are not this one's.
    for var in [
        "VELT_GOLDEN_FILE",
        "VELT_GOLDEN_PASSED",
        "VELT_GOLDEN_RECORD",
        crate::changed_first::VAR,
    ] {
        goldens.env_remove(var);
    }
    goldens
        .env("VELT_UNITS", "2")
        .env("VELT_GOLDEN_MODES", "debug")
        .env("VELT_GOLDEN", named);
    true
}

impl Gate<'_> {
    /// Checks the goldens of `list` with the checker by units (`VELT_UNITS=2`, #2943), as the
    /// nightly's `golden-units` checks every golden. Of the 27 that failed there from 2026-12-20
    /// to 24, 10 had been added that day or the day before (#5337).
    pub(super) fn goldens_by_units(
        &mut self,
        mut goldens: Command,
        list: &str,
    ) -> Result<(), String> {
        if !by_units(&mut goldens, list) {
            return Ok(());
        }
        self.step("the change's own goldens by units", &mut goldens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changes_goldens_are_checked_by_units() {
        let list = "test:veltc::units,unit:velt_sema::a::tests,tests/golden/lang/a.velt,\
                    package:velt_opt,tests/golden/std/net/";
        let mut test = Command::new("golden");
        test.env("VELT_GOLDEN_FILE", "subset")
            .env("VELT_CHANGED_TESTS", list);
        assert!(by_units(&mut test, list));
        let env = |name: &str| {
            let mut vars = test.get_envs();
            let (_, value) = vars.find(|(n, _)| *n == name).expect(name);
            value.map(|v| v.to_string_lossy().into_owned())
        };
        assert_eq!(env("VELT_UNITS").as_deref(), Some("2"));
        assert_eq!(env("VELT_GOLDEN_MODES").as_deref(), Some("debug"));
        assert_eq!(
            env("VELT_GOLDEN").as_deref(),
            Some("tests/golden/lang/a.velt,tests/golden/std/net/")
        );
        for unset in [
            "VELT_GOLDEN_FILE",
            "VELT_GOLDEN_PASSED",
            "VELT_GOLDEN_RECORD",
            "VELT_CHANGED_TESTS",
        ] {
            assert_eq!(env(unset), None, "{unset}");
        }
    }

    /// Without a filter the golden test would check every golden.
    #[test]
    fn a_change_without_goldens_checks_none_by_units() {
        for list in ["", " , ", "test:veltc::units,package:velt_opt"] {
            let mut test = Command::new("golden");
            assert!(!by_units(&mut test, list), "{list:?}");
            assert_eq!(test.get_envs().count(), 0);
        }
    }

    /// The list reaches both jobs that check a pull request's goldens.
    #[test]
    fn a_pull_requests_golden_jobs_get_the_list() {
        let read = |p: &str| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
            (std::fs::read_to_string(root.join(p)).unwrap()).replace("\r\n", "\n")
        };
        let ci = read("ci.yml");
        for needed in [
            "      changed_tests: ${{ steps.plan.outputs.changed_tests }}\n      zig_goldens:",
            "      units: ${{ needs.pr-plan.outputs.changed_tests }}\n",
            "UNITS_GOLDENS: ${{ matrix.part == 'golden' && steps.plan.outputs.changed_tests || '' }}",
            "--fast --base HEAD^1 --units \"$UNITS_GOLDENS\"\n",
        ] {
            assert_eq!(ci.matches(needed).count(), 1, "ci.yml: `{needed}`");
        }
        let shards = read("queue-goldens.yml");
        for needed in [
            "UNITS_GOLDENS: ${{ inputs.units }}\n",
            " --units \"$UNITS_GOLDENS\"\n",
        ] {
            assert_eq!(
                shards.matches(needed).count(),
                1,
                "queue-goldens.yml: `{needed}`"
            );
        }
    }
}
