//! What writes the text of a value (`String(x)`, a template, `join`) may run: an object's
//! `toString()`, and the traps of a view. It goes by the parts of the value's type, and the scan of a
//! body and lowering ask the same: a number or `null` is no object, though the program has a
//! `toString()` that throws.

use rustc_hash::FxHashSet;
use velt_sema::hir::{Def, Mentions, Program, TyId, TyKind, TyTable};

use super::scan::Scan;
use super::{CanThrow, Source, Viewed};
use crate::lower::{record, Cx};

/// How deep a type's parts are looked at: what is below may be anything.
const DEPTH: u32 = 16;

/// Is there a part of `t`, whose text is written with the whole's, that `is` says yes of? The lists
/// themselves are parts too, and what a union or an option may hold.
pub(super) fn part(
    p: &Program,
    types: &TyTable,
    t: TyId,
    is: &mut dyn FnMut(TyId, &TyKind) -> bool,
) -> bool {
    let seen = FxHashSet::default();
    Parts { p, types, is, seen }.of(t, false, 0)
}

struct Parts<'a> {
    p: &'a Program,
    types: &'a TyTable,
    is: &'a mut dyn FnMut(TyId, &TyKind) -> bool,
    seen: FxHashSet<(TyId, bool)>,
}

impl Parts<'_> {
    /// `member`: in the union's own terms, whose parameters are what its arguments say.
    fn of(&mut self, t: TyId, member: bool, depth: u32) -> bool {
        // (Also `type Nested = number | Nested[]`, and types that name each other.)
        if !self.seen.insert((t, member)) {
            return false;
        }
        if depth > DEPTH {
            return true;
        }
        let (p, types) = (self.p, self.types);
        let k = types.kind(t);
        if member && matches!(k, TyKind::Param(_)) {
            return false;
        }
        if (self.is)(t, k) {
            return true;
        }
        let next = depth + 1;
        match k {
            TyKind::Option(x, _) | TyKind::Array(x) | TyKind::Shared(x) => {
                self.of(*x, member, next)
            }
            TyKind::Tuple(xs) => xs.iter().any(|&x| self.of(x, member, next)),
            TyKind::Adt(d, xs) => match p.def(*d) {
                Def::Enum(e) => {
                    let mut held = e.variants.iter().flat_map(|v| &v.payload);
                    held.any(|&x| self.of(x, true, next))
                        || xs.iter().any(|&x| self.of(x, member, next))
                }
                _ => false,
            },
            _ => false,
        }
    }
}

/// May a value of the kind `k` be an object, whose text its class or the program writes?
fn object(p: &Program, k: &TyKind) -> bool {
    match k {
        TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Literal(_) => {
            false
        }
        TyKind::Unit | TyKind::Never | TyKind::Symbol => false,
        // What they hold says.
        TyKind::Option(..) | TyKind::Array(_) | TyKind::Shared(_) | TyKind::Tuple(_) => false,
        TyKind::Adt(d, _) => !matches!(p.def(*d), Def::Enum(_)),
        _ => true,
    }
}

/// May the text of a `t` be written by an object of it?
pub(super) fn by_object(p: &Program, types: &TyTable, t: TyId) -> bool {
    part(p, types, t, &mut |_, k| object(p, k))
}

/// May the text of a `t` be read out of a view, where those of `viewed` may be views?
pub(super) fn by_view(p: &Program, types: &TyTable, t: TyId, viewed: &Viewed) -> bool {
    part(p, types, t, &mut |x, k| {
        matches!(k, TyKind::Array(_) | TyKind::Tuple(_)) && viewed.may(p, types, x)
    })
}

/// Has a `t` no text, or a part of it: a symbol, or a record made by `Object.create(null)`? A
/// `TypeError` (template/symbol_text.rs, js_string.rs).
pub(super) fn refused(p: &Program, types: &TyTable, t: TyId) -> bool {
    part(p, types, t, &mut |_, k| match k {
        TyKind::Symbol => true,
        TyKind::Adt(d, _) => {
            p.null_proto_records
                && matches!(p.def(*d), Def::Adt(a) if a.name == velt_common::std_item!(prelude_record, "Record"))
        }
        _ => false,
    })
}

impl Scan<'_, '_> {
    /// The text of a value of type `t` is written.
    pub(super) fn text(&mut self, t: TyId) {
        let (p, types) = (self.p, &self.p.types);
        if refused(p, types, t) {
            self.source(Source::Always);
        }
        if types.may_mention(t, Mentions::PARAM) {
            self.source(Source::TextOf(t));
            return;
        }
        if by_object(p, types, t) {
            self.source(Source::Text);
        }
        if (self.arrays).is_some_and(|v| by_view(p, types, t, v)) {
            self.source(Source::View);
        }
    }
}

impl CanThrow {
    /// May what writes the text of a `t` throw?
    pub(super) fn text(&self, p: &Program, types: &TyTable, t: TyId) -> bool {
        refused(p, types, t)
            || self.texts && by_object(p, types, t)
            || self.arrays.some() && by_view(p, types, t, &self.standing.arrays)
    }
}

impl Cx<'_> {
    /// Is a text of a `t` one no code of the program writes, in one without proxies and views?
    fn calm_text(&mut self, o: record::Overview<'_>, t: TyId) -> bool {
        self.can_throw.is_none()
            && self.with_calm(o, |_| ()).is_some()
            && !by_object(self.hir.program(o), &self.types, t)
    }

    /// May what writes the text of a `t` (`toString()`, `valueOf()`, ...) throw?
    pub(in crate::lower) fn text_throws(&mut self, t: TyId) -> bool {
        record::answer("text_throws", t, |o| {
            let p = self.hir.program(o);
            // (Without an object in it, and no view in the program, its type says it.)
            if self.calm_text(o, t) {
                return refused(p, &self.types, t);
            }
            (self.can_throw(o)).text(p, &self.types, t)
        })
    }
}
