//! A new text that says the same as the one before: only its comments or its blank space changed. It is
//! not checked again. What is known of the old one is moved to where its text is now, in every analysis
//! that has the file, and what the check that runs finds is when it comes.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use lsp_types::Url;
use velt_common::{Diagnostic, FileId, SourceFile, SourceMap};
use velt_sema::ide::Shift;
use velt_syntax::ast;

use super::fresh::may_read;
use super::marks::Change;
use super::Server;
use crate::analysis::{self, Analysis};
use crate::diagnostics;

/// A change of the file at `path` after which it says the same.
#[derive(Clone)]
pub(super) struct Moved {
    path: PathBuf,
    old: String,
    new: String,
}

/// What it takes to move an analysis along: the file there, and its tree as it is now.
struct Move {
    shift: Shift,
    ast: ast::Module,
}

impl Moved {
    /// The change of the file at `path` from `old` to `new`, if both say the same.
    fn of(path: &Path, old: &str, new: &str) -> Option<Moved> {
        // What the linter reads in a comment: which line one is for depends on those around it.
        if [old, new].iter().any(|text| text.contains("velt-allow")) {
            return None;
        }
        let moved = Moved {
            path: path.to_path_buf(),
            old: old.to_string(),
            new: new.to_string(),
        };
        let before = analysis::parsed(path, old);
        let file = before.file();
        let shift = moved.of_tree(file, &before.module().ast)?.shift;
        // What the parser says besides: an extra word may leave no other trace.
        let after = analysis::parse(path, file, new).1;
        let same = shown(&before.diagnostics, Some(&shift)) == shown(&after, None);
        same.then_some(moved)
    }

    /// How to move an analysis that has the file with this tree as `file`: `None` if the new text's tree
    /// isn't the same but for the places.
    fn of_tree(&self, file: FileId, was: &ast::Module) -> Option<Move> {
        let change = Change::new(&self.old, &self.new);
        let (begins, ends) = change.of_old();
        let shift = Shift {
            file,
            begins: begins as u32,
            ends: ends as u32,
            by: self.new.len() as i64 - self.old.len() as i64,
        };
        let (ast, diags) = analysis::parse(&self.path, file, &self.new);
        if diags.iter().any(|d| d.is_error()) {
            return None;
        }
        let same = shown(&parts(was), Some(&shift)) == shown(&parts(&ast), None);
        same.then_some(Move { shift, ast })
    }

    /// Moves `analysis`, if it has the file: false if it can't be, and is as it was then.
    fn along(&self, analysis: &mut Analysis) -> bool {
        let found = analysis.sm.files().find(|(_, f)| f.path == self.path);
        let Some((file, text)) = found.map(|(id, f)| (id, f.text())) else {
            // Read by another path (through a link) it isn't known here which of its files that is.
            return !may_read(analysis, &self.path);
        };
        let of_file = |m: &velt_sema::SourceModule| m.file == file;
        let Some(at) = analysis.modules.iter().position(of_file) else {
            return false;
        };
        if text != self.old || analysis.modules.iter().filter(|m| of_file(m)).count() != 1 {
            return false;
        }
        let Some(Move { shift, ast }) = self.of_tree(file, &analysis.modules[at].ast) else {
            return false;
        };
        let has_text = |diags: &[Diagnostic]| diags.iter().any(|d| shift.may_be_in_a_fix(d));
        if has_text(&analysis.diagnostics) || has_text(&analysis.lint) {
            return false;
        }
        let mut sm = SourceMap::new();
        for (id, f) in analysis.sm.files() {
            match id == file {
                true => sm.add_file(&SourceFile::new(&self.path, self.new.as_str())),
                false => sm.add_file(f),
            };
        }
        analysis.sm = sm;
        analysis.modules[at].ast = ast.into();
        shift.diagnostics(&mut analysis.diagnostics);
        shift.diagnostics(&mut analysis.lint);
        if let Some(ide) = &mut analysis.ide {
            ide.shift(&shift);
        }
        analysis.docs = Default::default();
        true
    }
}

/// What `ast` says; its own span is from the file's begin to its end.
fn parts(ast: &ast::Module) -> impl std::fmt::Debug + '_ {
    let ast::Module {
        items,
        span: _,
        jsx_import_source,
        fn_names,
        typescript,
        value_catches,
    } = ast;
    (
        items,
        jsx_import_source,
        fn_names,
        typescript,
        value_catches,
    )
}

/// `what` as text, with its places moved by `shift`.
fn shown(what: &impl std::fmt::Debug, shift: Option<&Shift>) -> String {
    let mut out = Places {
        out: String::new(),
        shift,
    };
    let _ = write!(out, "{what:?}");
    out.out
}

/// Writes a `Debug` text with the spans in it moved. A span is written in parts, each number one of them.
struct Places<'a> {
    out: String,
    shift: Option<&'a Shift>,
}

impl Write for Places<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let number = |s: &str| s.parse::<u32>().ok();
        let place = self.shift.and_then(|shift| {
            let at = number(s)?;
            if self.out.ends_with(", lo: ") {
                Some(shift.lo(at))
            } else {
                self.out.ends_with(", hi: ").then(|| shift.hi(at))
            }
        });
        match place {
            Some(at) => write!(self.out, "{at}"),
            None => {
                self.out.push_str(s);
                Ok(())
            }
        }
    }
}

impl Server<'_> {
    /// The open document `uri` has another text than `old`: if that says the same, what is known is moved
    /// along and shown, and there is nothing to check.
    pub(super) fn only_moved(&mut self, uri: &Url, old: &str) -> bool {
        let Some(doc) = self.docs.get(uri) else {
            return false;
        };
        let known = self.analyses.fresh(uri).is_some() || self.is_being_checked(uri);
        // (Who isn't up to date is checked again anyway, with the texts as they are then.)
        if !known && !self.pending.contains_key(uri) {
            return false;
        }
        let Some(moved) = Moved::of(&doc.path, old, &doc.text) else {
            return false;
        };
        let edition = doc.edition;
        for other in self.docs.uris() {
            let moves = (self.analyses.fresh_mut(&other)).is_none_or(|a| moved.along(a));
            if !moves {
                // Those moved before it are checked again with it, as they read the file.
                return false;
            }
        }
        self.checks.moved(uri, edition, moved);
        for other in self.docs.uris() {
            let version = self.docs.get(&other).map(|d| d.version);
            if let Some(analysis) = self.analyses.fresh(&other) {
                let slow = self.slow.found(&other);
                let diags = diagnostics::for_document(analysis, slow, &|p| self.uri_of(p));
                self.publish(other, diags, version);
            }
        }
        true
    }
}

/// `analysis`, of the texts before `moves`, moved along: false if it can't be.
pub(super) fn all_along(moves: &[Moved], analysis: &mut Analysis) -> bool {
    moves.iter().all(|m| m.along(analysis))
}

/// `analysis` moved from `old` to `new`, the texts of the file at `path`, if they say the same.
#[cfg(test)]
pub(crate) fn moved_along(path: &Path, old: &str, new: &str, analysis: &mut Analysis) -> bool {
    Moved::of(path, old, new).is_some_and(|m| m.along(analysis))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_or_a_blank_line_says_the_same_and_nothing_else_does() {
        let path = Path::new("a.velt");
        let same = |old: &str, new: &str| {
            let (there, back) = (Moved::of(path, old, new), Moved::of(path, new, old));
            assert_eq!(there.is_some(), back.is_some(), "{old:?} and {new:?}");
            there.is_some()
        };
        let text = "function main() {\n  const n = 1; // one\n  console.log(n);\n}\n";
        assert!(same(text, &text.replace("// one", "// one more")));
        assert!(same(text, &text.replace("// one", "")));
        assert!(same(text, &text.replace("(n)", "(/* it */ n)")));
        assert!(same(text, &format!("/** Prints. */\n\n{text}")));
        assert!(!same(text, &text.replace("(n)", "(m)")));
        assert!(!same(text, &text.replace("= 1", "= 12")));
        assert!(!same(
            "function f(mut a: number) {}\n",
            "function f(a: number) {}\n"
        ));
        assert!(!same(
            text,
            &text.replace("// one", "// velt-allow perf/x: one")
        ));
        // Blank space that is in a string, or that a statement ends at.
        assert!(!same("const s = \"a b\";\n", "const s = \"a  b\";\n"));
        let ended = "function f() {\n  return\n  1;\n}\n";
        assert!(!same(ended, &ended.replace("return\n  1", "return 1")));
        // The text between tags is text.
        let element = "const e = <p>a b</p>;\n";
        assert!(!same(element, &element.replace("a b", "a  b")));
        let pragma = "// @jsxImportSource x\nconst e = 1;\n";
        assert!(!same(pragma, &pragma.replace("Source x", "Source xy")));
    }
}
