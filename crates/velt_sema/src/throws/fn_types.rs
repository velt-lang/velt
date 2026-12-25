//! Inferred error types of function types written without `throws` (https://veltlang.com/docs/reference/errors/
//! "Dynamic calls").
//!
//! Every function type written without a `throws` clause in a user module is a *site*, and so
//! is each trap of std/proxy's `ProxyHandler` (a trap may throw, as in JavaScript). When a
//! closure that throws is used as a value of a function type that does not allow its errors,
//! the sites that type may come from (matched structurally, a site's type parameters matching
//! anything, error parts ignored) get the closure's errors ([`Ctx::seed_fn_sites`]). When some
//! site's set grew, the program is checked again (`crate::check_on_current_thread`) with each
//! site resolved as if `throws <its set>` were written there (`Ctx::resolve_type`), until no set
//! grows. A program that stores no throwing closure into such a type is checked once.
//!
//! The sets outlive one check, whose interned types they can't use: an error type is kept as a
//! [`Portable`] type, classes and interfaces (`unknown` is one) by `DefId` and declaration span
//! (collected before any body is checked, so the same in every check of one program).

mod call_sites;
mod codec;
mod field_sites;
mod portable;
mod rename;
mod rounds;
mod site_match;
#[cfg(test)]
mod untyped_let_tests;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;
use velt_syntax::ast;

pub(crate) use portable::Portable;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// What each site throws, by the span of its written function type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FnTypeSeeds {
    pub(super) sites: FxHashMap<Span, Vec<Portable>>,
    /// The error types the previous check inferred for the functions declared before any body
    /// is checked, by `DefId` and declaration span: what a recursive call counts while the
    /// callee is still being checked ([`Ctx::recursion_hint`]).
    pub(super) hints: FxHashMap<DefId, (Span, Vec<Portable>)>,
    /// The error types the previous check inferred for interface method slots that a body read
    /// before the implementations converted to the interface were found (an object literal
    /// converted in code checked later), by interface `DefId` and slot, with the interface's
    /// declaration span: a call through the slot counts them from the start
    /// ([`Ctx::slot_hint`]).
    pub(super) slots: FxHashMap<(DefId, u32), (Span, Vec<Portable>)>,
    /// The same for the interfaces made of intersections' object parts while bodies are checked
    /// (`P & { extra: string }`, `crate::intersection_members`), which each check makes anew: by
    /// the part as written.
    pub(super) part_slots: FxHashMap<(String, u32), Vec<Portable>>,
    /// The sites closures were created for, by the closures' spans, found through the
    /// variable of the function type each was checked against: a check without variables
    /// knows them only from here. Closures made at one span (a signature's adapters) each pick
    /// the one their type is an instance of (`Ctx::closure_sites_for`, #3033; unit-tested in
    /// `fn_flows`, an end-to-end golden waits on #3038: #3042).
    pub(super) closure_targets: FxHashMap<Span, Vec<Span>>,
    /// The names of interface methods the program writes as properties (`crate::iface_method_writes`):
    /// an object literal's function property of such a name is a site from the next check on,
    /// so what is assigned to the method reaches the field storing it.
    pub(crate) methods: FxHashSet<String>,
    /// Check with the sets written in, without variables (`throws::vars`).
    no_vars: bool,
    /// The sites of std/proxy's `ProxyHandler` traps the previous check met.
    pub(super) proxy_sites: FxHashSet<Span>,
    /// Check without any variable, also for the traps (`FnSites::doubted`).
    exact: bool,
    /// The program converts to `any` a function that throws (`throws::any_calls`): a call
    /// through `any` in a user module throws `any`.
    pub(crate) any_calls_throw: bool,
    /// The comparators of a typed array's `sort` / `toSorted` that the previous check found to
    /// throw `any` (calling what calls through `any`) or the `ReferenceError` of a `const` read
    /// before its declaration (#4505), by span: they sort as an `any[]`'s comparators that may
    /// throw do (`body/expr/in_place_chain.rs`).
    pub(crate) any_sorts: FxHashSet<Span>,
    /// The parameters (by name span) whose function may give back a wrapper as the type of what it
    /// is given for them, as the types of the previous checks have it (`throws::wrappers::found`).
    pub(crate) wrappers: FxHashSet<Span>,
    /// The calls (by span) that give a wrapper back without its errors (`Ctx::without_wrappers`).
    pub(crate) wrappers_off: FxHashSet<Span>,
    /// By units, std's functions with a `catch` whose `try` throws more than std's unit found, as
    /// the previous check inferred it for the program: checked again (`crate::units::glue`).
    pub(crate) std_catches: FxHashSet<DefId>,
    /// Where the checks before the program was flagged reported errors (`Ctx::any_call_report`).
    pub(crate) base_reported: FxHashSet<Span>,
    /// The program is checked as one that converts no throwing function to `any`, whatever it
    /// converts (`Ctx::without_any_calls`).
    pub(super) any_calls_off: bool,
    /// The functions (by declaration span) and `try` bodies whose calls through `any` throw
    /// nothing (`throws::any_call_fns`).
    pub(crate) any_calls_off_in: FxHashSet<Span>,
    /// The functions (by declaration span) that throw nothing in a check with `any_calls_off`
    /// and are only called by name: a call of one in `any_calls_off_in` throws nothing.
    pub(crate) any_calls_only: FxHashSet<Span>,
    /// In a check with `any_calls_off`: where the check before it reported errors, and the
    /// functions it refused (`FnSites::proxy_refused`), from which the next one's
    /// `any_calls_off_in` is found when this one reports no error.
    pub(super) any_calls_from: Option<(Vec<Span>, FxHashSet<Span>)>,
    /// How many checks had an `any_calls_off_in`.
    pub(super) any_calls_tried: u32,
    /// A typed proxy's field reads throw nothing, their trap's error ending the process as
    /// uncaught (`Ctx::without_proxy_fields`).
    pub(crate) proxy_fields_off: bool,
    /// The functions (by declaration span) whose typed proxy field reads throw nothing: each
    /// was refused as a value where a function type allows no throw (`Ctx::without_proxy_fields`).
    pub(crate) proxy_fields_off_in: FxHashSet<Span>,
    /// A check that found the flag while bodies were checked, and the program converting no
    /// throwing function after all: this one finds it after inference only (`Ctx::any_calls_now`).
    pub(super) no_early: bool,
    /// Sites took `any`'s errors by their type alone (`Ctx::seed_loose_promises`).
    pub(super) any_loose: bool,
    /// No site does: a check in which some did has errors (`Ctx::without_any_calls`).
    pub(super) any_loose_off: bool,
    /// A value the program converts to `any` may hold a generator (`Ctx::any_generators`): an
    /// array pattern on an `any` takes a generator's values one at a time through std's
    /// `AnyTake` (`body/any_take.rs`). Without it, one known only after inference, the pattern
    /// reads by index, as it reads an array, and a program found to hold one is checked again.
    pub(crate) any_generators: bool,
    /// So may one hold a promise that rejects (`Ctx::note_held_promises`): the promises in the
    /// types an `any` is converted to take `any`'s errors.
    pub(super) any_rejects: bool,
    /// Where a promise is taken out of a value of a type parameter's type that an instance can
    /// hold one in (`throws::held_params`): it rejects with an `any`.
    pub(crate) held_in: FxHashSet<Span>,
    /// The late `const`s (by name span) whose reads before the assignment stop the program, as
    /// an uncaught error does, instead of throwing (`throws::tdz_stops`).
    pub(crate) tdz_stops: FxHashSet<Span>,
    /// Where the sets' members were stored from, for diagnostics (`throws::store_origins`).
    pub(super) origins: super::store_origins::StoreOrigins,
    /// By units, where the program's definitions started in the check these sets name them
    /// from (`fn_types::rename`).
    program_from: Option<u32>,
}

/// Where a check stands on `FnTypeSeeds::any_calls_throw` before inference ends, when its
/// seeds don't set it (`throws::any_calls`, `Ctx::any_calls_now`).
#[derive(Clone, Default)]
pub(crate) struct AnyNow {
    /// A body converted to `any` a function known to throw while bodies were checked: the
    /// calls through `any` throw `any` from then on.
    pub(crate) live: bool,
    /// A type was committed while the calls through `any` threw nothing (not `live`): a
    /// program found to convert a throwing function is checked again with the flag.
    pub(crate) dead: bool,
    /// The types user code converted to `any` so far, without type parameters.
    pub(crate) held: Vec<TyId>,
    /// How many of `held` the last look at them saw.
    pub(crate) tried: usize,
    /// Inference found the flag, and this check goes on with it: the inference and checks
    /// after it run again with the calls through `any` throwing `any`.
    pub(crate) flagged: bool,
    /// [`Ctx::any_calls_now`] is looking at `held`: what the functions there throw counts their
    /// calls through `any` as nothing.
    pub(crate) deciding: bool,
    /// With the flag `live`, the check without it reported an `any`, or found a method glue
    /// calls throwing one: base's own, or the types committed with it (`any_calls::note`).
    pub(crate) unclear: bool,
}

/// The sites of one check: the sets it applies and what it found.
#[derive(Clone, Default)]
pub(crate) struct FnSites {
    /// Where the type of the parameter being resolved is written (the experiment in `throws::common`).
    pub common_param: Option<Span>,
    /// The sets this check resolves its sites with.
    pub seeds: FnTypeSeeds,
    /// Every site resolved, with its type (in its own generic context).
    pub(super) sites: Vec<(Span, TyId)>,
    seen: FxHashSet<(Span, TyId)>,
    /// The types of `sites`, and those of them written with type parameters.
    site_types: FxHashSet<TyId>,
    generic_sites: Vec<TyId>,
    /// The sites resolved while a written union's member is (`Ctx::join_site_twins`).
    pub(super) resolving: Option<Vec<Span>>,
    /// The sites each place resolved through where an object type is written
    /// (`Ctx::join_object_sites`).
    pub(super) object_places: FxHashMap<TyId, Vec<Vec<Span>>>,
    /// `sites` by file, as indices into it.
    pub(crate) by_file: FxHashMap<velt_common::FileId, Vec<usize>>,
    /// `seeds` with what this check found added.
    pub(super) found: FnTypeSeeds,
    /// What a check without variables would have added to `found` for the stores the
    /// variables took (`promise_vars`): added to it when the program is checked again.
    pub(super) quiet: FxHashMap<Span, Vec<Portable>>,
    /// The function values (by type) converted in this check into a site its variable names
    /// (`seed_fn_sites`): what they throw has its destination.
    pub(super) var_values: FxHashSet<TyId>,
    /// A user module calls through `any` (`throws::any_calls`).
    pub(crate) any_calls: bool,
    /// One calls `bind`, `call` or `apply` so in a program with proxies: the method of a `Map` or a
    /// `Set` it may hold throws for a wrong `this` (std/lang/proxy/collection.velt).
    pub(crate) fn_methods: bool,
    /// The program's own code has a `catch` clause or a handler of a promise's rejection.
    pub(crate) takes_errors: bool,
    /// A user module converts an `any` to a promise type (`Ctx::seed_any_promise`).
    pub(crate) any_promises: bool,
    /// The promise types an `any` was converted to where no site is known, with the closure
    /// whose `return` it was, if one (`Ctx::seed_loose_promises`).
    pub(super) any_loose: Vec<(Option<Span>, TyId)>,
    /// The closures whose rejections reached the site they were stored into
    /// (`Ctx::bind_stored_fn`).
    pub(super) any_bound: FxHashSet<Span>,
    /// A user body counted a typed proxy's field read as throwing (`FnCx::proxy_field_src`).
    pub(crate) proxy_fields: bool,
    /// A user body counted a write its object may refuse as throwing (`FnCx::view_refusal_src`).
    pub(crate) view_refusals: bool,
    /// Whether a record may be a view of an object, which refuses writes (`throws::record_views`).
    pub(crate) record_views: super::record_views::RecordViews,
    /// The places of `FnTypeSeeds::held_in` this check doesn't know of: they reject with nothing.
    pub(crate) held_params: FxHashSet<Span>,
    /// The functions (by declaration span) refused as values where a function type allows no
    /// throw (`FnCx::proxy_fn_refused`).
    pub(crate) proxy_refused: FxHashSet<Span>,
    /// A value refused where a function type allows no throw that `FnCx::proxy_fn_refused`
    /// could not trace to its function (a parameter, a property, a call's result).
    pub(crate) proxy_refused_unknown: bool,
    /// The comparators of typed arrays' `sort` / `toSorted` calls in user modules of this
    /// check, by span, that sort as before: one found to throw `any` is added to the seeds'
    /// `any_sorts` ([`Ctx::any_sort_found`]).
    pub(crate) sort_cmps: FxHashSet<Span>,
    /// What this check finds of `FnTypeSeeds::wrappers`.
    pub(crate) wraps: super::Wraps,
    /// The late `const`s (by name span) a read of which throws its `ReferenceError` in this
    /// check (`throws::tdz_stops`).
    pub(crate) tdz_thrown: FxHashSet<Span>,
    /// The late `const` (by name span) each read of `tdz_thrown` (by span) is of: what a
    /// function's errors take a `ReferenceError` from (`Ctx::tdz_decls_of`).
    pub(crate) tdz_reads: crate::units::codec::lazy_map::LazyMap<Span, Span>,
    /// `ReferenceError`, when this check stopped reads of more late `const`s: the next check
    /// infers its sets without what those reads threw (`throws::tdz_stops`).
    pub(super) tdz_strip: Option<DefId>,
    /// The function type of the last value whose errors were added to the site it is stored
    /// into (`Ctx::fn_throws_differ`): the next check takes them there, so its mismatch here
    /// is no `ReferenceError` to stop (`body::expr::coerce_mismatch`).
    pub(crate) fn_value_seeded: Option<TyId>,
    /// Where this check stands on the flag before inference ends (`throws::any_calls`).
    pub(crate) any_now: AnyNow,
    /// An array pattern on an `any` read by index, this check not knowing of a generator held
    /// as `any` (`FnTypeSeeds::any_generators`).
    pub(crate) any_patterns: bool,
    /// The promises in the types an `any` was converted to, this check not knowing of one held as
    /// `any` that rejects (`FnTypeSeeds::any_rejects`): the sites known for it, else the closure
    /// that returned it, and its type.
    pub(super) held_promises: Vec<(Vec<Span>, Option<Span>, TyId)>,
    /// The value types of those promises, once it knows of one (`hir::Program::any_rejecting`).
    pub(crate) rejecting: Vec<TyId>,
    /// Structural matches of a converted value's errors (its type, the sites, the errors),
    /// added at the end of the check unless the value reached a site through its variable
    /// ([`Ctx::flush_structural`]).
    pub(super) structural: Vec<(TyId, Vec<Span>, Vec<Portable>)>,
    pub(super) grew: bool,
    /// A site's set grew (not only a hint for the next check).
    pub(super) sites_grew: bool,
    /// What a call through a function type may throw beyond its type, for the current `found`.
    pub(super) indirect: FxHashMap<TyId, Option<TyId>>,
    /// The same for a call through a value read from a known site.
    pub(super) indirect_sites: FxHashMap<Span, Option<TyId>>,
    /// The written type of each parameter and field, by the span of its name.
    pub(super) written: crate::units::codec::lazy_map::LazyMap<Span, Span>,
    /// The site the value being checked is stored into (an argument's parameter, a variable's
    /// or a field's type): what a closure created there throws goes into that site only.
    pub target: Option<Span>,
    /// The argument (by its span) of the `push` being checked and the site of its array's
    /// element type (`promise_sites`).
    pub push: Option<(Span, Span)>,
    /// Where each parameter's type is written, by the span of the function type written without
    /// `throws` it belongs to (`fn_flows`: the site of an argument of a call through its value).
    pub(super) param_types: FxHashMap<Span, Vec<Span>>,
    /// The arguments (by their spans) of the call through a function value being checked, each
    /// with where its parameter's type is written.
    pub value_args: Vec<(Span, Span)>,
    /// The result type of an async function is being resolved: its `Promise<T>` rejects with
    /// what the body throws, so it is no site (`promise_sites`).
    pub async_ret: bool,
    /// Where a `Promise<T>` that gets an error-set variable is written (`promise_vars`): the
    /// result of a function type, a function or a closure. Elsewhere (a type argument, a
    /// method's result, a variable's type) a promise type is compared as written, so the sites
    /// there take their errors by checking again.
    pub promise_var_at: Option<Span>,
    /// The result type of a generator function is being resolved: its `Generator<T>` throws
    /// what the body throws, so it is no site (`generator_sites`).
    pub generator_ret: bool,
    /// The open error types of `new Promise` executors being checked and of
    /// `Promise.withResolvers` calls, with the site of each (`promise_sites`).
    pub rejects: Vec<(TyId, Span)>,
    /// Where the type of a field of an object literal's anonymous type is written in its value
    /// (`{ list: [] as Promise<T>[] }`), by def and field (the first literal of that shape).
    pub anon_written: FxHashMap<(DefId, u32), Span>,
    /// Where the body of a type alias is written, by the span of a use of the alias (`const r:
    /// Pages` with `type Pages = Record<string, Promise<string>>`): that use's sites are in the
    /// body (`Ctx::site_in`).
    pub alias_written: crate::units::codec::lazy_map::LazyMap<Span, Span>,
    /// Where the fields of an object type are written, by the type's span: each field's name and
    /// type (`Ctx::note_object_written`).
    pub(super) object_written: FxHashMap<Span, Vec<(String, Span)>>,
    /// Where the object type of a type holding one is written (`{ … }[]`, `Opts<T> | null`).
    pub(super) object_inside: FxHashMap<Span, Span>,
    /// Async closures checked for a function type with a promise member in its result: the
    /// argument's span and the closure's (`promise_sites`).
    pub async_args: Vec<(Span, Span)>,
    /// The closure (by its span) whose `return` without a site is being checked, and what the
    /// promises returned there reject with that its type didn't allow (`promise_sites`).
    pub closure_return: Option<Span>,
    pub closure_rejects: Vec<(Span, TyId)>,
    /// The site each closure (by its span) was created for.
    pub(super) closure_sites: crate::units::codec::lazy_map::LazyMap<Span, Span>,
    /// The site each closure was created for by the variable of the function type it was
    /// checked against: exact where spans are shared (a signature's adapters, #3033).
    pub(super) closure_defs: FxHashMap<DefId, Span>,
    /// The closures behind each of `found.closure_targets`, by the closures' span and the site:
    /// a target whose closures were all made by checks that are undone goes with them.
    pub(super) target_defs: FxHashMap<(Span, Span), FxHashSet<DefId>>,
    /// The closures that also stand for those made at other spans (`Ctx::note_shared_closure`).
    pub(super) shared_closures: FxHashMap<Span, Vec<Span>>,
    /// The closures that end in a rest parameter (`(...args) => …`): their function types do.
    pub rest_closures: FxHashSet<DefId>,
    /// Where the values of each site are stored (an argument read from a parameter), so what
    /// is stored into a site is stored into those too.
    pub(super) flows: FxHashMap<Span, Vec<Span>>,
    /// The values stored into sites whose errors are known to come from somewhere.
    pub(crate) value_stores: Vec<super::value_origins::ValueStore>,
    /// Where the types that closures' parameters have from their context are written, by the span
    /// of the parameter's name (`value_origins`).
    pub(super) context_params: FxHashMap<Span, Span>,
    /// Where the function type of an assertion (`f as (x: number) => Promise<T>`) is written, by
    /// the span of the value (`value_origins`).
    pub(super) cast_sites: FxHashMap<Span, Span>,
    /// Where the result types of the closures that write one are written (`value_origins`).
    pub(crate) closure_rets: FxHashMap<DefId, Span>,
    /// The promises that closures without a written result type return, by the closure's span:
    /// where their errors come from and their type (`value_origins`).
    pub(super) closure_returns: FxHashMap<Span, Vec<(super::Origins, TyId)>>,
    /// What the values of each `let` without a type that is no site come with, by the span of its
    /// name (`value_origins`): its type is its initializer's, so no check starts with these.
    pub(super) let_sets: FxHashMap<Span, Vec<Portable>>,
    /// How many errors were added to `found`.
    pub added: usize,
    pub(super) last: bool,
    /// The check has error-set variables (`TyOp::ErrSite`): the program's own sites get one
    /// (`user_vars`), or the traps of std/proxy without a seeded set do. A trap's set grows
    /// through the program's sites and other traps (a `has` trap calling `Reflect.has` throws
    /// what `get` throws), so a variable for each, also in the checks with seeded sets, keeps a
    /// program whose traps throw at the number of checks it needs without proxies.
    pub use_vars: bool,
    /// The program's own sites get variables instead of seeded sets.
    pub user_vars: bool,
    /// The variable of each site, by its span, and the site of each variable.
    pub(super) var_of: FxHashMap<Span, TyId>,
    /// The variables of std/proxy's trap sites (`ProxyHandler`), by number.
    pub(super) trap_vars: FxHashSet<u32>,
    pub vars: Vec<Span>,
    /// The anonymous object defs replaced by the def of their solved shape before lowering
    /// (`Ctx::solved_anon_twins`).
    pub solved_anons: FxHashSet<DefId>,
    /// Each variable's solved error type, once solved (`never` for an empty set).
    pub solved: FxHashMap<TyId, TyId>,
    /// The constraints on the variables (`throws::vars`).
    pub(crate) var_sets: super::vars::VarSets,
    /// The members stores added to variables (`promise_vars`), by variable number.
    pub(crate) stored: Vec<(u32, TyId)>,
    /// The members closures created for sites' types throw into variables, by variable number:
    /// a member a store added first is the closure's too ([`Ctx::note_thrown`]).
    pub(crate) thrown: Vec<(u32, TyId)>,
    /// How many `reject` values of promises whose rejection type is a variable were checked
    /// and not called (`var_known`): what they are called with is not counted.
    pub(crate) reject_values: usize,
    /// Whether every variable's solved set is empty (`None` before they are solved).
    pub(crate) sets_empty: Option<bool>,
    /// The closures created for sites' types found so far (`var_known`).
    pub(crate) site_closures: super::var_known::SiteClosures,
}

impl Ctx<'_> {
    /// The sets to check the program with again when this check reported diagnostics
    /// (`reported`) that may show a variable as nothing, where a check without variables shows
    /// its set (`throws::vars`): with errors, a check without any variable
    /// ([`FnSites::doubted`]); a program that checks, with the solved sets written in
    /// (`FnSites::fallback`), which a check without variables ends with.
    pub(crate) fn checked_again(&mut self, reported: bool) -> Option<FnTypeSeeds> {
        if !reported || !self.fn_sites.shows_vars() {
            return None;
        }
        if crate::error_count(self) > 0 {
            return self.fn_sites.doubted(true);
        }
        self.var_seeds();
        self.fn_sites.grown()
    }

    /// `(params) => ret [throws E]`, with `rest`: `(a: A, ...xs: T[]) => R`, whose last parameter
    /// must have an array or tuple type. After a `Promise` result, `throws E` is the promise's
    /// rejection type (calling an async function never throws; awaiting its promise does).
    /// Without `throws` in a user module, it throws what the throwing closures stored into it
    /// throw (the module docs).
    pub(crate) fn resolve_fn_type(
        &mut self,
        written: &[ast::TypeExpr],
        rest: bool,
        ret: &ast::TypeExpr,
        throws: Option<&ast::TypeExpr>,
        env: &crate::resolve::TyEnv,
        span: Span,
    ) -> TyId {
        let params: Vec<TyId> = match self.type_level.callable_params.contains(&span) {
            true => (written.iter())
                .map(|t| self.resolve_param_form(t, env))
                .collect(),
            false => written.iter().map(|t| self.resolve_type(t, env)).collect(),
        };
        if let (true, Some(&last), Some(w)) = (rest, params.last(), written.last()) {
            // A tuple is its elements (`Types::intern`); a type parameter or `infer` slot is
            // one once it is known.
            let later = matches!(
                self.ty.kind(last),
                TyKind::Tuple(_) | TyKind::Param(_) | TyKind::Op(..)
            );
            if !later && !crate::collect::sigs::rest_param_type(self, w.span, last) {
                return self.ty.error;
            }
        }
        let never = self.ty.never;
        let ret_span = ret.span;
        let throws_clause = throws;
        let err = throws.map(|t| self.resolve_error(t, env));
        // `Promise<T>` with a written `throws E`: the promise rejects with `E` and nothing else
        // (https://veltlang.com/docs/reference/async/ "Errors"), so `E` is what an argument's promise rejects with,
        // not one member of a union with the inferred rejections of a `Promise<T>` site.
        let mut ret = match (promise_payload_written(ret), err) {
            (Some(payload), Some(e)) => {
                let v = self.resolve_type(payload, env);
                let e = self.canon_error(Some(e)).unwrap_or(never);
                self.ty.promise_rejecting(v, e)
            }
            _ => self.resolve_promise_var_at(ret, env),
        };
        let inferred = throws.is_none();
        // A trap of std/proxy gets a variable in every check with variables, unless the previous
        // check seeded its set; the program's own sites only in a check without seeds.
        let gets_var = match self.scopes.get(env.module).is_some_and(|s| s.is_std) {
            true => {
                self.fn_sites.use_vars && !self.fn_sites.seeds.sites.contains_key(&span)
                    || self.frozen_trap_var(span)
            }
            false => self.fn_sites.user_vars,
        };
        let c = crate::throws::common::common();
        let by_rule = c.fns
            && self.common_module(env.module)
            && !(c.nonparam && self.fn_sites.common_param == Some(span));
        let gets_var = gets_var && !by_rule;
        // A `Promise<T>` result written without an error type has a variable of its own
        // (`promise_sites`): the function type's errors are what its promise rejects with, so
        // the function type's site shares it.
        let ret_var = match self.ty.kind(ret) {
            TyKind::Promise(_, e) if gets_var && self.fn_sites.var_of.get(&ret_span) == Some(e) => {
                Some(*e)
            }
            _ => None,
        };
        let err = match (err, ret_var) {
            (Some(e), _) => self.canon_error(Some(e)),
            (None, Some(v)) => {
                self.fn_sites.var_of.insert(span, v);
                Some(v)
            }
            (None, None) if by_rule => self.common_error(),
            (None, None) if gets_var => self.site_var(span, env.module),
            (None, None) => self.site_error(span, env.module),
        };
        let var_site = inferred && err.is_some() && gets_var;
        let inferred = inferred && err.is_some() && !gets_var;
        let err = err.unwrap_or(never);
        let plain_ret = ret;
        // A function returning a promise or a generator rejects with its errors there. A call of
        // a generator function value throws only what its defaults throw, before the generator
        // exists, as in JavaScript (#4470): written without `throws`, a function type returning
        // a generator has a second site for those, at `call_site`, which only the functions
        // stored into it whose calls throw fill (`seed_fn_sites`, through `var_site`).
        let call = match self.rejection_error(ret) {
            Some(_) if throws_clause.is_none() => {
                let key = call_site(span);
                match gets_var {
                    true => self.site_var(key, env.module),
                    false => self.site_error(key, env.module),
                }
            }
            _ => None,
        };
        let throws = match self.rejection_error(ret) {
            Some(e) if err != never => {
                let e = self.join_errors(Some(e), Some(err)).unwrap_or(never);
                ret = self.with_rejection_error(ret, e);
                call.unwrap_or(never)
            }
            Some(_) => call.unwrap_or(never),
            _ => err,
        };
        let t = self.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        });
        if throws_clause.is_some() {
            self.note_written_throws(t, env.module);
        }
        if throws_clause.is_none() {
            self.record_fn_site(span, env.module, t);
            if self.site_module(env.module) && span != Span::DUMMY {
                let at: Vec<Span> = written.iter().map(|w| w.span).collect();
                self.fn_sites.param_types.entry(span).or_insert(at);
            }
        }
        // The type as written is interned here too, as in a check without variables: unions
        // order their members by it (`throws::vars`).
        if var_site {
            let TyKind::FnPtr { params, rest, .. } = self.ty.kind(t).clone() else {
                unreachable!("ICE: a function type");
            };
            let plain = self.ty.intern(TyKind::FnPtr {
                params,
                ret: plain_ret,
                throws: never,
                rest,
            });
            self.fn_sites.var_sets.note_written(t, plain);
        }
        if inferred {
            self.ty.inferred_fns.insert(t);
        }
        t
    }

    /// The type of a `let` declared at `span` in module `module` without a type, from its
    /// initializer's type `t`: a function type is a site too (it may be assigned a closure that
    /// throws), as if written there.
    pub(crate) fn untyped_let_site(&mut self, t: TyId, span: Span, module: usize) -> TyId {
        // A promise or nothing (`let p = cache.get(k)`, a `Promise<T> | undefined`): the promise
        // is the site, as in a `Promise<T> | undefined` written there.
        if let TyKind::Option(inner, n) = *self.ty.kind(t) {
            if matches!(self.ty.kind(inner), TyKind::Promise(..)) {
                let site = self.untyped_let_site(inner, span, module);
                return match site == inner {
                    true => t,
                    false => self.ty.intern(TyKind::Option(site, n)),
                };
            }
        }
        // A promise that can't reject: it rejects with what the promises assigned to it later
        // reject with (`let p = plain(1); p = f(2)`), as a `Promise<T>` written there would.
        // One that rejects already (`let p = cache.get(k)` of a site holding errors) rejects with
        // those and what the promises assigned to it reject with.
        if let TyKind::Promise(v, e) = *self.ty.kind(t) {
            // The site in every check, as a written one is (`promise_site`): what is assigned
            // in a later check still reaches it.
            let s = match self.site_error(span, module) {
                Some(err) => {
                    let all = self.join_errors(Some(e), Some(err)).unwrap_or(err);
                    self.ty.promise_rejecting(v, all)
                }
                None => t,
            };
            self.record_fn_site(span, module, s);
            return s;
        }
        let TyKind::FnPtr {
            params,
            mut ret,
            throws,
            rest,
        } = self.ty.kind(t).clone()
        else {
            return t;
        };
        let never = self.ty.never;
        let rejects = self.rejection_error(ret).is_some_and(|e| e != never);
        if throws != never || rejects {
            return t;
        }
        let Some(err) = self.site_error(span, module) else {
            self.record_fn_site(span, module, t);
            return t;
        };
        let throws = match self.rejection_error(ret) {
            Some(_) => {
                ret = self.with_rejection_error(ret, err);
                never
            }
            None => err,
        };
        let s = self.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        });
        self.record_fn_site(span, module, s);
        self.ty.inferred_fns.insert(s);
        s
    }

    /// The error-set variable of the site at `span` in module `module` (`None` outside user
    /// modules).
    pub(super) fn site_var(&mut self, span: Span, module: usize) -> Option<TyId> {
        if !self.site_module(module) || span == Span::DUMMY {
            return None;
        }
        if let Some(&v) = self.fn_sites.var_of.get(&span) {
            return Some(v);
        }
        let id = self.fn_sites.vars.len() as u32;
        let v = self
            .ty
            .intern(TyKind::Op(crate::hir::TyOp::ErrSite(id), vec![]));
        self.fn_sites.vars.push(span);
        self.fn_sites.var_of.insert(span, v);
        if self.scopes.get(module).is_some_and(|s| s.is_std) {
            self.fn_sites.trap_vars.insert(id);
        }
        Some(v)
    }

    /// A function type without `throws` written at `span` in module `module`, resolved to
    /// `params => ret`: what it throws (`never` when nothing was stored into it that throws),
    /// recording the site.
    pub(crate) fn site_error(&mut self, span: Span, module: usize) -> Option<TyId> {
        if !self.site_module(module) {
            return None;
        }
        let members = self.fn_sites.seeds.sites.get(&span)?.clone();
        let ms: Vec<TyId> = members.iter().filter_map(|p| self.unport(p)).collect();
        self.error_union(&ms)
    }

    /// Are the function types written without `throws` in module `module` sites: a user
    /// module's (not a generated one's: those are its declaration's, #3774), and the traps of
    /// std/lang/proxy's `ProxyHandler`, so a proxy operation throws what its trap throws.
    pub(super) fn site_module(&self, module: usize) -> bool {
        match self.scopes.get(module) {
            None => false,
            Some(_) if self.is_generated_module(module) => false,
            Some(s) if s.is_std => self.modules.get(module).is_some_and(|m| {
                crate::body::expr::proxy::PROXY_MODULES.contains(&m.path.as_str())
            }),
            Some(_) => true,
        }
    }

    /// Record `t` as the type of the site at `span` (a user module's function type written
    /// without `throws`).
    pub(super) fn record_fn_site(&mut self, span: Span, module: usize, t: TyId) {
        if !self.site_module(module) || span == Span::DUMMY {
            return;
        }
        if self.scopes.get(module).is_some_and(|s| s.is_std) {
            self.fn_sites.found.proxy_sites.insert(span);
        }
        self.fn_sites.note_resolved(span);
        if self.fn_sites.seen.insert((span, t)) {
            let i = self.fn_sites.sites.len();
            self.fn_sites.sites.push((span, t));
            if self.fn_sites.site_types.insert(t) && self.has_type_params(t) {
                self.fn_sites.generic_sites.push(t);
            }
            self.fn_sites.by_file.entry(span.file).or_default().push(i);
        }
    }

    /// A closure throwing `err` is used as a value of function type `used_as`, which does not
    /// allow it: add `err` to the sites `used_as` may come from. False when no site matches or
    /// `err` can't be kept (then the use is reported). Any thrown type another check can hold is
    /// kept (`null`, a string, a class), as JavaScript may throw any value.
    pub(crate) fn seed_fn_sites(
        &mut self,
        used_as: TyId,
        err: TyId,
        site: Option<Span>,
        value: Option<TyId>,
    ) -> bool {
        let mut members = vec![];
        for m in self.error_members(err) {
            match self.port_thrown(m) {
                Some(p) => members.push(p),
                None => return false,
            }
        }
        // Where the value is stored is not known, but `used_as`'s error type is the variable of
        // the site it was written at: that site. So an instance of a generic alias, whose site
        // is written in terms of its parameters (`(...args: TArgs) => R` at `[T1]`, which the
        // structural match below can't relate, #3033), takes the value's errors, and no other
        // site does: a value converted into a site (an adapter, a callable's `#call`) flows
        // there.
        let site = site.or_else(|| self.var_site(used_as));
        // Stored into a known site: that one, and the sites its values flow to.
        if let Some(s) = site {
            self.fn_sites.var_values.extend(value);
            self.add_to_site(s, &members);
            return true;
        }
        let matching: Vec<Span> = (self.fn_sites.sites.iter())
            .filter(|(_, g)| self.site_matches(*g, used_as, 0))
            .map(|(s, _)| *s)
            .collect();
        // A value of type `value` (a conversion's source) may also be converted into a site
        // its variable names in this check: then that is where it goes, and a same-shaped site
        // no such value reaches doesn't take its errors (#3054). Decided at the end of the
        // check.
        if let Some(v) = value {
            let found = !matching.is_empty();
            self.fn_sites.structural.push((v, matching, members));
            return found;
        }
        self.add_by_shape(&matching, &members);
        !matching.is_empty()
    }

    /// What a call through a value of function type `t` throws beyond what `t` says: what is
    /// stored into the sites `t` may come from, as found so far (`None` before anything is).
    /// The error types of the functions calling through such a type grow with them, and so
    /// do the sets of the sites those functions are stored into: the sets are propagated in
    /// the inference of one check (`throws::infer_all`), and the program is checked again
    /// once, with them.
    pub(crate) fn indirect_error(&mut self, t: TyId, site: Option<Span>) -> Option<TyId> {
        if self.fn_sites.found.sites.is_empty() {
            return None;
        }
        // A function returning a promise rejects with what is stored into its sites (its type
        // has those errors from the next check on); a call does not throw them.
        if let TyKind::FnPtr { ret, .. } = self.ty.kind(t) {
            if self.rejection_error(*ret).is_some() {
                return None;
            }
        }
        if let Some(s) = site {
            return self.site_set(s);
        }
        if let Some(e) = self.fn_sites.indirect.get(&t) {
            return *e;
        }
        let matching: Vec<Span> = (self.fn_sites.sites.iter())
            .filter(|(_, g)| self.site_matches(*g, t, 0))
            .map(|(s, _)| *s)
            .collect();
        let mut members = vec![];
        for s in matching {
            for p in self
                .fn_sites
                .found
                .sites
                .get(&s)
                .cloned()
                .unwrap_or_default()
            {
                members.extend(self.unport(&p));
            }
        }
        let e = self.error_union(&members);
        self.fn_sites.indirect.insert(t, e);
        e
    }

    /// Did this check start with error `m` in the sets of `sites` (some)?
    pub(super) fn sites_had(&self, sites: &[Span], m: TyId) -> bool {
        let Some(m) = self.port_thrown(m) else {
            return false;
        };
        let had = |s| {
            let set = self.fn_sites.seeds.sites.get(s);
            set.is_some_and(|v| v.contains(&m))
        };
        !sites.is_empty() && sites.iter().all(had)
    }

    /// Add `members` to the seeds of site `s`.
    pub(super) fn add_seed(&mut self, s: Span, members: Vec<Portable>) {
        self.add_to_site(s, &members);
    }
}

/// `T` of a result type written `Promise<T>` (no error type).
fn promise_payload_written(t: &ast::TypeExpr) -> Option<&ast::TypeExpr> {
    match &t.kind {
        ast::TypeExprKind::Named { path, args }
            if path.len() == 1 && path[0].name == "Promise" && args.len() == 1 =>
        {
            args.first()
        }
        _ => None,
    }
}

/// The key of the second site of the function type written at `span` returning a generator:
/// what its calls throw (the defaults of a generator function stored into it). The span with its
/// ends swapped, which no source span is (a written type is never empty).
pub(crate) fn call_site(span: Span) -> Span {
    Span {
        lo: span.hi,
        hi: span.lo,
        ..span
    }
}

/// Is `s` a [`call_site`] key?
pub(crate) fn is_call_site(s: Span) -> bool {
    s.lo > s.hi
}
