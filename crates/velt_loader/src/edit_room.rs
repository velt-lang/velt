//! Room for edits in a program's own files and those of the packages it uses by path, for
//! `velt dev` ([`LoadOptions::edit_room`], docs/internals/design/dev-warm-front-end.md "Room for edits"): blanks at the end of
//! each body of a top-level declaration and of each import's names (`velt_syntax::bodies`,
//! [`velt_common::Room`]), so that a body's new length, or a name more, moves nothing after it, before each
//! such declaration, so that a comment or a blank line above it doesn't either, and before each line of code in a
//! body, so that the edit of one leaves the others of its body where they are too.
//!
//! [`LoadOptions::edit_room`]: crate::LoadOptions::edit_room

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use velt_common::{End, FileId, Room, SourceMap};
use velt_syntax::ast::{self, ItemKind};

/// The blanks each body gets: about a hundred lines more than it had when its check was kept.
const PER_BODY: u32 = 4096;
/// Those of a constant that is a literal, a list or a name, and of an import's names: some hundred
/// lines of a file may be such, and they grow little.
const PER_VALUE: u32 = 256;
/// Those before a top-level definition, for a comment above it: some eight lines more. A file has many
/// definitions, and what stands between them grows little.
const PER_GAP: u32 = 512;
/// Those before a line of code in a body, for what is added to the line before it. What they can't take, the next
/// lines do.
const PER_LINE: u32 = 32;
/// The blanks a file gets at most: with more bodies than fit, each gets less.
const PER_FILE: u32 = 16 << 20;

/// Gives files room for edits (module docs): new room, or, for a file of a kept build, the room
/// that keeps its bodies' ends where they were.
#[derive(Clone, Debug, Default)]
pub struct EditRoom {
    kept: HashMap<PathBuf, Room>,
}

impl EditRoom {
    /// The room of the files of a kept build.
    pub fn of(files: &SourceMap) -> EditRoom {
        let kept = (files.files())
            .filter(|(_, f)| !f.room().is_empty())
            .map(|(_, f)| (f.path.clone(), f.room().clone()))
            .collect();
        EditRoom { kept }
    }

    /// `src` added to `sm` as the file `path`: with room, or as it is when there is no body to
    /// make it in or an edited body outgrew the room it had.
    pub fn add(&self, sm: &mut SourceMap, path: &Path, src: String) -> FileId {
        let made = match self.kept.get(path) {
            Some(room) => {
                let (ends, _): (Vec<End>, Vec<u32>) = ends(path, &src).into_iter().unzip();
                room.refit(&src, &ends)
            }
            // A file of a kept build without room gets none, or everything in it would move.
            None if !self.kept.is_empty() => None,
            None => {
                let (ends, sizes): (Vec<End>, Vec<u32>) = ends(path, &src).into_iter().unzip();
                // (The lines take little each and are many: the bodies share what is left.)
                let is_line = |e: &&End| matches!(e, End::Line(_));
                let lines = ends.iter().filter(is_line).count() as u32;
                let left = PER_FILE.saturating_sub(lines.saturating_mul(PER_LINE));
                let most = (left / (ends.len() as u32 - lines).max(1)).max(PER_LINE);
                Room::open(&src, &ends, |i| sizes[i].min(most))
            }
        };
        match made {
            Some((text, room)) => sm.add_with_room(path, text, room),
            None => sm.add(path, src),
        }
    }
}

/// Is `path` a source its author edits: one of the program, or of a package it uses by path, not
/// one of a package that was fetched (the package cache, `node_modules`)?
pub fn is_edited_here(path: &Path) -> bool {
    let Ok(path) = std::fs::canonicalize(path) else {
        return false;
    };
    let cache = vpm::locations::velt_home().map(|h| h.join("cache"));
    let cached = (cache.ok().and_then(|c| std::fs::canonicalize(c).ok()))
        .is_some_and(|c| path.starts_with(c));
    !cached && !path.components().any(|c| c.as_os_str() == "node_modules")
}

/// Where `src` has room, in order, and how many blanks each place gets: at the end of each body and of each
/// import's names, before each top-level definition, before each line of code of a body, and at the end of the file.
fn ends(path: &Path, src: &str) -> Vec<(End, u32)> {
    let opts = vpm::sources::parse_options(path);
    let module = velt_syntax::parse_with(FileId(0), src, &opts).module;
    // The top-level statements have no body of their own.
    let script = |i: &&ast::Item| matches!(&i.kind, ItemKind::Function(f) if velt_syntax::is_script_main(&f.sig.name));
    let mut items: Vec<&ast::Item> = module.items.iter().filter(|i| !script(i)).collect();
    items.sort_by_key(|i| i.span.lo);
    let (mut out, mut all) = (vec![], vec![]);
    let mut at = 0;
    for item in items {
        // (Not one the parser made of text inside another.)
        if item.span.lo >= at && item.span.hi > item.span.lo {
            out.push((End::Firm(item.span.lo), PER_GAP));
            at = item.span.hi;
        }
        let names = velt_syntax::bodies::import_list(src, item);
        out.extend(names.map(|(_, end)| (End::Firm(end), PER_VALUE)));
        let bodies = velt_syntax::bodies::bodies(src, item);
        out.extend((bodies.iter()).map(|b| {
            let blanks = if b.copied { PER_VALUE } else { PER_BODY };
            (End::Firm(b.room_at), blanks)
        }));
        all.extend(bodies);
    }
    let starts = velt_syntax::bodies::starts(src, &module, &all).into_iter();
    out.extend(starts.map(|at| (End::Line(at), PER_LINE)));
    // (The module ends with its text.)
    out.push((End::Firm(src.len() as u32), PER_GAP));
    // (A firm one before a line's at the same place.)
    out.sort_unstable_by_key(|&(end, _)| (end.at(), end));
    out.dedup_by_key(|b| b.0.at());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However many lines a file has, a body has its own room at its end.
    #[test]
    fn many_lines_leave_a_body_its_room() {
        let lines = "  f();\n".repeat(6000);
        let src = format!("function f(): void {{\n{lines}}}\n");
        let mut sm = SourceMap::new();
        let id = EditRoom::default().add(&mut sm, Path::new("a.velt"), src.clone());
        let file = sm.get(id);
        assert_eq!(file.written(), src);
        let sizes: Vec<u32> = (file.room().gaps(0, u32::MAX)).map(|g| g.1).collect();
        assert_eq!(sizes.iter().filter(|s| **s == PER_LINE).count(), 6000);
        assert_eq!(sizes.iter().filter(|s| **s == PER_BODY).count(), 1);
    }
}
