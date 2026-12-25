//! Decoding `workers` of `package.velt` (#5224): where the state of the package's own modules
//! lives once a value is installed on the workers. `process` and `perWorker` list module files
//! relative to the package root, `checked` dependency names.
//!
//! The reader checks what the text says (relative file paths inside the package and outside its
//! `node_modules`, each module in one list once, `checked` naming dependencies); whether each
//! file is one of the package's own is checked against the package on disk
//! ([`missing_workers_files`], when the manifest is read from its folder and by the editor).

use std::path::{Component, Path, PathBuf};

use velt_common::{Diagnostic, Diagnostics, FileId, Span};

use super::super::{schema, Dependency, WorkersConfig};
use super::{Reader, Value, ValueKind};

impl Reader<'_> {
    /// `workers: { process?: string[], perWorker?: string[], checked?: string[] }`.
    pub(super) fn workers(&mut self, value: &Value) -> Option<WorkersConfig> {
        let mut config = WorkersConfig::default();
        for (key, v) in self.object(value, "`workers`")? {
            match key.name.as_str() {
                "process" => config.process = self.worker_list(v, "process", check_module),
                "perWorker" => config.per_worker = self.worker_list(v, "perWorker", check_module),
                "checked" => config.checked = self.worker_list(v, "checked", check_name),
                _ => self.unknown_key(key, schema::WORKERS),
            }
        }
        let both = config
            .process
            .iter()
            .find(|p| config.per_worker.iter().any(|w| same(w, p)));
        if let Some(p) = both {
            self.error(
                format!("`workers` lists `{p}` in both `process` and `perWorker`: pick one"),
                value.span,
            );
        }
        Some(config)
    }

    /// The strings of array `value` (field `workers.<field>`), each checked by `check` and
    /// listed once, in the order written.
    fn worker_list(
        &mut self,
        value: &Value,
        field: &str,
        check: fn(&str, &str) -> Result<(), String>,
    ) -> Vec<String> {
        let ValueKind::Array(elems) = &value.kind else {
            self.error(
                format!(
                    "`workers.{field}` must be an array, not {}",
                    value.kind.describe()
                ),
                value.span,
            );
            return vec![];
        };
        let mut out: Vec<String> = vec![];
        for elem in elems {
            let ValueKind::Str(s) = &elem.kind else {
                self.error(
                    format!(
                        "`workers.{field}` entries must be strings, not {}",
                        elem.kind.describe()
                    ),
                    elem.span,
                );
                continue;
            };
            if let Err(why) = check(field, s) {
                self.error(why, elem.span);
                continue;
            }
            if out.iter().any(|o| same(o, s)) {
                self.error(format!("`workers.{field}` lists `{s}` twice"), elem.span);
                continue;
            }
            out.push(s.clone());
        }
        out
    }
}

/// Two entries name the same module or package. Compared ignoring case, as `tsCompat`'s
/// folders are: two that differ only in case are one file on macOS and Windows by default.
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A `/`-separated path to a module file inside the package, with its extension. Checked on the
/// text, like `entry`, so a manifest means the same on every OS.
fn check_module(field: &str, path: &str) -> Result<(), String> {
    let inside = !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..");
    let file = path.rsplit('/').next().unwrap_or(path);
    let module = [".velt", ".ts", ".tsx", ".js", ".mjs"]
        .iter()
        .any(|ext| file.len() > ext.len() && file.ends_with(ext));
    if path
        .split('/')
        .any(|s| s.eq_ignore_ascii_case("node_modules"))
    {
        Err(format!(
            "`workers.{field}` entry `{path}` is a module of an npm package: `{field}` takes the \
             package's own modules; name a dependency in `workers.checked` to check its module \
             state as the package's"
        ))
    } else if inside && module {
        Ok(())
    } else {
        Err(format!(
            "`workers.{field}` entry `{path}` must be a module file of the package, as a \
             `/`-separated path relative to its root with its extension (such as \
             `src/store.ts`: no `.` or `..` parts)"
        ))
    }
}

/// The span of string `entry` of `workers.<field>` in manifest value `value` (the `pkg` object).
pub(super) fn entry_span(value: &Value, field: &str, entry: &str) -> Option<Span> {
    let list = field_of(field_of(value, "workers")?, field)?;
    let ValueKind::Array(elems) = &list.kind else {
        return None;
    };
    elems
        .iter()
        .find(|e| matches!(&e.kind, ValueKind::Str(s) if s == entry))
        .map(|e| e.span)
}

/// Field `name` of object `value`.
fn field_of<'v>(value: &'v Value, name: &str) -> Option<&'v Value> {
    let ValueKind::Object(fields) = &value.kind else {
        return None;
    };
    fields.iter().find(|(k, _)| k.name == name).map(|(_, v)| v)
}

/// Errors for the `workers.process` and `workers.perWorker` entries of manifest text `src` that
/// are not files of the package rooted at `root` (none, or a folder), or that are in the folder
/// of one of its `path` dependencies, each at the string that names it. Entries the reader
/// rejects are left to its errors, and a manifest it cannot read gives none.
pub fn missing_workers_files(file: FileId, src: &str, root: &Path) -> Diagnostics {
    let Ok((manifest, value)) = super::read_with_value(file, src) else {
        return vec![];
    };
    let Some(workers) = &manifest.workers else {
        return vec![];
    };
    let root = normal(root);
    let deps: Vec<(&String, PathBuf)> = (manifest.dependencies.iter())
        .filter_map(|(name, d)| match d {
            Dependency::Detailed(d) => Some((name, normal(&root.join(d.path.as_ref()?)))),
            Dependency::Version(_) => None,
        })
        .collect();
    let mut out = vec![];
    for (field, list) in [
        ("process", &workers.process),
        ("perWorker", &workers.per_worker),
    ] {
        for entry in list {
            let at = normal(&root.join(entry));
            let message = match deps.iter().find(|(_, dir)| at.starts_with(dir)) {
                Some((name, _)) => format!(
                    "`workers.{field}` lists `{entry}`, a module of dependency `{name}`: `{field}` takes the package's own modules; name the dependency in `workers.checked` to check its module state as the package's"
                ),
                None if at.is_file() => continue,
                None if at.exists() => {
                    format!("`workers.{field}` lists `{entry}`, which is not a file")
                }
                None => format!(
                    "`workers.{field}` lists `{entry}`, which is not a file of the package (paths are relative to the folder of package.velt)"
                ),
            };
            let span = entry_span(&value, field, entry).unwrap_or(value.span);
            out.push(Diagnostic::error(message, span));
        }
    }
    out
}

/// `p` with its `.` and `..` parts resolved on the text.
fn normal(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// A package name, as `dependencies` keys are written.
fn check_name(field: &str, name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && !name.contains(['\\', ':', ' '])
        && !name.starts_with('.')
        && !name.ends_with('/');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`workers.{field}` entry `{name}` must be the name of a dependency, as \
             `dependencies` writes it"
        ))
    }
}
