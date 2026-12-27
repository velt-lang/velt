//! How much a compiler did for one command, in whole numbers that are the same on every machine:
//! `VELT_COUNTS=1` prints them (veltc `driver/counts.rs`), and `veltc/tests/build_counts.rs` holds
//! them for a set of programs against a table, so that a change which makes the compiler do more is
//! seen (#7816). Counted in a debug-built compiler only: in a released one [`add`] is nothing.
//!
//! What walks a program counts where all walks come by, in the visitors, so a new walk is counted
//! without being named.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// What is counted. Each as often as it was done.
#[derive(Clone, Copy, Debug)]
pub enum Work {
    /// Items of source files (functions, classes, …) a walk of the syntax tree came by.
    SourceItems,
    /// Blocks of statements in source files a walk of the syntax tree came by: also of a walk that
    /// starts at a function.
    SourceBlocks,
    /// Blocks of checked bodies a walk came by.
    CheckedBlocks,
    /// Functions lowered.
    Lowered,
    /// Lines of LLVM's text given to clang.
    ClangLines,
}

impl Work {
    pub const ALL: [Work; 5] = [
        Work::SourceItems,
        Work::SourceBlocks,
        Work::CheckedBlocks,
        Work::Lowered,
        Work::ClangLines,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Work::SourceItems => "source items walked",
            Work::SourceBlocks => "source blocks walked",
            Work::CheckedBlocks => "checked blocks walked",
            Work::Lowered => "functions lowered",
            Work::ClangLines => "lines to clang",
        }
    }
}

static DONE: [AtomicU64; Work::ALL.len()] = [const { AtomicU64::new(0) }; Work::ALL.len()];

/// Are these counted in this compiler?
pub const COUNTED: bool = cfg!(debug_assertions);

/// `n` more of `work`, from any thread.
#[inline(always)]
pub fn add(work: Work, n: u64) {
    if COUNTED {
        DONE[work as usize].fetch_add(n, Relaxed);
    }
}

/// How much of `work` this process has done.
pub fn done(work: Work) -> u64 {
    DONE[work as usize].load(Relaxed)
}

#[cfg(test)]
#[test]
fn each_work_has_a_count_of_its_own() {
    for (i, work) in Work::ALL.into_iter().enumerate() {
        assert_eq!(work as usize, i, "{work:?}");
        let before = Work::ALL.map(done);
        add(work, 3);
        let more: Vec<u64> = (Work::ALL.map(done).iter().zip(before))
            .map(|(now, before)| now - before)
            .collect();
        let expected: Vec<u64> = (0..more.len())
            .map(|k| if k == i { 3 } else { 0 })
            .collect();
        assert_eq!(more, expected, "{work:?}");
    }
}
