//! Function values whose type lists fewer parameters than the function takes (#3038).
//!
//! TypeScript lets a function taking more parameters, optional or with defaults or a rest one,
//! be a value of a type listing fewer (`const f: () => number = (x?: number) => …`), and a
//! value of a type taking fewer parameters be one of a type taking more (`const g: (x: number)
//! => number = f`). Node passes `g(5)`'s argument on to the function itself. Velt calls a
//! function through its type: `f` is a wrapper or closure taking none, so `g`'s wrapper, which
//! passes the first parameters `f`'s type lists, would drop the `5` (`fn_widen`).
//!
//! So checking a body records both conversions, and this pass refuses a widening of a value
//! whose type a function was **hidden** into: one made from a function taking parameters the
//! type doesn't list.
//! - **Hidden**: an arrow whose defaulted parameters go past the expected type's (`closure`), a
//!   function value adapted to a type passing fewer arguments than it takes, a rest parameter
//!   among them (`callback_adapter`, `widened_params`' rest shapes, method values, generic
//!   functions), and a conversion of a dynamic value to a function type. A dynamic value holds
//!   a function the program converted to a dynamic type, so such a conversion to `T` hides
//!   parameters only when the program converts to one a function that may be a `T` taking
//!   more (`boxed_fns`).
//! - **Widened**: a function value converted to a type taking more parameters
//!   (`widened_params`, a field of an object copy, a callback passed more arguments).
//!
//! A widening that adds only `void` parameters passes `undefined` for them, which a hidden
//! optional parameter or one with a default can't tell from no argument: it matches only a hide
//! that may leave out a rest parameter (whose array would be one longer in Node).
//!
//! Types are matched by their parameter and result types, error sets left out. A hide or a
//! widening in a generic body whose type mentions its type parameters is one at each type its
//! instantiations make (`instances`); a type that still mentions one (one whose instantiations
//! can't all be followed) matches any of its arity.
//!
//! The widened value is followed where the program shows what it may be (`values`), and matched
//! by type only where it doesn't. A closure (an arrow or a declared function) takes the
//! parameters its type lists unless it is one hidden into its type: it is no other function,
//! whatever else the program makes of its type. A local may be what the body writes to it (a
//! `let`'s or `const`'s writes, through conditionals, `??` and other locals), a parameter also
//! what the calls of its function pass when every call names it (no function value, no method
//! a vtable or an interface may run), a call naming a function what that function returns. A
//! value where a function is hidden is what the hides there make, though it names a function:
//! a wrapper, or the function as a type listing fewer parameters. So is a parameter's default
//! that hides a function: a wrapper made at the parameter.
//!
//! A trailing parameter of type `void` left out (`resolve` of a `Promise<void>` as a `() => void`)
//! is no hidden one: it holds nothing Velt keeps, whatever it is passed.
//!
//! A rest function hidden into a `() => R` by a rest wrapper (`hir::FnWrapped::Rest`, #4412,
//! `body/expr/rest_wrappers.rs`) matches no widening that tests for one and passes its function
//! every argument (`Event::Widen::unwraps`); it still matches any other widening, as a widening
//! that tests still matches any other hide. So does an arrow, wrapper or method value with a
//! rest entry (#4681, `body/expr/hidden_entry.rs`), which such a widening calls with every
//! argument: the hides of optional parameters and ones with defaults, except those of async arrows,
//! rest parameters, parameter patterns and generic functions.
//!
//! So does the closure that a write or a call through `any` stores as a function type
//! (`self.k = f` into a `Record<string, () => void>`, `body/expr/dynamic_fn_views.rs`), where the
//! program widens a value of that type (#5946). A conversion written in a body (`o.f as () =>
//! void`) has its entry made with it, and gets it once all widenings are known (`entries`).
//!
//! A hide that stays where it is made matches no widening (`stays`): a function passed to a
//! parameter of a function called by name, whose body only calls that parameter (`run(tick)`
//! with `function run(f: () => void) { f(); }`). The hidden function goes nowhere else.

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{DefId, LocalId, TyId, TyKind};

mod boxed;
mod entries;
mod follow;
mod instances;

use boxed::{boxed_fns, may_hide};
pub(crate) use entries::settle_entries;
use follow::{closure_vals, resolve, stays, values, Arg, Calls, Follow, Val};
pub(crate) use instances::Sites;

/// What checking the bodies found (module docs), in order (`Ctx::fn_hiding`).
#[derive(Clone, Copy)]
pub(crate) enum Event {
    /// A value of function type `ty` made from a function taking parameters it doesn't list:
    /// `closure`, when it is one closure (an arrow whose defaulted parameters it leaves out).
    Hide {
        ty: TyId,
        span: Span,
        closure: Option<DefId>,
        dynamic: bool,
        /// The function may take a rest parameter.
        rest: bool,
        /// The value is a rest wrapper (`hir::FnWrapped::Rest`), whose rest function a widening
        /// that `unwraps` calls with every argument.
        unwrap: Unwrap,
        /// The body it is in (`Ctx::checking`), whose instantiations its type is made at when
        /// it mentions type parameters (`instances`).
        within: Option<DefId>,
    },
    /// A value of function type `from` converted to `to`, which takes more parameters, with
    /// what the value is known to be (module docs).
    Widen {
        from: TyId,
        to: TyId,
        span: Span,
        exact: Origin,
        /// The widening tests for a rest wrapper and calls its rest function with every
        /// argument (`iface_adapt_fns.rs`): a hide that is one (`unwrap`) is no hide for it.
        unwraps: bool,
        /// The body it is in: a `from` mentioning its type parameters is matched at each type
        /// its instantiations make (`instances`).
        within: Option<DefId>,
    },
}

/// Whether a hidden value is a rest wrapper (`Event::Hide`, `body/expr/rest_wrappers.rs`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unwrap {
    No,
    /// One made from a rest function (a cast), or an arrow with a rest entry (#4681).
    Cast,
    /// A dynamic value converted in a body, whose closure gets this rest entry where the program
    /// widens a value of its type ([`settle_entries`]): then a `Cast`, else a `No`.
    Waiting(DefId),
    /// One made from a rest wrapper converted to another function type taking no parameters,
    /// made only where the program makes one of `Cast`: a hide only in such a program.
    Derived,
    /// The same of a value widened: the arguments past the type it is widened to are left out of
    /// a call by that type, and its rest entry passes them on. Its span is the widened value's
    /// too, so what that value is known to be is not this.
    Widened,
}

/// What a widened function value is known to be (`Event::Widen`).
#[derive(Clone, Copy)]
pub(crate) enum Origin {
    Unknown,
    /// That closure or declared function.
    Closure(DefId),
    /// The value of a local of the body of `.0` (not a closure's): what the body writes to it
    /// (`values`).
    Local(DefId, LocalId),
    /// What a call naming function `.0` returns (`returns`).
    Returned(DefId),
}

impl Ctx<'_> {
    /// A function hidden into function type `ty` at `span` (module docs).
    /// `rest`: the function may take a rest parameter.
    pub(crate) fn note_hide(&mut self, ty: TyId, span: Span, rest: bool) {
        self.note_hidden(ty, span, None, rest);
    }

    /// A function hidden into function type `ty` at `span`, the value `closure` when it is one.
    pub(crate) fn note_hidden(&mut self, ty: TyId, span: Span, closure: Option<DefId>, rest: bool) {
        self.push_hide(ty, span, closure, rest, Unwrap::No);
    }

    /// A rest function hidden into function type `ty` at `span` by a rest wrapper
    /// (`hir::FnWrapped::Rest`): a widening that unwraps it passes the arguments on.
    pub(crate) fn note_rest_wrapper(&mut self, ty: TyId, span: Span) {
        self.push_hide(ty, span, None, true, Unwrap::Cast);
    }

    /// A function hidden into function type `ty` at `span` with a rest entry (#4681): an arrow
    /// (`closure`, `hir::FnWrapped::Hidden`) or a wrapper (`HiddenLocal`, `HiddenFn`). A widening
    /// that unwraps it passes the arguments on, as one of a rest wrapper does.
    pub(crate) fn note_hidden_entry(&mut self, ty: TyId, span: Span, closure: Option<DefId>) {
        self.push_hide(ty, span, closure, false, Unwrap::Cast);
    }

    /// A rest wrapper made of another converted to function type `ty` at `span`
    /// (`Unwrap::Derived`).
    pub(crate) fn note_rest_rewrap(&mut self, ty: TyId, span: Span) {
        self.push_hide(ty, span, None, true, Unwrap::Derived);
    }

    /// A value widened to function type `ty` at `span` by the wrapper `closure`, which has a rest
    /// entry (`Unwrap::Widened`).
    pub(crate) fn note_widened(&mut self, ty: TyId, span: Span, closure: Option<DefId>) {
        self.push_hide(ty, span, closure, true, Unwrap::Widened);
    }

    fn push_hide(
        &mut self,
        ty: TyId,
        span: Span,
        closure: Option<DefId>,
        rest: bool,
        unwrap: Unwrap,
    ) {
        if arity(self, ty).is_some() {
            (self.fn_hiding).push(Event::Hide {
                ty,
                span,
                closure,
                dynamic: false,
                rest,
                unwrap,
                within: self.checking.last().copied(),
            });
        }
    }

    /// A dynamic value converted to function type `ty` at `span` (module docs), by a closure with a
    /// rest entry or without (`body/expr/hidden_entry.rs` `dynamic_entry`).
    pub(crate) fn note_dynamic_fn(&mut self, ty: TyId, span: Span, unwrap: Unwrap) {
        if arity(self, ty).is_some() {
            (self.fn_hiding).push(Event::Hide {
                ty,
                span,
                closure: None,
                dynamic: true,
                rest: true,
                unwrap,
                within: self.checking.last().copied(),
            });
        }
    }

    /// A value of function type `from` widened to `to`, taking more parameters, at `span`:
    /// `exact`, what it is known to be.
    pub(crate) fn note_fn_widen(&mut self, from: TyId, to: TyId, span: Span, exact: Origin) {
        self.push_widen((from, to, span, exact), false);
    }

    /// [`Self::note_fn_widen`] of a widening that passes every argument on to the rest function
    /// of a rest wrapper (`Event::Widen::unwraps`).
    pub(crate) fn note_fn_widen_unwrapping(
        &mut self,
        from: TyId,
        to: TyId,
        span: Span,
        exact: Origin,
    ) {
        self.push_widen((from, to, span, exact), true);
    }

    fn push_widen(&mut self, (from, to, span, exact): (TyId, TyId, Span, Origin), unwraps: bool) {
        // A rest parameter takes any number of arguments.
        let more = |f: usize| arity(self, to).is_some_and(|(t, rest)| rest || f < t);
        if fixed_params(self, from).is_some_and(more) {
            (self.fn_hiding).push(Event::Widen {
                from,
                to,
                span,
                exact,
                unwraps,
                within: self.checking.last().copied(),
            });
        }
    }
}

/// The parameter count of function type `t` (a generic function's too, `crate::generic_fns`)
/// and whether its last one is a rest one; `None` for any other type.
fn arity(cx: &Ctx, t: TyId) -> Option<(usize, bool)> {
    match cx.ty.kind(t) {
        TyKind::FnPtr { params, rest, .. } => Some((params.len(), *rest)),
        _ => cx.generic_sig(t).map(|g| (g.method.params.len(), false)),
    }
}

/// The number of fixed parameters of function type `t`, or `None` when it has a rest one (a
/// value of it takes every argument) or is no function type.
fn fixed_params(cx: &Ctx, t: TyId) -> Option<usize> {
    arity(cx, t).filter(|(_, rest)| !rest).map(|(n, _)| n)
}

impl Ctx<'_> {
    /// The function types of the values the bodies checked so far widen, for [`Self::widens_fn`].
    pub(crate) fn widened_fns(&mut self) -> Widened {
        let mut from: Vec<TyId> = (self.fn_hiding.iter())
            .filter_map(|e| match e {
                Event::Widen { from, .. } => Some(*from),
                Event::Hide { .. } => None,
            })
            .collect();
        from.sort_unstable_by_key(|t| t.0);
        from.dedup();
        Widened {
            from,
            ..Default::default()
        }
    }

    /// May a value of one of the function types `widened` be of function type `t`, and a function
    /// held as a dynamic value be stored as that one though it takes more parameters? Only there
    /// does a value need a rest entry, which costs its calls some instructions.
    pub(crate) fn widens_fn(&mut self, widened: &Widened, t: TyId) -> bool {
        (widened.from.iter()).any(|&f| may_be_same(self, f, t, 0) && self.hides_boxed(widened, f))
    }

    /// May a function held as a dynamic value be stored as an `f`, one of `widened`?
    fn hides_boxed(&mut self, widened: &Widened, f: TyId) -> bool {
        if let Some(&known) = widened.hides.borrow().get(&f) {
            return known;
        }
        let boxed = match widened.boxed.get() {
            Some(b) => b,
            None => {
                let b = boxed_fns(self, &mut Default::default());
                widened.boxed.get_or_init(|| b)
            }
        };
        let hides = boxed.iter().any(|&b| may_hide(self, b, f, false));
        widened.hides.borrow_mut().insert(f, hides);
        hides
    }
}

/// The function types the program widens a value of ([`Ctx::widened_fns`]).
#[derive(Default)]
pub(crate) struct Widened {
    from: Vec<TyId>,
    /// Those the program holds as dynamic values (`boxed_fns`), listed when first asked for: that
    /// follows every instantiation of the program.
    boxed: std::cell::OnceCell<Vec<TyId>>,
    /// Which of `from` one of `boxed` may be stored as.
    hides: std::cell::RefCell<rustc_hash::FxHashMap<TyId, bool>>,
}

/// Report the widenings of a type a function was hidden into.
pub(crate) fn check(cx: &mut Ctx, mut sites: Sites) {
    let events = std::mem::take(&mut cx.fn_hiding);
    refuse_in_unit(cx, &events);
    let hides: Vec<Hidden> = (events.iter())
        .filter_map(|e| match *e {
            Event::Hide {
                ty,
                span,
                closure,
                dynamic,
                rest,
                unwrap,
                within,
            } => Some(Hidden {
                ty,
                span,
                closure,
                dynamic,
                rest,
                unwrap: entries::settled(cx, unwrap),
                within,
            }),
            Event::Widen { .. } => None,
        })
        .collect();
    // A derived rest wrapper is made only where the program casts a rest function to one.
    // One made of a dynamic value (`note_dynamic_fn`) is a hide only where such a value may hold
    // a function taking more parameters.
    let derived = |h: &Hidden| matches!(h.unwrap, Unwrap::Derived | Unwrap::Widened);
    let derives = hides.iter().any(derived);
    let mut boxed = None;
    let casts = derives
        && (hides.iter().filter(|h| h.unwrap == Unwrap::Cast)).any(|h| {
            !h.dynamic || {
                let fns: &Vec<TyId> = boxed.get_or_insert_with(|| boxed_fns(cx, &mut sites));
                let open = instances::has_param(cx, h.ty);
                open || fns.iter().any(|&f| may_hide(cx, f, h.ty, false))
            }
        });
    let hides: Vec<Hidden> = (hides.into_iter())
        .filter(|h| casts || !derived(h))
        .collect();
    if hides.is_empty() || !events.iter().any(|e| matches!(e, Event::Widen { .. })) {
        return;
    }
    let widened = |h: &Hidden| h.unwrap == Unwrap::Widened;
    let made = hides.iter().filter(|h| !widened(h)).map(|h| h.span);
    let calls = Calls::of(cx, made.collect());
    let hides: Vec<Hidden> = (hides.into_iter())
        .filter(|h| h.dynamic || widened(h) || !stays(cx, h.span, &calls))
        .collect();
    if hides.is_empty() {
        return;
    }
    let widens: Vec<(TyId, Option<DefId>)> = (events.iter())
        .filter_map(|e| match *e {
            Event::Widen { from, within, .. } => Some((from, within)),
            Event::Hide { .. } => None,
        })
        .collect();
    let tos: Vec<(TyId, Option<DefId>)> = (events.iter())
        .filter_map(|e| match *e {
            Event::Widen { to, within, .. } => Some((to, within)),
            Event::Hide { .. } => None,
        })
        .collect();
    let mut to_insts = None;
    let mut m = Matcher {
        items: hides.iter().map(|h| (h.ty, h.within)).collect(),
        insts: None,
        widen_insts: None,
        boxed,
        sites,
    };
    let mut seen = rustc_hash::FxHashSet::default();
    let mut found: Vec<Widening> = vec![];
    let mut j = 0;
    for e in &events {
        let Event::Widen {
            from,
            to,
            span,
            exact,
            unwraps,
            within,
        } = *e
        else {
            continue;
        };
        j += 1;
        if !seen.insert(span) {
            continue;
        }
        // A widening in a generic body passes no arguments in a rest array at an instance where
        // it can't hold one (a `Request`, which holds a lock).
        let unwraps = unwraps
            && (!instances::has_param(cx, to) || {
                let ti = to_insts.get_or_insert_with(|| instances::of(cx, &mut m.sites, &tos));
                (ti[j - 1].clone()).is_some_and(|ts| ts.into_iter().all(|t| packs(cx, t)))
            });
        let rest = arity(cx, to).is_some_and(|(_, rest)| rest);
        let void_only = !rest && adds_only_void(cx, from, to);
        let mut vals = match exact {
            Origin::Closure(c) => closure_vals(cx, c, &calls),
            Origin::Local(d, l) => values(cx, d, l, &calls, &mut Follow::default()),
            Origin::Returned(g) => resolve(cx, Arg::Ret(g, span), &calls, &mut Follow::default()),
            Origin::Unknown => vec![Val::Unknown],
        };
        vals.dedup();
        // A widening in a generic body: at the types its instantiations make (`instances`).
        let froms = match instances::has_param(cx, from) {
            true => {
                let wi = m
                    .widen_insts
                    .get_or_insert_with(|| instances::of(cx, &mut m.sites, &widens));
                wi[j - 1].clone().unwrap_or_else(|| vec![from])
            }
            false => vec![from],
        };
        found.push(Widening {
            from,
            to,
            span,
            within,
            unwraps,
            void_only,
            vals,
            froms,
        });
    }
    // A widened value hides parameters where the value it was made of may.
    let mut live: Vec<bool> = hides.iter().map(|h| !widened(h)).collect();
    loop {
        let mut grown = false;
        for k in 0..hides.len() {
            if live[k] {
                continue;
            }
            let h = &hides[k];
            let from = found.iter().find(|w| w.span == h.span && w.to == h.ty);
            live[k] = from.is_none_or(|w| m.meets(cx, w, (&hides, &live), true).is_some());
            grown |= live[k];
        }
        if !grown {
            break;
        }
    }
    for w in &found {
        if let Some(h) = m.meets(cx, w, (&hides, &live), false) {
            let at = (w.from, w.to, w.span, w.within);
            report(cx, at, (h.ty, h.span, h.within));
        }
    }
}

/// A widening (`Event::Widen`) as the pass reads it, with what the widened value may be.
struct Widening {
    from: TyId,
    to: TyId,
    span: Span,
    within: Option<DefId>,
    unwraps: bool,
    /// It adds only `void` parameters.
    void_only: bool,
    vals: Vec<Val>,
    /// `from` at each instantiation of the body it is in.
    froms: Vec<TyId>,
}

/// The types `check` matches hides and widenings at, computed on first use.
struct Matcher {
    /// Each hide's type and the body it is made in.
    items: Vec<(TyId, Option<DefId>)>,
    insts: Option<Vec<Option<Vec<TyId>>>>,
    widen_insts: Option<Vec<Option<Vec<TyId>>>>,
    boxed: Option<Vec<TyId>>,
    sites: Sites,
}

impl Matcher {
    /// A hide of `hides` that is `live` and may have made the value `w` widens, when that loses
    /// arguments; `any`: also when `w` passes every argument on to its rest entry.
    fn meets<'h>(
        &mut self,
        cx: &mut Ctx,
        w: &Widening,
        (hides, live): (&'h [Hidden], &[bool]),
        any: bool,
    ) -> Option<&'h Hidden> {
        let void_only = w.void_only && !any;
        for v in &w.vals {
            for (k, h) in hides.iter().enumerate().filter(|(k, _)| live[*k]) {
                // A rest wrapper's rest function gets every argument of a widening that unwraps it.
                if !any && h.unwrap != Unwrap::No && w.unwraps {
                    continue;
                }
                let hit = match *v {
                    Val::Fn(c) => h.closure == Some(c) && (h.rest || !void_only),
                    Val::At(s) => {
                        h.span == s
                            && h.unwrap != Unwrap::Widened
                            && self.hits(cx, k, h, None, void_only)
                    }
                    Val::Unknown => {
                        may_be_same(cx, h.ty, w.from, 0)
                            && self.hits(cx, k, h, Some(&w.froms), void_only)
                    }
                };
                if hit {
                    return Some(h);
                }
            }
        }
        None
    }

    /// May the `k`th hide `h` make the widened value: a type it is made at may be one of
    /// `froms` (when the value isn't known to be what `h` makes), and a dynamic one may hold a
    /// function taking more parameters?
    fn hits(
        &mut self,
        cx: &mut Ctx,
        k: usize,
        h: &Hidden,
        froms: Option<&[TyId]>,
        void_only: bool,
    ) -> bool {
        if !(h.rest || !void_only) {
            return false;
        }
        // A hide in a generic body: the types its instantiations make (`instances`).
        let tys = match instances::has_param(cx, h.ty) {
            true => {
                let items = &self.items;
                let sites = &mut self.sites;
                let insts = (self.insts).get_or_insert_with(|| instances::of(cx, sites, items));
                insts[k].clone()
            }
            false => None,
        };
        let tys = tys.unwrap_or_else(|| vec![h.ty]);
        tys.into_iter().any(|t| {
            froms.is_none_or(|fs| fs.iter().any(|f| may_be_same(cx, t, *f, 0)))
                && (!h.dynamic || {
                    let sites = &mut self.sites;
                    let fns = (self.boxed).get_or_insert_with(|| boxed_fns(cx, sites));
                    (fns.clone().into_iter()).any(|f| may_hide(cx, f, t, void_only))
                })
        })
    }
}

/// A hide (`Event::Hide`) as the pass reads it.
struct Hidden {
    ty: TyId,
    span: Span,
    closure: Option<DefId>,
    dynamic: bool,
    rest: bool,
    unwrap: Unwrap,
    within: Option<DefId>,
}

/// Does a rest array (`unknown[]`) hold each argument a function of type `t` takes?
fn packs(cx: &mut Ctx, t: TyId) -> bool {
    let TyKind::FnPtr { params, .. } = cx.ty.kind(t).clone() else {
        return true;
    };
    params.into_iter().all(|p| cx.rest_holds(p))
}

impl Ctx<'_> {
    /// May a rest array (`unknown[]`) hold a value of type `t`: no lock, C pointer or `Atomic`?
    pub(crate) fn rest_holds(&mut self, t: TyId) -> bool {
        !self.holds_lock(t) && !self.ptr_in_dynamic(t) && self.atomic_value(t).is_none()
    }
}

/// Are the parameters `to` adds to `from`'s all `void` (or `undefined`): a call passes
/// `undefined` for each?
fn adds_only_void(cx: &Ctx, from: TyId, to: TyId) -> bool {
    let (TyKind::FnPtr { params: f, .. }, TyKind::FnPtr { params: t, .. }) =
        (cx.ty.kind(from), cx.ty.kind(to))
    else {
        return false;
    };
    let undefined = |p: TyId| {
        matches!(cx.ty.kind(p), TyKind::Unit)
            || (cx.ty.nothing_of(p).is_some_and(|n| n.has_undefined())
                && cx.ty.opt_payload(p).is_none())
    };
    t.iter().skip(f.len()).all(|p| undefined(*p))
}

/// May function types `a` and `b` be one type: the same parameter and result types, error sets
/// left out, a type parameter standing for any type (module docs)?
fn may_be_same(cx: &mut Ctx, a: TyId, b: TyId, depth: u32) -> bool {
    if a == b || depth > 8 || cx.canon(a) == cx.canon(b) {
        return true;
    }
    match (cx.ty.kind(a).clone(), cx.ty.kind(b).clone()) {
        // A type parameter (or a type made of one) inside a function type stands for any type;
        // two function types still need the same parameter count to be one.
        (TyKind::Param(_) | TyKind::Op(..), _) | (_, TyKind::Param(_) | TyKind::Op(..)) => true,
        (
            TyKind::FnPtr {
                params: pa,
                ret: ra,
                rest: xa,
                ..
            },
            TyKind::FnPtr {
                params: pb,
                ret: rb,
                rest: xb,
                ..
            },
        ) => {
            pa.len() == pb.len()
                && xa == xb
                && pa
                    .iter()
                    .zip(&pb)
                    .all(|(p, q)| may_be_same(cx, *p, *q, depth + 1))
                && may_be_same(cx, ra, rb, depth + 1)
        }
        // A generic function type stands for every instantiation: one of the same arity may be
        // one of them.
        _ if cx.generic_sig(a).is_some() || cx.generic_sig(b).is_some() => {
            arity(cx, a).is_some() && arity(cx, a) == arity(cx, b)
        }
        // Other types mentioning a type parameter (`T[]`, `Promise<T>`) may be any of theirs.
        _ => depth > 0 && (open(cx, a) || open(cx, b)),
    }
}

/// Does `t` mention a type parameter (or a type computed from one)?
fn open(cx: &Ctx, t: TyId) -> bool {
    let mut found = false;
    cx.ty.visit(t, &mut |k| {
        found |= matches!(k, TyKind::Param(_) | TyKind::Op(..))
    });
    found
}

/// Function type `t` as the message shows it: an error set checking hasn't settled (a
/// callback's expected type, filled in from the call) is left out, as a type written without
/// `throws` shows.
fn shown(cx: &mut Ctx, t: TyId) -> String {
    let error = cx.ty.error;
    let never = cx.ty.never;
    let plain = match cx.ty.kind(t).clone() {
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } if throws == error => cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: never,
            rest,
        }),
        _ => t,
    };
    cx.display(plain)
}

/// The names of the type parameters of body `d`, as its checking shows them.
fn param_names(cx: &Ctx, d: Option<DefId>) -> Vec<String> {
    match d.and_then(|d| cx.info.get(d.0 as usize)) {
        Some(crate::defs::DefInfo::Fn(f)) => f.generics.names.clone(),
        _ => vec![],
    }
}

/// Report widening `from` → `to` at `span` in body `within` of a type `hidden` a function is
/// hidden into at `at` in body `hid_in`; type parameters are shown by the names their bodies
/// give them.
fn report(
    cx: &mut Ctx,
    (from, to, span, within): (TyId, TyId, Span, Option<DefId>),
    (hidden, at, hid_in): (TyId, Span, Option<DefId>),
) {
    // A callback's result checking hasn't settled (`map`'s `U`) is the function's own.
    let to = match (cx.ty.kind(to).clone(), cx.ty.kind(from)) {
        (
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            },
            TyKind::FnPtr { ret: own, .. },
        ) if ret == cx.ty.error => {
            let ret = *own;
            cx.ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            })
        }
        _ => to,
    };
    let names = param_names(cx, within);
    let saved = std::mem::replace(&mut cx.display_params, names);
    let (f, t) = (shown(cx, from), shown(cx, to));
    cx.display_params = param_names(cx, hid_in);
    let h = shown(cx, hidden);
    cx.display_params = saved;
    let d = Diagnostic::error(
        format!(
            "a `{f}` converts to `{t}` by passing it only the first arguments, and this program makes a `{f}` from a function taking parameters `{f}` doesn't list"
        ),
        span,
    )
    .with_label(
        at,
        format!("a function taking more parameters becomes a `{h}` here"),
    )
    .with_note(format!(
        "TypeScript allows both and Node passes a call's arguments on to the function itself; Velt calls a `{f}` with the arguments its type lists, so the function made one here would not get the ones a `{t}` call adds"
    ))
    .with_note(format!(
        "declare the parameters the function reads in `{f}` (optional ones as `x?: T`), or convert the function itself to `{t}`"
    ));
    cx.error(d);
}

/// A function hidden into a type in the program is refused, or gets a rest entry, where a widening
/// of that type is, in whichever module: packages that hide or widen one are not checked in std's
/// unit, before there is a program (`units::at`). That leaves out one with the usual
/// `new Promise<void>((resolve) => setTimeout(resolve, 1))`, whose `resolve` takes a parameter that a
/// `() => void` hides, and not one that writes `() => resolve()`: a finer rule would let it in.
/// The check of a program notes it of the packages with it, so that no unit is tried for them
/// (`units::at::note_fit`).
fn refuse_in_unit(cx: &Ctx, events: &[Event]) {
    use crate::units::at::{self, CONVERTS};
    let files: rustc_hash::FxHashMap<_, usize> = (cx.modules.iter().enumerate())
        .filter(|(_, m)| !m.is_std)
        .map(|(i, m)| (m.file, i))
        .collect();
    let mut found = events.iter().filter_map(|e| {
        let (Event::Hide { span, .. } | Event::Widen { span, .. }) = e;
        files.get(&span.file).copied()
    });
    if !cx.makes_unit() {
        at::note_fit(cx, CONVERTS, found);
    } else if found.next().is_some() {
        at::refuse_packages(format_args!("one of them {CONVERTS}"));
    }
}
