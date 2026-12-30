//! The interned type table of the HIR (part of the hir.rs contract).

use super::numbers::Numbers;
use super::{Nothing, TyId, TyKind};

#[derive(Clone, Debug, Default)]
pub struct TyTable {
    kinds: Vec<TyKind>,
    /// Per type, what it may mention ([`Mentions`]).
    mentions: Vec<Mentions>,
    map: rustc_hash::FxHashMap<TyKind, TyId>,
    /// The error every function type and promise type is given, whatever is written (the switch `types` of
    /// `throws::common`).
    pub one_error: Option<TyId>,
    /// Lowering's copy: a function type says there whether its values throw, which is known by
    /// then, and a promise type is given its error where lowering makes it canonical, but for one
    /// of the executor's own.
    lowering: bool,
    /// With `one_error`: the iterator and generator types, whose second argument is an error type.
    pub iterators: Vec<super::DefId>,
    /// In a program that has the numbers of a version before: what only that one had.
    pub left: LeftOver,
}

/// The types and definitions that stand in a program for their numbers alone: the version it was numbered after had
/// them, and nothing of the program names them (`Program::number`). What lowering is told of a type by its name
/// says nothing of these.
#[derive(Clone, Debug, Default)]
pub struct LeftOver {
    types: rustc_hash::FxHashSet<TyId>,
    defs: rustc_hash::FxHashSet<super::DefId>,
}

impl LeftOver {
    pub fn has_type(&self, t: TyId) -> bool {
        self.types.contains(&t)
    }

    pub fn has_def(&self, d: super::DefId) -> bool {
        self.defs.contains(&d)
    }

    /// Keeps what is left over in `next`, a later version of the program, too.
    pub fn stays_in(&mut self, next: &LeftOver) {
        self.types.retain(|t| next.has_type(*t));
        self.defs.retain(|d| next.has_def(*d));
    }

    /// What of `types` types and `defs` definitions `to` gives no number.
    fn of(to: &super::NewNumbers, (defs, types): (usize, usize)) -> LeftOver {
        let mut left = LeftOver {
            types: (0..types as u32).map(TyId).collect(),
            defs: (0..defs as u32).map(super::DefId).collect(),
        };
        to.types.iter().for_each(|t| _ = left.types.remove(t));
        to.defs.iter().for_each(|d| _ = left.defs.remove(d));
        left
    }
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
    const ALL: Mentions = Mentions(15);

    fn and(self, o: Mentions) -> Mentions {
        Mentions(self.0 | o.0)
    }
}

impl TyTable {
    /// Are they the same types, each with the same number?
    pub fn same(&self, other: &TyTable) -> bool {
        self.kinds == other.kinds
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, mut kind: TyKind) -> TyId {
        self.one_error_of(&mut kind);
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
            // (Lowering makes one again that the program itself names no more.)
            if !self.left.types.is_empty() {
                self.left.types.remove(&id);
            }
            return id;
        }
        let mentions = self.mentions_of(&kind);
        let id = self.push(kind.clone(), mentions);
        self.map.insert(kind, id);
        id
    }

    /// A copy for lowering, in which function and promise types keep the error type they are made
    /// with.
    pub fn for_lowering(&self) -> TyTable {
        TyTable {
            lowering: true,
            ..self.clone()
        }
    }

    /// The type arguments of `d<args>` a message shows: not the one error type of an iterator's or
    /// a generator's, which no program writes.
    pub(crate) fn written_args<'a>(&self, d: super::DefId, args: &'a [TyId]) -> &'a [TyId] {
        let bare = args.len() > 1
            && self.one_error == Some(args[1])
            && self.iterators.contains(&d)
            && (args[2..].iter()).all(|t| matches!(self.kinds[t.0 as usize], TyKind::Never));
        if bare {
            &args[..1]
        } else {
            args
        }
    }

    /// The type arguments of `d<args>` but the one error type of an iterator's or a generator's.
    pub(crate) fn args_but_errors(&self, d: super::DefId, args: Vec<TyId>) -> Vec<TyId> {
        let errors = |i: usize, t: TyId| i == 1 && self.one_error == Some(t);
        let iterator = self.iterators.contains(&d);
        (args.into_iter().enumerate())
            .filter(|&(i, t)| !(iterator && errors(i, t)))
            .map(|(_, t)| t)
            .collect()
    }

    /// Gives `kind` the one error type where it has one (`one_error`).
    fn one_error_of(&self, kind: &mut TyKind) {
        let Some(e) = self.one_error else {
            return;
        };
        match kind {
            TyKind::FnPtr { .. } | TyKind::Promise(..) if self.lowering => {}
            TyKind::FnPtr { throws, .. } | TyKind::Promise(_, throws) => {
                if !matches!(self.kinds[throws.0 as usize], TyKind::Error) {
                    *throws = e;
                }
            }
            TyKind::Dyn(d, args) | TyKind::Adt(d, args)
                if args.len() > 1
                    && self.iterators.contains(d)
                    && !matches!(self.kinds[args[1].0 as usize], TyKind::Error) =>
            {
                args[1] = e;
            }
            _ => {}
        }
    }

    fn push(&mut self, kind: TyKind, mentions: Mentions) -> TyId {
        let id = TyId(self.kinds.len() as u32);
        self.kinds.push(kind);
        self.mentions.push(mentions);
        id
    }

    /// Gives each type the number `to` says, of the as many as `len` says there are then, after the definitions. One
    /// that nothing gets keeps what `before` has there.
    pub(super) fn number(&mut self, to: &super::NewNumbers, len: (usize, usize), before: &TyTable) {
        self.left = LeftOver::of(to, len);
        let len = len.1;
        let mut kinds = before.kinds.clone();
        let mut mentions = before.mentions.clone();
        kinds.resize(len, TyKind::Unit);
        mentions.resize(len, Mentions::default());
        let was = std::mem::take(&mut self.kinds)
            .into_iter()
            .zip(&self.mentions);
        for ((mut kind, m), at) in was.zip(&to.types) {
            kind.number(to);
            kinds[at.0 as usize] = kind;
            mentions[at.0 as usize] = *m;
        }
        (self.kinds, self.mentions) = (kinds, mentions);
        self.map.number(to);
        for (kind, t) in &before.map {
            self.map.entry(kind.clone()).or_insert(*t);
        }
        self.one_error.number(to);
        self.iterators.number(to);
    }

    /// Adds the types `other` has after those of this table, which are its first.
    pub fn add_after(&mut self, other: &TyTable) {
        for i in self.kinds.len()..other.kinds.len() {
            let (kind, mentions) = (other.kinds[i].clone(), other.mentions[i]);
            let t = self.push(kind.clone(), mentions);
            if other.map.get(&kind) == Some(&t) {
                self.map.entry(kind).or_insert(t);
            }
        }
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

    /// The array whose dynamic table has Buffer's tag and methods. A Uint8Array is a class.
    pub fn is_byte_array(&self, t: TyId) -> bool {
        matches!(self.kind(t), TyKind::Array(e) if matches!(self.kind(*e), TyKind::Int(super::IntTy::U8)))
    }

    /// Lookup without inserting: none where it is left over alone.
    pub fn get(&self, kind: &TyKind) -> Option<TyId> {
        (self.map.get(kind).copied()).filter(|t| !self.left.has_type(*t))
    }

    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }
}
