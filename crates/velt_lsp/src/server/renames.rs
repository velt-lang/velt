//! A rename, in every program that uses the name.
//!
//! It is made in the document's program first. A name that others import is then renamed in the program of
//! each file that does ([`super::importers`]), at the same declaration, until no file is left that imports it
//! and has not been reached. A file of two programs must be changed alike in both. With all the changes made,
//! each of the programs is checked for itself: right in every one, or refused.
//!
//! The package that declares the name, and the others of its workspace, are the importers' dependencies. They
//! are the user's own too, and are changed. But a file is changed only if it is in a folder the editor has
//! open, by its real path: another is another project's, whatever link leads there and though it be open
//! itself. A rename that would have to change such a file is refused; so is one in what a build or an
//! installation has written.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use lsp_types::{TextEdit, Url, WorkspaceEdit};
use velt_common::Span;

use super::requests::offset;
use super::sources::real;
use super::Server;
use crate::analysis::{self, Analysis};
use crate::code_actions::exports::imports_of;
use crate::line_index::LineIndex;
use crate::rename;
use crate::workspace_symbols::SKIPPED_DIRS;

/// A rename that would go through more programs is refused: each is checked twice.
const MAX_PROGRAMS: usize = 30;

/// The rename in one program.
struct Program<'a> {
    /// Its file.
    path: PathBuf,
    analysis: Checked<'a>,
    edits: Vec<(Span, String)>,
}

/// The document's analysis, or one made for the rename.
enum Checked<'a> {
    Shown(&'a Analysis),
    Made(Box<Analysis>),
}

impl std::ops::Deref for Checked<'_> {
    type Target = Analysis;

    fn deref(&self) -> &Analysis {
        match self {
            Checked::Shown(a) => a,
            Checked::Made(a) => a,
        }
    }
}

/// The packages that are the user's own, the one that declares the name and its workspace's, and where a
/// rename changes files.
struct Own {
    package: Option<PathBuf>,
    workspace: Option<PathBuf>,
    /// The editor's folders, by their real paths; without any, that workspace, or else the package, or else
    /// the folder of the module.
    folders: Vec<PathBuf>,
}

impl Own {
    fn of(module: &Path, roots: &[PathBuf]) -> Own {
        let package = package_of(module);
        let workspace = package.as_deref().and_then(vpm::workspace::find_root);
        let whole = workspace.as_deref().or(package.as_deref());
        let folders = match roots {
            [] => whole.or(module.parent()).into_iter().map(real).collect(),
            _ => roots.iter().map(|r| real(r)).collect(),
        };
        Own {
            package,
            workspace,
            folders,
        }
    }

    /// May the file at `path` be changed? Not what a build or an installation has written, either.
    fn has(&self, path: &Path) -> bool {
        let path = real(path);
        let is_written = |below: &Path| {
            let mut dirs = below.iter();
            // (On some systems `Target` is `target`.)
            dirs.any(|dir| SKIPPED_DIRS.iter().any(|s| dir.eq_ignore_ascii_case(s)))
        };
        let mut below = self
            .folders
            .iter()
            .filter_map(|f| path.strip_prefix(f).ok());
        below.any(|below| !is_written(below))
    }

    /// Makes the modules of these packages modules of the program itself.
    fn mark(&self, analysis: &mut Analysis) {
        for module in &mut analysis.modules {
            if module.package.is_none() {
                continue;
            }
            let package = package_of(&real(&analysis.sm.get(module.file).path));
            let is_member = || {
                let workspace = package.as_deref().and_then(vpm::workspace::find_root);
                workspace.is_some() && workspace == self.workspace
            };
            if package.is_some() && (package == self.package || is_member()) {
                module.package = None;
            }
        }
    }
}

fn package_of(file: &Path) -> Option<PathBuf> {
    vpm::manifest::find_package_root(file.parent()?)
}

/// What is written where in a file.
type Changes = Vec<(u32, u32, String)>;

impl Server<'_> {
    pub(super) fn rename(
        &self,
        p: &lsp_types::RenameParams,
    ) -> Result<Option<WorkspaceEdit>, String> {
        let (pos, new) = (&p.text_document_position, p.new_name.as_str());
        let Some(analysis) = self.analysis(&pos.text_document.uri) else {
            return Ok(None);
        };
        let (edits, declared) = rename::rename(analysis, offset(analysis, pos), new)?;
        let old = analysis.snippet(declared).to_string();
        let module = real(&analysis.sm.get(declared.file).path);
        let own = Own::of(&module, &self.roots);
        let mut files: BTreeMap<PathBuf, Changed> = BTreeMap::new();
        let mut programs = vec![];
        let mut lost: Vec<(PathBuf, String)> = vec![];
        let mut next = Some(Program {
            path: analysis.sm.get(analysis.file()).path.clone(),
            analysis: Checked::Shown(analysis),
            edits,
        });
        while let Some(program) = next.take() {
            self.add(&mut files, &program, &own, &old)?;
            for name in rename::exports_lost(&program.analysis, &program.edits) {
                if !lost.contains(&name) {
                    lost.push(name);
                }
            }
            programs.push(program);
            let inside = match lost.is_empty() {
                true => vec![],
                false => (programs.iter())
                    .flat_map(|p| p.analysis.modules.iter().map(move |m| (p, m)))
                    .map(|(p, m)| {
                        let path = p.analysis.sm.get(m.file).path.clone();
                        (path, imports_of(&m.ast))
                    })
                    .collect(),
            };
            let left = self.importers(lost.clone(), new, inside)?;
            if let Some(path) = left.first() {
                if programs.len() == MAX_PROGRAMS {
                    return Err(self.left_behind(&old, &left));
                }
                next = Some(self.importing(path, (&module, declared.lo), &own, new, &old)?);
            }
        }

        let texts: HashMap<PathBuf, String> = (files.values())
            .filter(|f| !f.changes.is_empty())
            .map(|f| (f.path.clone(), f.applied()))
            .collect();
        for program in &programs {
            let check = |here: HashMap<PathBuf, String>| {
                let mut overlay = self.docs.overlay();
                overlay.extend(here);
                overlay.extend(texts.clone());
                let mut after = analysis::check(self.loader, &program.path, &overlay);
                if let Checked::Made(_) = program.analysis {
                    own.mark(&mut after);
                }
                after
            };
            rename::is_right(&program.analysis, &program.edits, new, check)?;
        }

        let mut changes: HashMap<Url, Vec<TextEdit>> = HashMap::new();
        for file in files.into_values().filter(|f| !f.changes.is_empty()) {
            let uri = (self.uri_of(&file.path)).ok_or("a file that names it has no address")?;
            let index = LineIndex::new(&file.text);
            let edits = (file.changes.into_iter())
                .map(|(lo, hi, text)| TextEdit::new(index.range(lo, hi), text));
            changes.insert(uri, edits.collect());
        }
        Ok(Some(WorkspaceEdit::new(changes)))
    }

    /// The rename to `new` in the program of the file at `path`, which imports `old`: of what the module at
    /// the real path `module` declares at `at`.
    fn importing(
        &self,
        path: &Path,
        (module, at): (&Path, u32),
        own: &Own,
        new: &str,
        old: &str,
    ) -> Result<Program<'static>, String> {
        let left = || self.left_behind(old, &[path.to_path_buf()]);
        if !own.has(path) {
            return Err(left());
        }
        let mut analysis = analysis::check(self.loader, path, &self.docs.overlay());
        own.mark(&mut analysis);
        let place = |a: &Analysis, m: &velt_sema::SourceModule| a.sm.get(m.file).path.clone();
        let declares = (analysis.modules.iter()).position(|m| real(&place(&analysis, m)) == module);
        analysis.root = declares.ok_or_else(left)?;
        let (edits, _) = rename::rename(&analysis, at, new).map_err(|why| {
            let importer = self.shown(path);
            format!("`{old}` is exported, and can't be renamed in `{importer}`, which imports it: {why}")
        })?;
        Ok(Program {
            path: path.to_path_buf(),
            analysis: Checked::Made(Box::new(analysis)),
            edits,
        })
    }

    /// Adds what `program` changes in its files, or finds it to be what another program changes in them.
    fn add(
        &self,
        files: &mut BTreeMap<PathBuf, Changed>,
        program: &Program,
        own: &Own,
        old: &str,
    ) -> Result<(), String> {
        let sm = &program.analysis.sm;
        for (m, module) in program.analysis.modules.iter().enumerate() {
            if program.analysis.is_std(m) {
                continue;
            }
            let file = sm.get(module.file);
            let mut changes: Changes = (program.edits.iter())
                .filter(|(at, _)| at.file == module.file)
                .map(|(at, text)| (at.lo, at.hi, text.clone()))
                .collect();
            changes.sort();
            // The document itself is the user's wherever it is; and with no folder open, what its own program
            // has.
            let is_shown = match program.analysis {
                Checked::Shown(a) => a.file() == module.file || self.roots.is_empty(),
                Checked::Made(_) => false,
            };
            if !is_shown && !changes.is_empty() && !own.has(&file.path) {
                return Err(self.left_behind(old, std::slice::from_ref(&file.path)));
            }
            let known = files.entry(real(&file.path)).or_insert_with(|| Changed {
                path: file.path.clone(),
                text: file.text().to_string(),
                changes: changes.clone(),
            });
            if known.changes != changes || known.text != file.text() {
                return Err(format!(
                    "`{old}` can't be renamed: `{}` would be changed differently for `{}`",
                    self.shown(&file.path),
                    self.shown(&program.path)
                ));
            }
        }
        Ok(())
    }
}

/// A file of the programs, and what is changed in it.
struct Changed {
    path: PathBuf,
    text: String,
    /// In order.
    changes: Changes,
}

impl Changed {
    fn applied(&self) -> String {
        let (mut out, mut from) = (String::new(), 0);
        for (lo, hi, text) in &self.changes {
            out.push_str(&self.text[from..*lo as usize]);
            out.push_str(text);
            from = *hi as usize;
        }
        out + &self.text[from..]
    }
}
