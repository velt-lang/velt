//! `velt manifest` and `velt native build` (`native headers` is in `native_headers`). Status lines
//! go to stderr (cargo style), so stdout stays free for program output.

use vpm::native::c_build::{build, CBuildRequest};
use vpm::native::{NativeMeta, NativeOrigin};

use super::project::Project;
use crate::style;

/// `velt manifest [--json]`: read and validate the package's manifest; with `json`, print it on
/// stdout with defaults filled in, for tools that cannot read `package.velt` themselves.
pub fn manifest(json: bool) -> Result<(), String> {
    let root = Project::current_root()?;
    let manifest = vpm::Manifest::from_dir(&root)?;
    super::project::warn_toolchain_mismatch(&manifest);
    if json {
        let mut json = manifest.to_json();
        if let Some(local) = local_view(&root)? {
            json["local"] = local;
        }
        let json = serde_json::to_string_pretty(&json).expect("ICE: a manifest serializes to JSON");
        println!("{json}");
    } else {
        let path = root.join(vpm::manifest::MANIFEST_FILE);
        let package = &manifest.package;
        style::status(
            "Checked",
            &format!("{} ({} {})", path.display(), package.name, package.version),
        );
    }
    Ok(())
}

/// What `package.local.velt` files make of the package at `root`: the `files`, the `places` where one is
/// looked for, and the merged `manifest`. `None` for a compiler without a `velt` to ask.
fn local_view(root: &std::path::Path) -> Result<Option<serde_json::Value>, String> {
    let Some(cli) = velt_toolchain::cli::Cli::find() else {
        return Ok(None);
    };
    let said = cli.ask(&["local".as_ref()], Some(root), &[])?;
    let unreadable = |e: &dyn std::fmt::Display| {
        format!("`velt` gave no answer about local files: {e} (are both from one toolchain?)")
    };
    let mut view: serde_json::Value = serde_json::from_str(&said).map_err(|e| unreadable(&e))?;
    let text = view["manifest"].as_str().unwrap_or_default();
    view["manifest"] = vpm::Manifest::parse_installed(text)?.to_json();
    Ok(Some(view))
}

/// `velt native build [--target <triple>]`.
pub fn native_build(target: Option<String>) -> Result<(), String> {
    let root = Project::current_root()?;
    let manifest = vpm::Manifest::from_dir(&root)?;
    let target = target.unwrap_or_else(velt_codegen_cl::host_triple);
    if !vpm::manifest::NATIVE_TARGETS.contains(&target.as_str()) {
        return Err(format!(
            "native libraries cannot be built for `{target}` (supported: {})",
            vpm::manifest::NATIVE_TARGETS.join(", ")
        ));
    }
    if !manifest.has_bundles() {
        return Err(format!(
            "package `{}` has no C `sources` in package.velt (`native.c`)",
            manifest.package.name
        ));
    }
    let out = root.join("target").join("velt-native").join(&target);
    style::status("Building", &format!("native library for {target}"));
    build(CBuildRequest {
        root: &root,
        manifest: &manifest,
        target: &target,
        out: &out,
        origin: NativeOrigin::BuiltFromSource,
        velt_h: crate::native::velt_h_dir().as_deref(),
        compiling: &|| {},
        first_for_target: &|| crate::native::first_for_target(&target),
        needs_redistributable: &|library, dlls| {
            crate::native::needs_redistributable(&manifest.package.name, library, dlls);
        },
        stop: &Default::default(),
        kept: None,
    })?;
    let meta = NativeMeta::read(&out)?;
    let count = meta.c.len();
    let plural = if count == 1 {
        "C library"
    } else {
        "C libraries"
    };
    style::status("Built", &format!("{} ({count} {plural})", out.display()));
    Ok(())
}
