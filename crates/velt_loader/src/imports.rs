//! Resolving an import and adding its file are separate steps. Only the loader chooses
//! paths, checks visibility, diagnoses clashes and assigns final module and file numbers.

use super::{is_std_path, locate, packages, pick, Loader, ModuleRef, Origin};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use velt_common::{Diagnostics, Span};

mod siblings;
pub(crate) use siblings::{threads, Prepared, MIN_FILES};

/// A file after resolution and visibility checks, before deduplication.
struct Located {
    file: PathBuf,
    key: PathBuf,
    origin: Origin,
    canonical: Option<String>,
    aliased: bool,
}

pub(super) type Request = (String, Span, Option<Vec<String>>, bool);

/// A result waiting for its place in import order. Resolution may already have
/// produced a warning or failed, even when there is no file to read.
pub(super) struct Pending {
    found: Option<Located>,
    diags: Diagnostics,
    read: Option<Box<siblings::Read>>,
}

impl Loader<'_, '_> {
    /// Locate (and load if new) the module `spec` imported by module `index`; `written`: the
    /// import is the source's, so std's visibility rule applies ([`crate::visibility`]).
    pub(super) fn import_anew(
        &mut self,
        index: usize,
        spec: &str,
        span: Span,
        written: bool,
        queue: &mut VecDeque<usize>,
    ) -> Option<usize> {
        let found = self.locate_import(index, spec, span, written)?;
        self.include(found, None, spec, span, queue)
    }

    fn locate_import(
        &mut self,
        index: usize,
        spec: &str,
        span: Span,
        written: bool,
    ) -> Option<Located> {
        let (importer, from) = self.origins[index].clone();
        let dir = importer.parent().unwrap_or(Path::new(""));
        let alias = match vpm::imports::is_specifier(spec) {
            true => match self.conditional(spec, &importer, &from, span) {
                Ok(file) => Some(file),
                Err((msg, notes)) => {
                    self.error(msg, notes, span);
                    return None;
                }
            },
            false => self.path_alias(&importer, spec),
        };
        let mut aliased = alias.is_some();
        // No npm package was found for the specifier: an error that follows says why the
        // workspace walk may have missed it.
        let mut npm_missed = false;
        let module = match alias {
            Some(file) => ModuleRef::Relative { file },
            None => {
                let in_std = matches!(from, Origin::Std(_));
                let classified = packages::classify(spec, &importer, in_std, self.opts.packages);
                if let (true, Ok(ModuleRef::Package { name, .. })) =
                    (classified.declared, &classified.module)
                {
                    if let Err((msg, notes)) = self.check_clash(&importer, name) {
                        self.error(msg, notes, span);
                        return None;
                    }
                    if matches!(from, Origin::Root(_)) {
                        self.warn_shadowed_npm(&importer, name, spec, span);
                    }
                }
                match locate::npm_module(
                    &mut self.npm,
                    self.opts.packages,
                    &importer,
                    spec,
                    &classified,
                ) {
                    Some(Ok(file)) => {
                        aliased = true;
                        ModuleRef::Relative { file }
                    }
                    Some(Err((msg, notes))) => {
                        self.error(msg, notes, span);
                        return None;
                    }
                    None => {
                        npm_missed = !classified.declared
                            && matches!(classified.module, Ok(ModuleRef::Package { .. }));
                        match classified.module {
                            Ok(m) => m,
                            Err(msg) => {
                                let notes = self.npm.workspace_note(&importer);
                                self.error(msg, notes.into_iter().collect(), span);
                                return None;
                            }
                        }
                    }
                }
            }
        };
        let target = match locate::target(
            module,
            &importer,
            &from,
            self.opts.std_root.as_deref(),
            self.opts.packages,
        ) {
            Ok(t) => t,
            Err((msg, mut notes)) => {
                if npm_missed {
                    notes.extend(self.npm.workspace_note(&importer));
                }
                self.error(msg, notes, span);
                return None;
            }
        };
        let shown = pick::Shown {
            dir,
            relative: aliased || spec.starts_with('.'),
        };
        let file = self.pick_file(spec, span, &target, &shown)?;
        let key = self.keys.of(&file);
        let harness = self.harness == Some(index);
        let target = self.std_test_origin(target, &file, &key, harness);
        if written {
            if let Err((msg, notes)) = self.visible(&from, &target, &key, spec, harness) {
                self.error(msg, notes, span);
                return None;
            }
        }
        if let Err(msg) = self.std_membership(&target.origin, &key, spec) {
            self.error(msg, vec![], span);
            return None;
        }
        Some(Located {
            file,
            key,
            origin: target.origin,
            canonical: target.canonical,
            aliased,
        })
    }

    pub(super) fn include_pending(
        &mut self,
        pending: Pending,
        spec: &str,
        span: Span,
        queue: &mut VecDeque<usize>,
    ) -> Option<usize> {
        self.diags.extend(pending.diags);
        self.include(pending.found?, pending.read, spec, span, queue)
    }

    fn include(
        &mut self,
        found: Located,
        ready: Option<Box<siblings::Read>>,
        spec: &str,
        span: Span,
        queue: &mut VecDeque<usize>,
    ) -> Option<usize> {
        let Located {
            file,
            key,
            origin,
            canonical,
            aliased,
        } = found;
        if let Some(&existing) = self.by_file.get(&key) {
            return Some(existing);
        }
        let input = match ready {
            Some(ready) => ready.take(),
            None => self.read(&file).map(|s| (s, None)),
        };
        let (src, parsed) = match input {
            Ok(s) => s,
            Err(e) => {
                return self.error(
                    format!("cannot read module `{spec}` (`{}`): {e}", file.display()),
                    vec![],
                    span,
                )
            }
        };
        let canonical = canonical.unwrap_or_else(|| origin.canonical(&file));
        // `std/…` names the standard library: a user module with such a path (a `./std/`
        // directory, a path alias into one) would collide with it.
        let reserved = !matches!(origin, Origin::Std(_)) && is_std_path(&canonical);
        let canonical = if self.extra_phase && (reserved || self.is_taken(&canonical)) {
            self.fallback_name(&canonical)
        } else {
            canonical
        };
        if reserved && !self.extra_phase {
            let fix = if aliased {
                "change the `paths` alias"
            } else {
                "rename its `std` directory"
            };
            let msg = format!(
                "module `{spec}` would have the module path `{canonical}`, which is reserved for the standard library ({fix})"
            );
            return self.error(msg, vec![], span);
        }
        if self.is_taken(&canonical) {
            let msg = format!("module `{spec}` has the same module path `{canonical}` as another module (rename the file)");
            return self.error(msg, vec![], span);
        }
        let new = self.add_parsed(&file, key, src, canonical, origin, parsed);
        queue.push_back(new);
        Some(new)
    }
}
