//! Where the locals in memory are alive, told to LLVM (`llvm.lifetime.start` / `.end`), so that those
//! that never are together share a place in the frame, as they do in a debug build (#2048). LLVM
//! takes most of a function's locals apart and keeps the rest in the frame, each in a place of its
//! own unless it is told: a server renderer's generator, a long function with an arm per kind of
//! node, had a frame of 40 KB, and three of those for each nested component of a page (#7474).
//!
//! Where a local is alive is `velt_vir::memory_lives`'s to say. `VELT_SLOT_MARKS=off` leaves the
//! marks out, and `poison` fills each slot with garbage at these places instead, so that a value
//! read outside its span shows (the goldens are run so when this changes).

use velt_vir::memory_lives::{Lives, Spans};
use velt_vir::vir::{Function, Program, Proj, Rvalue, Stmt, Ty};

use super::Emitter;
use crate::types::size_align;
use crate::CodegenResult;

/// The marks of a function.
#[derive(Default)]
pub(super) struct Marks {
    spans: Spans,
    poison: bool,
}

/// The marks of `function`, but for its locals `kept` elsewhere than in an `alloca` of their own.
pub(super) fn of(program: &Program, function: &Function, kept: &dyn Fn(usize) -> bool) -> Marks {
    let mode = std::env::var_os("VELT_SLOT_MARKS");
    if mode.as_ref().is_some_and(|m| m == "off") {
        return Marks::default();
    }
    let mut in_memory: Vec<bool> = (function.locals.iter())
        .map(|l| matches!(l.ty, Ty::Agg(_)))
        .collect();
    for s in function.blocks.iter().flat_map(|b| &b.stmts) {
        if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
            if !matches!(p.proj.first(), Some(Proj::Deref(_))) {
                in_memory[p.local.0 as usize] = true;
            }
        }
    }
    let shared: Vec<bool> = (in_memory.iter().enumerate())
        .map(|(i, m)| {
            *m && i >= function.params.len() && !kept(i) && function.locals[i].ty != Ty::Unit
        })
        .collect();
    if !shared.contains(&true) {
        return Marks::default();
    }
    Marks {
        spans: Lives::new(program, function, &in_memory, &shared).spans(),
        poison: mode.is_some_and(|m| m == "poison"),
    }
}

impl Emitter<'_> {
    /// Before statement `si` of block `bi` (`stmts.len()`: its terminator), of the `n` that are one
    /// instruction from there on: the slots that end here, then those that start.
    pub(super) fn slot_marks(&mut self, bi: usize, si: usize, n: usize) -> CodegenResult<()> {
        self.slot_ends(bi, si)?;
        for i in si..si + n {
            let at = (bi as u32, i as u32);
            for l in self.marks.spans.starts.remove(&at).unwrap_or_default() {
                self.slot_mark("start", l)?;
            }
        }
        Ok(())
    }

    /// The slots that start before the first block.
    pub(super) fn entry_marks(&mut self) -> CodegenResult<()> {
        for l in std::mem::take(&mut self.marks.spans.entry) {
            self.slot_mark("start", l)?;
        }
        Ok(())
    }

    /// The slots that end before statement `si` of block `bi`.
    pub(super) fn slot_ends(&mut self, bi: usize, si: usize) -> CodegenResult<()> {
        let at = (bi as u32, si as u32);
        for l in self.marks.spans.ends.remove(&at).unwrap_or_default() {
            self.slot_mark("end", l)?;
        }
        Ok(())
    }

    /// The slot of `local` starts or ends here (`name`), or is filled with garbage in the mode that
    /// looks for wrong marks.
    fn slot_mark(&mut self, name: &str, local: u32) -> CodegenResult<()> {
        if !self.marks.poison {
            self.line(format_args!(
                "call void @llvm.lifetime.{name}.p0(i64 -1, ptr %l{local})"
            ));
            return Ok(());
        }
        let ty = self.function.locals[local as usize].ty;
        let (size, _) = size_align(self.program, ty)?;
        self.line(format_args!(
            "call void @llvm.memset.p0.i64(ptr %l{local}, i8 -86, i64 {size}, i1 true)"
        ));
        Ok(())
    }

    /// Declares what the marks call. With a size (-1: all of it), as LLVM before 22 has them; later
    /// ones read that form too.
    pub(super) fn need_marks(&mut self) {
        if self.marks.spans.starts.is_empty() && self.marks.spans.entry.is_empty() {
            return;
        }
        let needed: &[&str] = match self.marks.poison {
            true => &["declare void @llvm.memset.p0.i64(ptr, i8, i64, i1)"],
            false => &[
                "declare void @llvm.lifetime.start.p0(i64, ptr)",
                "declare void @llvm.lifetime.end.p0(i64, ptr)",
            ],
        };
        for d in needed {
            self.intrinsics.need((*d).into());
        }
    }
}
