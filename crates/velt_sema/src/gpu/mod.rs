//! `@gpu` functions, which can run on the graphics card (docs/internals/design/gpu.md).
//!
//! 1. [`mark`] checks where the decorators stand and lists the marked functions.
//! 2. After every body is checked, [`check`] walks the marked functions and all they call
//!    ([`build`]): what a graphics card lacks is an error, and the rest becomes a small form of its
//!    own ([`ir`]), which is what a printer of its language reads.
//!
//! A program without a mark does none of it.

mod build;
mod fold;
// Made whole, and read by the printers, which the note describes and this crate doesn't have yet.
#[allow(dead_code)]
mod ir;
mod mark;
mod note;

use crate::ctx::Ctx;
use crate::hir::DefId;

pub(crate) use mark::{check as check_mark, roles as mark_roles};

/// What the check of a program knows of its `@gpu` functions; empty without velt/gpu.
#[derive(Clone, Debug, Default)]
pub(crate) struct Gpu {
    /// The functions marked `@gpu`, in the order of their definitions.
    pub marked: Vec<DefId>,
}

/// Checks the marked functions.
pub(crate) fn check(cx: &mut Ctx) {
    if cx.gpu.marked.is_empty() {
        return;
    }
    let marked = cx.gpu.marked.clone();
    let mut b = build::Builder::new(cx);
    for d in marked {
        b.root(d);
    }
}
