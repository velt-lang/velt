//! Where a program's [`Note`] lies: a file for the program's place, its root file's path, and one for its name,
//! which every checkout of its repository has the same (`super`).

use std::path::PathBuf;

use super::{Note, KIND};
use crate::driver::BuildOptions;

impl Note {
    /// The note of the program's place, else the one of its name.
    pub(super) fn read(
        cache: &velt_build_cache::Cache,
        opts: &BuildOptions,
        check_only: bool,
    ) -> Option<Note> {
        let at = |path: Option<PathBuf>| {
            let path = path?;
            let note = Note::parse(&std::fs::read_to_string(&path).ok()?)?;
            cache.used_own(&path);
            Some(note)
        };
        at(Note::path(cache, opts, check_only)).or_else(|| {
            let note = at(Note::path_by_name(cache, opts, check_only))?;
            Some(Note {
                elsewhere: true,
                ..note
            })
        })
    }

    /// The note for a program that is `large` or not: one of its name tells nothing of a small one.
    pub(in crate::driver) fn for_size(&self, large: bool) -> Note {
        match self.elsewhere && !large {
            true => Note::default(),
            false => self.clone(),
        }
    }

    pub(super) fn path(
        cache: &velt_build_cache::Cache,
        opts: &BuildOptions,
        check_only: bool,
    ) -> Option<PathBuf> {
        let input = std::fs::canonicalize(&opts.input).ok()?;
        let mut name = velt_build_cache::KeyHasher::new();
        name.part(input.as_os_str().as_encoded_bytes());
        name.part(&[u8::from(check_only)]);
        Some(cache.own_dir(KIND).join(name.finish().hex()))
    }

    pub(super) fn path_by_name(
        cache: &velt_build_cache::Cache,
        opts: &BuildOptions,
        check_only: bool,
    ) -> Option<PathBuf> {
        let mut name = velt_build_cache::KeyHasher::new();
        name.part(b"by name");
        name.part(opts.program_name()?.as_bytes());
        name.part(&[u8::from(check_only)]);
        Some(cache.own_dir(KIND).join(name.finish().hex()))
    }
}
