//! Function wrappers keep the identity of the function they wrap (#2688, `hir::Program::
//! fn_wrappers`, hir_encodings.md "Function wrappers"). Sema makes a closure around a function
//! value to fit another function type (`{ const f = value; (p…) => f(p…) }`, or `(p…) =>
//! named(p…)`), a new value at each conversion. In JavaScript the converted function is the same
//! object, so `===`, `Object.is` and `Set` / `Map` keys look through the wrapper at the function
//! it stands for, through every wrapper in a chain.
//!
//! In a program that compares function values or writes properties of functions through `any`
//! (`Boxing::fn_identity`) and makes a wrapper
//! (`Boxing::fn_wrappers`), a wrapper's value has the low bit of its environment pointer set
//! (environments are aligned to 8), and its environment is
//! `{ drop, clone, transfer, kind, the wrapped value, … }`. The wrapped value is the wrapper's
//! one capture, or the named function's value (`KIND_FN`), or the `any` a dynamic value
//! converted to a function type holds (`KIND_ANY`), whose table says `FN_VALUE_ID` in its class
//! id word when it holds a function value.
//!
//! An `any` may hold a function with properties (`Object.assign(fn, { … })`), an object to lowering.
//! A wrapper of that `any` is a function without them, so where the wrapper is held as an `any`
//! again, that is the `any` it wraps ([`FnLower::fn_to_any`], #5477): `"stamp" in f`, `f === held`
//! and a read of `stamp` see the one function, as in JavaScript.
//!
//! What reads an environment through a function value takes the bit off first
//! ([`FnLower::closure_env`]): the drop, clone, share, transfer and many-threads glue of
//! function values, which put it back on the copy they make, and a wrapper's own code
//! (abi.rs). `===` of two values neither of which has the bit compares their words as before;
//! one with it follows the wrapped values to the function they lead to ([`FnLower::fn_root`]),
//! and so does the hash of a key. Two `any`s of two function types compare the functions they
//! lead to (any_eq.rs). Other programs are unchanged.

use velt_sema::hir::{DefId, FnWrapped, PassMode, TyId, TyKind};

use super::super::operand::proj;
use super::super::{cfunc, cint, Cx, FnLower, ThunkKind, Work};
use crate::vir::{
    AggId, BinOp, Callee, Const, Function, Inline, Local, Operand, Place, Proj, Rvalue, StaticData,
    StaticId, Terminator, Ty,
};

/// The field of a wrapper's environment saying what the wrapped value is (`KIND_*`).
pub(super) const KIND: u32 = 3;
/// The field of a wrapper's environment holding the value it wraps.
pub(super) const WRAPPED: u32 = 4;
/// The wrapped value is a function value.
const KIND_FN: i128 = 0;
/// The wrapped value is an `any`.
const KIND_ANY: i128 = 1;
/// The wrapped value is a rest function the wrapper calls with no arguments
/// (`hir::FnWrapped::Rest`): followed as `KIND_FN` is.
pub(super) const KIND_REST: i128 = 2;
/// Not a wrapper: an arrow (or a method value's closure) hidden into a type listing fewer
/// parameters than it takes (`hir::FnWrapped::Hidden`, #4681). Its environment holds the code of
/// its rest entry where a wrapper's holds the wrapped value (`{ entry code, 0 }`), and its
/// captures after that; the entry runs on that environment (rest_unwrap.rs). A root for `===`.
pub(super) const KIND_HIDDEN: i128 = 3;
/// A wrapper (`KIND_FN`, followed as it is) of a function taking parameters the wrapper's type
/// doesn't list (`hir::FnWrapped::HiddenLocal`, `HiddenFn`, #4681), whose environment holds the
/// code of its rest entry after the wrapped value (`{ entry code, 0 }`, `ENTRY`).
pub(super) const KIND_HIDDEN_WRAP: i128 = 4;
/// A wrapper of an `any` (`KIND_ANY`, followed as it is) with a rest entry (velt_sema
/// `hidden_entry.rs` `dynamic_entry`), held as `KIND_HIDDEN_WRAP`'s is. The last kind: from
/// `KIND_REST` on, `IsRestWrapper` is true, and from `KIND_HIDDEN_WRAP` on, `ENTRY` is there.
const KIND_HIDDEN_ANY: i128 = 5;
/// The field of a hidden wrapper's environment holding its rest entry's code (`KIND_HIDDEN_WRAP`,
/// `KIND_HIDDEN_ANY`).
pub(super) const ENTRY: u32 = 5;

/// The class id word of the `any` table of a function type in a program whose wrappers keep the
/// identity: its values are `{ code, env }`.
pub(in crate::lower) const FN_VALUE_ID: u64 = u64::MAX - 3;

// The reserved class id words are distinct.
const _: () = assert!(
    FN_VALUE_ID != super::super::adapters::ASK_INNER
        && FN_VALUE_ID != super::super::class_test::ASK_OBJECT
        && FN_VALUE_ID != super::super::any_set_site::ARRAY_ID
);

/// What a wrapper's environment holds after its header.
#[derive(Clone, Debug)]
pub(in crate::lower) enum Wrapper {
    /// Its one capture, the function value it calls.
    Captured,
    /// Its one capture, the `any` it calls.
    CapturedAny,
    /// Its one capture, the rest function it calls with no arguments (`KIND_REST`).
    Rest,
    /// The value of the module-level function it calls by name (not a capture).
    Named(DefId, Vec<TyId>),
    /// Not a wrapper: a hidden arrow or method value whose rest entry is `.0` (`KIND_HIDDEN`).
    Hidden(DefId),
}

impl Cx<'_> {
    /// Closure `def` as a wrapper whose environment can lead to the function it wraps: one that
    /// captures that function value (or an `any`) by move, or calls a named function and
    /// captures nothing.
    pub(in crate::lower) fn fn_wrapper(&self, def: DefId) -> Option<Wrapper> {
        let w = self.hir.fn_wrappers().get(&def)?;
        let f = self.fn_def(def);
        if f.is_async || f.is_generator {
            return None;
        }
        match w {
            // The wrapper's one capture is the local sema recorded, by construction; its number
            // is not compared: for a wrapper made in a closure's body (`() => h(g)`), the
            // capture's number differs from the one recorded (#2687's `std/events_identity`).
            FnWrapped::Local(_) | FnWrapped::Rest(_) | FnWrapped::HiddenLocal(..) => {
                let [c] = f.captures.as_slice() else {
                    return None;
                };
                let local = &f.body.locals[c.inner.0 as usize];
                if c.mode != PassMode::Owned || local.boxed {
                    return None;
                }
                let rest = matches!(w, FnWrapped::Rest(_));
                match self.kind(local.ty) {
                    TyKind::FnPtr { .. } if rest => Some(Wrapper::Rest),
                    TyKind::FnPtr { .. } | TyKind::Closure(_) => Some(Wrapper::Captured),
                    _ if self.is_dynamic(local.ty) && !rest => Some(Wrapper::CapturedAny),
                    _ => None,
                }
            }
            FnWrapped::Fn(d, targs) | FnWrapped::HiddenFn(d, targs, _) => f
                .captures
                .is_empty()
                .then(|| Wrapper::Named(*d, targs.clone())),
            FnWrapped::Hidden(e) => {
                self.same_entry_captures(def, *e);
                Some(Wrapper::Hidden(*e))
            }
            FnWrapped::Entry(_) => None,
        }
    }

    /// The rest entry of wrapper `def` of a function taking parameters its type doesn't list
    /// (`KIND_HIDDEN_WRAP`), in a program that tests for rest wrappers.
    pub(in crate::lower) fn wrapper_entry(&self, def: DefId) -> Option<DefId> {
        let e = match self.hir.fn_wrappers().get(&def)? {
            FnWrapped::HiddenLocal(_, e) | FnWrapped::HiddenFn(_, _, e) => *e,
            _ => return None,
        };
        if !self.boxing.rest_wrappers.get() || self.fn_wrapper(def).is_none() {
            return None;
        }
        self.same_entry_captures(def, e);
        Some(e)
    }

    /// The rest entry `e` of closure `def` runs on its environment: it captures alike (sema
    /// `hidden_entry.rs`, ownership's `sync_hidden_entries`).
    fn same_entry_captures(&self, def: DefId, e: DefId) {
        let caps = |f: &velt_sema::hir::FnDef| -> Vec<(PassMode, TyId, bool)> {
            (f.captures.iter())
                .map(|c| {
                    let l = &f.body.locals[c.inner.0 as usize];
                    (c.mode, l.ty, l.boxed)
                })
                .collect()
        };
        if caps(self.fn_def(def)) != caps(self.fn_def(e)) {
            super::super::ice("a rest entry captures otherwise than its closure");
        }
    }

    /// [`Cx::fn_wrapper`] in a program whose wrappers keep the identity (module docs), or a rest
    /// wrapper, a hidden arrow or a wrapper with a rest entry in one that tests for them
    /// (`Boxing::rest_wrappers`; a hidden arrow in no other).
    pub(in crate::lower) fn marked_wrapper(&self, def: DefId) -> Option<Wrapper> {
        let rest = self.boxing.rest_wrappers.get();
        let w = self.fn_wrapper(def)?;
        let marked = match (self.boxing.fn_wrappers.get(), rest) {
            (true, _) => rest || !matches!(w, Wrapper::Hidden(_)),
            (false, true) => {
                matches!(w, Wrapper::Rest | Wrapper::Hidden(_)) || self.wrapper_entry(def).is_some()
            }
            (false, false) => false,
        };
        marked.then_some(w)
    }

    /// [`Cx::marked_wrapper`] whose environment layout closure `def` has: a hidden arrow's rest
    /// entry runs on that arrow's environment.
    fn layout_wrapper(&self, def: DefId) -> Option<Wrapper> {
        match self.hir.fn_wrappers().get(&def) {
            Some(FnWrapped::Entry(h)) => self.marked_wrapper(*h),
            _ => self.marked_wrapper(def),
        }
    }

    /// May a function value of type `ty` stand for an `any` that holds a function with properties
    /// (module docs)?
    pub(in crate::lower) fn unwraps_to_any(&self, ty: TyId) -> bool {
        self.boxing.callable_anys.get()
            && self.boxing.fn_wrappers.get()
            && matches!(self.kind(ty), TyKind::FnPtr { .. })
    }

    /// Do some function values carry the wrapper bit (`marked_wrapper`)?
    pub(in crate::lower) fn tags_envs(&self) -> bool {
        self.boxing.fn_wrappers.get() || self.boxing.rest_wrappers.get()
    }

    /// The header fields of closure `def`'s environment in front of its captures: drop, clone
    /// and transfer entries, and a marked wrapper's kind.
    pub(in crate::lower) fn env_header(&self, def: DefId) -> u32 {
        match self.layout_wrapper(def) {
            Some(Wrapper::Hidden(_)) => WRAPPED + 1,
            Some(_) => WRAPPED,
            None => super::ENV_HEADER,
        }
    }

    /// The fields closure `def`'s environment has in front of its captures (layout.rs), and
    /// the ones after them.
    pub(in crate::lower) fn wrapper_env_fields(&mut self, def: DefId) -> (Vec<Ty>, Vec<Ty>) {
        let mut header = vec![Ty::Ptr; WRAPPED.min(self.env_header(def)) as usize];
        let ca = Ty::Agg(self.closure_agg());
        let mut after = match self.layout_wrapper(def) {
            Some(Wrapper::Named(..)) => vec![ca],
            Some(Wrapper::Hidden(_)) => {
                header.push(ca);
                vec![]
            }
            _ => vec![],
        };
        // A hidden wrapper's entry, after its one capture or named function's value.
        let of = match self.hir.fn_wrappers().get(&def) {
            Some(FnWrapped::Entry(w)) => *w,
            _ => def,
        };
        if self.wrapper_entry(of).is_some() {
            after.push(ca);
        }
        (header, after)
    }

    /// The layout of a hidden wrapper's environment (`KIND_HIDDEN_WRAP`): the header, the wrapped
    /// value and the entry.
    pub(in crate::lower) fn hidden_wrapper_env_agg(&mut self) -> AggId {
        crate::lower::record::answer("hidden_wrapper_env", (), || {
            self.find_hidden_wrapper_env_agg()
        })
    }

    fn find_hidden_wrapper_env_agg(&mut self) -> AggId {
        if let Some(a) = self.lay.fn_hidden_wrapper_env {
            return a;
        }
        let ca = Ty::Agg(self.closure_agg());
        let fields = [Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::Ptr, ca, ca];
        let a = self.new_agg("fn hidden wrapper env".into(), &fields);
        self.lay.fn_hidden_wrapper_env = Some(a);
        a
    }

    /// The layout every wrapper's environment starts with: the header and the wrapped value (a
    /// function value or an `any`, two words either way).
    pub(in crate::lower) fn wrapper_env_agg(&mut self) -> AggId {
        crate::lower::record::answer("wrapper_env", (), || self.find_wrapper_env_agg())
    }

    fn find_wrapper_env_agg(&mut self) -> AggId {
        if let Some(a) = self.lay.fn_wrapper_env {
            return a;
        }
        let ca = Ty::Agg(self.closure_agg());
        let fields = [Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::Ptr, ca];
        let a = self.new_agg("fn wrapper env".into(), &fields);
        self.lay.fn_wrapper_env = Some(a);
        a
    }

    /// The class id word of the `any` table of `ty`, when it is a function type (`FN_VALUE_ID`):
    /// in a program with wrappers, or with record views, whose table keys a function value by
    /// its identity and any other object by its address (record_view.rs `record_view_key`).
    pub(in crate::lower) fn fn_value_id(&self, ty: TyId) -> Option<u64> {
        let f = matches!(self.kind(ty), TyKind::FnPtr { .. } | TyKind::Closure(_));
        let marked = self.boxing.fn_wrappers.get() || !self.boxing.record_views.is_empty();
        (marked && f).then_some(FN_VALUE_ID)
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The env parameter `env` of closure `def`'s code, the wrapper bit taken off when `def` is
    /// a marked wrapper, or the rest entry of one (its values have it).
    pub(in crate::lower) fn wrapper_own_env(&mut self, def: DefId, env: Local) -> Local {
        if self.cx.layout_wrapper(def).is_none() {
            return env;
        }
        let bare = self.untag_env(Operand::Copy(Place::local(env)));
        let l = self.new_local(Ty::Ptr, Some("env".into()));
        self.assign(Place::local(l), Rvalue::Use(bare));
        l
    }

    /// Record that closure `def` is made, when it is a wrapper (`Boxing::fn_wrappers`).
    pub(in crate::lower) fn note_wrapper_made(&mut self, def: DefId) {
        match self.cx.fn_wrapper(def) {
            Some(Wrapper::Rest) => {
                self.cx.note_fn_wrapper();
                self.cx.note_rest_wrapper();
            }
            Some(Wrapper::Hidden(_)) => self.cx.note_rest_wrapper(),
            Some(_) => {
                self.cx.note_fn_wrapper();
                if matches!(
                    self.cx.hir.fn_wrappers().get(&def),
                    Some(FnWrapped::HiddenLocal(..) | FnWrapped::HiddenFn(..))
                ) {
                    self.cx.note_rest_wrapper();
                }
            }
            None => {}
        }
    }

    /// The header field a marked wrapper `def` adds to its environment at `base`, its kind, and
    /// a named function's value.
    pub(in crate::lower) fn fill_wrapper_header(&mut self, def: DefId, base: &Place) {
        let Some(w) = self.cx.marked_wrapper(def) else {
            return;
        };
        let entry = self.cx.wrapper_entry(def);
        let kind = match w {
            Wrapper::CapturedAny if entry.is_some() => KIND_HIDDEN_ANY,
            Wrapper::CapturedAny => KIND_ANY,
            Wrapper::Rest => KIND_REST,
            Wrapper::Hidden(_) => KIND_HIDDEN,
            _ if entry.is_some() => KIND_HIDDEN_WRAP,
            _ => KIND_FN,
        };
        self.assign(
            proj(base, Proj::Field(KIND)),
            Rvalue::Use(cint(kind, Ty::Ptr)),
        );
        let ca = self.cx.closure_agg();
        if let Some(e) = entry {
            let v = Rvalue::Aggregate(ca, vec![self.entry_code(e), cint(0, Ty::Ptr)]);
            self.assign(proj(base, Proj::Field(ENTRY)), v);
        }
        let code = match w {
            Wrapper::Named(d, targs) => {
                let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
                cfunc(self.cx.func(Work::Thunk(ThunkKind::Env(None), d, targs)))
            }
            Wrapper::Hidden(e) => self.entry_code(e),
            _ => return,
        };
        let v = Rvalue::Aggregate(ca, vec![code, cint(0, Ty::Ptr)]);
        self.assign(proj(base, Proj::Field(WRAPPED)), v);
    }

    /// The environment of the function `def<targs>` made a value of a type whose other functions
    /// throw, with code of its own for that type (`ThunkKind::Env`): a marked wrapper's of the
    /// function's plain value (`KIND_FN`), which the values of every type lead to. Static data
    /// without a drop, a clone or a transfer entry: nothing counts or copies it.
    pub(in crate::lower) fn adapted_env(&mut self, def: DefId, targs: Vec<TyId>) -> Operand {
        self.cx.note_fn_wrapper();
        if !self.cx.boxing.fn_wrappers.get() {
            return cint(0, Ty::Ptr);
        }
        let plain = self.cx.func(Work::Thunk(ThunkKind::Env(None), def, targs));
        let agg = self.cx.wrapper_env_agg();
        let (size, _) = self.cx.size_align(Ty::Agg(agg));
        let at = self.cx.aggs[agg.0 as usize].fields[WRAPPED as usize].1;
        // Memoized under a key no content has (alignment 0).
        let key = (format!("adapted function {}", plain.0).into_bytes(), 0);
        let id = match self.cx.static_map.get(&key) {
            Some(&id) => id,
            None => {
                let id = StaticId(self.cx.statics.len() as u32);
                self.cx.statics.push(StaticData {
                    bytes: vec![0; size as usize],
                    align: 8,
                    relocs: vec![(at, Const::Func(plain))],
                    ..Default::default()
                });
                self.cx.static_map.insert(key, id);
                id
            }
        };
        let env = Operand::Const(Const::Static(id), Ty::Ptr);
        let tagged = Rvalue::Binary(BinOp::PtrAdd, env, cint(1, Ty::I64));
        self.rvalue_temp(Ty::Ptr, tagged)
    }

    /// The code of rest entry `e`, instantiated as its closure is (it shares its generics).
    fn entry_code(&mut self, e: DefId) -> Operand {
        let targs = self.targs.clone();
        self.entry_meets_type(e);
        cfunc(match self.cx.fn_def(e).captures.is_empty() {
            true => self.cx.func(Work::Thunk(ThunkKind::Env(None), e, targs)),
            false => self.cx.func(Work::Fn(e, targs)),
        })
    }

    /// With one error type for all, rest entry `e` is called as a value of its own type
    /// (`any_apply_rest`, `Intrinsic::RestOf`): both must say the same of whether it throws.
    fn entry_meets_type(&mut self, e: DefId) {
        let Some(ty) = self.cx.can_throw().closure_type(e) else {
            return;
        };
        let ty = self.sub(ty);
        let TyKind::FnPtr { throws, .. } = self.cx.kind(ty) else {
            return;
        };
        let says = self.cx.error_ty(Some(throws));
        let targs = self.targs.clone();
        self.cx.meets(e, &targs, says, "the rest function's type");
    }

    /// The environment pointer `env` of a new value of closure `def`, with the wrapper bit when
    /// `def` is a marked wrapper.
    pub(in crate::lower) fn tag_wrapper_env(&mut self, def: DefId, env: Operand) -> Operand {
        match self.cx.marked_wrapper(def) {
            Some(_) => self.rvalue_temp(
                Ty::Ptr,
                Rvalue::Binary(BinOp::PtrAdd, env, cint(1, Ty::I64)),
            ),
            None => env,
        }
    }

    /// The wrapper bit of the environment pointer `env`, as an `i64` (0 or 1).
    pub(super) fn env_bit(&mut self, env: Operand) -> Operand {
        let w = self.cast_to(env, Ty::Ptr, Ty::U64);
        let b = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, w, cint(1, Ty::U64)));
        self.cast_to(b, Ty::U64, Ty::I64)
    }

    /// `env` without the wrapper bit, which is `bit` (`env_bit`).
    pub(super) fn env_without(&mut self, env: Operand, bit: Operand) -> Operand {
        let neg = self.rvalue_temp(Ty::I64, Rvalue::Binary(BinOp::Sub, cint(0, Ty::I64), bit));
        self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, env, neg))
    }

    /// The environment pointer `env` with the wrapper bit taken off (in a program whose
    /// wrappers keep the identity; as it is in any other).
    pub(in crate::lower) fn untag_env(&mut self, env: Operand) -> Operand {
        if !self.cx.tags_envs() {
            return env;
        }
        let bit = self.env_bit(env.clone());
        self.env_without(env, bit)
    }

    /// The environment of the function value at `place`, the wrapper bit taken off, and the bit
    /// (`None` in a program without wrapper bits) to put back on a copy made of it.
    pub(in crate::lower) fn closure_env(&mut self, place: &Place) -> (Operand, Option<Operand>) {
        let env = Operand::Copy(proj(place, Proj::Field(1)));
        let env = self.rvalue_temp(Ty::Ptr, Rvalue::Use(env));
        if !self.cx.tags_envs() {
            return (env, None);
        }
        let bit = self.env_bit(env.clone());
        let bare = self.env_without(env, bit.clone());
        (bare, Some(bit))
    }

    /// `env` (a new environment) with the wrapper bit `bit` of the one it was made from.
    pub(in crate::lower) fn retag_env(&mut self, env: Operand, bit: Option<Operand>) -> Operand {
        match bit {
            Some(b) => self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, env, b)),
            None => env,
        }
    }

    /// `===` of the function values at `a` and `b` whose words compare as `same`: the same
    /// value, or, when either has the wrapper bit, two that lead to one function.
    pub(in crate::lower) fn fn_same_through_wrappers(
        &mut self,
        a: &Place,
        b: &Place,
        same: Operand,
    ) -> Operand {
        if !self.cx.boxing.fn_wrappers.get() {
            return same;
        }
        let _ = same;
        let word = |lw: &mut Self, p: &Place, k: u32| {
            let w = Operand::Copy(proj(p, Proj::Field(k)));
            lw.cast_to(w, Ty::Ptr, Ty::U64)
        };
        let (ca, cb, ea, eb) = (
            word(self, a, 0),
            word(self, b, 0),
            word(self, a, 1),
            word(self, b, 1),
        );
        let out = Place::local(self.temp(Ty::Bool));
        let no = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        self.assign(out.clone(), Rvalue::Use(no));
        let (one_code, two_codes, envs_differ) =
            (self.new_block(), self.new_block(), self.new_block());
        let (b_plain, yes, follow, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        let codes = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, ca, cb));
        self.branch(codes, one_code, two_codes);
        // One code: the same value, or two values of one closure, both wrappers or neither, so
        // `b`'s bit says (`b` is the value looked for in `indexOf`, `includes` and a key lookup:
        // a test the optimizer can take out of the loop).
        self.switch_to(one_code);
        let envs = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, ea.clone(), eb.clone()));
        self.branch(envs, yes, envs_differ);
        self.switch_to(envs_differ);
        let tb = self.low_bit(eb.clone());
        self.branch(tb, follow, done);
        // Two codes: equal only through a wrapper on either side.
        self.switch_to(two_codes);
        let tb = self.low_bit(eb);
        self.branch(tb, follow, b_plain);
        self.switch_to(b_plain);
        let ta = self.low_bit(ea);
        self.branch(ta, follow, done);
        self.switch_to(yes);
        let t = Operand::Const(crate::vir::Const::Bool(true), Ty::Bool);
        self.assign(out.clone(), Rvalue::Use(t));
        self.goto(done);
        self.switch_to(follow);
        // `a` by its address (an element, where the loops of `indexOf` and of a key lookup
        // read it, so its words are compared in place), `b` by value (the value looked for: an
        // address would keep it in memory).
        let f = cfunc(self.cx.func(Work::FnSame));
        let w = |p: &Place, k: u32| Operand::Copy(proj(p, Proj::Field(k)));
        let pa = self.addr(a.clone());
        let args = vec![pa, w(b, 0), w(b, 1)];
        let callee = Callee::Ptr {
            target: f,
            params: vec![Ty::Ptr; 3],
            ret: Ty::Bool,
        };
        self.call(callee, args, Some(out.clone()), false);
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Is the low bit of the word `w` set?
    fn low_bit(&mut self, w: Operand) -> Operand {
        let bit = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, w, cint(1, Ty::U64)));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64)))
    }

    /// The root of the function value at `place`, from the out-of-line [`Work::FnRoot`].
    fn fn_root_call(&mut self, place: &Place) -> Place {
        let ca = self.cx.closure_agg();
        let out = Place::local(self.temp(Ty::Agg(ca)));
        let f = cfunc(self.cx.func(Work::FnRoot));
        let w = |k: u32| Operand::Copy(proj(place, Proj::Field(k)));
        let dst = self.addr(out.clone());
        let callee = Callee::Ptr {
            target: f,
            params: vec![Ty::Ptr, Ty::Ptr, Ty::Ptr],
            ret: Ty::Unit,
        };
        self.call(callee, vec![w(0), w(1), dst], None, false);
        out
    }

    /// The function value at `place`, or, when it has the wrapper bit, the function it leads
    /// to (out of line): what a key's hash sees, the words of any value that is no wrapper.
    pub(in crate::lower) fn fn_root_out_of_line(&mut self, place: &Place) -> Place {
        if !self.cx.boxing.fn_wrappers.get() {
            return place.clone();
        }
        let ca = self.cx.closure_agg();
        let out = Place::local(self.temp(Ty::Agg(ca)));
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(place.clone())));
        let env = Operand::Copy(proj(place, Proj::Field(1)));
        let bit = self.env_bit(env);
        let tagged = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::I64)));
        let (slow, done) = (self.new_block(), self.new_block());
        self.branch(tagged, slow, done);
        self.switch_to(slow);
        let r = self.fn_root_call(place);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(r)));
        self.goto(done);
        self.switch_to(done);
        out
    }

    /// `(a: ptr, b_code, b_env) -> bool`: [`Work::FnSame`], kept out of line so comparisons
    /// stay short.
    pub(in crate::lower) fn build_fn_same(cx: &'c mut Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let ws: Vec<Local> = ["a", "b_code", "b_env"]
            .iter()
            .map(|n| lw.new_local(Ty::Ptr, Some((*n).into())))
            .collect();
        let ca = lw.cx.closure_agg();
        let pa = proj(&Place::local(ws[0]), Proj::Deref(Ty::Agg(ca)));
        let (c, e) = (
            Operand::Copy(Place::local(ws[1])),
            Operand::Copy(Place::local(ws[2])),
        );
        let pb = Place::local(lw.temp(Ty::Agg(ca)));
        lw.assign(pb.clone(), Rvalue::Aggregate(ca, vec![c, e]));
        let r = lw.fn_roots_same(&pa, &pb);
        lw.terminate(Terminator::Return(r));
        let mut func = lw.finish("_Gfn_same".into(), vec![Ty::Ptr; 3], Ty::Bool);
        func.inline = Inline::Never;
        func
    }

    /// `(code, env, out: ptr)`: [`Work::FnRoot`], kept out of line so hashes stay short.
    pub(in crate::lower) fn build_fn_root(cx: &'c mut Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let code = lw.new_local(Ty::Ptr, Some("code".into()));
        let env = lw.new_local(Ty::Ptr, Some("env".into()));
        let out = lw.new_local(Ty::Ptr, Some("out".into()));
        let ca = lw.cx.closure_agg();
        let src = Place::local(lw.temp(Ty::Agg(ca)));
        let words = vec![
            Operand::Copy(Place::local(code)),
            Operand::Copy(Place::local(env)),
        ];
        lw.assign(src.clone(), Rvalue::Aggregate(ca, words));
        let root = lw.fn_root(&src);
        let dst = proj(&Place::local(out), Proj::Deref(Ty::Agg(ca)));
        lw.assign(dst, Rvalue::Use(Operand::Copy(root)));
        lw.terminate(Terminator::Return(super::super::unit()));
        let mut func = lw.finish("_Gfn_root".into(), vec![Ty::Ptr; 3], Ty::Unit);
        func.inline = Inline::Never;
        func
    }

    /// `===` of the functions the values at `a` and `b` lead to.
    fn fn_roots_same(&mut self, a: &Place, b: &Place) -> Operand {
        let (ra, rb) = (self.fn_root(a), self.fn_root(b));
        self.roots_same(&ra, &rb)
    }

    /// `===` of two function values that are no wrappers (roots).
    fn roots_same(&mut self, ra: &Place, rb: &Place) -> Operand {
        let w = |lw: &mut Self, k: u32| {
            let (x, y) = (proj(ra, Proj::Field(k)), proj(rb, Proj::Field(k)));
            let (x, y) = (Operand::Copy(x), Operand::Copy(y));
            lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
        };
        let (code, env) = (w(self, 0), w(self, 1));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, code, env))
    }

    /// The function value at `place` (a closure aggregate), or the one the wrappers around it
    /// stand for (module docs): what `===` and a key's hash see. Its environment never has the
    /// wrapper bit.
    pub(in crate::lower) fn fn_root(&mut self, place: &Place) -> Place {
        if !self.cx.boxing.fn_wrappers.get() {
            return place.clone();
        }
        let ca = self.cx.closure_agg();
        let wa = self.cx.wrapper_env_agg();
        let cur = Place::local(self.temp(Ty::Agg(ca)));
        self.assign(cur.clone(), Rvalue::Use(Operand::Copy(place.clone())));
        let (head, wraps_bb, body, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        let (held, body_any, strip) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(head);
        self.switch_to(head);
        let env = Operand::Copy(proj(&cur, Proj::Field(1)));
        let env = self.rvalue_temp(Ty::Ptr, Rvalue::Use(env));
        let bit = self.env_bit(env.clone());
        let wraps = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, bit.clone(), cint(0, Ty::I64)),
        );
        self.branch(wraps, wraps_bb, done);
        self.switch_to(wraps_bb);
        let bare = self.env_without(env, bit);
        let ep = self.operand_place(bare.clone(), Ty::Ptr);
        let base = proj(&ep, Proj::Deref(Ty::Agg(wa)));
        let kind = Operand::Copy(proj(&base, Proj::Field(KIND)));
        let mut is_kind = |k: i128| {
            let eq = Rvalue::Binary(BinOp::Eq, kind.clone(), cint(k, Ty::Ptr));
            self.rvalue_temp(Ty::Bool, eq)
        };
        let (plain, entered) = (is_kind(KIND_ANY), is_kind(KIND_HIDDEN_ANY));
        let is_any = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, plain, entered));
        let other = self.new_block();
        self.branch(is_any, held, other);
        // A hidden arrow is no wrapper: the root, without the bit.
        self.switch_to(other);
        let hidden = cint(KIND_HIDDEN, Ty::Ptr);
        let is_hidden = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, kind, hidden));
        self.branch(is_hidden, strip, body);
        self.switch_to(body);
        let inner = Operand::Copy(proj(&base, Proj::Field(WRAPPED)));
        self.assign(cur.clone(), Rvalue::Use(inner));
        self.goto(head);
        // A wrapper of an `any`: the function value the `any` holds, if it holds one.
        self.switch_to(held);
        let any = proj(&base, Proj::Field(WRAPPED));
        let table = Operand::Copy(proj(&any, Proj::Field(1)));
        let id = self.vtable_class_id(table);
        let f = cint(FN_VALUE_ID as i128, Ty::U64);
        let is_fn = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, f));
        self.branch(is_fn, body_any, strip);
        // An `any` holding another callable: the wrapper is its own function, without the bit,
        // so nothing reads its environment through a tagged pointer.
        self.switch_to(strip);
        self.assign(proj(&cur, Proj::Field(1)), Rvalue::Use(bare));
        // The closure and its rest entry run on one environment, which tells them from any other.
        let none = Rvalue::Use(cint(0, Ty::Ptr));
        self.assign(proj(&cur, Proj::Field(0)), none);
        self.goto(done);
        self.switch_to(body_any);
        let data = Operand::Copy(proj(&any, Proj::Field(0)));
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Use(data));
        let dp = self.operand_place(data, Ty::Ptr);
        let inner = Operand::Copy(proj(&dp, Proj::Deref(Ty::Agg(ca))));
        self.assign(cur.clone(), Rvalue::Use(inner));
        self.goto(head);
        self.switch_to(done);
        cur
    }

    /// Is function value `e` a closure made here (or by the `let` of the
    /// variable it is) that is no wrapper? It needs no test, and without one LLVM may still see
    /// that nothing keeps the environment.
    pub(in crate::lower) fn wraps_nothing(&mut self, e: &velt_sema::hir::Expr) -> bool {
        use velt_sema::hir::ExprKind;
        let made = match e.kind {
            // One of a type whose other functions throw is marked (`adapted_env`).
            ExprKind::FnRef(..) => return false,
            ExprKind::Closure(d) => Some(d),
            ExprKind::Local(l, _) => self.let_closure(l),
            _ => None,
        };
        made.is_some_and(|d| self.cx.marked_wrapper(d).is_none())
    }

    /// The owned function value `v` of type `cty` as an `any` `ty` (through `impl_index`): the
    /// `any` it wraps where that holds a function with properties, else the function.
    pub(in crate::lower) fn fn_to_any(
        &mut self,
        v: Operand,
        cty: TyId,
        (ty, impl_index): (TyId, u32),
    ) -> Operand {
        let vt = self.cx.ty(ty);
        let out_local = self.temp(vt);
        let out = Place::local(out_local);
        let closure = self.cx.ty(cty);
        let p = Place::local(self.copy_to_temp(v, closure));
        let env = Operand::Copy(proj(&p, Proj::Field(1)));
        let bit = self.env_bit(env);
        let tagged = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::I64)));
        let (wraps, held) = (self.new_block(), self.new_block());
        let (plain, done) = (self.new_block(), self.new_block());
        self.branch(tagged, wraps, plain);
        // The root of a wrapper of such an `any`, or of a hidden arrow, is its environment, with no
        // code (`fn_root`).
        self.switch_to(wraps);
        let root = self.fn_root_call(&p);
        let (code, env) = (proj(&root, Proj::Field(0)), proj(&root, Proj::Field(1)));
        let own = self.new_block();
        let coded = self.non_null(Operand::Copy(code));
        self.branch(coded, plain, own);
        self.switch_to(own);
        let wa = self.cx.wrapper_env_agg();
        let ep = self.operand_place(Operand::Copy(env), Ty::Ptr);
        let base = proj(&ep, Proj::Deref(Ty::Agg(wa)));
        let kind = Operand::Copy(proj(&base, Proj::Field(KIND)));
        let hidden = cint(KIND_HIDDEN, Ty::Ptr);
        let hidden = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, kind, hidden));
        self.branch(hidden, plain, held);
        self.switch_to(held);
        let wrapped = proj(&base, Proj::Field(WRAPPED));
        let w = |k: u32| Rvalue::Use(Operand::Copy(proj(&wrapped, Proj::Field(k))));
        let any = Place::local(self.temp(vt));
        self.assign(proj(&any, Proj::Field(0)), w(0));
        self.assign(proj(&any, Proj::Field(1)), w(1));
        let share = self.share_value(Operand::Copy(any), ty);
        self.assign(out.clone(), Rvalue::Use(share));
        self.drop_glue(p.clone(), cty);
        self.goto(done);
        self.switch_to(plain);
        let r = self.value_to_dyn_boxed(Operand::Copy(p), cty, ty, impl_index);
        // The value made here is the joined one's, which owns it.
        let owned = matches!(&r, Operand::Copy(rp) if self.take_temp(rp));
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        if owned {
            self.own_temp(out_local, ty);
        }
        Operand::Copy(out)
    }

    /// Do the `any` tables `xa` and `xb` both hold function values (`FN_VALUE_ID`)?
    pub(in crate::lower) fn any_both_fns(&mut self, xa: &Operand, xb: &Operand) -> Operand {
        let f = cint(FN_VALUE_ID as i128, Ty::U64);
        let ia = self.vtable_class_id(xa.clone());
        let ib = self.vtable_class_id(xb.clone());
        let fa = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, ia, f.clone()));
        let fb = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, ib, f));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, fa, fb))
    }

    /// Does the `any` table `desc` say its value is a function value (`FN_VALUE_ID`)?
    pub(in crate::lower) fn any_is_fn_value(&mut self, desc: Operand) -> Operand {
        let f = cint(FN_VALUE_ID as i128, Ty::U64);
        let id = self.vtable_class_id(desc);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, f))
    }

    /// `===` of the function values at the data pointers `da` and `db` of two `any`s: the
    /// functions their wrappers lead to.
    pub(in crate::lower) fn fn_values_same(&mut self, da: &Operand, db: &Operand) -> Operand {
        let ca = self.cx.closure_agg();
        let at = |lw: &mut Self, d: &Operand| {
            let d = lw.rvalue_temp(Ty::Ptr, Rvalue::Use(d.clone()));
            let p = lw.operand_place(d, Ty::Ptr);
            proj(&p, Proj::Deref(Ty::Agg(ca)))
        };
        let (a, b) = (at(self, da), at(self, db));
        self.fn_roots_same(&a, &b)
    }
}
