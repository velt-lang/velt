//! Installing in a workspace ([`crate::workspace`]): one resolution of every member, in the
//! lockfile at the workspace root, whichever member asks; the graph is that member's.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{build_graph, fetch, natives, settle_lock, to_lockfile, InstallOptions, Installed};
use crate::locations::Locations;
use crate::lockfile::{Lockfile, LOCK_FILE};
use crate::relpath;
use crate::resolve::{Resolution, ResolvedPackage};
use crate::workspace::Workspace;

/// Install the workspace `ws`. With `member` (a member's directory) the graph holds that member,
/// first, and the packages it uses; without one, every member and package.
pub fn install(
    ws: &Workspace,
    member: Option<&Path>,
    loc: &Locations,
    opts: InstallOptions,
) -> Result<Installed, String> {
    for m in ws.members.iter().filter(|m| m.dir != ws.root) {
        if crate::probe::is_file(&m.dir.join(LOCK_FILE)) {
            let rel = relpath::relative(&m.dir, &ws.root);
            let fix = match crate::probe::is_file(&ws.root.join(LOCK_FILE)) {
                true => "delete this one",
                false => "move it there to keep its versions, or delete it",
            };
            return Err(format!(
                "{rel}/{LOCK_FILE}: a member of a workspace has no lockfile of its own; the workspace's is the {LOCK_FILE} beside velt.workspace.velt ({fix})"
            ));
        }
    }
    let mut loc = loc.clone();
    if loc.remote.is_none() {
        loc.remote = ws.file.registry.clone();
    }
    let existing = Lockfile::read(&ws.root)?;
    let prefer = if opts.update { None } else { existing.as_ref() };
    let manifests = ws.effective_manifests();
    let resolution = crate::resolve::resolve_members_with(
        &ws.root,
        &manifests,
        &loc,
        prefer,
        crate::tree_stamp::for_install(&opts),
    )?;
    let member_dirs: Vec<PathBuf> = ws.members.iter().map(|m| m.dir.clone()).collect();
    let lockfile = to_lockfile(&resolution, &ws.root, &member_dirs);
    let (lockfile, lock_changed) = settle_lock(
        existing.as_ref(),
        lockfile,
        ws.file.toolchain.as_deref(),
        &opts,
    )?;
    // A member's install fetches (and verifies) only what the member uses, not the whole
    // workspace's packages.
    let (root, packages) = match member.and_then(|dir| ws.member_at(dir)) {
        Some(m) => {
            let deps = &resolution.packages[m.name()].dependencies;
            let used = used_by(&resolution, deps);
            let packages: Vec<&ResolvedPackage> = resolution
                .packages
                .values()
                .filter(|p| p.name != m.name() && used.contains(p.name.as_str()))
                .collect();
            let root = (&manifests[&m.dir], m.dir.as_path(), deps.as_slice());
            (Some(root), packages)
        }
        None => (None, resolution.packages.values().collect()),
    };
    let check = crate::tree_stamp::for_install(&opts);
    let mut dirs = fetch((&loc, check), packages.iter().copied())?;
    if let Some((manifest, dir, _)) = root {
        // A package the member uses may depend back on it.
        dirs.insert(manifest.package.name.clone(), dir.to_path_buf());
    }
    let native = match root {
        Some(root) => super::allow_native::check(root, packages.iter().copied(), &dirs)?,
        // No package is the root, but the next step builds what the members use, and building
        // runs build scripts: each member's list has to allow what that member uses.
        None => {
            let mut native = vec![];
            for m in &ws.members {
                let deps = &resolution.packages[m.name()].dependencies;
                let used = used_by(&resolution, deps);
                let theirs = (packages.iter().copied())
                    .filter(|p| p.name != m.name() && used.contains(p.name.as_str()));
                let root = (&manifests[&m.dir], m.dir.as_path(), deps.as_slice());
                let theirs = super::allow_native::check(root, theirs, &dirs)
                    .map_err(|e| format!("workspace member `{}`: {e}", m.name()))?;
                native.extend(theirs);
            }
            native.sort();
            native.dedup();
            native
        }
    };
    let mut notes = super::override_notes(&resolution);
    notes.extend(super::native_changes(existing.as_ref(), &lockfile, &native));
    let natives = natives(
        &loc,
        root.map(|(manifest, dir, _)| (dir, manifest)),
        packages.iter().copied(),
        (&lockfile, &dirs),
        &opts,
    )?;
    if lock_changed {
        lockfile.write(&ws.root)?;
    }
    super::check_npm_overlap(packages.iter().copied())?;
    let mut graph = build_graph(root, packages.iter().copied(), &dirs, natives);
    graph.set_fetched(crate::tree_stamp::fetched(&loc, packages.iter().copied()));
    Ok(Installed {
        graph,
        lockfile,
        lock_changed,
        yanked: resolution.yanked.clone(),
        warnings: resolution.warnings.clone(),
        notes,
    })
}

/// The names of the packages `roots` depend on, directly or not, in `resolution`.
fn used_by<'r>(resolution: &'r Resolution, roots: &'r [String]) -> BTreeSet<&'r str> {
    let mut used = BTreeSet::new();
    let mut todo: Vec<&str> = roots.iter().map(String::as_str).collect();
    while let Some(name) = todo.pop() {
        if used.insert(name) {
            if let Some(pkg) = resolution.packages.get(name) {
                todo.extend(pkg.dependencies.iter().map(String::as_str));
            }
        }
    }
    used
}
