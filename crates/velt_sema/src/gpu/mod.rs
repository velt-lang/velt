//! `@gpu` functions, which can run on the graphics card, and `gpuCode`, which gives their code in
//! its language (docs/internals/design/gpu.md).
//!
//! 1. [`mark`] checks where the decorator stands and lists the marked functions; [`site`] checks
//!    each call of `gpuCode` and makes it a call of velt/gpu's `gpuCodeOf` with a number for its
//!    text.
//! 2. After every body is checked, [`check`] walks the marked functions and all they call
//!    ([`build`]): what a graphics card lacks is an error, and the rest becomes a small form of its
//!    own ([`ir`]).
//! 3. For each `gpuCode` the functions it reaches are named ([`names`]) and printed by the target's
//!    printer ([`target`], [`wgsl`]); [`fill`] puts the texts into the finished program.
//!
//! A program without a mark does none of it.

mod build;
mod encode;
mod fold;
mod ir;
mod kept;
mod level;
mod mark;
mod names;
mod note;
mod site;
mod target;
mod wgsl;
mod wgsl_words;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::DefId;

pub(crate) use encode::fill;
pub(crate) use mark::{check as check_mark, roles as mark_roles};
pub(crate) use site::share_params;

/// What the check of a program knows of its `@gpu` functions; empty without velt/gpu.
#[derive(Clone, Debug, Default)]
pub(crate) struct Gpu {
    /// The functions marked `@gpu`, in the order of their definitions.
    pub marked: Vec<DefId>,
    /// Their parameters marked `@index`: function and place.
    pub indices: Vec<(DefId, u32)>,
    /// velt/gpu's `gpuCode`, when the program loads it.
    pub code: Option<DefId>,
    /// velt/gpu's `Vec2f`, `Vec3f` and `Vec4f` with their numbers of parts, when the program loads
    /// them.
    pub vectors: Vec<(DefId, u8)>,
    /// The same of `Mat3f` and `Mat4f`.
    pub matrices: Vec<(DefId, u8)>,
    /// The same of `Vec2i`, `Vec3i` and `Vec4i`.
    pub ints: Vec<(DefId, u8)>,
    /// The same of `Vec2b`, `Vec3b` and `Vec4b`.
    pub masks: Vec<(DefId, u8)>,
    /// `Texture2D`, `WritableTexture2D` and `Sampler`.
    pub handles: Vec<(DefId, ir::Handle)>,
    /// The marked function of each call of `gpuCode`, and whether its indices are checked; the call
    /// has its place here as its number.
    pub calls: Vec<(DefId, bool)>,
    /// What each of [`Gpu::calls`] gives, once the functions are checked.
    pub printed: Vec<Printed>,
}

impl Gpu {
    /// Has the unit being checked a function marked `@gpu`, or a call of `gpuCode`?
    pub(crate) fn used(&self) -> bool {
        !self.marked.is_empty() || !self.calls.is_empty()
    }

    /// Is the type `d` one of velt/gpu's vectors?
    pub(crate) fn is_vector(&self, d: DefId) -> bool {
        self.vectors.iter().chain(&self.ints).any(|v| v.0 == d)
    }
}

/// What `gpuCodeOf` (std/gpu/code.velt) takes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Printed {
    pub parts: String,
    /// Where each line of the texts stands.
    pub places: Vec<Span>,
}

/// Finds velt/gpu's own function and types, once the modules' items are declared. Before any type
/// is resolved: a signature that asks for the result of a function (`ReturnType<typeof f>`) has
/// its body checked while signatures are collected, and `v * 2` is told from `2 * 2` by them.
pub(crate) fn find_types(cx: &mut Ctx) {
    cx.gpu.code = mark::code_role(cx);
    cx.gpu.vectors = mark::vector_roles(cx);
    cx.gpu.matrices = mark::matrix_roles(cx);
    cx.gpu.ints = mark::ints_roles(cx);
    cx.gpu.masks = mark::mask_roles(cx);
    cx.gpu.handles = mark::handle_roles(cx);
}

/// Checks the marked functions, and prints those `gpuCode` is called with.
pub(crate) fn check(cx: &mut Ctx) {
    if cx.gpu.marked.is_empty() {
        return;
    }
    let marked = cx.gpu.marked.clone();
    let mut b = build::Builder::new(cx);
    let roots: Vec<build::Root> = marked.into_iter().filter_map(|d| b.root(d)).collect();
    let program = std::mem::take(&mut b.program);
    let calls = cx.gpu.calls.clone();
    cx.gpu.printed = encode::print_calls(cx, &program, &roots, &calls);
}
