//! Functions put away during the first round of a large program (`crate::rounds`).
//!
//! Inlining nearly doubles a program before the first passes over the inlined bodies halve it again,
//! and that moment was the most memory a release build took. The inliner visits callees before their
//! callers and changes no function once its visit is over, so it puts it away then
//! (`vir::Function::pack`, about a tenth of its size) and takes a copy of a callee out where it copies
//! the body. What the steps after it ask of every function is noted here as it is put away; the first
//! passes then take each one out for good.

use std::borrow::Cow;

use velt_vir::notes::{FnNotes, Noted};
use velt_vir::vir::{FuncId, Function, Packer, Program};

use crate::const_fields::{has_constant_fields, Reads};
use crate::inline::{cost, SMALL_COST};

/// What was noted of the functions put away, by number; empty in a round that puts none away.
#[derive(Default)]
pub(crate) struct Away {
    of: Vec<Option<Notes>>,
    packer: Packer,
    /// The size up to which a function stays as it is.
    stays: u64,
}

struct Notes {
    refers: FnNotes,
    reads: Reads,
    constant_fields: bool,
}

/// The programs worth it: of this many statements and blocks ([`cost`]) or more. packages/velt-cli,
/// 9% above it with 1,307,000, takes a fifth less memory for it. One of 600,000 took no less, its peak
/// being elsewhere, and only more instructions.
const LARGE: u64 = 1_200_000;

/// Whether the functions of a program of this size are put away; `VELT_PUT_AWAY=1` or `0` says it for
/// every size, to compare the two.
pub(crate) fn worth_it(size: u64) -> bool {
    large(size, "VELT_PUT_AWAY")
}

/// Whether a program of this size loses the functions nothing calls after each round
/// (`dead_funcs::drop_bodies`); `VELT_DROP_DEAD=1` or `0` says it for every size. Unlike putting
/// functions away it changes what the optimizer makes.
pub(crate) fn drops(size: u64) -> bool {
    large(size, "VELT_DROP_DEAD")
}

fn large(size: u64, var: &str) -> bool {
    match std::env::var(var).as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => size >= LARGE,
    }
}

/// The bytes of the functions put away together.
const BLOCK: usize = 1 << 20;

impl Away {
    pub(crate) fn new() -> Away {
        Away {
            stays: SMALL_COST,
            ..Away::default()
        }
    }

    /// Puts away function `f` of `program`, which nothing changes for now: with those that come next,
    /// once they make a block of [`BLOCK`] bytes. A small one stays as it is: the inliner copies it to
    /// every call, and all of them together are a small part of a program.
    pub(crate) fn put(&mut self, program: &mut Program, f: FuncId) {
        let i = f.0 as usize;
        let Some(func) = program.funcs.get(i).filter(|f| cost(f) > self.stays) else {
            return;
        };
        if self.of.len() <= i {
            self.of.resize_with(i + 1, || None);
        }
        self.of[i] = Some(Notes {
            refers: FnNotes::of(func),
            reads: Reads::of(func),
            constant_fields: has_constant_fields(func),
        });
        self.packer.add(i, func);
        if self.packer.size() >= BLOCK {
            self.packer.finish(&mut program.funcs);
        }
    }

    /// No more come for now: the last ones go too.
    pub(crate) fn finish(&mut self, program: &mut Program) {
        self.packer.finish(&mut program.funcs);
    }

    fn notes(&self, i: usize) -> Option<&Notes> {
        self.of.get(i)?.as_ref()
    }

    /// What function `i`, `func`, does with the pointers it is given.
    pub(crate) fn reads(&self, i: usize, func: &Function) -> Cow<'_, Reads> {
        match self.notes(i) {
            Some(n) => Cow::Borrowed(&n.reads),
            None => Cow::Owned(Reads::of(func)),
        }
    }

    /// Whether function `i` was put away and has no constant field for `const_fields` to pass on.
    pub(crate) fn no_constant_fields(&self, i: usize) -> bool {
        self.notes(i).is_some_and(|n| !n.constant_fields)
    }

    /// What the functions of `program` refer to.
    pub(crate) fn refers<'a>(&'a self, program: &'a Program) -> Refers<'a> {
        Refers(self, program)
    }
}

pub(crate) struct Refers<'a>(&'a Away, &'a Program);

impl Noted for Refers<'_> {
    fn notes(&self, func: FuncId) -> Cow<'_, FnNotes> {
        let i = func.0 as usize;
        match self.0.notes(i) {
            Some(n) => Cow::Borrowed(&n.refers),
            None => Cow::Owned(FnNotes::of(&self.1.funcs[i])),
        }
    }
}
