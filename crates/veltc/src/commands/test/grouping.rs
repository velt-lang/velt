//! Which test files share a harness, where it goes and how it imports them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::Planned;

/// Which files of `planned` share a harness: those that only declare, in one; each other one
/// alone. Of two files with the same module path (`a.test.ts` and `a.test.velt` side by side,
/// which one program cannot import both of), the second is alone too.
pub(super) fn groups(planned: &[Planned]) -> Vec<Vec<usize>> {
    let mut shared = vec![];
    let mut alone = vec![];
    let mut paths = HashSet::new();
    for (i, p) in planned.iter().enumerate() {
        let path = p.file.with_file_name(&p.module_name);
        if p.found.runs_code || !paths.insert(path) {
            alone.push(vec![i]);
        } else {
            shared.push(i);
        }
    }
    let mut groups = vec![];
    if !shared.is_empty() {
        groups.push(shared);
    }
    groups.extend(alone);
    groups
}

/// The deepest directory holding every one of `files`.
pub(super) fn common_dir<'p>(mut files: impl Iterator<Item = &'p Path>) -> PathBuf {
    let parent = |f: &Path| f.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut dir = files.next().map(parent).unwrap_or_default();
    for f in files {
        while !f.starts_with(&dir) {
            match dir.parent() {
                Some(up) => dir = up.to_path_buf(),
                None => return PathBuf::new(),
            }
        }
    }
    dir
}

/// `./sub/a.test.velt`: how a harness in `dir` imports `file`.
pub(super) fn import_spec(dir: &Path, file: &Path) -> String {
    let rel = file.strip_prefix(dir).unwrap_or(file);
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    format!("./{}", parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(file: &str, runs_code: bool) -> Planned {
        let name = Path::new(file).file_name().unwrap().to_string_lossy();
        Planned {
            file: PathBuf::from(file),
            module_name: vpm::sources::strip_source_extension(&name)
                .unwrap()
                .to_string(),
            found: super::super::discover::TestFunctions {
                runs_code,
                ..Default::default()
            },
        }
    }

    #[test]
    fn files_that_only_declare_share_a_harness() {
        let files = [
            planned("p/tests/a.test.velt", false),
            planned("p/tests/b.test.velt", true),
            planned("p/src/c.test.velt", false),
            // Same module path as `a.test.velt`: one program can't import both.
            planned("p/tests/a.test.ts", false),
        ];
        assert_eq!(groups(&files), [vec![0, 2], vec![1], vec![3]]);
        assert_eq!(groups(&files[1..2]), [vec![0]]);
    }

    #[test]
    fn harness_goes_where_it_can_import_every_file() {
        let (a, c) = (
            Path::new("p/tests/a.test.velt"),
            Path::new("p/src/x/c.test.velt"),
        );
        assert_eq!(common_dir([a].into_iter()), Path::new("p/tests"));
        let dir = common_dir([a, c].into_iter());
        assert_eq!(dir, Path::new("p"));
        assert_eq!(import_spec(&dir, c), "./src/x/c.test.velt");
        assert_eq!(import_spec(Path::new("p/tests"), a), "./a.test.velt");
    }
}
