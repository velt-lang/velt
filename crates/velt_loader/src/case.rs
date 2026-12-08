//! Case-exact file names, like TypeScript's `forceConsistentCasingInFileNames`: the part of a
//! module's path an import spells must match the names on disk exactly, so `"./Util"` does not
//! load `util.velt` on Windows or macOS (whose file systems ignore case) when it would fail on
//! Linux. Names come from directory listings, read once per directory for the whole load.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// How a path's names compare with the files on disk.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Case {
    /// Every name below the base is on disk exactly as spelled.
    Exact,
    /// The file exists under names that differ only in case: the path as named on disk.
    Differs(PathBuf),
    /// Some name is not on disk in any case (or is not UTF-8).
    Unknown,
}

/// The directory listings read so far, by directory, and which paths are files and directories:
/// every import of a file probes its candidates again, and the files do not change while a
/// program loads.
#[derive(Default)]
pub(super) struct DirNames {
    listings: RefCell<HashMap<PathBuf, Vec<String>>>,
    files: RefCell<HashMap<PathBuf, bool>>,
    dirs: RefCell<HashMap<PathBuf, bool>>,
}

impl DirNames {
    /// Whether `path` is a file ([`vpm::probe::is_file`], noted for the build stamp).
    pub(super) fn is_file(&self, path: &Path) -> bool {
        remember(&self.files, path, vpm::probe::is_file)
    }

    /// Whether `path` is a directory ([`Path::is_dir`]).
    pub(super) fn is_dir(&self, path: &Path) -> bool {
        remember(&self.dirs, path, Path::is_dir)
    }

    /// How the components of `file` below `base` compare with the names on disk. A file that is
    /// not below `base` is [`Case::Unknown`].
    pub(super) fn case_of(&self, file: &Path, base: &Path) -> Case {
        let Ok(rel) = file.strip_prefix(base) else {
            return Case::Unknown;
        };
        let mut real = base.to_path_buf();
        let mut differs = false;
        for component in rel.components() {
            let Component::Normal(name) = component else {
                real.push(component);
                continue;
            };
            let Some(name) = name.to_str() else {
                return Case::Unknown;
            };
            match self.find(&real, name) {
                Some(found) => {
                    differs |= found != name;
                    real.push(found);
                }
                None => return Case::Unknown,
            }
        }
        if differs {
            Case::Differs(real)
        } else {
            Case::Exact
        }
    }

    /// The entry of `dir` named `name`, else the only one whose name differs from it in case.
    fn find(&self, dir: &Path, name: &str) -> Option<String> {
        let mut cache = self.listings.borrow_mut();
        let names = cache.entry(dir.to_path_buf()).or_insert_with(|| list(dir));
        if names.iter().any(|n| n == name) {
            return Some(name.to_string());
        }
        let lower = name.to_lowercase();
        let mut matches = names.iter().filter(|n| n.to_lowercase() == lower);
        let first = matches.next()?;
        matches.next().is_none().then(|| first.clone())
    }
}

/// `probe(path)`, asked once per path in `seen`.
fn remember(
    seen: &RefCell<HashMap<PathBuf, bool>>,
    path: &Path,
    probe: impl FnOnce(&Path) -> bool,
) -> bool {
    if let Some(&is) = seen.borrow().get(path) {
        return is;
    }
    let is = probe(path);
    seen.borrow_mut().insert(path.to_path_buf(), is);
    is
}

/// The names in `dir` (the empty path is the current directory).
fn list(dir: &Path) -> Vec<String> {
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let Ok(entries) = vpm::probe::read_dir(dir) else {
        return vec![];
    };
    entries
        .into_iter()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// `spec` with the names that differ in case between `candidate` (the file it was resolved to)
/// and `real` (that file as named on disk) spelled as on disk, or `None` when a name that differs
/// is not one `spec` spells (a folder's `index` file, a directory a path alias maps to).
pub(super) fn respell(spec: &str, candidate: &Path, real: &Path) -> Option<String> {
    let names = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect()
    };
    let (candidate, real) = (names(candidate), names(real));
    if candidate.len() != real.len() {
        return None;
    }
    let mut pairs: Vec<(&str, &str)> = candidate
        .iter()
        .zip(&real)
        .map(|(c, r)| (c.as_str(), r.as_str()))
        .collect();
    let mut segments: Vec<String> = spec.split('/').map(str::to_string).collect();
    // A folder module's `index` file is a name the specifier doesn't spell.
    let stem = |name: &str| {
        vpm::sources::strip_source_extension(name)
            .unwrap_or(name)
            .to_string()
    };
    let last_segment = segments.last().map(|s| stem(s).to_lowercase());
    if let Some(&(c, r)) = pairs.last() {
        if stem(c) == "index" && last_segment.as_deref() != Some("index") {
            if c != r {
                return None;
            }
            pairs.pop();
        }
    }
    let mut segment = segments.len();
    while let Some((c, r)) = pairs.pop() {
        let spelled = segment
            .checked_sub(1)
            .filter(|&i| !matches!(segments[i].as_str(), "" | "." | ".."));
        let Some(i) = spelled else {
            // The rest of the path comes from the importer's directory: nothing to respell.
            if c != r || pairs.iter().any(|(c, r)| c != r) {
                return None;
            }
            break;
        };
        segment = i;
        if c != r {
            segments[i] = respell_segment(&segments[i], c, r)?;
        }
    }
    Some(segments.join("/"))
}

/// Specifier segment `segment`, which names the file or directory `candidate` (`Util` for
/// `Util.velt`, `Util.js` for `Util.ts`), spelled like `real`.
fn respell_segment(segment: &str, candidate: &str, real: &str) -> Option<String> {
    if segment == candidate {
        return Some(real.to_string());
    }
    let candidate_stem = vpm::sources::strip_source_extension(candidate)?;
    let real_stem = vpm::sources::strip_source_extension(real)?;
    let rest = segment.strip_prefix(candidate_stem)?;
    (rest.is_empty() || rest.starts_with('.')).then(|| format!("{real_stem}{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_with_the_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        std::fs::create_dir_all(base.join("Lib")).unwrap();
        std::fs::write(base.join("Lib/util.velt"), "").unwrap();
        let names = DirNames::default();
        assert_eq!(
            names.case_of(&base.join("Lib/util.velt"), base),
            Case::Exact
        );
        assert_eq!(
            names.case_of(&base.join("lib/Util.velt"), base),
            Case::Differs(base.join("Lib").join("util.velt"))
        );
        assert_eq!(names.case_of(&base.join("Lib/x.velt"), base), Case::Unknown);
        // Only the part below the base is compared.
        let sub = base.join("Lib");
        assert_eq!(names.case_of(&sub.join("util.velt"), &sub), Case::Exact);
    }

    #[test]
    fn probes_are_asked_once_per_load() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, file) = (tmp.path().join("lib"), tmp.path().join("lib/util.velt"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "").unwrap();
        let names = DirNames::default();
        assert!(names.is_file(&file) && !names.is_file(&dir));
        assert!(names.is_dir(&dir) && !names.is_dir(&file));
        assert!(!names.is_file(&dir.join("x.velt")));
        // The answers stay what the load saw first.
        std::fs::remove_file(&file).unwrap();
        std::fs::write(dir.join("x.velt"), "").unwrap();
        assert!(names.is_file(&file) && !names.is_file(&dir.join("x.velt")));
        assert!(DirNames::default().is_file(&dir.join("x.velt")));
    }

    #[test]
    fn specifiers_are_respelled_as_on_disk() {
        let p = |s: &str| PathBuf::from(s);
        let cases = [
            ("./Util", "app/Util.velt", "app/util.velt", Some("./util")),
            ("./Util.js", "app/Util.ts", "app/util.ts", Some("./util.js")),
            (
                "./Util.tsx",
                "app/Util.tsx",
                "app/util.tsx",
                Some("./util.tsx"),
            ),
            ("../Lib/x", "Lib/x.velt", "lib/x.velt", Some("../lib/x")),
            ("./Ui", "app/Ui/index.ts", "app/ui/index.ts", Some("./ui")),
            (
                "./ui/Index",
                "app/ui/Index.ts",
                "app/ui/index.ts",
                Some("./ui/index"),
            ),
            // The index file itself is misspelled on disk: no specifier can fix that.
            ("./ui", "app/ui/index.ts", "app/ui/Index.ts", None),
            // A path alias mapping to a misspelled directory.
            ("@app/x", "SRC/x.velt", "src/x.velt", None),
            ("@app/X", "src/X.velt", "src/x.velt", Some("@app/x")),
            (
                "pkg/Sub",
                "pkg/src/Sub.ts",
                "pkg/src/sub.ts",
                Some("pkg/sub"),
            ),
        ];
        for (spec, candidate, real, fixed) in cases {
            assert_eq!(
                respell(spec, &p(candidate), &p(real)).as_deref(),
                fixed,
                "{spec}"
            );
        }
    }
}
