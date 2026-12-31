//! Every source file that may import a module: below the workspace's folders and in the workspace or package
//! the module is of, or else below its own directory. Hidden folders, `target` and `node_modules` too: a
//! program may lie in any. Each real folder is walked once, whatever links lead there.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// With more source files, or more entries of any kind, nothing is told.
const MAX_FILES: usize = if cfg!(test) { 60 } else { 50_000 };
const MAX_ENTRIES: usize = 1_000_000;

pub(super) struct Sources {
    /// In real folders; the last part may be a link.
    pub files: Vec<PathBuf>,
    /// The links to folders, and where each leads.
    folders: Vec<(PathBuf, PathBuf)>,
    /// Every link to a file or folder, and where it leads; without those in a `node_modules`, where npm puts
    /// one to each package of a workspace.
    links: Vec<(PathBuf, PathBuf)>,
    /// What the links in a `node_modules` are called, without the extension, in lowercase.
    installed: HashSet<String>,
    walked: HashSet<PathBuf>,
    entries: usize,
}

/// `path` without links. What isn't on disk, as a file that isn't saved yet, is where the nearest folder around
/// it that is there really is.
pub(super) fn real(path: &Path) -> PathBuf {
    if let Ok(real) = path.canonicalize() {
        return real;
    }
    match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) if folder != Path::new("") => real(folder).join(name),
        _ => path.to_path_buf(),
    }
}

impl Sources {
    /// Those for the module at `module`, or why they can't be told.
    pub fn of(roots: &[PathBuf], module: &Path) -> Result<Sources, String> {
        let mut sources = Sources {
            files: vec![],
            folders: vec![],
            links: vec![],
            installed: HashSet::new(),
            walked: HashSet::new(),
            entries: 0,
        };
        for root in roots {
            sources.walk(&real(root))?;
        }
        for module in [module.to_path_buf(), real(module)] {
            let Some(dir) = module.parent() else {
                continue;
            };
            let package = vpm::manifest::find_package_root(dir);
            let whole = package.map(|p| vpm::workspace::find_root(&p).unwrap_or(p));
            sources.walk(&real(whole.as_deref().unwrap_or(dir)))?;
        }
        Ok(sources)
    }

    fn walk(&mut self, dir: &Path) -> Result<(), String> {
        if !self.walked.insert(dir.to_path_buf()) {
            return Ok(());
        }
        let cannot = |e: std::io::Error| format!("`{}`: {e}", dir.display());
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(cannot(e)),
        };
        for entry in entries {
            let entry = entry.map_err(cannot)?;
            let (path, name) = (entry.path(), entry.file_name());
            self.entries += 1;
            if self.files.len() == MAX_FILES || self.entries == MAX_ENTRIES {
                return Err(format!("there are too many files in `{}`", dir.display()));
            }
            let kind = entry.file_type().map_err(cannot)?;
            if kind.is_symlink() {
                match path.components().any(|c| c.as_os_str() == "node_modules") {
                    true => _ = self.installed.insert(stem(&path)),
                    false => self.links.push((path.clone(), real(&path))),
                }
            }
            if kind.is_dir() || kind.is_symlink() && path.is_dir() {
                // (It has no source file: its branches' names may end like one's.)
                if name == ".git" {
                    continue;
                }
                if kind.is_symlink() {
                    let to = real(&path);
                    self.folders.push((path, to.clone()));
                    self.walk(&to)?;
                } else {
                    self.walk(&path)?;
                }
            } else if vpm::sources::is_source_file(&path) {
                self.files.push(path);
            }
        }
        Ok(())
    }

    /// What the last part of an import that names `module` can be, in lowercase and without an extension:
    /// its own name, its folder's for an `index`, or that of a link in a `node_modules`. (With another link to
    /// it nothing is told: [`Sources::link_to`].)
    pub fn ends(&self, module: &Path) -> HashSet<String> {
        let mut ends = self.installed.clone();
        for module in [module.to_path_buf(), real(module)] {
            let own = stem(&module);
            if own == "index" {
                ends.extend(["", ".", ".."].map(String::from));
                ends.extend(module.parent().map(name));
            }
            ends.insert(own);
        }
        ends
    }

    /// A link to `module` or to a folder it is in: by it the module has other names.
    pub fn link_to(&self, module: &Path) -> Option<&Path> {
        let module = real(module);
        let mut links = self.links.iter();
        let (link, _) = links.find(|(link, to)| module.starts_with(to) && *link != module)?;
        Some(link)
    }

    /// The paths by which the file at `path` may be loaded: its own, and those through links to a folder it
    /// is in. `../lib` in it is another file from each.
    pub fn places(&self, path: &Path) -> Vec<PathBuf> {
        let mut places = vec![path.to_path_buf()];
        if path.is_symlink() {
            places.push(real(path));
        }
        let mut next = 0;
        while next < places.len() && places.len() < 64 {
            for (link, to) in &self.folders {
                let through = places[next].strip_prefix(to).map(|rest| link.join(rest));
                places.extend(through.ok().filter(|p| !places.contains(p)));
            }
            next += 1;
        }
        places
    }
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().to_lowercase()
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().to_lowercase()
}
