//! The tools of packages (`tools` of `package.velt`), for `velt`: which there are in a project, and building
//! one. Both are for the packages as they are installed: nothing is installed or fetched here, since a
//! mistyped command asks too (packages/velt-cli/src/package_tools).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Value};
use vpm::{Manifest, OpenOptions};

use super::project::Project;
use crate::cli::BuildArgs;

/// Builds `file`, a tool of one of the packages that the package around the current directory depends
/// on, to `output`, as `velt build` builds a program of its own: with its versions and its
/// `allowNative`. Says what went wrong; the exit code is a build's.
pub(super) fn build(file: &Path, output: &Path) -> ExitCode {
    super::build::build_command(&BuildArgs {
        input: Some(file.to_path_buf()),
        tool: true,
        output: Some(output.to_path_buf()),
        ..Default::default()
    })
}

/// The package around the current directory as its packages are installed for `target`; `None` when they
/// aren't as `package.velt` and the lockfile have them.
pub(super) fn installed(target: &str) -> Result<Option<Project>, String> {
    Project::installed(
        &Project::current_root()?,
        OpenOptions {
            locked: false,
            target: Some(target),
        },
    )
}

/// `{ "version", "project", "packages": [{ "name", "version", "dir", "direct", "dev", "through", "tools" }] }` of the
/// package around the current directory, itself left out, or `null` ([`installed`]). `direct`: it is in the
/// project's `dependencies` or `devDependencies` (`dev`); `through`: the packages that depend on it.
pub(super) fn packages() -> Result<Value, String> {
    let Some(project) = installed(&velt_codegen_cl::host_triple())? else {
        return Ok(Value::Null);
    };
    let all = project.graph.packages();
    let Some((root, rest)) = all.split_first() else {
        return Ok(Value::Null);
    };
    let is = |dir: &PathBuf, p: &vpm::graph::GraphPackage| *dir == p.root;
    let packages = rest.iter().map(|p| {
        let own = root.dependencies.iter().find(|(_, dir)| is(dir, p));
        let through: Vec<&str> = (rest.iter())
            .filter(|q| q.dependencies.values().any(|dir| is(dir, p)))
            .map(|q| q.name.as_str())
            .collect();
        Ok(json!({
            "name": p.name,
            "version": p.version,
            "dir": with_slashes(&p.root),
            "direct": own.is_some(),
            "dev": own.is_some_and(|(name, _)| root.dev_dependencies.contains(name)),
            "through": through,
            "tools": Manifest::installed_at(&p.root)?.tools,
        }))
    });
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "project": with_slashes(&project.root),
        "packages": packages.collect::<Result<Vec<Value>, String>>()?,
    }))
}

/// `path` with `/` on every system, as the install record writes paths.
fn with_slashes(path: &Path) -> String {
    let text = path.to_string_lossy();
    match cfg!(windows) {
        true => text.replace('\\', "/"),
        false => text.into_owned(),
    }
}
