//! The interned type table of the HIR (part of the hir.rs contract).

use super::{DefId, Nothing, TyId, TyKind};

#[derive(Clone, Debug, Default)]
pub struct TyTable {
    kinds: Vec<TyKind>,
    /// Per type, what it may mention ([`Mentions`]).
    mentions: Vec<Mentions>,
    /// Brands whose object part mentions type parameters (`symbol & { __t?: T }`): substitution
    /// brands the substituted object part (`Ctx::subst`). Empty in most programs. Each is added
    /// before its type is made ([`Mentions::BRAND`]).
    pub(crate) generic_brands: rustc_hash::FxHashSet<DefId>,
    map: rustc_hash::FxHashMap<TyKind, TyId>,
}

/// What a type may mention, itself or in a part of it at any depth: found once, when the type is
/// made, so a walk that looks for one of these knows where there is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mentions(u8);

impl Mentions {
    /// `TyKind::Param`.
    pub const PARAM: Mentions = Mentions(1);
    /// `TyKind::Op`.
    pub const OP: Mentions = Mentions(2);
    /// `TyKind::Ptr`.
    pub const PTR: Mentions = Mentions(4);
    /// `TyKind::Error`.
    pub const ERROR: Mentions = Mentions(8);
    /// A brand whose object part has type parameters, which its kind doesn't show (`Ctx::brands_at`).
    pub const BRAND: Mentions = Mentions(16);
    const ALL: Mentions = Mentions(31);

    pub(crate) fn and(self, o: Mentions) -> Mentions {
        Mentions(self.0 | o.0)
    }
}

impl TyTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, kind: TyKind) -> TyId {
        // An option of an option is one option (hir_encodings.md "Undefined"). `(T | null) |
        // undefined` (also under `T | null | undefined`) is `T | null | undefined`, whose value
        // is the outer option of a `T | null`; otherwise it is the inner option, whose nothing
        // is kept (`T | null | null` is `T | null`): wrapping into it is the identity.
        if let TyKind::Option(inner, outer) = kind {
            if let TyKind::Option(p, n) = self.kinds[inner.0 as usize] {
                if n == Nothing::Null && outer.has_undefined() {
                    return self.intern(TyKind::Option(p, Nothing::Both));
                }
                return inner;
            }
            // `T | null | undefined` holds a `T | null` (its payload, `TyTable::payload`).
            if outer == Nothing::Both {
                self.intern(TyKind::Option(inner, Nothing::Null));
            }
        }
        if let Some(&id) = self.map.get(&kind) {
            return id;
        }
        let mentions = self.mentions_of(&kind);
        let id = self.push(kind.clone(), mentions);
        self.map.insert(kind, id);
        id
    }

    fn push(&mut self, kind: TyKind, mentions: Mentions) -> TyId {
        let id = TyId(self.kinds.len() as u32);
        self.kinds.push(kind);
        self.mentions.push(mentions);
        id
    }

    /// What a type of kind `kind` mentions, by what its parts do.
    fn mentions_of(&self, kind: &TyKind) -> Mentions {
        let of = |ts: &[TyId]| {
            (ts.iter()).fold(Mentions::default(), |m, t| {
                m.and((self.mentions.get(t.0 as usize)).map_or(Mentions::ALL, |m| *m))
            })
        };
        match kind {
            TyKind::Param(_) => Mentions::PARAM,
            TyKind::Error => Mentions::ERROR,
            TyKind::Op(_, ts) => Mentions::OP.and(of(ts)),
            TyKind::Ptr(t) => Mentions::PTR.and(of(&[*t])),
            TyKind::Adt(d, ts) if ts.is_empty() && self.generic_brands.contains(d) => {
                Mentions::BRAND
            }
            TyKind::Adt(_, ts) | TyKind::Dyn(_, ts) | TyKind::Tuple(ts) => of(ts),
            TyKind::Array(t) | TyKind::Option(t, _) | TyKind::Shared(t) => of(&[*t]),
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => of(&[*a, *b]),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => of(params).and(of(&[*ret, *throws])),
            _ => Mentions::default(),
        }
    }

    /// May `t` mention `what`? False only where it doesn't.
    pub fn may_mention(&self, t: TyId, what: Mentions) -> bool {
        self.mentions[t.0 as usize].0 & what.0 != 0
    }

    /// A second type of kind `kind`, distinct from the one `intern` gives (which stays the one
    /// the kind names): a twin that sema checks differently and replaces with the interned type
    /// before lowering (a read-only array, `Types::readonly_array`). Lowering never sees one. It
    /// may mention anything ([`Self::may_mention`]): what it stands for is not all in its kind.
    pub fn twin(&mut self, kind: TyKind) -> TyId {
        self.push(kind, Mentions::ALL)
    }

    /// [`Self::twin`] of a kind that has all the twin mentions.
    pub fn plain_twin(&mut self, kind: TyKind) -> TyId {
        let mentions = self.mentions_of(&kind);
        self.push(kind, mentions)
    }

    /// The type a `WrapSome` / `UnwrapSome` / `PatKind::Some` of option type `t` holds: `T` of
    /// `T | null` and `T | undefined`, `T | null` of `T | null | undefined` (whose own nothing
    /// is `undefined`; hir_encodings.md "Undefined"). `None` if `t` is not an option.
    pub fn payload(&self, t: TyId) -> Option<TyId> {
        match *self.kind(t) {
            TyKind::Option(p, Nothing::Both) => Some(
                self.get(&TyKind::Option(p, Nothing::Null))
                    .expect("ICE: `T | null | undefined` interned without its `T | null`"),
            ),
            TyKind::Option(p, _) => Some(p),
            _ => None,
        }
    }

    pub fn kind(&self, id: TyId) -> &TyKind {
        &self.kinds[id.0 as usize]
    }

    /// Lookup without inserting.
    pub fn get(&self, kind: &TyKind) -> Option<TyId> {
        self.map.get(kind).copied()
    }

    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }
}
