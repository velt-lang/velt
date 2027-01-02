//! Programs written in Velt, loaded with the real std through `velt_loader` (as `velt build`
//! loads them: the prelude, the `// load for:` globals) and checked by sema, for the tests whose
//! lowering reaches std's hooks: a hand-built HIR program has no std, and a hook lowering cannot
//! do without (integers as text, velt_common `std_hooks.rs`) is an ICE there (#2197). Tests that
//! never reach a hook keep their hand-built HIR (builder.rs). Shared with tests/native.rs, so
//! it names nothing of velt_vir: lowering is the caller's (`super::lower_src`).

use std::path::Path;

use velt_sema::hir;

/// `src` (the root module, `main`) loaded with std and checked; panics with the diagnostics.
pub fn check_src(src: &str) -> hir::Program {
    check_src_for(src, None)
}

/// [`check_src`] for the target triple `target` (`None`: this machine's), whose `#name` imports
/// pick std's variants.
pub fn check_src_for(src: &str, target: Option<&str>) -> hir::Program {
    check_src_map(src, target).0
}

/// [`check_src_for`] with the sources, for lowering with locations.
pub fn check_src_map(src: &str, target: Option<&str>) -> (hir::Program, velt_common::SourceMap) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/main.velt");
    check_src_at(&root, src, target)
}

/// [`check_src_map`] of `src` as the file `root`, whose folder has the modules it imports.
pub(crate) fn check_src_at(
    root: &Path,
    src: &str,
    target: Option<&str>,
) -> (hir::Program, velt_common::SourceMap) {
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let load = |preload: &[String]| {
        let (mut sm, mut diags) = (velt_common::SourceMap::new(), vec![]);
        let opts = velt_loader::LoadOptions {
            std_root: Some(std.clone()),
            root_source: Some(src.to_string()),
            target: target.map(str::to_string),
            preload,
            ..Default::default()
        };
        let loaded = velt_loader::load_program(&mut sm, root, opts, &mut diags)
            .unwrap_or_else(|e| panic!("load: {e}"));
        (loaded, sm, diags)
    };
    let (mut loaded, mut sm, mut diags) = load(&[]);
    // `RegExp` calls its engine by role, and nothing here serves a module that the check demands: it
    // is loaded for the program, whose source has it then (as with `--release`).
    let regexp = velt_common::std_module!(text_regex_regexp);
    if loaded.modules.iter().any(|m| m.path == regexp) {
        let engine = velt_common::std_module!(text_regex_engine).to_string();
        (loaded, sm, diags) = load(&[engine]);
    }
    assert!(
        diags.iter().all(|d| !d.is_error()),
        "load:\n{diags:#?}\n{src}"
    );
    let (program, diags) = velt_sema::check(&loaded.modules, loaded.root);
    let program = program.unwrap_or_else(|| panic!("check:\n{diags:#?}\n{src}"));
    (program, sm)
}

/// [`check_src`] with the root loaded as a std module (`velt/lang/<name>`), which may import
/// the intrinsics.
#[allow(dead_code)] // tests/native.rs shares this file and needs only `check_src`
pub fn check_std_src(name: &str, src: &str) -> hir::Program {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let std = manifest.join("../../std");
    let mut sm = velt_common::SourceMap::new();
    let mut diags = vec![];
    let root = std.join(format!("lang/{name}.velt"));
    let opts = velt_loader::LoadOptions {
        std_root: Some(std),
        root_source: Some(src.to_string()),
        std_root_as_std: true,
        ..Default::default()
    };
    let loaded = velt_loader::load_program(&mut sm, &root, opts, &mut diags)
        .unwrap_or_else(|e| panic!("load: {e}"));
    assert!(
        diags.iter().all(|d| !d.is_error()),
        "load:\n{diags:#?}\n{src}"
    );
    let (program, diags) = velt_sema::check(&loaded.modules, loaded.root);
    program.unwrap_or_else(|| panic!("check:\n{diags:#?}\n{src}"))
}
