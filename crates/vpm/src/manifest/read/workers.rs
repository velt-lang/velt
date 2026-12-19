//! Decoding `workers` of `package.velt` (#5224): where the state of the package's own modules
//! lives once a value is installed on the workers. `process` and `perWorker` list module files
//! relative to the package root, `checked` dependency names.
//!
//! The reader checks what the text says (relative file paths inside the package, each module in
//! one list once); whether the files exist is the loader's to say, against the package on disk.

use super::super::{schema, WorkersConfig};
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
    if inside && module {
        Ok(())
    } else {
        Err(format!(
            "`workers.{field}` entry `{path}` must be a module file of the package, as a \
             `/`-separated path relative to its root with its extension (such as \
             `src/store.ts`: no `.` or `..` parts)"
        ))
    }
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
