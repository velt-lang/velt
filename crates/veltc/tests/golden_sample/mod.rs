//! Which goldens take the costlier or the rarer path of a build, by a hash of their path: the
//! release builds that go through LLVM, and the builds that compile std's prebuilt hook modules in.

use std::process::Command;

/// FNV-1a of a golden's path, with `/` (so the same on every OS).
pub(crate) fn path_hash(rel: &str) -> u64 {
    rel.bytes()
        .map(|b| if b == b'\\' { b'/' } else { b })
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// The backend flags of a golden's build in `mode`. A release build is velt_opt's optimized VIR
/// either way; LLVM (`velt`'s default for `--release`) then compiles the whole program, std and
/// packages included, at -O3 on every build, which took four fifths of the goldens' time (a
/// program that uses `fetch` was 100 MB of IR and a minute of clang), while Cranelift compiles
/// each function once into the build cache, for every golden after it. So one golden in
/// `VELT_GOLDEN_LLVM` (default 4, by a hash of its path, the same on every machine and run; `1`
/// or `all`: every golden; `0` or `none`: none) builds through LLVM and the others through
/// Cranelift. The Linux merge queue and the nightly check every golden through LLVM.
pub(crate) fn release_backend(mode: Option<&str>, rel: &str) -> &'static [&'static str] {
    let every = std::env::var("VELT_GOLDEN_LLVM").ok();
    match mode.is_some() && !through_llvm(rel, every.as_deref()) {
        true => &["--backend", "cranelift"],
        false => &[],
    }
}

/// Does the release build of the golden at `rel` go through LLVM, with `VELT_GOLDEN_LLVM` set to
/// `every`? By a hash of the path with `/`, so a golden builds through the same backend on every
/// OS.
fn through_llvm(rel: &str, every: Option<&str>) -> bool {
    let every = match every.map(str::trim) {
        Some("all") => 1,
        Some("none" | "0") => return false,
        Some(n) => n.parse::<u64>().unwrap_or(LLVM_EVERY),
        None => LLVM_EVERY,
    };
    path_hash(rel).is_multiple_of(every)
}

/// [`release_backend`]'s default: one golden in this many builds `--release` through LLVM.
const LLVM_EVERY: u64 = 4;

/// The goldens' builds link std's prebuilt hook modules' objects, as an installed toolchain's
/// builds do (`lib/hooks`): the first build that misses one compiles it in and stores its object
/// in the build cache (`VELT_PREBUILT_HOOKS=fill`, where clang is there), and the builds after it
/// link the object (#4182: 7% of a shard's build time). One golden in [`HOOKS_IN_EVERY`] (by a
/// hash of its path, the same on every OS) compiles the modules into the program instead, as a
/// checkout's builds do, so that path is checked on every shard at a fraction of the cost (whole
/// shards that compiled them in took 18% longer). `VELT_PREBUILT_HOOKS` set for the run (`0`:
/// compile them in every time) is kept.
pub(crate) fn hook_objects(cmd: &mut Command, rel: &str) {
    if std::env::var_os("VELT_PREBUILT_HOOKS").is_none() {
        let compiled_in = (path_hash(rel) >> 16).is_multiple_of(HOOKS_IN_EVERY);
        cmd.env(
            "VELT_PREBUILT_HOOKS",
            if compiled_in { "0" } else { "fill" },
        );
    }
}

/// [`hook_objects`]: one golden in this many compiles std's prebuilt hook modules in.
const HOOKS_IN_EVERY: u64 = 8;

#[test]
fn release_builds_through_llvm_for_a_sample() {
    let goldens: Vec<String> = (0..4000)
        .map(|i| format!("tests/golden/m{i}/a.velt"))
        .collect();
    let llvm = |every| (goldens.iter()).filter(|g| through_llvm(g, every)).count();
    // One in 4 by default, every one with `all` or `1`, none with `none` or `0`.
    assert!((800..1200).contains(&llvm(None)), "{}", llvm(None));
    assert_eq!(llvm(Some("4")), llvm(None));
    assert!((300..700).contains(&llvm(Some("8"))), "{}", llvm(Some("8")));
    assert_eq!(llvm(Some("all")), goldens.len());
    assert_eq!(llvm(Some("1")), goldens.len());
    assert_eq!(llvm(Some("none")), 0);
    assert_eq!(llvm(Some("0")), 0);
    // The same golden on every OS.
    for g in &goldens[..50] {
        assert_eq!(
            through_llvm(g, None),
            through_llvm(&g.replace('/', "\\"), None)
        );
    }
    // A debug build names no backend.
    assert!(release_backend(None, &goldens[0]).is_empty());
}

/// json_pad_keeps_its_panic.velt checks a release build through LLVM only (#5310: Windows x64's
/// funclets): its path keeps it in the sample on every run, so a rename must keep it there too.
#[test]
fn a_cleanup_pad_s_panic_golden_builds_through_llvm() {
    let rel = "tests/golden/std/json_pad_keeps_its_panic.velt";
    assert!(through_llvm(rel, None));
    assert!(through_llvm(&rel.replace('/', "\\"), None));
    assert!(release_backend(Some("release"), rel).is_empty());
}
