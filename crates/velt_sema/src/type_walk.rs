//! What a walk over a type's parts remembers. Types are interned, so one that names another
//! twice (`type L1 = [L0, L0]`) holds the same type twice, and walking each mention took
//! exponential time in the depth (#5657).

use rustc_hash::FxHashMap;

use crate::hir::{Mentions, TyId, TyKind};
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
        self.table.may_mention(t, Mentions::PARAM)
            && self.any_in(t, &mut |_, k| matches!(k, TyKind::Param(_)))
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

    /// Does `t` mention `Error` outside its error types (what a promise rejects with, what a
    /// function type throws)?
    pub fn has_error_outside_error_types(&self, t: TyId) -> bool {
        self.error_outside_in(t, &mut Walked::default())
    }

    fn error_outside_in(&self, t: TyId, walked: &mut Walked<()>) -> bool {
        // A type walked before holds none: the first one found ends the walk.
        if walked.known(t).is_some() {
            return false;
        }
        let mut any = |ts: &[TyId]| ts.iter().any(|x| self.error_outside_in(*x, walked));
        let found = match self.kind(t) {
            TyKind::Error => true,
            TyKind::Promise(v, _) => any(&[*v]),
            TyKind::FnPtr { params, ret, .. } => any(params) || any(&[*ret]),
            TyKind::Adt(_, args)
            | TyKind::Dyn(_, args)
            | TyKind::Tuple(args)
            | TyKind::Op(_, args) => any(args),
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => {
                any(&[*e])
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) => any(&[*a, *b]),
            _ => false,
        };
        walked.done(t, ());
        found
    }

    /// `t` with every error type (of a promise, thrown by a function type) made `Error`, i.e.
    /// unconstrained: `Promise<T>` as a contextual type says nothing about what it rejects with.
    pub fn without_error_types(&mut self, t: TyId) -> TyId {
        self.without_error_types_in(t, &mut Walked::default())
    }

    fn without_error_types_in(&mut self, t: TyId, walked: &mut Walked<TyId>) -> TyId {
        if let Some(r) = walked.known(t) {
            return r;
        }
        let r = self.without_error_types_of(t, walked);
        walked.done(t, r);
        r
    }

    fn without_error_types_of(&mut self, t: TyId, walked: &mut Walked<TyId>) -> TyId {
        let error = self.error;
        if let Some(r) = self.map_array_rest(t, &mut |s, x| s.without_error_types_in(x, walked)) {
            return r;
        }
        if let Some(&e) = self.readonly_elem(t) {
            let e = self.without_error_types_in(e, walked);
            return self.readonly_array(e);
        }
        if self.is_void_union(t) {
            let p = self.void_plain(t);
            let p = self.without_error_types_in(p, walked);
            return self.void_union(p);
        }
        let k = self.kind(t).clone();
        let mut m = |s: &mut Self, x: TyId| s.without_error_types_in(x, walked);
        let nk = match k {
            TyKind::Promise(v, _) => TyKind::Promise(m(self, v), error),
            TyKind::FnPtr {
                params, ret, rest, ..
            } => TyKind::FnPtr {
                params: params.iter().map(|a| m(self, *a)).collect(),
                ret: m(self, ret),
                throws: error,
                rest,
            },
            TyKind::Adt(d, args) => TyKind::Adt(d, args.iter().map(|a| m(self, *a)).collect()),
            TyKind::Dyn(d, args) => TyKind::Dyn(d, args.iter().map(|a| m(self, *a)).collect()),
            TyKind::Array(e) => TyKind::Array(m(self, e)),
            TyKind::Map(a, b) => TyKind::Map(m(self, a), m(self, b)),
            TyKind::Tuple(ts) => TyKind::Tuple(ts.iter().map(|a| m(self, *a)).collect()),
            TyKind::Option(e, n) => TyKind::Option(m(self, e), n),
            TyKind::Result(a, b) => TyKind::Result(m(self, a), m(self, b)),
            TyKind::Shared(e) => TyKind::Shared(m(self, e)),
            TyKind::Ptr(e) => TyKind::Ptr(m(self, e)),
            _ => return t,
        };
        self.intern(nk)
    }
}
