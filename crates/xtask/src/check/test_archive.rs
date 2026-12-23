//! The unit and integration tests' build in one file, so a train builds them once per OS and runs
//! them in shards on other runners: `cargo xtask check --part nextest --pack <file>` builds every
//! test binary and packs them with nextest's own archive (`cargo nextest archive`), and
//! `--part nextest --archive <file>` unpacks it and runs the tests without building (with
//! `VELT_TEST_SHARD=<i>/<n>`, one shard). Every shard sees the same list of tests, so nextest's
//! `--partition` gives each test to exactly one of them.
//!
//! What the archive holds besides the test binaries and `velt` (the runtime libraries for this OS
//! and for WebAssembly, `velt-kit`) is listed in .config/nextest.toml, `profile.default.archive`.
//! Like the goldens' archive ([`crate::golden_archive`]) it unpacks into a checkout at the path it
//! was built in: the test binaries have that path compiled in.

use super::*;

impl Gate<'_> {
    /// Builds the tests of `plan` that are in `half` and packs them into `file`.
    pub(super) fn pack_tests(
        &mut self,
        plan: &Plan,
        ws: &[String],
        file: &str,
        half: Half,
    ) -> Result<(), String> {
        let Some(filterset) = plan.filterset() else {
            return Err("--pack: the plan selects no tests, so there is nothing to pack".into());
        };
        if !self.dry_run && !has_nextest() {
            return Err("--pack needs cargo-nextest (its `archive`)".into());
        }
        // The runtime library is linked by the programs the tests build, not by the tests.
        let mut libraries = cargo(&["build"]);
        libraries.args(ws).args(["--exclude", "xtask"]);
        libraries.args(["--lib", "--bins"]);
        self.step("the libraries and programs", &mut libraries)?;
        for (target, _) in golden_archive::WASM_RUNTIMES {
            let mut runtime = cargo(&["build", "-p", "velt_support", "--target", target]);
            self.step(&format!("the WebAssembly runtime ({target})"), &mut runtime)?;
        }
        let mut pack = cargo(&["nextest", "archive"]);
        pack.args(ws).args(half.targets());
        pack.args(["-E", &half.filter(&filterset)]);
        pack.args(["--archive-file", file]);
        self.step(
            &format!("build the {} and pack them into {file}", half.name()),
            &mut pack,
        )
    }
}

/// nextest's arguments that choose what it runs: the workspace's tests in `half`, built first, or those in
/// the archive `file`, unpacked into the checkout `root`.
pub(super) fn source_args(
    root: &Path,
    ws: &[String],
    half: Half,
    file: Option<&str>,
) -> Vec<String> {
    let Some(file) = file else {
        let targets = half.targets().iter().map(|t| t.to_string());
        return ws.iter().cloned().chain(targets).collect();
    };
    let root = root.to_string_lossy().into_owned();
    let mut args = vec!["--archive-file".to_string(), file.to_string()];
    args.extend(["--extract-to".to_string(), root.clone()]);
    args.push("--extract-overwrite".into());
    args.extend(["--workspace-remap".to_string(), root]);
    args
}

/// Makes `tmp` in the target directory, `CARGO_TARGET_TMPDIR` of the integration tests: cargo does
/// when it builds them, and an archive doesn't have it. A test that takes the directory for granted
/// (crates/veltc/tests/packages.rs) passed only when one that makes it ran before.
pub(super) fn make_tmp_dir(target: &Path, dry_run: bool) -> Result<(), String> {
    let dir = target.join("tmp");
    if dry_run {
        return Ok(());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_from_an_archive_has_the_tests_tmp_directory() {
        let target = std::env::temp_dir().join(format!("velt-xtask-tmp-{}", std::process::id()));
        make_tmp_dir(&target, true).unwrap();
        assert!(!target.exists());
        // Twice: a target directory that has it stays as it is.
        make_tmp_dir(&target, false).unwrap();
        std::fs::write(target.join("tmp/kept"), "").unwrap();
        make_tmp_dir(&target, false).unwrap();
        assert!(target.join("tmp/kept").is_file());
        std::fs::remove_dir_all(&target).unwrap();
        // Only a run from an archive needs it, and it does so before the tests start.
        let check = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/check.rs");
        let check = std::fs::read_to_string(check).unwrap();
        let call = check
            .find("test_archive::make_tmp_dir(")
            .expect("check.rs calls it");
        assert!(call < check.find("self.step(&name, &mut tests)").unwrap());
    }

    #[test]
    fn an_archive_replaces_the_build_and_goes_into_the_checkout() {
        let ws = workspace_args();
        let root = Path::new("/w/velt");
        let built = |half| source_args(root, &ws, half, None);
        assert_eq!(built(Half::Both), ["--workspace"]);
        assert_eq!(built(Half::Unit), ["--workspace", "--lib", "--bins"]);
        assert_eq!(built(Half::Integration), ["--workspace", "--test", "*"]);
        assert_eq!(
            source_args(root, &ws, Half::Integration, Some("tests.tar.zst")),
            [
                "--archive-file",
                "tests.tar.zst",
                "--extract-to",
                "/w/velt",
                "--extract-overwrite",
                "--workspace-remap",
                "/w/velt",
            ]
        );
    }

    #[test]
    fn the_archive_takes_the_libraries_programs_link() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let config = std::fs::read_to_string(root.join(".config/nextest.toml")).unwrap();
        let archive = config
            .split("[profile.default.archive]")
            .nth(1)
            .and_then(|t| t.split("\n]").next())
            .expect(".config/nextest.toml: [profile.default.archive]");
        let mut wanted = vec![
            "target/debug/libvelt_support.a",
            "target/debug/velt_support.lib",
            "target/debug/velt-kit",
            "target/debug/velt-kit.exe",
        ];
        wanted.extend(golden_archive::WASM_RUNTIMES.iter().map(|(_, lib)| *lib));
        for file in wanted {
            let path = file.strip_prefix("target/").unwrap();
            assert!(archive.contains(&format!("path = \"{path}\"")), "{path}");
        }
    }
}
