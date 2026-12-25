//! Errors of functions called through `any` (#1938, #2353; hir_encodings.md "Member reads and
//! calls"). A call through `any` (`AnyApply`, `AnyApplyThis`, `AnyCall`) runs whatever function the value holds,
//! which may throw, as in JavaScript. A read (`AnyGet`) runs a getter, which may too: counted in a
//! program with a getter that may throw ([`FnCx::count_any_read`]). Sema can't tell which, so in a program that converts to
//! `any` a value holding a function that throws (a function value, a closure, a method or
//! accessor of a class or object, in the value itself or in its fields, elements and options),
//! every such call in a user module throws `any` ([`FnCx::any_call_op`], a
//! `ThrowSrc::AnyCall`), and lowering carries the function's error back from the slot to the
//! caller's `catch` (velt_vir `lower/any_member.rs`, status `ST_THREW`).
//!
//! Whether the program does is a fact of the whole program: what a function throws is known
//! once inference ends. A type committed while bodies are checked (a `catch` variable's, a
//! closure's errors, a sort) asks earlier ([`Ctx::any_calls_now`]): yes once user code
//! called through `any` and converted to `any` a value holding a function known to throw then
//! (`AnyNow::live`), else no (`AnyNow::dead`). After inference [`note`] decides from the whole
//! program, as `FnTypeSeeds::any_calls_throw`: when no committed type said no, inference and
//! its checks run again with the flag in the same check (`infer_all`, [`Before`]); otherwise
//! the program is checked again with it, like the sets of function types written without
//! `throws` (`fn_types`). An early yes that the whole program doesn't confirm, or that leaves the check
//! without the flag unable to tell its own `any` from the committed types' (`AnyNow::unclear`),
//! checks the program again from clean seeds, finding the flag after inference only
//! (`FnTypeSeeds::no_early`). A program that converts no throwing function to `any`, or calls
//! nothing through `any` in its own code, is checked and compiled as before.
//!
//! The errors that calls through `any` add are never a compile error, and never change where an
//! error goes that a program without them catches. A report of the `any` is dropped
//! ([`Ctx::any_call_report`]) where lowering can send what the `any` holds on as the allowed
//! error type; where it can't, or where the check has other errors (a `catch` variable that is
//! an `any` now), the program is checked again without the flag, and then with it but for the
//! functions the errors come from ([`Ctx::without_any_calls`], `any_call_fns`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_modules::ANY_CALL_MODULES;
use velt_common::Span;

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{self, TyId, TyKind};

/// The class of an iterator helper.
const HELPER: &str = velt_common::std_item!(lang_map_iterator_helper, "IteratorHelper");

/// How many types the search looks at, at most: a program past it counts as converting a
/// throwing function (a call through `any` throws `any`, which is always sound).
pub(crate) const MAX_TYPES: usize = 1 << 14;

/// How many generic classes and object types deep the search follows fields and methods, at
/// most, with the type arguments of each: a method of `Box<T>` that returns a `Box<{ value: T }>` makes a
/// deeper type at each step, and each costs more to make (#4883). A program past it counts as
/// [`MAX_TYPES`] does.
pub(crate) const MAX_NESTING: u32 = 64;

/// How large, written out, a type the search reaches may be ([`larger_than`]): a method of
/// `T<X>` that returns a `T<[X, X]>`, `T<[X, X, X]>` or `T<{ a: X; b: X }>` multiplies its type
/// at each step, and the walks over a type's parts (substitution's canonical object types, which
/// are named by their written form; `has_error`) take time in its written-out size (#4906). A
/// program past it counts as [`MAX_TYPES`] does.
pub(crate) const MAX_TYPE_SIZE: usize = 1 << 12;

/// Is `t`, written out, made of more than `most` types? Its parts are its type arguments,
/// elements and payloads, and an object type's fields (an object type made by substitution holds
/// its parts there, `{ a: X; b: X }` at a deeper `X`). Each type is measured once, so the count
/// costs a visit per distinct type, however often a part appears; a type that reaches itself
/// (a recursive object type) counts no more through itself.
pub(crate) fn larger_than(cx: &Ctx, t: TyId, most: usize) -> bool {
    type_size(cx, t, most) > most
}

/// How many types `t`, written out, is made of ([`larger_than`]); `most + 1` for one of more.
pub(crate) fn type_size(cx: &Ctx, t: TyId, most: usize) -> usize {
    fn size(cx: &Ctx, t: TyId, most: usize, memo: &mut FxHashMap<TyId, usize>) -> usize {
        if let Some(&s) = memo.get(&t) {
            return s;
        }
        memo.insert(t, 0);
        let k = cx.ty.kind(t);
        let mut parts = crate::types::children(k);
        if let TyKind::Adt(d, _) = k {
            if let Some(a) = cx.adt(*d).filter(|a| a.kind == hir::AdtKind::Anon) {
                parts.extend(a.fields.iter().map(|f| f.ty));
            }
        }
        let mut s = 1usize;
        for p in parts {
            s = s.saturating_add(size(cx, p, most, memo));
            if s > most {
                break;
            }
        }
        let s = s.min(most + 1);
        memo.insert(t, s);
        s
    }
    size(cx, t, most, &mut FxHashMap::default())
}

impl FnCx<'_, '_> {
    /// Is `h` a promise that rejects with the `any` of calls through `any`, where a promise of the
    /// same value is expected that rejects with less (`(key) => load(key)` as a `(key: string) =>
    /// Promise<T, Error>`)? Never a compile error, as where such an error leaves a function
    /// ([`Ctx::any_call_report`]): lowering sends it on where the promise settles (velt_vir
    /// `async_fn/widen.rs`), or reports it as uncaught.
    pub(crate) fn rejects_any_call(&mut self, h: &hir::Expr, exp: TyId) -> bool {
        let ty = &self.cx.ty;
        let (&TyKind::Promise(v, e), &TyKind::Promise(w, f)) = (ty.kind(h.ty), ty.kind(exp)) else {
            return false;
        };
        let less = v == w && e != f && !ty.is_bottom(f);
        less && self.cx.any_type() == Some(e) && self.cx.any_call_report(h.span, e, Some(f))
    }

    /// Call `i` through an `any` (`AnyApply`, `AnyApplyThis` or `AnyCall`): in a user module of a program that
    /// converts a throwing function to `any` (module docs), it throws `any`; so does one in a
    /// standard library module that calls through `any` on its caller's behalf
    /// (`ANY_CALL_MODULES`).
    pub(crate) fn any_call_op(
        &mut self,
        i: hir::Intrinsic,
        args: Vec<hir::Expr>,
        ty: TyId,
        span: Span,
    ) -> hir::Expr {
        self.count_any_call(i, &args, span);
        self.any_op(i, args, ty, span)
    }

    /// Operation `i` through an `any` throws `any`, where it does ([`Self::any_call_op`]).
    pub(super) fn count_any_call(&mut self, i: hir::Intrinsic, args: &[hir::Expr], span: Span) {
        let user = !self.cx.scopes[self.module].is_std;
        let path = self.cx.modules[self.module].path.as_str();
        if user || ANY_CALL_MODULES.contains(&path) {
            // Such a module's calls are the program's own (a program that loads `ThisFn`
            // calls through `any` with its helpers).
            self.cx.fn_sites.any_calls = true;
            // The keys glue is called with (`instantiation_cycles::any_growth`), as lowering
            // notes them: a literal key by its text, any other key as every name.
            if matches!(i, hir::Intrinsic::AnyCall) {
                match args.get(1).map(|k| &k.kind) {
                    Some(hir::ExprKind::Lit(hir::Lit::Str(name))) => {
                        let name = name.to_string();
                        self.cx.method_facts.glue_keys.insert(name);
                    }
                    _ => self.cx.method_facts.computed_glue = true,
                }
            }
            // Whether they throw is the program's: its check by units checks such a body of
            // std's again (`units::glue`).
            if let (crate::units::Stage::Std, Some(d)) = (self.cx.units_stage, self.body_def) {
                self.cx.glue_bodies.insert(d);
            }
            // In a closure whose function type can take no `any` error, the error leaves only to
            // a `catch` in it; else it is reported as uncaught where it is thrown, as in a
            // program that converts no throwing function (`any_threw_check`): such a closure
            // compiles as it does there.
            // So is it in a function or a `try` whose calls through `any` are off
            // (`throws::any_call_fns`).
            let kept = self.any_errors_kept();
            let off = self.cx.fn_sites.seeds.any_calls_off;
            if !off && !kept && self.cx.any_type().is_some() {
                // One source per list: a body's calls through `any` throw the same `any`, or
                // all nothing ([`Ctx::any_calls_now`]).
                let list = self.f.tries.last().unwrap_or(&self.f.uncaught);
                let seen = |s: &ThrowSrc| matches!(s, ThrowSrc::AnyCall(_));
                if !list.iter().any(seen) {
                    self.throw_src(ThrowSrc::AnyCall(span));
                }
            } else if !off {
                self.note_any_off();
            }
        }
    }

    /// Do the errors of calls through `any` stay in what is being checked: a closure whose function
    /// type can take none, or a function or `try` where such calls are off?
    pub(crate) fn any_errors_kept(&self) -> bool {
        (self.f.any_calls_kept && self.f.catch_depth == 0) || self.any_calls_off_here()
    }

    /// Does the error type `t` a closure is checked against leave out `any` (a function type
    /// written without `throws`, before its inferred errors include it, or one whose `throws`
    /// names other types)?
    pub(crate) fn allows_no_any(&mut self, t: TyId) -> bool {
        let Some(any) = self.cx.any_type() else {
            return false;
        };
        // An error set inferred from what is stored into the type takes the `any` too.
        if self.cx.mentions_err_var(t) {
            return false;
        }
        self.cx.error_outside(Some(t), Some(any)).is_some()
    }
}

impl super::FnSites {
    /// Does user code call through `any`, or take a promise out of one, whose `await` then
    /// throws what the promise rejects with?
    fn uses_any(&self) -> bool {
        self.any_calls || self.any_promises
    }
}

impl Ctx<'_> {
    /// Do the calls through `any` throw `any` in this check's inference and the checks after
    /// it: its seeds say so, or its inference found it ([`note`]).
    pub(crate) fn any_calls_flagged(&self) -> bool {
        let s = &self.fn_sites;
        s.seeds.any_calls_throw || s.any_now.flagged
    }

    /// Do the calls through `any` throw `any` for a type committed now, while bodies are
    /// checked (a `catch` variable's type, a closure's errors, a promise's, a sort)? Yes when
    /// the seeds say so, or once user code called through `any` and converted to `any` a value
    /// holding a function known to throw (`live`). Otherwise no, and the check remembers it
    /// (`dead`): a program found to convert a throwing function and call through `any` after
    /// all is checked again with the flag ([`note`]).
    pub(crate) fn any_calls_now(&mut self) -> bool {
        let s = &self.fn_sites;
        if s.seeds.any_calls_throw || s.any_now.live || s.any_now.flagged {
            return true;
        }
        if s.seeds.any_calls_off {
            return false;
        }
        // Looking at `held` checks bodies, whose types are committed as nothing too. Until user
        // code calls through `any`, no call throws: a program that never does is not flagged.
        let looking = s.any_now.deciding;
        let new = s.any_now.held.len() > s.any_now.tried;
        if !looking && !s.seeds.no_early && s.uses_any() && new {
            let new = s.any_now.held[s.any_now.tried..].to_vec();
            self.fn_sites.any_now.tried = self.fn_sites.any_now.held.len();
            self.fn_sites.any_now.deciding = true;
            let live = holds_throwing(self, &new, true);
            self.fn_sites.any_now.deciding = false;
            if live {
                self.fn_sites.any_now.live = true;
                crate::timings::mark("mark: any_calls found while checking");
                return true;
            }
        }
        self.fn_sites.any_now.dead = true;
        false
    }

    /// User code converts a value of type `t` to `any` (or `unknown`, `object`, `Function`):
    /// what [`Ctx::any_calls_now`] looks at. Types with type parameters are left to [`note`],
    /// which sees each instance.
    pub(crate) fn note_any_held(&mut self, t: TyId) {
        let s = &self.fn_sites;
        if s.seeds.any_calls_throw || s.seeds.any_calls_off || s.any_now.live {
            return;
        }
        if s.seeds.no_early || self.has_type_params(t) || s.any_now.held.contains(&t) {
            return;
        }
        self.fn_sites.any_now.held.push(t);
    }

    /// Is the closure at `span` the comparator of a typed sort whose errors a check still finds?
    /// It throws them rather than keep them: that check has the sort take comparators that may
    /// throw ([`Self::any_sort_found`], #4505).
    pub(crate) fn sort_takes_errors(&self, span: Span) -> bool {
        !self.fn_sites.is_last() && self.fn_sites.sort_cmps.contains(&span)
    }

    /// The comparator at `span` of a typed array's `sort` or `toSorted` call that sorts as
    /// before (`FnSites::sort_cmps`) throws `m`, which the comparator type of that sort does not
    /// allow: when `m` is `any` (it calls what calls through `any`), the program is checked
    /// again with the call sorting as an `any[]`'s comparators that may throw do, which sends
    /// the error to the caller (`body/expr/in_place_chain.rs`), and this check's report is
    /// dropped. True when so. So when `m` is the `ReferenceError` of a `const` read before its
    /// declaration: a `catch` around the sort takes it, as in JavaScript (#4505), where
    /// stopping the reads (`throws::tdz_stops`) would end the program.
    pub(crate) fn any_sort_found(&mut self, span: Span, m: TyId) -> bool {
        self.sort_error(m) && self.throwing_sort_found(span)
    }

    /// The comparator at `span` of a sort that sorts as before throws an error a `catch` around
    /// the sort takes in JavaScript: checked again as [`Self::any_sort_found`] says, whatever the
    /// error. True when so.
    pub(crate) fn throwing_sort_found(&mut self, span: Span) -> bool {
        let sites = &mut self.fn_sites;
        if sites.is_last() || !sites.sort_cmps.contains(&span) {
            return false;
        }
        sites.found.any_sorts.insert(span);
        sites.grew = true;
        true
    }

    /// Does a typed sort's comparator that throws `m` sort as an `any[]`'s comparators that
    /// may throw do ([`Ctx::any_sort_found`])? `any`, or the `ReferenceError` of a `const` read
    /// before its declaration in this check.
    pub(crate) fn sort_error(&mut self, m: TyId) -> bool {
        self.any_type() == Some(m)
            || (!self.fn_sites.tdz_thrown.is_empty() && self.is_reference_error(m))
    }

    /// The error type `t` inferred for function `d`, or nothing when `d` is a method glue calls,
    /// which cannot throw (`hooks::cannot_throw`), in a program whose calls through `any` throw:
    /// lowering reports what they throw as uncaught where it leaves the method (velt_vir
    /// `route_error`), as in a program that converts no throwing function. A method the check
    /// without the flag found throwing keeps its error type: it is the compile error it is there
    /// ([`Ctx::without_any_calls`]).
    pub(crate) fn kept_errors(&mut self, d: hir::DefId, t: Option<TyId>) -> Option<TyId> {
        let any = self.any_type();
        if t.is_none() || any.is_none() || !self.any_calls_flagged() {
            return t;
        }
        if !crate::hooks::cannot_throw(self, d) {
            return t;
        }
        let at = self.fn_info(d).name_span;
        // `found` holds the seeds' and what this check's inference without the flag found.
        t.filter(|_| self.fn_sites.found.base_reported.contains(&at))
    }

    /// A report at `key` (a function's span), of the error `m` outside
    /// what is allowed there: the errors that calls through `any` add are never a compile error.
    /// A check of a program that does not convert a throwing function to `any` (`base`) records
    /// where it reports. In a check that does, a report of `any` where that check reported
    /// nothing is dropped: the `any` comes from calls through `any` (a collapsed union with it,
    /// too), and lowering reports it as uncaught where it leaves a function whose type does not
    /// hold it (velt_vir `route_error`), as base does at the call. True when dropped.
    /// `allowed`: the error type at `key`; where lowering can't tell its values from others
    /// ([`Ctx::any_error_sorted`]), the program is checked again without the flag.
    pub(crate) fn any_call_report(&mut self, key: Span, m: TyId, allowed: Option<TyId>) -> bool {
        if !self.any_calls_flagged() {
            // Types committed once the flag was live while bodies were checked hold the `any`
            // already: a report of it may be base's or theirs ([`note`]).
            if self.fn_sites.any_now.live && Some(m) == self.any_type() {
                self.fn_sites.any_now.unclear = true;
            }
            self.fn_sites.found.base_reported.insert(key);
            return false;
        }
        let reported = self.fn_sites.found.base_reported.contains(&key);
        if reported || Some(m) != self.any_type() {
            return false;
        }
        if let Some(t) = allowed.filter(|&t| !self.any_error_sorted(t)) {
            self.fn_sites.found.any_calls_off = true;
            self.any_calls_off_at.get_or_insert((key, t));
        }
        true
    }

    /// Can lowering send an `any` that leaves for error type `t` on as a value of `t` when it
    /// holds one (velt_vir `any_error_into`): an object of a class, by its class id, one of a
    /// generic class nothing extends, a string, a number, a boolean, an enum's member, an array,
    /// a tuple or a value of an object type, by the table of its type? Not a value of an
    /// interface or a function type, nor `null`.
    fn any_error_sorted(&mut self, t: TyId) -> bool {
        self.error_members(t).into_iter().all(|m| {
            let (d, args) = match self.ty.kind(m) {
                TyKind::Str
                | TyKind::Bool
                | TyKind::Int(_)
                | TyKind::Float(_)
                | TyKind::Array(_)
                | TyKind::Tuple(_) => return true,
                TyKind::Adt(d, args) => (*d, args.is_empty()),
                _ => return false,
            };
            let Some(a) = self.adt(d) else {
                return matches!(
                    self.info.get(d.0 as usize),
                    Some(crate::defs::DefInfo::Enum(e)) if !e.is_union
                );
            };
            // An object of a subclass has that one's table, not `MyErr<number>`'s.
            a.kind != hir::AdtKind::Class || args || !self.has_subclass(d)
        })
    }
}

/// After inference: when user code calls through `any` and the program converts a throwing
/// function to `any`, and this check didn't assume it, the check goes on with it (true: the
/// inference and its checks run again, `infer_all`), or, when a type committed while bodies
/// were checked counted the calls through `any` as nothing (`dead`), or the check is checked
/// again anyway, the program is checked again with it (module docs). A check that counted
/// them as `any` while bodies were checked ([`Ctx::any_calls_now`]) of a program found to
/// convert no throwing function, or to call nothing through `any` in its own code, is checked
/// again, finding the flag here only.
pub(super) fn note(cx: &mut Ctx, dead: bool, saved: bool) -> bool {
    let sites = &cx.fn_sites;
    if sites.seeds.any_calls_off || sites.any_now.flagged {
        return false;
    }
    if sites.seeds.any_calls_throw || sites.found.any_calls_throw {
        return false;
    }
    // A program whose own code calls nothing through `any` is not flagged, whatever it converts.
    let throwing = sites.uses_any() && {
        let held = crate::any_iface_sites::held_types(cx);
        holds_throwing(cx, &held, false)
    };
    if !throwing {
        if cx.fn_sites.any_now.live {
            // What this check found rests on the types committed with the `any`.
            cx.fn_sites.found = super::FnTypeSeeds::without_early(&cx.fn_sites.seeds);
            cx.fn_sites.grew = true;
            crate::timings::mark("mark: any_calls found early, wrongly");
        }
        return false;
    }
    cx.fn_sites.found.any_calls_throw = true;
    // The methods glue calls that this check, the program's as it was before it is
    // flagged, finds throwing: the passes that report them don't run in a check that is
    // checked again (`any_call_report`, `kept_errors`).
    let any = cx.any_type();
    for d in cx.unit_fns() {
        if crate::hooks::cannot_throw(cx, d) && throws_some(cx, cx.fn_throws(d)) {
            let at = cx.fn_info(d).name_span;
            cx.fn_sites.found.base_reported.insert(at);
            let t = cx.fn_throws(d);
            let held = match (t, any) {
                (Some(t), Some(a)) => t == a || cx.error_members(t).contains(&a),
                _ => false,
            };
            if cx.fn_sites.any_now.live && held {
                cx.fn_sites.any_now.unclear = true;
            }
        }
    }
    // With the flag live while bodies were checked, the types committed hold the `any`, so
    // this check, inference without the flag, can't tell an `any` of the program's own from
    // theirs where it reports one: the program is checked again as one without the flag,
    // finding it after inference only, as before.
    if cx.fn_sites.any_now.unclear && !cx.fn_sites.is_last() {
        cx.fn_sites.found = super::FnTypeSeeds::without_early(&cx.fn_sites.seeds);
        cx.fn_sites.grew = true;
        crate::timings::mark("mark: any_calls checked again (an unclear report)");
        return false;
    }
    if dead || !saved || cx.fn_sites.grew || cx.fn_sites.is_last() {
        let s = &cx.fn_sites;
        crate::timings::mark(if dead {
            "mark: any_calls checked again (a type committed without)"
        } else if s.grew {
            "mark: any_calls checked again (another round anyway)"
        } else if cx.units {
            "mark: any_calls checked again (by units)"
        } else {
            "mark: any_calls checked again (the last round)"
        });
        cx.fn_sites.grew = true;
        return false;
    }
    cx.fn_sites.any_now.flagged = true;
    crate::timings::mark("mark: any_calls flagged in the check");
    true
}

/// What inference and the checks after it change, saved before them when the check may go on
/// with the flag ([`note`]): they run again from it. The sites hold what the error-set
/// variables were solved to (`throws::vars`) and what the checks found for the next check.
pub(super) struct Before {
    diags: usize,
    throw_checks: Vec<super::ThrowCheck>,
    impl_checks: Vec<super::ThrowCheck>,
    iface_generators: Vec<(hir::DefId, String)>,
    sites: Box<super::FnSites>,
}

impl Before {
    /// The state before inference, when [`note`] may go on with the flag: the program calls
    /// through `any` in user code, no type committed while bodies were checked counted them
    /// as nothing, and it is checked as a whole (not by units, whose finished units hold
    /// error types inference raises: `units::raised`).
    pub(super) fn save(cx: &Ctx) -> Option<Before> {
        let s = &cx.fn_sites;
        let plain = !s.seeds.any_calls_off && !s.seeds.any_calls_throw && !s.any_now.flagged;
        if !plain || !s.uses_any() || s.any_now.dead || s.grew || cx.units {
            return None;
        }
        Some(Before {
            diags: cx.diags.len(),
            throw_checks: cx.throw_checks.clone(),
            impl_checks: cx.object_impls.throw_checks.clone(),
            iface_generators: cx.iface_generators.clone(),
            sites: Box::new(s.clone()),
        })
    }

    /// Back to the state saved, keeping where the checks without the flag reported, and with
    /// the flag (`base_reported`, `any_calls_throw`, `AnyNow::flagged`).
    pub(super) fn restore(self, cx: &mut Ctx) {
        cx.diags.truncate(self.diags);
        cx.throw_checks = self.throw_checks;
        cx.object_impls.throw_checks = self.impl_checks;
        cx.iface_generators = self.iface_generators;
        let reported = std::mem::take(&mut cx.fn_sites.found.base_reported);
        cx.fn_sites = *self.sites;
        cx.fn_sites.found.base_reported = reported;
        cx.fn_sites.found.any_calls_throw = true;
        cx.fn_sites.any_now.flagged = true;
    }
}

impl Ctx<'_> {
    /// After inference: a check that converted an `any` to a type with a promise in it, of a
    /// program found to hold as `any` a promise that may reject, or a function that returns one,
    /// is checked again with `any`'s errors for them ([`Ctx::seed_held_promises`]). So is one
    /// whose own code calls `then`, `catch` or `finally` through `any`, where a function that
    /// throws makes such a promise.
    pub(crate) fn note_held_promises(&mut self) {
        let s = &self.fn_sites;
        if s.held_promises.is_empty() || s.seeds.any_rejects || s.is_last() {
            return;
        }
        let held = crate::any_iface_sites::held_types(self);
        let calls = &self.method_facts;
        let chained = calls.computed_glue
            || ["then", "catch", "finally"]
                .iter()
                .any(|n| calls.call_names.contains(*n));
        let rejects = holds(self, &held, false, Holds::Rejecting)
            || chained && holds(self, &held, false, Holds::Throwing);
        if rejects {
            self.fn_sites.found.any_rejects = true;
            self.fn_sites.grew = true;
            // What the next check would find at first: an `await` of one throws, and where they
            // are written.
            if !self.fn_sites.seeds.any_calls_off {
                self.fn_sites.found.any_calls_throw = true;
                self.seed_held_sites();
                self.seed_loose_promises();
                // With sites seeded the next check has no error-set variables: it starts from the
                // sets this one solved (as `checks::check_all` does for the sites seeded before).
                if self.fn_sites.use_vars && !self.fn_sites.vars.is_empty() {
                    self.var_seeds();
                }
            }
        }
    }
}

/// What [`holds`] looks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// A function that throws, or a promise that rejects.
    Throwing,
    /// A promise that rejects, or a function that returns one.
    Rejecting,
}

/// [`holds`] a function that throws.
fn holds_throwing(cx: &mut Ctx, held: &[TyId], now: bool) -> bool {
    holds(cx, held, now, Holds::Throwing)
}

/// Does a value of one of the types `held` hold a function that throws (`what`): itself, its fields,
/// elements, options and results, a class's methods and accessors and those the program's
/// subclasses of it add (its object may be of one; their overrides share their error type:
/// `groups`), the implementations of an interface?
fn holds(cx: &mut Ctx, held: &[TyId], now: bool, what: Holds) -> bool {
    let rejecting = what == Holds::Rejecting;
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut subclasses: Option<Vec<(hir::DefId, hir::DefId)>> = None;
    // Each type with how many generic classes and object types deep it was reached.
    let mut work: Vec<(TyId, u32)> = held.iter().map(|&t| (t, 0)).collect();
    // What the type taken holds, at its depth; the parts of a class or object type with type
    // arguments are one deeper.
    let (mut todo, mut deeper): (Vec<TyId>, Vec<TyId>) = (vec![], vec![]);
    while let Some((t, n)) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        if seen.len() > MAX_TYPES || n > MAX_NESTING || larger_than(cx, t, MAX_TYPE_SIZE) {
            return true;
        }
        let k = cx.ty.kind(t).clone();
        if let TyKind::Adt(d, _) = k {
            let all = subclasses.get_or_insert_with(|| program_subclasses(cx));
            for s in all.iter().filter(|p| p.0 == d).map(|p| p.1) {
                if class_throws(cx, s, now, what, &mut deeper) {
                    return true;
                }
            }
        }
        match &k {
            // The arguments are converted from `any` to the parameter types: not held.
            TyKind::FnPtr { ret, throws, .. } => {
                if !rejecting && known_throwing(cx, Some(*throws), now) {
                    return true;
                }
                work.push((*ret, n));
                continue;
            }
            TyKind::Closure(d) => {
                if (!rejecting || cx.fn_info(*d).is_async) && throwing_fn(cx, *d, now) {
                    return true;
                }
                todo.push(cx.fn_info(*d).ret);
            }
            // A promise that rejects, in a program that takes one out of an `any`: awaiting it
            // throws there (`Ctx::seed_any_promise`).
            &TyKind::Promise(_, e) if rejecting || cx.fn_sites.any_promises => {
                if known_throwing(cx, Some(e), now) {
                    return true;
                }
            }
            // A generator runs the program's body: held as `any`, it throws only when the program
            // can reach its methods through `any` and one of them may throw (`generator_throws`).
            TyKind::Adt(d, args) if cx.generator_class() == Some(*d) => {
                if !rejecting && generator_throws(cx, args) {
                    return true;
                }
                work.extend(args.iter().map(|&a| (a, n)));
                continue;
            }
            // An async generator, in a program that takes one out of an `any`: its `next()`
            // rejects with what its body throws (`Ctx::seed_any_generators`).
            TyKind::Adt(d, args) if cx.casts_async_generators(*d) => {
                if known_throwing(cx, args.get(1).copied(), now) {
                    return true;
                }
                work.extend(args.iter().map(|&a| (a, n)));
                continue;
            }
            // An iterator helper runs the program's callbacks, which throw its `E` (#6787).
            TyKind::Adt(d, args) if cx.prelude_adt(HELPER) == Some(*d) => {
                if !rejecting && known_throwing(cx, args.get(1).copied(), now) {
                    return true;
                }
                work.extend(args.iter().map(|&a| (a, n)));
                continue;
            }
            // A standard library class holds the program's functions only through its type
            // arguments (a `Map`'s values, a `ThisFn`'s function): its private fields and its
            // methods are its own and don't set the flag (when another value sets it, their
            // errors are carried back too). An object type is the shape of the program's values
            // wherever it was first written.
            TyKind::Adt(d, args) if std_class(cx, *d) => {
                work.extend(args.iter().map(|&a| (a, n)));
                continue;
            }
            TyKind::Adt(d, args) => {
                let Some(a) = cx.adt(*d) else {
                    // A union holds what its members hold.
                    let members = cx.union_members(t).unwrap_or_default();
                    work.extend(members.into_iter().map(|m| (m, n)));
                    work.extend(crate::types::children(&k).into_iter().map(|c| (c, n)));
                    continue;
                };
                let base = a.base;
                let mut parts = vec![];
                if class_throws(cx, *d, now, what, &mut parts) {
                    return true;
                }
                for p in parts {
                    deeper.push(subst(cx, p, args));
                }
                deeper.extend(base);
                // Without arguments the parts are types already made: no deeper.
                if args.is_empty() {
                    todo.append(&mut deeper);
                }
            }
            TyKind::Dyn(i, _) if cx.dynamic(t).is_none() => {
                let impls: Vec<TyId> = (cx.impls.iter())
                    .filter(|m| m.iface == *i)
                    .map(|m| m.ty)
                    .collect();
                todo.extend(impls);
            }
            _ => {}
        }
        todo.extend(crate::types::children(&k));
        work.extend(todo.drain(..).map(|c| (c, n)));
        work.extend(deeper.drain(..).map(|c| (c, n + 1)));
    }
    false
}

/// Does a method or accessor of class or object type `d` throw? Else adds what its fields hold and
/// its methods return to `parts`, in the terms of its type parameters.
fn class_throws(
    cx: &mut Ctx,
    d: hir::DefId,
    now: bool,
    what: Holds,
    parts: &mut Vec<TyId>,
) -> bool {
    let Some(a) = cx.adt(d) else { return false };
    let fields: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
    let methods: Vec<_> = (a.methods.values())
        .filter(|m| !m.is_static)
        .map(|m| m.def)
        .collect();
    for m in methods {
        let asked = what == Holds::Throwing || cx.fn_info(m).is_async;
        if asked && (throwing_fn(cx, m, now) || defaults_throw(cx, m, now)) {
            return true;
        }
        parts.push(cx.fn_info(m).ret);
    }
    parts.extend(fields);
    false
}

/// The program's own classes that extend another, each with every class it extends, as
/// (base, class).
fn program_subclasses(cx: &Ctx) -> Vec<(hir::DefId, hir::DefId)> {
    let base_of = |d: hir::DefId| match cx.ty.kind(cx.adt(d)?.base?) {
        TyKind::Adt(b, _) => Some(*b),
        _ => None,
    };
    let mut out = vec![];
    for s in (0..cx.info.len() as u32).map(hir::DefId) {
        if base_of(s).is_none() || crate::any_iface_sites::std_def(cx, s) {
            continue;
        }
        // A chain in error (a class extending itself) ends too.
        let mut cur = s;
        for _ in 0..64 {
            let Some(b) = base_of(cur) else { break };
            out.push((b, s));
            cur = b;
        }
    }
    out
}

/// Does a default of method `m` that its callers fill in throw? A call through `any` places it
/// in the method's entry (`any_defaults`), which then throws it. `now`: as for [`throwing_fn`].
fn defaults_throw(cx: &mut Ctx, m: hir::DefId, now: bool) -> bool {
    let srcs: Vec<ThrowSrc> = (cx.fn_info(m).params.iter())
        .filter_map(|p| p.default.as_ref())
        .filter_map(|d| cx.default_throws.get(&d.span))
        .flatten()
        .cloned()
        .collect();
    !srcs.is_empty() && {
        let t = match now {
            true => super::srcs_now(cx, &srcs),
            false => super::infer::srcs_final(cx, &srcs),
        };
        known_throwing(cx, t, now)
    }
}

/// Is `d` a class or struct of the standard library (not an object type, `AdtKind::Anon`, nor a
/// union)?
pub(crate) fn std_class(cx: &Ctx, d: hir::DefId) -> bool {
    let class = cx
        .adt(d)
        .is_some_and(|a| !matches!(a.kind, hir::AdtKind::Anon));
    class && crate::any_iface_sites::std_def(cx, d)
}

/// `t` with the type arguments `args` of its definition, when it has any.
pub(super) fn subst(cx: &mut Ctx, t: TyId, args: &[TyId]) -> TyId {
    match args.is_empty() {
        true => t,
        false => cx.subst(t, args),
    }
}

/// Does function `d` throw: by its inferred error type, or (`now`, while bodies are checked)
/// by what it is known to throw now, its body checked first if it wasn't.
fn throwing_fn(cx: &mut Ctx, d: hir::DefId, now: bool) -> bool {
    let t = match now {
        true => super::throws_now(cx, d, &[]),
        false => cx.fn_throws(d),
    };
    known_throwing(cx, t, now)
}

/// Is the error type `t` not empty; `now`, while bodies are checked: not empty with what is
/// known now, an error-set variable (`throws::vars`, solved after inference) counting as
/// nothing yet.
fn known_throwing(cx: &mut Ctx, t: Option<TyId>, now: bool) -> bool {
    if now && t.is_some_and(|t| cx.mentions_err_var(t)) {
        let Some(t) = t else { return false };
        let members = cx.error_members(t);
        return members.into_iter().any(|m| !cx.mentions_err_var(m));
    }
    throws_some(cx, t)
}

/// Is the error type `t` (an error-set variable solved) not empty?
fn throws_some(cx: &mut Ctx, t: Option<TyId>) -> bool {
    let t = t.map(|t| match cx.fn_sites.solved.is_empty() {
        true => t,
        false => cx.solved_type(t),
    });
    cx.canon_error(t).is_some()
}

/// Does a generator of type arguments `args`, held as `any`, make calls through `any` throw? Its
/// `next()` and `return()` run its body, which throws its `E` (`args[1]`), and its `throw(e)`
/// throws `e` back unless the body catches it. So: when the program calls `next`, `return` or
/// `throw` through `any` by name, with a computed key, or spreads or destructures an `any` (std's
/// hooks call `next()` on its behalf, `ANY_CALL_MODULES`), and either `E` may hold an error or the
/// program calls `throw` or `return` (a body that calls its own `return` through `any` gets
/// JavaScript's `TypeError: Generator is already running`, std/prelude/iter.velt). A program
/// that only holds a generator as `any` (prints it, passes it on) keeps its calls through `any`
/// as they were (#4466). A generator that takes values (an `N`) and a program that calls `next`
/// through `any`: a value its `yield` can't take is a `TypeError`.
fn generator_throws(cx: &Ctx, args: &[TyId]) -> bool {
    let names = &cx.method_facts.call_names;
    let calls_throw = names.contains("throw");
    let calls_return = names.contains("return");
    let reached = calls_throw
        || names.contains("next")
        || names.contains("return")
        || cx.method_facts.computed_calls()
        || cx.method_facts.any_iterated;
    let body_throws = args
        .get(1)
        .is_none_or(|&e| !matches!(cx.ty.kind(e), TyKind::Never));
    // A generator that takes values (an `N`): `next(v)` with a `v` its `yield` can't take throws a
    // `TypeError` (std/prelude/iter.velt `nextRejected`).
    let takes_values = (names.contains("next") || cx.method_facts.computed_calls())
        && args
            .get(2)
            .is_some_and(|&n| !matches!(cx.ty.kind(n), TyKind::Never));
    reached && (body_throws || calls_throw || calls_return || takes_values)
}
