//! Sparse checkouts (#3786): a git dependency with a `path` has that directory of the commit
//! alone, and what it reaches, not the repository's whole tree. `packages/vpm/src/git/` makes
//! them; `<checkout>.only`, beside the checkout and outside the hashed tree, lists what one
//! holds: the repository's URL, then one path per line. [`outside`] reads it to say why a file
//! of the repository is not there.

use std::path::{Path, PathBuf};

/// `<checkout>.only`.
fn only_file(checkout: &Path) -> PathBuf {
    let mut name = checkout.file_name().unwrap_or_default().to_os_string();
    name.push(".only");
    checkout.with_file_name(name)
}

/// Whether `path` is `root` or below it (`/`-separated; an empty `root` is the repository).
fn within(path: &str, root: &str) -> bool {
    root.is_empty()
        || path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// For a file that isn't there: when `file` is inside a sparse checkout and outside what it
/// holds, a note saying so, naming the file's path in the repository.
pub fn outside(file: &Path) -> Option<String> {
    for root in file.ancestors().skip(1) {
        root.file_name()?;
        let Ok(text) = std::fs::read_to_string(only_file(root)) else {
            continue;
        };
        let rel = file.strip_prefix(root).ok()?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        let mut lines = text.lines();
        let url = lines.next()?;
        let held: Vec<&str> = lines.collect();
        if held.iter().any(|p| within(&rel, p)) {
            return None;
        }
        let held: Vec<String> = held.iter().map(|p| format!("`{p}`")).collect();
        return Some(format!(
            "`{rel}` is outside what this git dependency checks out of {url}: a dependency with a `path` fetches that directory alone ({}); a package reaches other files of its repository through a `path` dependency on the package that holds them",
            held.join(", ")
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_the_checkout_leaves_out_is_explained() {
        let tmp = tempfile::tempdir().unwrap();
        let checkout = tmp.path().join("0123-abcd");
        std::fs::create_dir_all(checkout.join("packages/vue")).unwrap();
        let file = |rel: &str| checkout.join(rel);
        assert_eq!(outside(&file("packages/other/x.ts")), None, "a whole one");
        let only = "https://h.example/o/r\npackages/vue\npackage.json\n";
        std::fs::write(tmp.path().join("0123-abcd.only"), only).unwrap();
        let why = outside(&file("packages/other/x.ts")).unwrap();
        assert!(
            why.starts_with("`packages/other/x.ts` is outside")
                && why.contains("https://h.example/o/r")
                && why.contains("(`packages/vue`, `package.json`)"),
            "{why}"
        );
        // Missing, but from a directory that is there: no such note.
        assert_eq!(outside(&file("packages/vue/x.ts")), None);
        assert!(outside(&file("packages/vue2/x.ts")).is_some());
        assert_eq!(outside(&tmp.path().join("elsewhere/x.ts")), None);
    }
}
