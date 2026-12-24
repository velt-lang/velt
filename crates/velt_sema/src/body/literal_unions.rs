//! The unions of the object literals that functions of the program without a written result type
//! return (`body::expr::differing_objects`, #5896): a field one of the literals leaves out reads as
//! `undefined` in them.
//!
//! Such a union is the type a program may write too (`type U = { a: number } | { a: number; b:
//! string }`), and a function's result is known only once its body is checked. A field refused in the
//! type before that would be read after it, by the order of the declarations: the program is then
//! checked again with the type known ([`grown`], `crate::rounds`), so that the order says nothing.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::TyId;

/// What a round knows about them.
#[derive(Clone, Default)]
pub(crate) struct LiteralUnions {
    /// Those of the functions checked so far.
    found: FxHashSet<TyId>,
    /// The unions in which a field was refused.
    refused: FxHashSet<TyId>,
    /// Those the rounds before found refused and returned, as shown (a `TyId` may differ from round
    /// to round).
    known: Vec<String>,
}

impl Ctx<'_> {
    /// Notes that a function returns object literals of the types in `t`.
    pub(super) fn returns_literals(&mut self, t: TyId) {
        self.literal_unions.found.insert(t);
    }

    /// May a field that some members of the union `t` lack be read (module docs)? Noted when not.
    pub(super) fn reads_missing_field(&mut self, t: TyId) -> bool {
        if self.literal_unions.found.contains(&t) {
            return true;
        }
        if !self.literal_unions.known.is_empty() {
            let shown = self.display(t);
            if self.literal_unions.known.contains(&shown) {
                return true;
            }
        }
        self.literal_unions.refused.insert(t);
        false
    }
}

/// Starts a round with the unions `known`.
pub(crate) fn assume(cx: &mut Ctx, known: &[String]) {
    cx.literal_unions.known = known.to_vec();
}

/// Adds to `known` the unions this round refused a field in and found returned: whether there are
/// any, for one more round.
pub(crate) fn grown(cx: &mut Ctx, known: &mut Vec<String>) -> bool {
    let both = cx.literal_unions.refused.iter();
    let both: Vec<TyId> = (both.filter(|t| cx.literal_unions.found.contains(t)))
        .copied()
        .collect();
    let before = known.len();
    for t in both {
        let shown = cx.display(t);
        if !known.contains(&shown) {
            known.push(shown);
        }
    }
    known.len() > before
}
