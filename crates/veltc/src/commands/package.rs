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
        let json = serde_json::to_string_pretty(&manifest.to_json())
            .expect("ICE: a manifest serializes to JSON");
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
        stop: &Default::default(),
        // What is published is compiled.
        keeps: None,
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
