//! The files a kept function's version depends on as a whole: those it has places in that don't move
//! with its definition.

use velt_common::{FileId, Span};

use crate::lower::record::{Records, Said, Say as _};
use crate::lower::{work_defs::work_def, Cx, FuncId, Work};
use crate::notes::FnNotes;
use crate::vir::{Function, SrcLoc};

impl Cx<'_> {
    /// The text of `file`, by its fingerprint; std's is the same in every program.
    pub(super) fn file_text(&self, file: FileId) -> Said {
        let of = (self.locs.as_deref()).and_then(|l| l.text_of(file));
        of.map(|t| (t as u64, (t >> 64) as u64)).say()
    }
}

/// The files `f`, whose code is `code`, has places in that don't move with its definition: another
/// file's, and those of its own file outside the definition (`Cx::extent`), or that a question
/// names by their offset. Its version is right while their texts are the same. Not std's files.
pub(super) fn files_named(
    cx: &Cx,
    f: FuncId,
    code: &Function,
    (records, questions, facts): (&Records, &[u32], &[u32]),
) -> Vec<FileId> {
    let Some(locs) = cx.locs.as_deref() else {
        return vec![];
    };
    let mut files: Vec<FileId> = vec![];
    let mut add = |file: FileId| {
        if !files.contains(&file) && !locs.is_std(Span::new(file, 0, 0)) {
            files.push(file);
        }
    };
    let work = cx.works.as_ref().and_then(|w| w.get(&f));
    let extent = work.and_then(work_def).and_then(|d| cx.extent(d));
    let moves = |at: &SrcLoc| {
        extent
            .is_some_and(|e| e.start.file == at.file && (e.start.line..=e.last).contains(&at.line))
    };
    let mut place = |at: &SrcLoc| {
        if !moves(at) && at.file != u32::MAX {
            add(FileId(at.file));
        }
    };
    code.locs.iter().flatten().flatten().for_each(&mut place);
    for d in code.locals.iter().filter_map(|l| l.debug.as_deref()) {
        place(&d.decl);
        d.end.iter().for_each(&mut place);
    }
    let notes = FnNotes::of(code);
    for s in &notes.statics {
        cx.statics[s.0 as usize].place.iter().for_each(&mut place);
    }
    // One whose name has the place of a call.
    let called = notes.functions().filter_map(|c| cx.works.as_ref()?.get(&c));
    for at in called.chain(work).filter_map(work_place) {
        add(FileId(at.file));
    }
    let questions = questions.iter().map(|q| &records.questions[*q as usize]);
    let facts = facts.iter().map(|t| &records.facts[*t as usize]);
    for mark in questions.chain(facts) {
        for said in [&mark.of, &mark.is] {
            said.each(&mut |s| {
                if let Said::At(at) = s {
                    // A file as a whole is at its start.
                    if (at.lo, at.hi) != (0, 0) {
                        add(at.file);
                    }
                }
            });
        }
    }
    files
}

/// The place in the name of a function built for `work`.
fn work_place(work: &Work) -> Option<SrcLoc> {
    let at = match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => return work_place(w),
        Work::Tracked(.., at) | Work::Frozen(.., Some(at), _) => at,
        _ => return None,
    };
    (at.file != u32::MAX).then_some(*at)
}
