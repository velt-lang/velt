//! Type interning helpers, classification, substitution of generic parameters and
//! pattern matching of generic signatures against concrete types (type-argument inference).

use crate::array_rest::ArrayRest;
use crate::hir::{FloatTy, IntTy, Nothing, TyId, TyKind, TyTable};
use crate::type_walk::Walked;

#[derive(Clone)]
pub(crate) struct Types {
    pub table: TyTable,
    pub unit: TyId,
    pub never: TyId,
    pub error: TyId,
    pub bool_: TyId,
    pub str_: TyId,
    pub i32: TyId,
    pub i64: TyId,
    pub u64: TyId,
    pub usize: TyId,
    pub f64: TyId,
    /// The type `bigint` was named where velt/math's `BigInt` isn't loaded (std code that doesn't
    /// import it), so it is `never` there (#1088).
    pub bigint_named: bool,
    /// The function types of sites resolved with an inferred error type, and the types made
    /// from them by substitution: shown as written, without it (`throws::fn_types`).
    pub inferred_fns: rustc_hash::FxHashSet<TyId>,
    /// The read-only array of each element type (`readonly T[]`, `ReadonlyArray<T>`): a twin of
    /// `T[]` of the same kind ([`TyTable::twin`]), which sema refuses to write through or to
    /// convert to `T[]`, and which is `T[]` for lowering (#3061).
    pub(crate) readonly_arrays: rustc_hash::FxHashMap<TyId, TyId>,
    /// Each read-only array's element type.
    pub(crate) readonly_elems: rustc_hash::FxHashMap<TyId, TyId>,
    /// The types by position of each tuple with an array rest (`readonly [X, ...T[]]`), another
    /// twin of `U[]` that `readonly_elems` has too (`crate::array_rest`).
    pub(crate) array_rests: rustc_hash::FxHashMap<TyId, ArrayRest>,
    /// The tuple with an array rest of each element type and types by position.
    pub(crate) array_rest_ids: rustc_hash::FxHashMap<(TyId, ArrayRest), TyId>,
    /// The `T | void` of each `T | undefined` written with `void` (#4986): a twin of the same
    /// kind, which takes a `void` value as `undefined`, as TypeScript's `T | void` does, and is
    /// `T | undefined` everywhere else and for lowering.
    pub(crate) void_unions: rustc_hash::FxHashMap<TyId, TyId>,
    /// Each `T | void`'s `T | undefined`.
    pub(crate) void_plains: rustc_hash::FxHashMap<TyId, TyId>,
    /// The `any` of each `x || a` with `x: T` and `a: any`, by `T` (#5458): a twin of `any`,
    /// which remembers the `T` a use that takes no `any` converts it to
    /// (`body::any_fallback`), and is `any` everywhere else and for lowering.
    pub(crate) any_twins: rustc_hash::FxHashMap<TyId, TyId>,
    /// Each such `any`'s `any` and `T`.
    pub(crate) any_fallbacks: rustc_hash::FxHashMap<TyId, (TyId, TyId)>,
}

/// The note on an error about a `never` where `bigint` was named as a `never` ([`Types::bigint`]):
/// the `never` is likely a `bigint` (`bigint[]` is `never[]`).
pub(crate) const BIGINT_NEVER_NOTE: &str =
    "a `bigint` is a `never` where velt/math's `BigInt` isn't loaded (import it from `velt/math`)";

impl Types {
    pub fn new() -> Self {
        let mut table = TyTable::new();
        let unit = table.intern(TyKind::Unit);
        let never = table.intern(TyKind::Never);
        let error = table.intern(TyKind::Error);
        let bool_ = table.intern(TyKind::Bool);
        let str_ = table.intern(TyKind::Str);
        let i32 = table.intern(TyKind::Int(IntTy::I32));
        let i64 = table.intern(TyKind::Int(IntTy::I64));
        let u64 = table.intern(TyKind::Int(IntTy::U64));
        let usize = table.intern(TyKind::Int(IntTy::USize));
        let f64 = table.intern(TyKind::Float(FloatTy::F64));
        Types {
            table,
            unit,
            never,
            error,
            bool_,
            str_,
            i32,
            i64,
            u64,
            usize,
            f64,
            bigint_named: false,
            inferred_fns: Default::default(),
            readonly_arrays: Default::default(),
            readonly_elems: Default::default(),
            array_rests: Default::default(),
            array_rest_ids: Default::default(),
            void_unions: Default::default(),
            void_plains: Default::default(),
            any_twins: Default::default(),
            any_fallbacks: Default::default(),
        }
    }

    /// The type `bigint` where velt/math's `BigInt` isn't loaded: `never` (`Ctx::bigint_type`).
    pub fn bigint(&mut self) -> TyId {
        self.bigint_named = true;
        self.never
    }

    /// The id of type `k`. A function type whose rest parameter is a tuple
    /// (`(...args: [string, number]) => R`, often a type parameter's or `infer`'s value) is the
    /// function type with those parameters (`(a: string, b: number) => R`), as in TypeScript.
    pub fn intern(&mut self, k: TyKind) -> TyId {
        if let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: true,
        } = &k
        {
            if let Some(TyKind::Tuple(ts)) = params.last().map(|t| self.kind(*t)) {
                let mut params = params[..params.len() - 1].to_vec();
                params.extend(ts);
                let (ret, throws) = (*ret, *throws);
                return self.table.intern(TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest: false,
                });
            }
        }
        self.table.intern(k)
    }

    /// `to`, a function type made from `from` by replacing its parts, is shown as written when
    /// `from` is ([`Types::inferred_fns`]).
    pub fn inferred_like(&mut self, from: TyId, to: TyId) -> TyId {
        if from != to && !self.inferred_fns.is_empty() && self.inferred_fns.contains(&from) {
            self.inferred_fns.insert(to);
        }
        to
    }

    pub fn kind(&self, t: TyId) -> &TyKind {
        self.table.kind(t)
    }

    pub fn int_ty(&self, t: TyId) -> Option<IntTy> {
        match self.kind(t) {
            TyKind::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn is_int(&self, t: TyId) -> bool {
        matches!(self.kind(t), TyKind::Int(_))
    }

    /// `f32` or `f64` (`number`): a float arithmetic runs in. The storage floats (`f16`,
    /// `bf16`) are not, so code written for floats rejects them until it handles them
    /// ([`Types::is_storage_float`]) instead of treating their bits as a float.
    pub fn is_float(&self, t: TyId) -> bool {
        matches!(self.kind(t), TyKind::Float(f) if !f.is_storage())
    }

    /// `f16` or `bf16` (#2049).
    pub fn is_storage_float(&self, t: TyId) -> bool {
        matches!(self.kind(t), TyKind::Float(f) if f.is_storage())
    }

    pub fn is_numeric(&self, t: TyId) -> bool {
        self.is_int(t) || self.is_float(t)
    }

    /// `Error` or `Never`: compatible with anything, never the source of a new diagnostic.
    pub fn is_bottom(&self, t: TyId) -> bool {
        t == self.error || t == self.never
    }

    /// `t | null`
    pub fn option(&mut self, t: TyId) -> TyId {
        self.intern(TyKind::Option(t, Nothing::Null))
    }

    /// `t | null`, `t | undefined` or both, per `n`.
    pub fn option_of(&mut self, t: TyId, n: Nothing) -> TyId {
        self.intern(TyKind::Option(t, n))
    }

    /// Which nothings option type `t` allows (`None` if `t` is not an option).
    pub fn nothing_of(&self, t: TyId) -> Option<Nothing> {
        match self.kind(t) {
            TyKind::Option(_, n) => Some(*n),
            _ => None,
        }
    }

    pub fn array(&mut self, t: TyId) -> TyId {
        self.intern(TyKind::Array(t))
    }

    /// `readonly T[]`: the read-only twin of `T[]` (one per `t`).
    pub fn readonly_array(&mut self, t: TyId) -> TyId {
        if let Some(&r) = self.readonly_arrays.get(&t) {
            return r;
        }
        let r = self.table.twin(TyKind::Array(t));
        self.readonly_arrays.insert(t, r);
        self.readonly_elems.insert(r, t);
        r
    }

    /// `to` (rebuilt from `from`'s kind) read-only when `from` is a read-only array, and a
    /// `T | void` when `from` is one: a rebuild interns the kind, which names the plain type.
    pub fn keep_readonly(&mut self, from: TyId, to: TyId) -> TyId {
        if self.is_void_union(from) {
            return self.void_union(to);
        }
        if self.any_fallbacks.contains_key(&from) {
            return from;
        }
        match (self.is_readonly_array(from), self.kind(to)) {
            (true, &TyKind::Array(e)) => self.readonly_array(e),
            _ => to,
        }
    }

    /// `T | void`: the twin of `plain`, a `T | undefined` (one per `plain`); `plain` itself when
    /// it holds no `undefined`.
    pub fn void_union(&mut self, plain: TyId) -> TyId {
        let plain = self.void_plain(plain);
        if !matches!(self.kind(plain), TyKind::Option(_, n) if n.has_undefined()) {
            return plain;
        }
        if let Some(&v) = self.void_unions.get(&plain) {
            return v;
        }
        let k = self.kind(plain).clone();
        let v = self.table.twin(k);
        self.void_unions.insert(plain, v);
        self.void_plains.insert(v, plain);
        v
    }

    /// Is `t` a `T | void` ([`Self::void_union`])?
    pub fn is_void_union(&self, t: TyId) -> bool {
        !self.void_plains.is_empty() && self.void_plains.contains_key(&t)
    }

    /// `T | undefined` for a `T | void`, else `t`.
    pub fn void_plain(&self, t: TyId) -> TyId {
        match self.void_plains.is_empty() {
            true => t,
            false => self.void_plains.get(&t).copied().unwrap_or(t),
        }
    }

    /// `a` and `b` without their `T | void`s ([`Self::void_union`]), when either has one.
    pub fn voids_apart(&mut self, a: TyId, b: TyId) -> Option<(TyId, TyId)> {
        if !self.has_void_unions() {
            return None;
        }
        let (pa, pb) = (self.without_voids(a, 0), self.without_voids(b, 0));
        (pa != a || pb != b).then_some((pa, pb))
    }

    /// `t` with each `T | void` in it its `T | undefined` (read-only arrays kept).
    fn without_voids(&mut self, t: TyId, depth: u32) -> TyId {
        if depth > 64 {
            return t;
        }
        let t = self.void_plain(t);
        if let Some(r) = self.map_array_rest(t, &mut |s, x| s.without_voids(x, depth + 1)) {
            return r;
        }
        if let Some(&e) = self.readonly_elem(t) {
            let e = self.without_voids(e, depth + 1);
            return self.readonly_array(e);
        }
        let k = self.kind(t).clone();
        let k = map_children(&k, &mut |x| self.without_voids(x, depth + 1));
        self.intern(k)
    }

    /// The `any` that remembers `fallback` ([`Self::any_twins`]).
    pub fn any_or(&mut self, any: TyId, fallback: TyId) -> TyId {
        if let Some(&t) = self.any_twins.get(&fallback) {
            return t;
        }
        let k = self.kind(any).clone();
        let t = self.table.twin(k);
        self.any_twins.insert(fallback, t);
        self.any_fallbacks.insert(t, (any, fallback));
        t
    }

    /// Does the program have an `any` that remembers a type (erased before lowering)?
    pub fn has_any_fallbacks(&self) -> bool {
        !self.any_fallbacks.is_empty()
    }

    /// Does either type have an `any` that remembers a type?
    pub fn remember(&mut self, a: TyId, b: TyId) -> bool {
        self.has_any_fallbacks()
            && (self.without_fallbacks(a, false) != a || self.without_fallbacks(b, false) != b)
    }

    /// `t` with each `any` in it that remembers a type that type (`typed`) or a plain `any`.
    pub fn without_fallbacks(&mut self, t: TyId, typed: bool) -> TyId {
        match self.has_any_fallbacks() {
            true => self.without_fallbacks_in(t, typed, 0),
            false => t,
        }
    }

    fn without_fallbacks_in(&mut self, t: TyId, typed: bool, depth: u32) -> TyId {
        if depth > 64 {
            return t;
        }
        if let Some(&(any, fallback)) = self.any_fallbacks.get(&t) {
            return if typed { fallback } else { any };
        }
        if let Some(&e) = self.readonly_elem(t) {
            let e = self.without_fallbacks_in(e, typed, depth + 1);
            return self.readonly_array(e);
        }
        if self.is_void_union(t) {
            let p = self.void_plain(t);
            let p = self.without_fallbacks_in(p, typed, depth + 1);
            return self.void_union(p);
        }
        let k = self.kind(t).clone();
        let nk = map_children(&k, &mut |x| self.without_fallbacks_in(x, typed, depth + 1));
        match nk == k {
            true => t,
            false => self.intern(nk),
        }
    }

    /// Does the program have a `T | void` (erased before lowering)?
    pub fn has_void_unions(&self) -> bool {
        !self.void_plains.is_empty()
    }

    /// Does the program have a read-only array type (erased before lowering)?
    pub fn has_readonly_arrays(&self) -> bool {
        !self.readonly_elems.is_empty()
    }

    /// The element type of `t` if it is a read-only array (no hashing in a program without one:
    /// `Types::map` asks for every node).
    fn readonly_elem(&self, t: TyId) -> Option<&TyId> {
        match self.readonly_elems.is_empty() {
            true => None,
            false => self.readonly_elems.get(&t),
        }
    }

    /// Is `t` a read-only array (`readonly T[]`)?
    pub fn is_readonly_array(&self, t: TyId) -> bool {
        self.readonly_elems.contains_key(&t)
    }

    /// `T[]` for a read-only array `readonly T[]`, else `t`.
    pub fn mutable_twin(&mut self, t: TyId) -> TyId {
        match self.readonly_elems.get(&t) {
            Some(&e) => self.array(e),
            None => t,
        }
    }

    pub fn param(&mut self, n: u32) -> TyId {
        self.intern(TyKind::Param(n))
    }

    /// Payload of `T | null` (or `T | undefined`): what `WrapSome` / `UnwrapSome` hold. For
    /// `T | null | undefined` that is `T | null` (`TyTable::payload`); `core` is `T` itself.
    pub fn opt_payload(&self, t: TyId) -> Option<TyId> {
        self.table.payload(t)
    }

    /// `undefined` alone as a type: an option of `never`, so its one value is the option's
    /// nothing (hir_encodings.md "Undefined").
    pub fn undefined(&mut self) -> TyId {
        let never = self.never;
        self.option_of(never, Nothing::Undefined)
    }

    /// `null` alone as a type (a field that is always `null` in one member of a discriminated
    /// union): an option of `never`, like `undefined` alone.
    pub fn null_alone(&mut self) -> TyId {
        let never = self.never;
        self.option_of(never, Nothing::Null)
    }

    /// `T` of `T | null`, `T | undefined` and `T | null | undefined`.
    pub fn core(&self, t: TyId) -> Option<TyId> {
        match self.kind(t) {
            TyKind::Option(p, _) => Some(*p),
            _ => None,
        }
    }

    /// `Promise<t>` that never rejects.
    pub fn promise(&mut self, t: TyId) -> TyId {
        let never = self.never;
        self.intern(TyKind::Promise(t, never))
    }

    /// `Promise<t, e>`: resolves to `t` or rejects with `e`.
    pub fn promise_rejecting(&mut self, t: TyId, e: TyId) -> TyId {
        self.intern(TyKind::Promise(t, e))
    }

    /// `T` of `Promise<T, E>`.
    pub fn promise_payload(&self, t: TyId) -> Option<TyId> {
        match self.kind(t) {
            TyKind::Promise(p, _) => Some(*p),
            _ => None,
        }
    }

    /// `E` of `Promise<T, E>` (`never` when it cannot reject).
    pub fn promise_error(&self, t: TyId) -> Option<TyId> {
        match self.kind(t) {
            TyKind::Promise(_, e) => Some(*e),
            _ => None,
        }
    }

    /// A non-throwing function type.
    pub fn fn_ptr(&mut self, params: Vec<TyId>, ret: TyId) -> TyId {
        let throws = self.never;
        self.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: false,
        })
    }

    /// What an async function with declared return type `t` returns from its body.
    pub fn async_result(&self, t: TyId) -> TyId {
        self.promise_payload(t).unwrap_or(t)
    }

    pub fn array_elem(&self, t: TyId) -> Option<TyId> {
        match self.kind(t) {
            TyKind::Array(e) => Some(*e),
            _ => None,
        }
    }

    /// Does `t` mention `Error` anywhere (an unknown / failed part)?
    pub fn has_error(&self, t: TyId) -> bool {
        let mut found = false;
        self.visit(t, &mut |k| found |= matches!(k, TyKind::Error));
        found
    }

    /// Is a type argument among `args` nested more than [`MAX_ARG_DEPTH`] deep? A generic type
    /// that refers to itself at a growing type argument (`L<T>` holding an `L<T[]>`, which
    /// `crate::expansive_types` reports) gets there in a walk that substitutes field types,
    /// which then asks whether it is one before it stops (a deep type that is not one is
    /// walked to its end). Cheap: it looks no deeper than the limit.
    pub(crate) fn args_too_deep(&self, args: &[TyId]) -> bool {
        fn deeper(ty: &Types, t: TyId, budget: u32) -> bool {
            budget == 0
                || children(ty.kind(t))
                    .into_iter()
                    .any(|c| deeper(ty, c, budget - 1))
        }
        args.iter().any(|a| deeper(self, *a, MAX_ARG_DEPTH))
    }

    /// Replace `Param(i)` by `args[i]` (params beyond `args` are kept).
    pub fn subst(&mut self, t: TyId, args: &[TyId]) -> TyId {
        if args.is_empty() {
            return t;
        }
        self.map(t, &mut |k| match k {
            TyKind::Param(i) => args.get(*i as usize).copied(),
            _ => None,
        })
    }

    /// Like [`Types::subst`] with partially known args; unknown ones become `Error`
    /// ("no constraint" when used as an expected type).
    pub fn subst_known(&mut self, t: TyId, slots: &[Option<TyId>]) -> TyId {
        let error = self.error;
        self.map(t, &mut |k| match k {
            TyKind::Param(i) => slots.get(*i as usize).map(|s| s.unwrap_or(error)),
            _ => None,
        })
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

    /// Rebuild `t` bottom-up; `f` may replace a node (returning `Some`), the same for each
    /// mention of a type: it isn't asked for every one.
    pub fn map(&mut self, t: TyId, f: &mut dyn FnMut(&TyKind) -> Option<TyId>) -> TyId {
        self.map_in(t, f, &mut Walked::default())
    }

    fn map_in(
        &mut self,
        t: TyId,
        f: &mut dyn FnMut(&TyKind) -> Option<TyId>,
        walked: &mut Walked<TyId>,
    ) -> TyId {
        if let Some(r) = walked.known(t) {
            return r;
        }
        let r = self.map_of(t, f, walked);
        walked.done(t, r);
        r
    }

    fn map_of(
        &mut self,
        t: TyId,
        f: &mut dyn FnMut(&TyKind) -> Option<TyId>,
        walked: &mut Walked<TyId>,
    ) -> TyId {
        let k = self.kind(t).clone();
        if let Some(r) = f(&k) {
            return r;
        }
        // A read-only array stays one (its kind is `T[]`'s), and a `T | void` one.
        if let Some(r) = self.map_array_rest(t, &mut |s, x| s.map_in(x, f, walked)) {
            return r;
        }
        if let Some(&e) = self.readonly_elem(t) {
            let e = self.map_in(e, f, walked);
            return self.readonly_array(e);
        }
        if self.is_void_union(t) {
            let p = self.void_plain(t);
            let p = self.map_in(p, f, walked);
            return self.void_union(p);
        }
        if let Some(&(any, fallback)) = self.any_fallbacks.get(&t) {
            let fallback = self.map_in(fallback, f, walked);
            return self.any_or(any, fallback);
        }
        let mut m = |s: &mut Self, x: TyId| s.map_in(x, f, walked);
        let nk = match k {
            TyKind::Adt(d, args) => TyKind::Adt(d, args.iter().map(|a| m(self, *a)).collect()),
            TyKind::Dyn(d, args) => TyKind::Dyn(d, args.iter().map(|a| m(self, *a)).collect()),
            TyKind::Op(o, args) => TyKind::Op(o, args.iter().map(|a| m(self, *a)).collect()),
            TyKind::Array(e) => TyKind::Array(m(self, e)),
            TyKind::Map(a, b) => TyKind::Map(m(self, a), m(self, b)),
            TyKind::Tuple(ts) => TyKind::Tuple(ts.iter().map(|a| m(self, *a)).collect()),
            TyKind::Option(e, n) => TyKind::Option(m(self, e), n),
            TyKind::Result(a, b) => TyKind::Result(m(self, a), m(self, b)),
            TyKind::Promise(v, e) => TyKind::Promise(m(self, v), m(self, e)),
            TyKind::Shared(e) => TyKind::Shared(m(self, e)),
            TyKind::Ptr(e) => TyKind::Ptr(m(self, e)),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => TyKind::FnPtr {
                params: params.iter().map(|a| m(self, *a)).collect(),
                ret: m(self, ret),
                throws: m(self, throws),
                rest,
            },
            other => return self.intern(other),
        };
        let out = self.intern(nk);
        self.inferred_like(t, out)
    }

    /// Resolve a primitive type name (`i64`, `number`, `string`, ...).
    pub fn primitive(&mut self, name: &str) -> Option<TyId> {
        let k = match name {
            "i8" => TyKind::Int(IntTy::I8),
            "i16" => TyKind::Int(IntTy::I16),
            "i32" => TyKind::Int(IntTy::I32),
            "i64" => TyKind::Int(IntTy::I64),
            "isize" => TyKind::Int(IntTy::ISize),
            "u8" => TyKind::Int(IntTy::U8),
            "u16" => TyKind::Int(IntTy::U16),
            "u32" => TyKind::Int(IntTy::U32),
            "u64" => TyKind::Int(IntTy::U64),
            "usize" => TyKind::Int(IntTy::USize),
            "f32" => TyKind::Float(FloatTy::F32),
            "f16" => TyKind::Float(FloatTy::F16),
            "bf16" => TyKind::Float(FloatTy::BF16),
            "f64" | "number" => TyKind::Float(FloatTy::F64),
            // `boolean` is TypeScript's name, so code can be shared with `tsc` (#353).
            "bool" | "boolean" => TyKind::Bool,
            "string" => TyKind::Str,
            "symbol" | "unique symbol" => TyKind::Symbol,
            "void" => TyKind::Unit,
            "never" => TyKind::Never,
            _ => TyKind::Simd(crate::hir::SimdTy::named(name)?),
        };
        Some(self.intern(k))
    }
}

/// Is `name` one of the built-in type names TypeScript does not have (`i8`..`u64`, `isize`,
/// `usize`, `f32`, `f64`, `bool`)? A declaration of the program may use it (#1074).
pub(crate) fn velt_only_type_name(name: &str) -> bool {
    matches!(
        name,
        "i8" | "i16"
            | "i32"
            | "i64"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "usize"
            | "f16"
            | "bf16"
            | "f32"
            | "f64"
            | "bool"
    )
}

/// How deep type arguments may nest before [`Types::args_too_deep`] calls them grown without end.
pub(crate) const MAX_ARG_DEPTH: u32 = 64;

/// The types of the values a value of kind `k` holds: [`children`], except that a C pointer
/// (`Ptr<T>`, #3094) holds none. Its pointee is C memory, not a Velt value, so walks over what a
/// value contains (printing, cloning, locks, liveness) stop at it; walks over what a type
/// mentions (parameters, substitution, inference) use [`children`].
pub(crate) fn contents(k: &TyKind) -> Vec<TyId> {
    match k {
        TyKind::Ptr(_) => vec![],
        k => children(k),
    }
}

/// Direct component types of a type.
pub(crate) fn children(k: &TyKind) -> Vec<TyId> {
    match k {
        TyKind::Adt(_, a) | TyKind::Dyn(_, a) | TyKind::Tuple(a) | TyKind::Op(_, a) => a.clone(),
        TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => vec![*e],
        TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => vec![*a, *b],
        TyKind::FnPtr {
            params,
            ret,
            throws,
            ..
        } => {
            let mut v = params.clone();
            v.push(*ret);
            v.push(*throws);
            v
        }
        _ => vec![],
    }
}

/// `k` with each direct component type mapped by `f` (in [`children`]'s order).
pub(crate) fn map_children(k: &TyKind, f: &mut dyn FnMut(TyId) -> TyId) -> TyKind {
    fn m(ts: &[TyId], f: &mut dyn FnMut(TyId) -> TyId) -> Vec<TyId> {
        ts.iter().map(|t| f(*t)).collect()
    }
    match k {
        TyKind::Adt(d, a) => TyKind::Adt(*d, m(a, f)),
        TyKind::Dyn(d, a) => TyKind::Dyn(*d, m(a, f)),
        TyKind::Tuple(a) => TyKind::Tuple(m(a, f)),
        TyKind::Op(o, a) => TyKind::Op(*o, m(a, f)),
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } => {
            let params = m(params, f);
            TyKind::FnPtr {
                params,
                ret: f(*ret),
                throws: f(*throws),
                rest: *rest,
            }
        }
        TyKind::Array(e) => TyKind::Array(f(*e)),
        TyKind::Option(e, n) => TyKind::Option(f(*e), *n),
        TyKind::Shared(e) => TyKind::Shared(f(*e)),
        TyKind::Ptr(e) => TyKind::Ptr(f(*e)),
        TyKind::Map(a, b) => TyKind::Map(f(*a), f(*b)),
        TyKind::Result(a, b) => TyKind::Result(f(*a), f(*b)),
        TyKind::Promise(a, b) => TyKind::Promise(f(*a), f(*b)),
        k => k.clone(),
    }
}

/// The generic parameters `t` mentions, in order of first occurrence (appended to `out`).
pub(crate) fn collect_params(ty: &Types, t: TyId, out: &mut Vec<u32>) {
    collect_params_in(ty, t, out, &mut Walked::default());
}

fn collect_params_in(ty: &Types, t: TyId, out: &mut Vec<u32>, walked: &mut Walked<()>) {
    if let TyKind::Param(i) = ty.kind(t) {
        if !out.contains(i) {
            out.push(*i);
        }
        return;
    }
    if walked.known(t).is_some() {
        return;
    }
    for c in children(ty.kind(t)) {
        collect_params_in(ty, c, out, walked);
    }
    walked.done(t, ());
}

pub(crate) fn int_name(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 => "i8",
        IntTy::I16 => "i16",
        IntTy::I32 => "i32",
        IntTy::I64 => "i64",
        IntTy::ISize => "isize",
        IntTy::U8 => "u8",
        IntTy::U16 => "u16",
        IntTy::U32 => "u32",
        IntTy::U64 => "u64",
        IntTy::USize => "usize",
    }
}

/// Largest literal magnitude allowed for `i` (`negated`: the literal is the operand of unary `-`).
pub(crate) fn int_max(i: IntTy, negated: bool) -> u128 {
    let bits = i.bits();
    if i.is_signed() {
        let m = (1u128 << (bits - 1)) - 1;
        if negated {
            m + 1
        } else {
            m
        }
    } else {
        (1u128 << bits) - 1
    }
}

pub(crate) fn int_range(i: IntTy) -> String {
    let bits = i.bits();
    if i.is_signed() {
        let m = 1i128 << (bits - 1);
        format!("{}..={}", -m, m - 1)
    } else {
        format!("0..={}", (1u128 << bits) - 1)
    }
}

/// A property name in a displayed object type, as TypeScript writes it: bare when it is an
/// identifier, otherwise quoted (`{ "content-type": string }`).
pub(crate) fn display_key(name: &str) -> String {
    let mut chars = name.chars();
    let ident = chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$');
    if ident {
        name.to_string()
    } else {
        format!("{name:?}")
    }
}
