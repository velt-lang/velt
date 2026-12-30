//! Whether a file that a search upward found is the user's own to follow, by who owns it and who may write
//! to it and its folders. The package manager has the same rule (packages/vpm/src/files/rights.velt).

use std::path::Path;

/// Whether `file`, which is in the folder `root` or in one above it, isn't to be followed: another user of
/// this machine owns it or may write to it, or to a folder on the way, or to the one its link leads to.
///
/// The owner of `root`, the user who runs this and the administrator are trusted, and so is the owner of a
/// folder on the way: who has the folder that a package is in can put another package there. In a `root`
/// that is open to all, as everything is on some mounted disks, the mode says nothing: the file and the
/// folders must then belong to one of the first three, and the file not to the administrator alone.
#[cfg(unix)]
pub fn not_to_follow(root: &Path, file: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let rights = |path: &Path| {
        let m = std::fs::metadata(path).ok()?;
        Some((m.uid(), m.mode() & 0o002 != 0))
    };
    let own = rights(root);
    let mode_counts = !own.is_some_and(|(_, open)| open);
    let mut trusted: Vec<u32> = own.map(|(owner, _)| owner).into_iter().collect();
    let is_trusted = |trusted: &mut Vec<u32>, owner: u32| {
        if !trusted.contains(&owner) {
            trusted.extend(user_number());
        }
        trusted.contains(&owner)
    };
    let dir = file.parent().unwrap_or(root);
    for folder in (root.ancestors().skip(1)).take_while(|d| d.starts_with(dir)) {
        match rights(folder) {
            Some((_, true)) | None if mode_counts => return true,
            Some((owner, _)) if mode_counts => trusted.push(owner),
            Some((owner, _)) if owner == 0 || is_trusted(&mut trusted, owner) => {}
            _ => return true,
        }
    }
    let real = file.canonicalize().ok();
    if let Some(led) = real.as_deref().and_then(Path::parent).filter(|d| *d != dir) {
        match rights(led) {
            Some((owner, open))
                if !(open && mode_counts) && (owner == 0 || is_trusted(&mut trusted, owner)) => {}
            _ => return true,
        }
    }
    match rights(file) {
        Some((owner, open)) => {
            let owners = is_trusted(&mut trusted, owner) || mode_counts && owner == 0;
            !owners || open && mode_counts
        }
        None => true,
    }
}

/// On Windows rights aren't looked at.
#[cfg(not(unix))]
pub fn not_to_follow(_: &Path, _: &Path) -> bool {
    false
}

/// Whether `file`, which a search from the folder `start` upward found, is of another user than the one
/// who runs this, the administrator and the owner of `start`. Who may write to what isn't looked at.
#[cfg(unix)]
pub fn is_of_another(start: &Path, file: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let owner = |path: &Path| std::fs::metadata(path).ok().map(|m| m.uid());
    owner(file).is_some_and(|of| of != 0 && Some(of) != owner(start) && Some(of) != user_number())
}

/// On Windows owners aren't looked at.
#[cfg(not(unix))]
pub fn is_of_another(_: &Path, _: &Path) -> bool {
    false
}

/// The number of the user who runs this. On Linux it is told without `id`, which an image may lack: this
/// process's own folder is its user's.
#[cfg(unix)]
fn user_number() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    if let Ok(own) = std::fs::metadata("/proc/self") {
        return Some(own.uid());
    }
    let said = std::process::Command::new("id").arg("-u").output().ok()?;
    String::from_utf8(said.stdout).ok()?.trim().parse().ok()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{chown, symlink, PermissionsExt};

    fn mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// The same cases as packages/vpm/tests/workspace/workspace.test.velt has for the package manager.
    #[test]
    fn a_file_above_is_followed_where_nobody_else_has_a_say() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().canonicalize().unwrap();
        let root = top.join("in/a");
        std::fs::create_dir_all(&root).unwrap();
        let file = top.join("file");
        std::fs::write(&file, "").unwrap();
        for (dir, m) in [(&top, 0o755), (&top.join("in"), 0o755), (&root, 0o755)] {
            mode(dir, m);
        }
        mode(&file, 0o644);
        assert!(!not_to_follow(&root, &file));
        for open in [top.join("in"), top.clone()] {
            mode(&open, 0o1777);
            assert!(not_to_follow(&root, &file), "{}", open.display());
            mode(&open, 0o755);
        }
        mode(&file, 0o666);
        assert!(not_to_follow(&root, &file));
        mode(&file, 0o644);
        // The folder a link leads to counts too.
        let shared = top.join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::rename(&file, shared.join("file")).unwrap();
        symlink(shared.join("file"), &file).unwrap();
        mode(&shared, 0o755);
        assert!(!not_to_follow(&root, &file));
        mode(&shared, 0o777);
        assert!(not_to_follow(&root, &file));

        // A folder on the way that is another user's gives trust to that one, the file's owner doesn't.
        mode(&shared, 0o755);
        let own = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&root).unwrap());
        let (real, inner) = (shared.join("file"), top.join("in"));
        if chown(&real, Some(12345), None).is_ok() {
            assert!(not_to_follow(&root, &file));
            chown(&inner, Some(12345), None).unwrap();
            assert!(!not_to_follow(&root, &file));
            mode(&inner, 0o777);
            assert!(not_to_follow(&root, &file));
            mode(&inner, 0o755);
            for path in [&inner, &real] {
                chown(path, Some(own), None).unwrap();
            }
        }

        // Everything open to all: the owners decide. Only an administrator can give a file away.
        for path in [&root, &top.join("in"), &top, &file] {
            mode(path, 0o777);
        }
        assert!(!not_to_follow(&root, &file));
        if chown(&file, Some(12345), None).is_ok() {
            assert!(not_to_follow(&root, &file));
            chown(&root, Some(12345), None).unwrap();
            assert!(!not_to_follow(&root, &file));
        }
    }
}
