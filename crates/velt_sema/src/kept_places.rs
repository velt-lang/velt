//! Numbers left free after the bodies of a check that keeps itself (`crate::kept`).
//!
//! The passes after the bodies' check make definitions and types of their own. What a reload keeps of them
//! (`crate::kept_rules`) goes by number, and an edit that makes a closure takes the
//! numbers they had. So each check from the kept context on fills its tables up to the same place before
//! those passes run: the kept check itself, the one its answers are made with, and every reload, which has the
//! edit's definitions and types where the others have empty ones. What the passes make has the same numbers in
//! all of them. An edit that makes more than there is room for goes over the whole program, as one did without.

use std::ops::Range;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind};
use crate::hir::{self, Def, DefId};

/// The definitions and the types an edit may make. A closure is one of each, and its function type may be
/// another.
const ROOM: (usize, usize) = (64, 256);

/// The numbers after those of the kept context: of definitions and of types. Empty in a check that doesn't
/// keep itself.
#[derive(Clone, Default)]
pub(crate) struct Places {
    pub defs: Range<usize>,
    pub types: Range<usize>,
}

/// Leaves them after what `cx` has, which is about to be kept.
pub(crate) fn leave(cx: &mut Ctx) {
    let (defs, types) = (cx.defs.len(), cx.ty.table.len());
    cx.for_reload.places = Places {
        defs: defs..defs + ROOM.0,
        types: types..types + ROOM.1,
    };
}

/// Fills those that are free with what nothing refers to: the passes after the bodies come next.
pub(crate) fn fill(cx: &mut Ctx) {
    let Places { defs, types } = cx.for_reload.places.clone();
    while cx.defs.len() < defs.end {
        empty(cx);
    }
    cx.ty.table.fill(types.end);
}

/// Did an edit make a definition or a type? Asked once the places are filled.
pub(crate) fn makes(cx: &Ctx) -> bool {
    // (The first free place is taken first, and `void` has its number from the start.)
    let types = &cx.for_reload.places.types;
    let first = crate::hir::TyId(types.start as u32);
    made(cx).next().is_some()
        || !types.is_empty() && !matches!(cx.ty.table.kind(first), crate::hir::TyKind::Unit)
}

/// The definitions an edit made.
pub(crate) fn made<'c>(cx: &'c Ctx) -> impl Iterator<Item = DefId> + 'c {
    let places = cx.for_reload.places.defs.clone();
    (places.filter(|&d| !is_empty(cx, d))).map(|d| DefId(d as u32))
}

/// Is definition `d` an empty one?
fn is_empty(cx: &Ctx, d: usize) -> bool {
    matches!(&cx.info[d], DefInfo::Fn(f) if f.name == name(d))
}

fn name(d: usize) -> String {
    crate::interface::taken_out("", DefId(d as u32))
}

/// A definition as one that an undone check leaves (`body::recheck`).
fn empty(cx: &mut Ctx) {
    let (d, unit) = (cx.defs.len(), cx.ty.unit);
    let at = Span::DUMMY;
    let mut info = crate::collect::fn_placeholder(name(d), at, at, cx.root, FnKind::Closure, None);
    info.ret = unit;
    info.state = BodyState::Done;
    cx.info.push(DefInfo::Fn(Box::new(info)));
    cx.def_spans.push(at);
    cx.defs.push(Some(Def::Fn(hir::FnDef {
        name: name(d),
        generics: 0,
        params: vec![],
        ret: unit,
        is_async: false,
        is_generator: false,
        self_ty: None,
        captures: vec![],
        shares_captures: false,
        let_go: vec![],
        body: hir::Body {
            locals: vec![],
            block: hir::Block {
                stmts: vec![],
                value: None,
                span: at,
            },
        },
        throws: None,
        span: at,
    })));
}
