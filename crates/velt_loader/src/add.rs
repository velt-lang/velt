//! A module of the program added to its load: its file read, parsed and registered.

use std::path::{Path, PathBuf};

use velt_sema::SourceModule;

use crate::locate::{self, Origin};
use crate::{ambient, import_meta, is_edited_here, Loader};

impl Loader<'_, '_> {
    /// Parse and register a module (`key`: its [`crate::file_key`]); returns its index.
    pub(super) fn add(
        &mut self,
        path: &Path,
        key: PathBuf,
        src: String,
        canonical: String,
        origin: Origin,
    ) -> usize {
        let is_std = matches!(origin, Origin::Std(_));
        self.size += self.counted(&origin, &src);
        let again = !is_std && self.opts.parsed.borrow().has(path);
        let before = match is_std {
            true => None,
            false => (self.opts.parsed.borrow_mut()).add(self.sm, path, &src),
        };
        let (file, before) = before.unwrap_or_else(|| {
            let edited = || {
                !self.overlay.contains_key(&key)
                    && match &origin {
                        Origin::Std(_) => false,
                        Origin::Root(_) => true,
                        Origin::Package { .. } => is_edited_here(path),
                    }
            };
            let file = match self.opts.edit_room.as_ref().filter(|_| edited()) {
                Some(room) => room.add(self.sm, path, src),
                None => self.sm.add(path, src),
            };
            (file, None)
        });
        self.warn_old_extension(file, path, &origin);
        let plain_ts = vpm::sources::is_plain_ts(path);
        // A std function body nothing before the type check reads is kept encoded until the
        // check reaches it (#5249).
        let mut lazy_bodies = Default::default();
        if !is_std {
            self.ambient.read_declarations(self.sm, path);
        }
        let ast = match before {
            Some(ast) => {
                self.parsed_alone.insert(file);
                ast
            }
            None => {
                let mut ast = if is_std {
                    let on_disk = !self.overlay.contains_key(&key);
                    let (ast, lazy) = self.parse_std(path, file, plain_ts, on_disk);
                    lazy_bodies = lazy;
                    ast
                } else {
                    self.parses += 1;
                    self.parses_again += usize::from(again);
                    let opts = velt_syntax::ParseOptions {
                        defines: self.ambient.defines(),
                        ..vpm::sources::parse_options(path)
                    };
                    let parsed = velt_syntax::parse_with(file, self.sm.get(file).text(), &opts);
                    if parsed.diags.is_empty() && parsed.ambient.is_empty() {
                        self.parsed_alone.insert(file);
                    }
                    self.diags.extend(parsed.diags);
                    let typed = ambient::global_vars(&parsed.ambient);
                    if !typed.is_empty() {
                        self.global_vars.push((self.modules.len(), typed));
                    }
                    self.ambient
                        .declared(parsed.ambient, file, parsed.is_module);
                    parsed.module
                };
                import_meta::fill(&mut ast, path, canonical == "main");
                if is_std {
                    import_meta::no_suppressed_error(&mut ast);
                }
                ast.into()
            }
        };
        let index = self.modules.len();
        self.by_file.insert(key, index);
        let package = match &origin {
            Origin::Package { name, .. } => Some(name.clone()),
            _ => None,
        };
        self.modules.push(SourceModule {
            path: canonical,
            is_std,
            package,
            worker_class: locate::workers::class(self.opts.packages, path, &origin),
            extra: is_std && self.std_extras,
            file,
            ast,
            imports: Default::default(),
            jsx_runtime: None,
            lazy_bodies,
        });
        self.origins.push((path.to_path_buf(), origin));
        index
    }

    /// The bytes of `src`, a file from `origin`, that count for [`crate::LoadOptions::stop_above`].
    fn counted(&self, origin: &Origin, src: &str) -> usize {
        let counts = |name: &str| self.opts.counts.is_none_or(|counts| counts(name));
        match origin {
            Origin::Std(_) => 0,
            Origin::Package { name, .. } if !counts(name) => 0,
            _ => src.len(),
        }
    }

    /// Is the load to end where it is ([`crate::LoadOptions::stop_above`])?
    pub(super) fn stops(&self) -> bool {
        self.opts.stop_above.is_some_and(|most| self.size > most)
    }
}
