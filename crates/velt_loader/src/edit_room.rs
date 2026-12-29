//! Room for edits in a program's own files and those of the packages it uses by path, for
//! `velt dev` ([`LoadOptions::edit_room`], docs/internals/design/dev-warm-front-end.md "Room for edits"): blanks at the end of
//! each body of a top-level declaration and of each import's names (`velt_syntax::bodies`,
//! [`velt_common::Room`]), so that a body's new length, or a name more, moves nothing after it.
//!
//! [`LoadOptions::edit_room`]: crate::LoadOptions::edit_room

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use velt_common::{FileId, Room, SourceMap};
use velt_syntax::ast::ItemKind;

/// The blanks each body gets: about a hundred lines more than it had when its check was kept.
const PER_BODY: u32 = 4096;
/// Those of a constant that is a literal, a list or a name, and of an import's names: some hundred
/// lines of a file may be such, and they grow little.
const PER_VALUE: u32 = 256;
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
                let (ends, _): (Vec<u32>, Vec<bool>) = ends(path, &src).into_iter().unzip();
                room.refit(&src, &ends)
            }
            // A file of a kept build without room gets none, or everything in it would move.
            None if !self.kept.is_empty() => None,
            None => {
                let (ends, values): (Vec<u32>, Vec<bool>) = ends(path, &src).into_iter().unzip();
                let most = PER_FILE / (ends.len() as u32).max(1);
                let size = |i: usize| if values[i] { PER_VALUE } else { PER_BODY };
                Room::open(&src, &ends, |i| size(i).min(most))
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

/// Where `src`'s bodies and the names of its imports have room, in order, and whether each is one that grows
/// little: a constant's value (`Body::copied`) or an import's names.
fn ends(path: &Path, src: &str) -> Vec<(u32, bool)> {
    let opts = vpm::sources::parse_options(path);
    let module = velt_syntax::parse_with(FileId(0), src, &opts).module;
    let mut out: Vec<(u32, bool)> = (module.items.iter())
        // The top-level statements have no body of their own.
        .filter(|i| !matches!(&i.kind, ItemKind::Function(f) if velt_syntax::is_script_main(&f.sig.name)))
        .flat_map(|item| {
            let names = velt_syntax::bodies::import_list(src, item).map(|(_, end)| (end, true));
            let bodies = velt_syntax::bodies::bodies(src, item);
            (bodies.into_iter().map(|b| (b.room_at, b.copied))).chain(names)
        })
        .collect();
    out.sort_unstable();
    out.dedup_by_key(|b| b.0);
    out
}
