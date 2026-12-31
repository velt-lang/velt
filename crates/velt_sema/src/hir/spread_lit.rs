//! What only the `AdtLit` of a spread literal, or of an object made from another one, has.

use super::{DefId, Expr, ExprKind, LocalId};

/// What a spread literal's `AdtLit` says besides its fields. Here, on the literal, so that
/// whatever renumbers or copies a body's locals does these too.
#[derive(Clone, Debug, Default)]
pub struct SpreadLit {
    /// The variables its key order plan reads its sources from (`key_order::PLAN_SOURCE` names
    /// one by its index here).
    pub sources: Vec<LocalId>,
    /// Fields are set after it is built, in the temporary its `let` declares
    /// (`key_order::SPREAD_RESULT`).
    pub finished_later: bool,
    /// The literal is no spread the program wrote, but the object `sources[0]` holds as another
    /// type (an object conversion, a fresh object widened): the fields read from that variable
    /// to the object, each `(type, field index)`. It lists its keys as that object does.
    pub copied: Option<Vec<(DefId, u32)>>,
    /// The parts of a spread literal, in `key_order::SPREAD_PLAN`'s form (without the marker),
    /// each source among them: where one's type may keep keys it lacks (`crate::extra_keys`),
    /// the new object takes those an object of it has (#5360). In an object made of another one
    /// (`copied`), that one. Empty in any other literal.
    pub kept: Plan,
    /// Nothing between the reads of the sources and the end of the object (its fields' values, and
    /// those set after it) runs code of the program: the kept keys may be looked for last, in one
    /// test, as no write can come before it.
    pub quiet: bool,
}

/// The parts of a spread (`key_order::plan_parts`), whose types are numbers among the others.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Plan(pub Vec<u32>);

impl std::ops::Deref for Plan {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        &self.0
    }
}

/// With its types as such, for who compares two programs by this (`interface/std_defs.rs`).
impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let types = crate::key_order::plan_types(self);
        let mut l = f.debug_list();
        for (i, n) in self.iter().enumerate() {
            match types.contains(&i) {
                true => l.entry(&DefId(*n)),
                false => l.entry(n),
            };
        }
        l.finish()
    }
}

impl Expr {
    /// Is this a spread literal whose fields are set after it is built (`SpreadLit`)?
    pub fn finished_later(&self) -> bool {
        matches!(&self.kind, ExprKind::AdtLit { spread: Some(s), .. } if s.finished_later)
    }
}
