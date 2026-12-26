//! The benchmarks that measure std's ports of the runtime's work (#2196): each `bench(…)` of the
//! hook table (`Hook::bench`, std_hooks.rs) names a program of `bench/stdport/`, and every port's
//! program is on the warm-up list.

use std::path::{Path, PathBuf};

use velt_common::std_hooks::HOOKS;

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The `bench/stdport/` rows of ports that have no hook, because only std called the Rust they
/// replaced, so `HOOKS` can't name them. `html_escape_jsx` is the HTML escaper's second row:
/// `escapeHtml` and std/jsx's `escapeHtmlHexApos` in a program that sorts a class holding a
/// string, where `string` parameters have other attributes than in `html_escape` (they are in a
/// release object's key, docs/internals/design/std-object.md).
const PORTS_WITHOUT_A_HOOK: [&str; 4] = ["prng", "fnv", "html_escape", "html_escape_jsx"];

/// Ports whose benchmark is only on the longer list (`all.txt`): a debug program made of nothing but
/// the port's work runs at most 1.2 times faster with its objects (`html_escape_jsx` 1.4 times, but
/// it takes the most work of all but regular expressions).
const GAIN_LITTLE: [&str; 5] = [
    "html_escape_jsx",
    "mutex_with",
    "pow_int",
    "string_join",
    "string_order",
];

/// The warm-up stores what debug builds link (`velt cache warm`, std_cache/serve.rs), and prebuilt
/// objects will be what it reaches: a port not on its list runs unoptimized in debug builds, as
/// `localeCompare` did (+163% against the Rust). A port's benchmark exercises it, so it goes there.
#[test]
fn every_ported_hook_is_warmed() {
    let list = |name: &str| {
        let path = crates().join("../share/velt/warm").join(name);
        std::fs::read_to_string(path).expect("the warm-up list")
    };
    let (few, all) = (list("programs.txt"), list("all.txt"));
    let hooked = HOOKS.iter().filter_map(|h| Some((h.name, h.bench?)));
    let unhooked = PORTS_WITHOUT_A_HOOK.iter().map(|&row| (row, row));
    for (name, row) in hooked.chain(unhooked) {
        let line = format!("../../../bench/stdport/{row}.velt");
        let (list, file) = match GAIN_LITTLE.contains(&row) {
            true => (&all, "all.txt"),
            false => (&few, "programs.txt"),
        };
        assert!(
            list.lines().any(|l| l.trim() == line),
            "{name}: share/velt/warm/{file} has no `{line}`, so debug builds would compile \
             this port unoptimized",
        );
    }
}

#[test]
fn every_bench_row_exists() {
    let rows = crates().join("../bench/stdport");
    let mut benched = 0;
    for h in HOOKS {
        let Some(row) = h.bench else { continue };
        benched += 1;
        let file = rows.join(format!("{row}.velt"));
        assert!(
            file.is_file(),
            "{}: bench(\"{row}\") names no bench/stdport/{row}.velt",
            h.name
        );
    }
    assert!(benched > 0, "no hook names its benchmark");
}
