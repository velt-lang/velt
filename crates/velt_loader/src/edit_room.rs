//! Room for edits in a program's own files and those of the packages it uses by path, for
//! `velt dev` ([`LoadOptions::edit_room`], docs/internals/design/dev-warm-front-end.md "Room for edits"): blanks at the end of
//! each body of a top-level declaration (`velt_syntax::bodies`, [`velt_common::Room`]), so that
//! a body's new length moves nothing after it, and before each such declaration, so that a comment
//! or a blank line above it doesn't either.
//!
//! [`LoadOptions::edit_room`]: crate::LoadOptions::edit_room

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use velt_common::{FileId, Room, SourceMap};
use velt_syntax::ast::{self, ItemKind};

/// The blanks each body gets: about a hundred lines more than it had when its check was kept.
const PER_BODY: u32 = 4096;
/// Those of a constant that is a literal, a list or a name: some hundred lines of a file may be
/// such constants, and they grow little.
const PER_VALUE: u32 = 256;
/// Those before a top-level definition, for a comment above it: some eight lines more. A file has many
/// definitions, and what stands between them grows little.
const PER_GAP: u32 = 512;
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
                let (ends, _): (Vec<u32>, Vec<u32>) = ends(path, &src).into_iter().unzip();
                room.refit(&src, &ends)
            }
            // A file of a kept build without room gets none, or everything in it would move.
            None if !self.kept.is_empty() => None,
            None => {
                let (ends, sizes): (Vec<u32>, Vec<u32>) = ends(path, &src).into_iter().unzip();
                let most = PER_FILE / (ends.len() as u32).max(1);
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

/// Where `src` has room, in order, and how many blanks each place gets: at the end of each body, before
/// each top-level definition, and at the end of the file.
fn ends(path: &Path, src: &str) -> Vec<(u32, u32)> {
    let opts = vpm::sources::parse_options(path);
    let module = velt_syntax::parse_with(FileId(0), src, &opts).module;
    // The top-level statements have no body of their own.
    let script = |i: &&ast::Item| matches!(&i.kind, ItemKind::Function(f) if velt_syntax::is_script_main(&f.sig.name));
    let mut items: Vec<&ast::Item> = module.items.iter().filter(|i| !script(i)).collect();
    items.sort_by_key(|i| i.span.lo);
    let mut out = vec![];
    let mut at = 0;
    for item in items {
        // (Not one the parser made of text inside another.)
        if item.span.lo >= at && item.span.hi > item.span.lo {
            out.push((item.span.lo, PER_GAP));
            at = item.span.hi;
        }
        let bodies = velt_syntax::bodies::bodies(src, item).into_iter();
        out.extend(bodies.map(|b| (b.room_at, if b.copied { PER_VALUE } else { PER_BODY })));
    }
    // (The module ends with its text.)
    out.push((src.len() as u32, PER_GAP));
    // Of two at one place (the last body, without a `;` or a line break after it, and the file's end) the
    // larger.
    out.sort_unstable_by_key(|&(at, size)| (at, std::cmp::Reverse(size)));
    out.dedup_by_key(|b| b.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_at_the_end_of_the_file_keeps_its_room() {
        let src = "const a = 1;\nconst f = (n: number) => n + 1";
        let last = *ends(Path::new("a.velt"), src).last().expect("some room");
        assert_eq!(last, (src.len() as u32, PER_BODY));
    }
}
