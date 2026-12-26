//! Lifetimes of a function's locals on the stack.
//!
//! VIR names every temporary, and each aggregate one (a string, a union, a struct) has an `alloca`.
//! LLVM splits most of them into registers, but not one whose address a call receives, as the place of
//! its result or by reference. It may give two of those one place on the stack only where it is told
//! that they are never needed at the same time: a large function had a place for each of its
//! thousands of temporaries, 36 KB for a server renderer's generator, which is on the stack once for
//! each level of the page (#7632).
//!
//! So `llvm.lifetime.start` and `end` stand where such a local begins and ends to matter
//! (`velt_vir::slots`, by which Cranelift's locals share slots too). Only in a function with
//! [`LARGE`] bytes of them or more: in a small one there is nothing to win, and it is compiled as
//! before.

use std::ops::Range;

use velt_vir::slots::{memory_locals, Lifetimes, Scan};
use velt_vir::vir::{Function, Program, Ty};

use super::Emitter;
use crate::types::size_align;
use crate::CodegenResult;

/// The bytes of locals from which a function's have lifetimes.
const LARGE: u64 = 1024;

/// Per block of `function`: where the lifetimes begin and end. Empty where it has none.
pub(super) fn of(program: &Program, function: &Function) -> CodegenResult<Vec<Lifetimes>> {
    let aggregates = (function.locals.iter().enumerate())
        .map(|(i, l)| i >= function.params.len() && matches!(l.ty, Ty::Agg(_)));
    let mut of: Vec<bool> = aggregates.collect();
    let bytes = |of: &[bool]| -> CodegenResult<u64> {
        let mut all = 0u64;
        for (l, _) in function.locals.iter().zip(of).filter(|(_, of)| **of) {
            all += u64::from(size_align(program, l.ty)?.0);
        }
        Ok(all)
    };
    if bytes(&of)? < LARGE {
        return Ok(vec![]);
    }
    let scan = Scan::new(program, function, &memory_locals(function)?, &of);
    for (i, of) in of.iter_mut().enumerate() {
        *of = *of && scan.addressed(i) && !scan.escaped[i];
    }
    match bytes(&of)? < LARGE {
        true => Ok(vec![]),
        false => Ok(scan.lifetimes(&of)),
    }
}

impl Emitter<'_> {
    /// The lifetimes that are over as block `b` is entered.
    pub(super) fn lifetimes_over(&mut self, b: usize) {
        let over = self.lifetimes.get(b).map_or(vec![], |l| l.over.clone());
        for local in over {
            self.lifetime("end", local);
        }
    }

    /// Those that begin before one of the statements `stmts` of block `b`.
    pub(super) fn lifetimes_begin(&mut self, b: usize, stmts: Range<usize>) {
        for local in (self.lifetimes.get(b)).map_or(vec![], |l| at(&l.begin, stmts)) {
            self.lifetime("start", local);
        }
    }

    /// Those that end after one.
    pub(super) fn lifetimes_end(&mut self, b: usize, stmts: Range<usize>) {
        for local in (self.lifetimes.get(b)).map_or(vec![], |l| at(&l.end, stmts)) {
            self.lifetime("end", local);
        }
    }

    fn lifetime(&mut self, what: &str, local: u32) {
        self.intrinsics
            .need(format!("declare void @llvm.lifetime.{what}.p0(i64, ptr)"));
        self.line(format_args!(
            "call void @llvm.lifetime.{what}.p0(i64 -1, ptr %l{local})"
        ));
    }
}

/// The locals of `places`, which are sorted, at one of the statements `stmts`.
fn at(places: &[(u32, u32)], stmts: Range<usize>) -> Vec<u32> {
    let from = places.partition_point(|p| (p.0 as usize) < stmts.start);
    (places[from..].iter())
        .take_while(|p| (p.0 as usize) < stmts.end)
        .map(|p| p.1)
        .collect()
}
