//! The `package.local.velt` files of a `velt dev` session: those that are there when it starts hold for
//! it to the end. One that appears later is said and used from the next start, so that whoever agreed
//! to what the session builds with isn't given something else. A change of one that holds is taken in
//! as one of `package.velt` is.

use std::path::{Path, PathBuf};

use vpm::manifest::LOCAL_FILE;
use vpm::record::LOCAL_VAR;

/// The local files of one session.
#[derive(Default)]
pub(super) struct LocalFiles {
    held: Vec<PathBuf>,
    /// Where one may still appear.
    empty: Vec<PathBuf>,
}

impl LocalFiles {
    /// Those of the package around `input` (or around the current directory), for this process and the
    /// ones it starts. Called before there are other threads.
    pub fn hold(input: Option<&Path>) -> LocalFiles {
        let chosen = std::env::var_os(LOCAL_VAR).is_some_and(|c| !c.is_empty() && c != "auto");
        let Some(root) = root_of(input).filter(|_| !chosen) else {
            return LocalFiles::default();
        };
        // As the package manager looks for them (packages/vpm/src/local/local_layer.velt).
        let places = std::iter::once(root.as_path())
            .chain((root.ancestors().skip(1)).take_while(|dir| !is_open(dir, &root)))
            .map(|dir| dir.join(LOCAL_FILE));
        let (held, empty): (Vec<_>, Vec<_>) = places.partition(|f| f.is_file());
        let names: Vec<String> = (held.iter())
            .map(|f| f.to_string_lossy().replace('\\', "/"))
            .collect();
        std::env::set_var(LOCAL_VAR, format!("held:{}", names.join("\n")));
        LocalFiles { held, empty }
    }

    /// The files that hold: a session looks for changes of them.
    pub fn held(&self) -> &[PathBuf] {
        &self.held
    }

    /// The files that appeared since the last call, each once.
    pub fn appeared(&mut self) -> Vec<PathBuf> {
        let mut found = vec![];
        self.empty.retain(|file| {
            let there = file.is_file();
            if there {
                found.push(file.clone());
            }
            !there
        });
        found
    }
}

/// Whether another user may write to the folder `dir`, which is above the package at `root`.
#[cfg(unix)]
fn is_open(dir: &Path, root: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let owner = std::fs::metadata(root).map(|m| m.uid());
    std::fs::metadata(dir).map_or(true, |m| {
        m.mode() & 0o002 != 0 || (m.uid() != 0 && owner.as_ref().ok() != Some(&m.uid()))
    })
}

#[cfg(not(unix))]
fn is_open(_: &Path, _: &Path) -> bool {
    false
}

/// What is said of `file`, which appeared.
pub(super) fn later(file: &Path) -> String {
    let dir = file.parent().unwrap_or(file);
    format!(
        "{LOCAL_FILE} appeared in {}: used from the next start",
        dir.display()
    )
}

/// The package of a session for `input`.
pub(super) fn root_of(input: Option<&Path>) -> Option<PathBuf> {
    let start = (input.and_then(Path::parent))
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    vpm::manifest::find_package_root(&vpm::relpath::absolute(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_appears_is_said_once() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(LOCAL_FILE);
        let mut files = LocalFiles {
            held: vec![],
            empty: vec![file.clone(), tmp.path().join("sub").join(LOCAL_FILE)],
        };
        assert!(files.appeared().is_empty());
        std::fs::write(&file, "").unwrap();
        assert_eq!(files.appeared(), std::slice::from_ref(&file));
        assert!(files.appeared().is_empty());
        assert!(later(&file).ends_with(": used from the next start"));
    }
}
