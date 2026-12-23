//! What std's unit keeps of the code of each of its definitions ([`Ctx::std_code`]) for the passes
//! of a check that go over the code a program has: each finds there what reading the body would
//! give, and decodes none.
//!
//! What is kept is written by the code of the pass that asks for it, run as std's stage ends.
//! With `VELT_UNITS_KEPT_CHECK=1` a check reads the bodies as well and compares: a pass that
//! starts to look at something else can't go on with what an older question kept.

use std::borrow::Cow;

use crate::any_iface_sites::Code;
use crate::body::lazy_std::Walk;
use crate::ctx::{Ctx, DefTable};
use crate::defs::{AdtInfo, FnKind};
use crate::hir::{Def, DefId, LocalId, TyId};
use crate::inst_sites::Sites;

#[derive(Clone, Default)]
pub(crate) struct StdCode {
    /// What the live walk finds (`lazy_std::live::kept`), where it is the same in every program.
    pub(crate) walk: Option<Walk>,
    /// The conversions to and from `any` and what the code instantiates (`any_iface_sites`).
    pub(crate) conversions: Option<Code>,
    /// What a function's body instantiates and the types it mentions (`inst_sites`).
    pub(crate) sites: Option<Sites>,
    /// The object types whose fields it writes (`assigned_fields`).
    pub(crate) written: Option<Vec<DefId>>,
    /// Where a generic function instantiates another (`instantiation_cycles`).
    pub(crate) cycles: Option<crate::instantiation_cycles::BodySites>,
    /// Its copies, generic calls and closures (`promise_copies`).
    pub(crate) copies: Option<crate::promise_copies::Facts>,
    /// The nothings it keeps apart of its type parameters (`undefined_args`).
    pub(crate) nothings: Option<crate::undefined_args::Keeps>,
    /// The function values and dynamic values it makes (`local_async::targets`).
    pub(crate) literals: Option<crate::ownership::Scanned>,
    /// What its body adds to the graph of values (`local_async::graph`).
    pub(crate) graph: Option<crate::ownership::KeptGraph>,
    /// The functions it names as values (`generic_fns::mark_shared_values`).
    pub(crate) refs: Option<Vec<DefId>>,
    /// What lowering looks it up by (`lazy_std::live::roots`).
    pub(crate) seed: Option<Seed>,
    /// A function's class, and whether it is a generator ([`Ctx::owner_of`]).
    head: Option<Head>,
    /// It is a type C declares ([`Ctx::is_c_type`]).
    c_type: bool,
    /// Its params, for a function with a body ([`Ctx::param_locals`]).
    sig: Option<Sig>,
    /// The type of the errors it throws (`Ctx::fn_throws`).
    pub(crate) throws: Option<TyId>,
    /// What it replaces and runs (`exclusive::stores`).
    pub(crate) stores: Option<crate::ownership::BodyStores>,
    /// The types it writes of what it only borrows (`exclusive::runs_code`).
    pub(crate) borrowed: Option<Vec<TyId>>,
    /// What it writes when it is called as a value (`exclusive::runs_code`).
    pub(crate) value_writes: Option<crate::ownership::ValueWrites>,
    /// What it captures (`replaced_holders::implicit`).
    pub(crate) captured: Option<crate::replaced_holders::implicit::Captured>,
    /// The weak maps it makes (`replaced_holders::implicit`).
    pub(crate) weak_maps: Option<Vec<TyId>>,
    /// Where its params go (`value_params`).
    pub(crate) passes: Option<crate::value_params::Passes>,
    /// What it stores in fields (`local_async::fed`).
    pub(crate) fed: Option<crate::ownership::Fed>,
    /// What it gives other threads (`weak_threads`).
    pub(crate) crossings: Option<crate::weak_threads::BodyCrossings>,
}

/// What makes a free function of std's one lowering looks up by name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seed {
    /// Its name says so (`lazy_std::is_helper`).
    pub(crate) helper: bool,
    /// What live code must have for it to be live.
    pub(crate) gates: Vec<crate::body::lazy_std::Gate>,
}

/// What is kept of the definitions of `cx`, std's unit as its stage ends.
pub(super) fn keep(cx: &mut Ctx) -> DefTable<StdCode> {
    let mut conversions = crate::any_iface_sites::codes(cx).into_iter();
    let mut sites = crate::inst_sites::sites(cx).into_iter();
    let ctors = crate::promise_copies::Ctors::of(cx);
    let sends = cx.channel_sends();
    let weak_map = cx.prelude_adt("WeakMap");
    let mut stores = crate::ownership::all_body_stores(cx).into_iter();
    let mut fed = crate::ownership::all_stores(cx).into_iter();
    (crate::body::lazy_std::std_walks(cx).into_iter().enumerate())
        .map(|(i, walk)| {
            let d = DefId(i as u32);
            StdCode {
                walk,
                conversions: conversions.next().flatten(),
                sites: sites.next().flatten(),
                written: crate::assigned_fields::written(cx, d),
                cycles: crate::instantiation_cycles::body_sites(cx, d),
                copies: crate::promise_copies::facts(cx, &ctors, d),
                nothings: crate::undefined_args::keeps(cx, d),
                literals: crate::ownership::scanned(cx, d),
                fed: fed.next().flatten(),
                stores: stores.next().flatten(),
                graph: crate::ownership::KeptGraph::of(cx, d),
                sig: sig(cx, d),
                refs: crate::generic_fns::refs(cx, d),
                seed: crate::body::lazy_std::seed_of(cx, d),
                head: head(cx, d),
                c_type: cx.adt(d).is_some_and(c_type),
                throws: thrown(cx, d),
                borrowed: crate::ownership::borrowed_written(cx, d),
                value_writes: crate::ownership::value_writes(cx, d),
                captured: crate::replaced_holders::implicit::captured(cx, d),
                weak_maps: weak_map
                    .and_then(|m| crate::replaced_holders::implicit::weak_maps(cx, m, d)),
                passes: crate::ownership::passes(cx, d),
                crossings: crate::weak_threads::crossings(cx, &sends, d),
            }
        })
        .collect::<Vec<_>>()
        .into()
}

/// What a function's record says of it that is asked of every function.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Head {
    owner: Option<DefId>,
    generator: bool,
}

fn head(cx: &Ctx, d: DefId) -> Option<Head> {
    let f = cx.try_fn(d)?;
    (f.owner.is_some() || f.is_generator).then_some(Head {
        owner: f.owner,
        generator: f.is_generator,
    })
}

fn c_type(a: &AdtInfo) -> bool {
    a.decl.get().is_some_and(|t| t.c_type)
}

/// The params of a function.
#[derive(Clone, Debug)]
struct Sig {
    closure: bool,
    /// Its first param is `this`.
    this: bool,
    captures: usize,
    params: Vec<LocalId>,
}

fn sig(cx: &Ctx, d: DefId) -> Option<Sig> {
    match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => Some(Sig {
            closure: cx.fn_info(d).kind == FnKind::Closure,
            this: f.self_ty.is_some(),
            captures: f.captures.len(),
            params: f.params.iter().map(|p| p.local).collect(),
        }),
        _ => None,
    }
}

/// The type of the errors function `d` throws by its record, if any.
fn thrown(cx: &Ctx, d: DefId) -> Option<TyId> {
    cx.try_fn(d).and_then(|f| f.throws)
}

impl Ctx<'_> {
    /// Is `d`'s code that of std's unit, as it was when what is kept of it was found?
    pub(crate) fn is_std_code(&self, d: DefId) -> bool {
        let i = d.0 as usize;
        i < self.std_code.len() && self.defs.is_frozen(i) && self.info.is_frozen(i)
    }

    /// What std's unit keeps of `d`'s code, when that is still its code.
    pub(crate) fn kept_code(&self, d: DefId) -> Option<&StdCode> {
        (self.is_std_code(d)).then(|| &self.std_code[d.0 as usize])
    }

    /// What `read` finds in the code of `d`: what std's unit keeps of it as `kept`, or what
    /// reading it gives. `None`: nothing.
    pub(crate) fn code_answer<T: Clone + PartialEq + std::fmt::Debug>(
        &self,
        d: DefId,
        kept: fn(&StdCode) -> &Option<T>,
        read: impl FnOnce(&Self) -> Option<T>,
    ) -> Option<Cow<'_, T>> {
        let Some(code) = self.kept_code(d) else {
            return read(self).map(Cow::Owned);
        };
        let kept = kept(code);
        if crate::body::lazy_std::kept_check() {
            assert_eq!(
                *kept,
                read(self),
                "ICE: what is kept of the code of std's definition {} is not what it has",
                d.0
            );
        }
        kept.as_ref().map(Cow::Borrowed)
    }

    /// The kind ([`super::kind`]) of definition `i`, told by the unit's summary for one of std's
    /// unit: reading its record decodes it.
    pub(crate) fn kind_of(&self, i: usize) -> u8 {
        match self.unit_sums.places.get(i) {
            Some(place) if i < self.unit_base as usize => place.0,
            _ => super::place(&self.info[i]).0,
        }
    }

    /// `Ctx::fn_throws` of `d`, or `None` for another definition than a function: without reading
    /// the record of one of std's unit.
    pub(crate) fn throws_of(&self, d: DefId) -> Option<TyId> {
        match self.unit_sums.raised.throws.get(&d) {
            Some(t) => *t,
            None => Some(*self.code_answer(d, |k| &k.throws, |cx| thrown(cx, d))?),
        }
    }

    /// The class, struct or interface function `d` is a member of.
    pub(crate) fn owner_of(&self, d: DefId) -> Option<DefId> {
        self.code_answer(d, |k| &k.head, |cx| head(cx, d))?.owner
    }

    /// Is `d` a generator?
    pub(crate) fn is_generator(&self, d: DefId) -> bool {
        (self.code_answer(d, |k| &k.head, |cx| head(cx, d))).is_some_and(|h| h.generator)
    }

    /// Is `a`, definition `d`, a type C declares? The declaration of one of std's is syntax read
    /// for this alone.
    pub(crate) fn is_c_type(&self, d: DefId, a: &AdtInfo) -> bool {
        match self.kept_code(d) {
            Some(k) => {
                assert!(
                    !crate::body::lazy_std::kept_check() || k.c_type == c_type(a),
                    "ICE: what is kept of std's type {} is not what it is",
                    d.0
                );
                k.c_type
            }
            None => c_type(a),
        }
    }

    /// The module of function `d`; `None` for another definition. Told as [`Ctx::kind_of`].
    pub(crate) fn fn_module(&self, d: DefId) -> Option<usize> {
        let i = d.0 as usize;
        (i < self.info.len() && self.kind_of(i) == super::kind::FN)
            .then(|| self.module_of(d))
            .flatten()
    }

    /// Is `d` a closure?
    pub(crate) fn is_closure(&self, d: DefId) -> bool {
        match self.kept_code(d) {
            Some(k) => k.sig.as_ref().is_some_and(|s| s.closure),
            None => self.try_fn(d).is_some_and(|f| f.kind == FnKind::Closure),
        }
    }

    /// Is `d` a function with a body and no `this`?
    pub(crate) fn takes_no_this(&self, d: DefId) -> bool {
        match self.kept_code(d) {
            Some(k) => k.sig.as_ref().is_some_and(|s| !s.this),
            None => matches!(&self.defs[d.0 as usize], Some(Def::Fn(f)) if f.self_ty.is_none()),
        }
    }

    /// The locals of the params of function `d`, and how many of them, the first, are captures;
    /// none for another definition.
    pub(crate) fn param_locals(&self, d: DefId) -> (Cow<'_, [LocalId]>, usize) {
        match (self.kept_code(d), &self.defs) {
            (Some(k), _) => match &k.sig {
                Some(s) => (Cow::Borrowed(&s.params), s.captures),
                None => (Cow::Borrowed(&[]), 0),
            },
            (None, defs) => match &defs[d.0 as usize] {
                Some(Def::Fn(f)) => (f.params.iter().map(|p| p.local).collect(), f.captures.len()),
                _ => (Cow::Borrowed(&[]), 0),
            },
        }
    }

    /// The module of definition `d` (none for an enum), told as [`Ctx::kind_of`] tells its kind.
    pub(crate) fn module_of(&self, d: DefId) -> Option<usize> {
        let i = d.0 as usize;
        let place = match self.unit_sums.places.get(i) {
            Some(place) if d.0 < self.unit_base => *place,
            _ => super::place(self.info.get(i)?),
        };
        (place.1 != super::NO_MODULE).then_some(place.1 as usize)
    }
}

// The encoding of a finished unit (`codec`): every field, so a new one fails to build.
super::codec::structs! {
    Sig { closure, this, captures, params, }
    Head { owner, generator, }
    Seed { helper, gates, }
}
super::codec::sparse::sparse! {
    StdCode {
        head, seed, refs, c_type,
        walk, conversions, sites, written, cycles, copies, nothings, literals, fed, crossings, graph, sig, throws, stores, borrowed,
        value_writes, captured, weak_maps, passes,
    }
}
