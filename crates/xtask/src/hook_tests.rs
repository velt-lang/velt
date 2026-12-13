//! The tests of the compiler's std hook table (crates/velt_common/src/std_hooks.rs) that
//! `cargo xtask precheck` runs when a change can break them, so a renamed std function or a
//! benchmark the table names that is gone fails before the push, not in CI.

/// What a change needs of the hook tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HookTests {
    /// `cargo test -p velt_sema --test std_hooks`: every entry resolves in std with its
    /// signature (a few seconds once built).
    pub signatures: bool,
    /// `cargo test -p velt_common --test hook_benches`: the benchmarks the table names and the
    /// warm-up list (bench/stdport, share/velt/warm; well under a second).
    pub guard: bool,
}

/// The table (with module state's, the string methods', the `any` operations' and the weak core's
/// rows), the type language its signatures are written in (whose macros build every `Sig`) and the
/// std module table it names modules by.
const TABLE: &[&str] = &[
    "crates/velt_common/src/std_hooks.rs",
    "crates/velt_common/src/std_hooks/string_hooks.rs",
    "crates/velt_common/src/std_hooks/weak_hooks.rs",
    "crates/velt_common/src/std_hooks/module_hooks.rs",
    "crates/velt_common/src/std_hooks/any_hooks.rs",
    "crates/velt_common/src/std_hooks/inspect_hooks.rs",
    "crates/velt_common/src/hook_sig.rs",
    "crates/velt_common/src/std_modules.rs",
];

/// What the guard reads: its own file, the benchmarks the table names and the warm-up list.
const GUARDED: &[&str] = &[
    "crates/velt_common/tests/hook_benches.rs",
    "bench/stdport/",
    "share/velt/warm/programs.txt",
];

impl HookTests {
    /// Adds what a change to `path` (relative, `/`-separated) needs.
    pub fn add(&mut self, path: &str) {
        let table = TABLE.contains(&path);
        self.signatures |=
            table || path == "crates/velt_sema/tests/std_hooks.rs" || path.starts_with("std/");
        self.guard |= table || GUARDED.iter().any(|g| path.starts_with(g));
    }

    /// The `cargo test` arguments of each selected test, with its name and how to fix it.
    pub fn commands(&self) -> Vec<(&'static str, [&'static str; 5], &'static str)> {
        let mut out = vec![];
        if self.signatures {
            out.push((
                "std hook signatures (velt_sema std_hooks)",
                ["test", "-p", "velt_sema", "--test", "std_hooks"],
                "make velt_common's std_hooks.rs and std agree: each entry names a definition of \
                 std with the signature the table gives",
            ));
        }
        if self.guard {
            out.push((
                "port benchmarks (velt_common hook_benches)",
                ["test", "-p", "velt_common", "--test", "hook_benches"],
                "give each `bench(…)` of the table its bench/stdport program, and list it in \
                 share/velt/warm/programs.txt",
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(paths: &[&str]) -> HookTests {
        let mut t = HookTests::default();
        for p in paths {
            t.add(p);
        }
        t
    }

    #[test]
    fn std_and_the_table_run_the_signatures_and_the_compiler_the_guard() {
        let both = HookTests {
            signatures: true,
            guard: true,
        };
        assert_eq!(of(&["crates/velt_common/src/std_hooks.rs"]), both);
        assert_eq!(of(&["crates/velt_common/src/hook_sig.rs"]), both);
        let std = of(&["std/lang/hooks/number_text.velt"]);
        assert_eq!((std.signatures, std.guard), (true, false));
        for path in [
            "bench/stdport/int_to_string.velt",
            "share/velt/warm/programs.txt",
        ] {
            assert_eq!(
                of(&[path]),
                HookTests {
                    signatures: false,
                    guard: true
                },
                "{path}"
            );
        }
        for path in [
            "crates/velt_fmt/src/lib.rs",
            "docs/README.md",
            "crates/velt_vir/tests/a.rs",
            "crates/velt_vir/src/lower/strbuf.rs",
            "crates/velt_opt/src/lib.rs",
        ] {
            assert_eq!(of(&[path]), HookTests::default(), "{path}");
        }
        assert_eq!(
            of(&["std/a.velt", "bench/stdport/fnv.velt"])
                .commands()
                .len(),
            2
        );
    }

    /// CI selects the guard for the benchmarks it reads (read_by_tests.rs `bench/`), even for a
    /// comment-only change, and no longer for the compiler crates, whose sources no velt_common
    /// test reads.
    #[test]
    fn ci_runs_the_guard_with_the_sources_it_reads() {
        use crate::graph::Graph;
        use crate::plan::Plan;
        let krate = |dir: &str, dep: &str| {
            let deps = match dep {
                "" => String::new(),
                d => format!("{d}.workspace = true\n"),
            };
            let toml = format!("[package]\nname = \"{dir}\"\n\n[dependencies]\n{deps}");
            (dir.to_string(), toml)
        };
        let g = Graph::from_manifests(&[
            krate("velt_common", ""),
            krate("velt_sema", "velt_common"),
            krate("velt_vir", "velt_sema"),
            krate("velt_opt", "velt_vir"),
            krate("velt_codegen_llvm", "velt_opt"),
            krate("velt_codegen_cl", "velt_vir"),
            krate("velt_lsp", "velt_sema"),
            krate("veltc", "velt_lsp"),
        ]);
        let paths = vec!["bench/stdport/int_to_string.velt".to_string()];
        let p = Plan::for_paths(&g, &paths);
        assert!(!p.full && p.packages.contains("velt_common"), "{p:?}");
        let comments = Plan::for_changes(&g, &paths, &paths.iter().cloned().collect());
        assert!(comments.packages.contains("velt_common"), "{comments:?}");
        for path in [
            "crates/velt_lsp/src/hover.rs",
            "crates/velt_sema/src/check.rs",
            "crates/velt_vir/src/lower/strbuf.rs",
            "crates/velt_codegen_cl/src/lib.rs",
        ] {
            let p = Plan::for_paths(&g, &[path.to_string()]);
            assert!(!p.packages.contains("velt_common"), "{path}: {p:?}");
        }
    }
}
