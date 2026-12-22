//! Which changes run the C header check (`c-headers`) and the constant-time check
//! (`ct-counts`).

use super::*;

#[test]
fn the_header_check_runs_only_when_a_change_touches_what_it_checks() {
    for path in [
        "crates/veltc/src/native/headers/ctype.rs",
        "crates/veltc/src/native/c_decls.rs",
        "crates/veltc/src/native/mod.rs",
        "crates/veltc/tests/c_headers.rs",
        "crates/veltc/tests/c_constants.rs",
        "crates/veltc/tests/c_sources.rs",
        "crates/veltc/tests/c_crates.rs",
        "crates/vpm/src/native/crate_build.rs",
        "crates/veltc/tests/zig_env/mod.rs",
        "crates/velt_toolchain/src/zig.rs",
        "crates/vpm/src/native/c_build.rs",
        "crates/vpm/src/manifest/read/native.rs",
        "crates/vpm/src/manifest/allow_native.rs",
        "std/ffi/out.velt",
        ".github/actions/zig/action.yml",
    ] {
        assert!(plan(&[path]).c_headers, "{path}");
    }
    // Unrelated changes never download zig, even those that select everything else.
    for path in [
        "crates/velt_sema/src/check.rs",
        "crates/veltc/src/main.rs",
        "crates/veltc/src/commands/mod.rs",
        "crates/veltc/tests/c_functions.rs",
        "crates/veltc/tests/c_headers.rs.orig",
        "crates/veltc/tests/c_sources_more.rs",
        "crates/vpm/src/native/build.rs",
        "crates/velt_toolchain/src/lib.rs",
        "crates/vpm/src/manifest/read.rs",
        "std/fs/index.velt",
        "docs/internals/design/c-ffi.md",
        "Cargo.lock",
        "scripts/check.sh",
        ".github/workflows/ci.yml",
        ".github/actions/setup/action.yml",
        "something/new.txt",
    ] {
        assert!(!plan(&[path]).c_headers, "{path}");
    }
    // `--full` (a merge train, the nightly) knows no changes, so it checks the headers too, and
    // so does a change git can't tell.
    assert!(Plan::everything("--full").c_headers);
    assert!(Plan::unknown_changes("no base").c_headers);
    // A change that selects everything runs it only when it touches the check.
    assert!(!plan(&["Cargo.lock"]).c_headers);
    // A change that selects everything still runs it when it touches the check too, whichever
    // file comes first.
    assert!(plan(&["Cargo.lock", "std/ffi/out.velt"]).c_headers);
    assert!(plan(&["std/ffi/out.velt", "Cargo.lock"]).c_headers);
    // Comments change nothing it checks.
    let paths = vec!["crates/veltc/src/native/headers/ctype.rs".to_string()];
    let comments = Plan::for_changes(&graph(), &paths, &paths.iter().cloned().collect());
    assert!(!comments.c_headers);
}

#[test]
fn the_constant_time_check_runs_only_when_a_change_touches_what_it_checks() {
    for path in [
        "std/crypto/ed25519_sign.velt",
        "std/crypto/x25519_base.velt",
        "bench/crypto/ct/ed25519.probe",
        "scripts/ct-counts.py",
        "scripts/ct-shim.c",
        "crates/veltc/tests/ct_counts.rs",
        "std/lang/intrinsics/decorators.velt",
    ] {
        assert!(plan(&[path]).ct_counts, "{path}");
    }
    // The optimizer and the code generator are the nightly's: too many changes touch them.
    for path in [
        "crates/velt_opt/src/lib.rs",
        "crates/velt_codegen_llvm/src/lib.rs",
        "std/fs/index.velt",
        "Cargo.lock",
        ".github/workflows/ci.yml",
    ] {
        assert!(!plan(&[path]).ct_counts, "{path}");
    }
    assert!(Plan::everything("--full").ct_counts);
    assert!(plan(&["Cargo.lock", "std/crypto/sha512.velt"]).ct_counts);
    assert!(plan(&["std/crypto/sha512.velt", "Cargo.lock"]).ct_counts);
}
