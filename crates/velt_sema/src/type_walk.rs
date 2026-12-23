//! What a walk over a type's parts remembers. Types are interned, so one that names another
//! twice (`type L1 = [L0, L0]`) holds the same type twice, and walking each mention took
//! exponential time in the depth (#5657).

use rustc_hash::FxHashMap;

use crate::hir::{TyId, TyKind};
use crate::types::{children, Types};

/// The types a walk looks at before it remembers them: most end sooner, and then cost no table.
const PLAIN_STEPS: u32 = 64;

/// The answers of one walk by type, from its 65th type on.
pub struct Walked<V> {
    steps: u32,
    known: FxHashMap<TyId, V>,
}

impl<V> Default for Walked<V> {
    fn default() -> Self {
        Walked {
            steps: 0,
            known: FxHashMap::default(),
        }
    }
}

impl<V: Copy> Walked<V> {
    /// What the walk found for `t` before; counts a step.
    pub fn known(&mut self, t: TyId) -> Option<V> {
        self.steps += 1;
        match self.steps > PLAIN_STEPS {
            true => self.known.get(&t).copied(),
            false => None,
        }
    }

    /// The walk's answer for `t`.
    pub fn done(&mut self, t: TyId, v: V) {
        if self.steps > PLAIN_STEPS {
            self.known.insert(t, v);
        }
    }
}

impl Types {
    /// Calls `f` for the kind of each type in `t`, outermost first: at least once, but not once
    /// per mention.
    pub(crate) fn visit(&self, t: TyId, f: &mut dyn FnMut(&TyKind)) {
        self.any_in(t, &mut |_, k| {
            f(k);
            false
        });
    }

    /// Does `t` mention a type parameter?
    pub(crate) fn mentions_param(&self, t: TyId) -> bool {
        self.any_in(t, &mut |_, k| matches!(k, TyKind::Param(_)))
    }

    /// Does `f` hold for `t` or a type in it? Asked outermost first, up to the first it holds
    /// for, and not once per mention of a type.
    pub(crate) fn any_in(&self, t: TyId, f: &mut dyn FnMut(TyId, &TyKind) -> bool) -> bool {
        self.any_in_walk(t, f, &mut Walked::default())
    }

    fn any_in_walk(
        &self,
        t: TyId,
        f: &mut dyn FnMut(TyId, &TyKind) -> bool,
        walked: &mut Walked<()>,
    ) -> bool {
        // A type walked before has none: the first one found ends the walk.
        if walked.known(t).is_some() {
            return false;
        }
        let k = self.kind(t);
        if f(t, k) || (children(k).into_iter()).any(|c| self.any_in_walk(c, f, walked)) {
            return true;
        }
        walked.done(t, ());
        false
    }
}
