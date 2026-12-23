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
    /// Builds the tests of `plan` and packs them into `file`.
    pub(super) fn pack_tests(
        &mut self,
        plan: &Plan,
        ws: &[String],
        file: &str,
    ) -> Result<(), String> {
        let Some(filterset) = plan.filterset() else {
            return Err("--pack: the plan selects no tests, so there is nothing to pack".into());
        };
        if !self.dry_run && !has_nextest() {
            return Err("--pack needs cargo-nextest (its `archive`)".into());
        }
        // The libraries, `velt` and the tests in one call: in two, no test binary starts to build
        // before the last library is done. (`cargo nextest archive` alone would leave out the
        // runtime library, which the tests' programs link and no test depends on; it builds what
        // is left, xtask's tests: this running program can't be replaced on Windows.)
        let mut build = cargo(&["build"]);
        build.args(ws).args(["--exclude", "xtask"]);
        build.args(["--lib", "--bins", "--tests"]);
        self.step("build", &mut build)?;
        for (target, _) in golden_archive::WASM_RUNTIMES {
            let mut runtime = cargo(&["build", "-p", "velt_support", "--target", target]);
            self.step(&format!("the WebAssembly runtime ({target})"), &mut runtime)?;
        }
        let mut pack = cargo(&["nextest", "archive"]);
        pack.args(ws).args(["-E", &filterset]);
        pack.args(["--archive-file", file]);
        self.step(
            &format!("build the tests and pack them into {file}"),
            &mut pack,
        )
    }
}

/// nextest's arguments that choose what it runs: the workspace's tests, built first, or those in
/// the archive `file`, unpacked into the checkout `root`.
pub(super) fn source_args(root: &Path, ws: &[String], file: Option<&str>) -> Vec<String> {
    let Some(file) = file else {
        return ws.to_vec();
    };
    let root = root.to_string_lossy().into_owned();
    let mut args = vec!["--archive-file".to_string(), file.to_string()];
    args.extend(["--extract-to".to_string(), root.clone()]);
    args.push("--extract-overwrite".into());
    args.extend(["--workspace-remap".to_string(), root]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_replaces_the_build_and_goes_into_the_checkout() {
        let ws = workspace_args();
        let root = Path::new("/w/velt");
        assert_eq!(source_args(root, &ws, None), ["--workspace"]);
        assert_eq!(
            source_args(root, &ws, Some("tests.tar.zst")),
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
