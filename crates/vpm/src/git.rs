//! Git dependencies (#1860): a package in a git repository, at a branch, a tag or a commit.
//!
//! ```ts ignore
//! dependencies: {
//!   sigx: { git: "https://github.com/signalxjs/core", branch: "main", path: "packages/velt/velt" },
//! }
//! ```
//!
//! `packages/vpm/src/git/` resolves and checks them out. Here are the manifest's fields, and what
//! a build checks of a checkout: its checksum ([`tree_checksum`]) and that its links stay inside
//! ([`check_links`]). A dependency with a `path` has that directory alone: [`sparse`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::manifest::{Dependency, DetailedDependency};

/// Which commit of the repository a dependency follows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitRef {
    /// The repository's default branch (`HEAD`).
    Default,
    Branch(String),
    Tag(String),
    /// A full commit hash.
    Rev(String),
}

/// A git dependency's source: the repository, which commit it follows, and the package's
/// directory in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GitSpec {
    pub url: String,
    pub reference: GitRef,
    /// The package's directory relative to the repository root (`/`-separated), `None` for the
    /// root.
    pub subdir: Option<String>,
}

impl GitSpec {
    /// How the spec reads in messages: `https://github.com/x/y (branch main)`.
    pub fn describe(&self) -> String {
        let at = match &self.reference {
            GitRef::Default => String::new(),
            GitRef::Branch(b) => format!(" (branch {b})"),
            GitRef::Tag(t) => format!(" (tag {t})"),
            GitRef::Rev(r) => format!(" (commit {})", &r[..r.len().min(12)]),
        };
        let path = self
            .subdir
            .as_ref()
            .map(|d| format!(", path {d}"))
            .unwrap_or_default();
        format!("{}{at}{path}", self.url)
    }
}

/// Whether `s` is a full commit hash (SHA-1 or SHA-256, lowercase hex).
pub fn is_commit(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `url` is a repository URL `velt` hands to git: `https://`, `http://`, `ssh://`,
/// `git://`, `file://`, or scp-like `git@host:path`. Nothing that git could take for an option
/// or for another transport (`ext::`).
pub fn check_url(url: &str) -> Result<(), String> {
    let schemes = ["https://", "http://", "ssh://", "git://", "file://"];
    let scp = url
        .split_once(':')
        .is_some_and(|(host, path)| host.contains('@') && !host.contains('/') && !path.is_empty());
    let ok = (schemes.iter().any(|s| url.starts_with(s)) || scp)
        && !url.starts_with('-')
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '#' || c == '?');
    if !ok {
        return Err(format!(
            "`{url}` is not a git repository URL (https://…, ssh://…, git@host:path or file://…, without `?` or `#`)"
        ));
    }
    // A token in the URL would be printed in messages and written to `velt.lock.json`, which is
    // committed. `ssh://git@host/…` names a user, not a secret.
    let userinfo = url.split_once("://").and_then(|(scheme, rest)| {
        let authority = rest.split('/').next().unwrap_or("");
        authority.rsplit_once('@').map(|(info, _)| (scheme, info))
    });
    if let Some((scheme, info)) = userinfo {
        if info.contains(':') || scheme.starts_with("http") {
            return Err(
                "a git URL can't hold credentials (they would be printed and written to velt.lock.json); let git supply them with a credential helper (`git config credential.helper`) or use an SSH URL".to_string(),
            );
        }
    }
    Ok(())
}

/// Every symbolic link in the checkout at `tree` must point inside it: the checksum covers a
/// link's text, not what it points to, so a link out of the repository (`/etc/…`, `../../x`, a
/// file elsewhere on this machine) would build what the lock doesn't pin. Each link is resolved
/// inside the checkout, following the checkout's own links, so a chain can't leave it either; a
/// part that doesn't exist yet is taken as written.
pub(crate) fn check_links(tree: &Path) -> Result<(), String> {
    let mut files = vec![];
    collect(tree, "", &mut files)?;
    for rel in files {
        let path = tree.join(&rel);
        let is_link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        if !is_link {
            continue;
        }
        let target = std::fs::read_link(&path)
            .map_err(|e| format!("has a symbolic link `{rel}` that can't be read: {e}"))?;
        let dir: Vec<OsString> = rel.split('/').map(OsString::from).collect();
        let dir = dir[..dir.len() - 1].to_vec();
        if let Err(why) = resolve_inside(tree, dir, &target, &mut 0) {
            let what = match why {
                Unresolved::Out => "points out of the repository",
                Unresolved::Loop => "loops",
            };
            return Err(format!(
                "has a symbolic link `{rel}` that {what} (`{}`)",
                target.display()
            ));
        }
    }
    Ok(())
}

/// Why a link doesn't resolve inside the checkout.
enum Unresolved {
    Out,
    /// More than 40 links followed.
    Loop,
}

/// Where `target`, a link's text in the checkout's directory `at` (its components), leads inside
/// the checkout at `tree`, following the checkout's links (at most 40 of them).
fn resolve_inside(
    tree: &Path,
    mut at: Vec<OsString>,
    target: &Path,
    hops: &mut u32,
) -> Result<Vec<OsString>, Unresolved> {
    use std::path::Component;
    for c in target.components() {
        match c {
            Component::Normal(name) => {
                at.push(name.to_os_string());
                let path = tree.join(at.iter().collect::<PathBuf>());
                let is_link =
                    std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
                if is_link {
                    *hops += 1;
                    if *hops > 40 {
                        return Err(Unresolved::Loop);
                    }
                    let next = std::fs::read_link(&path).map_err(|_| Unresolved::Out)?;
                    at.pop();
                    at = resolve_inside(tree, at, &next, hops)?;
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                at.pop().ok_or(Unresolved::Out)?;
            }
            Component::RootDir | Component::Prefix(_) => return Err(Unresolved::Out),
        }
    }
    Ok(at)
}

/// `sha256:<hex>` over every file of the checkout, as [`crate::contents::checksum`] hashes a
/// package's: for each file in path order, its `/`-separated relative path, a NUL, its length
/// and its bytes. Symbolic links are hashed as their target's text.
pub fn tree_checksum(root: &Path) -> Result<String, String> {
    let mut files = vec![];
    collect(root, "", &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for rel in files {
        let path = root.join(&rel);
        let bytes = match std::fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => {
                std::fs::read_link(&path).map(|t| t.to_string_lossy().into_owned().into_bytes())
            }
            _ => std::fs::read(&path),
        }
        .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(format!("sha256:{hex}"))
}

fn collect(dir: &Path, rel: &str, out: &mut Vec<String>) -> Result<(), String> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("cannot read `{}`: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read `{}`: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let child = match rel.is_empty() {
            true => name.clone(),
            false => format!("{rel}/{name}"),
        };
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot read `{}`: {e}", entry.path().display()))?;
        if kind.is_dir() {
            collect(&entry.path(), &child, out)?;
        } else {
            out.push(child);
        }
    }
    Ok(())
}

impl Dependency {
    /// The git source, if this is a git dependency.
    pub fn git(&self) -> Option<GitSpec> {
        let Dependency::Detailed(d) = self else {
            return None;
        };
        let reference = match (&d.branch, &d.tag, &d.rev) {
            (Some(b), _, _) => GitRef::Branch(b.clone()),
            (_, Some(t), _) => GitRef::Tag(t.clone()),
            (_, _, Some(r)) => GitRef::Rev(r.clone()),
            _ => GitRef::Default,
        };
        Some(GitSpec {
            url: d.git.clone()?,
            reference,
            subdir: d.path.clone(),
        })
    }
}

/// The git fields of dependency `name`: `branch`, `tag` and `rev` only with `git`, at most one of
/// them, a full commit hash in `rev`, and with `git` a `path` inside the repository.
pub(crate) fn check_fields(name: &str, d: &DetailedDependency) -> Result<(), String> {
    let refs = [("branch", &d.branch), ("tag", &d.tag), ("rev", &d.rev)];
    let given: Vec<&str> = refs
        .iter()
        .filter(|(_, v)| v.is_some())
        .map(|(k, _)| *k)
        .collect();
    let Some(url) = &d.git else {
        return match given.first() {
            Some(key) => Err(format!(
                "dependency `{name}`: `{key}` needs a `git` repository"
            )),
            None => Ok(()),
        };
    };
    check_url(url).map_err(|e| format!("dependency `{name}`: {e}"))?;
    if given.len() > 1 {
        return Err(format!(
            "dependency `{name}`: `{}` and `{}` both name a commit; keep one",
            given[0], given[1]
        ));
    }
    if let Some(rev) = &d.rev {
        if !is_commit(rev) {
            return Err(format!(
                "dependency `{name}`: `rev` must be a full commit hash in lowercase hex (40 digits, or 64 for SHA-256), not `{rev}`"
            ));
        }
    }
    for (key, value) in [("branch", &d.branch), ("tag", &d.tag)] {
        if let Some(v) = value {
            if v.is_empty() || v.starts_with('-') || v.contains(char::is_whitespace) {
                return Err(format!(
                    "dependency `{name}`: `{key}` `{v}` is not a git ref name"
                ));
            }
        }
    }
    if let Some(path) = &d.path {
        // Plain directory names on every OS: no `C:` drive, no root, no `..`.
        let inside = path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != ".." && !s.contains(['\\', ':']))
            && Path::new(path)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !inside {
            return Err(format!(
                "dependency `{name}`: with `git`, `path` is a `/`-separated directory inside the repository, not `{path}`"
            ));
        }
    }
    Ok(())
}

pub mod sparse;
#[cfg(test)]
mod tests;
