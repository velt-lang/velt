//! Views of objects (`Ctx::field_views`, #4705, #4709): an object cast to an object type of
//! another layout through `unknown` or `any` is a view of that object where the pair of types
//! is one a view works for (`crate::view_refusal`). Only casts, also of an array, a tuple or a
//! record with such objects, and the getters of interface fields make views ([`Views::casts`],
//! [`Views::getters`]).
//!
//! Which pairs are accepted is known once every body is checked, and a program with views is
//! checked differently (a value that may be a view takes the typed proxy paths,
//! `FnCx::program_makes_proxies`: `Object.keys`, `for...in` and `in` of a view ask the object it
//! views), with `Proxy` loaded, so it is checked again then (`Ctx::views_changed`,
//! `crate::rounds`), but for one that constructs a `Proxy` itself (`view_refusal/early.rs`). A
//! program none is accepted in is never checked so: it stays the program it is without views, down
//! to the std modules it loads.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::std_hooks::{hook_index, HOOKS};
use velt_common::Span;

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic, TyId, TyKind, TyOp};
use crate::object_copies::{holders::Holders, related};
use crate::record_cast_views::made_dynamic;

/// The global module that declares `Proxy`.
pub(crate) const PROXY_GLOBAL: &str = "std/prelude/global/proxy";

/// What decides whether conversions make views (`ObjectImpls::views`).
#[derive(Clone, Default)]
pub(crate) struct Views {
    /// The object types dynamic values are cast to (`FnCx::note_view_cast`).
    pub targets: Vec<TyId>,
    /// The type of the value of each such cast (`c as unknown as Marked` of a `c: Ctx`) with the
    /// type it is cast to; `None`: known only at run time. Only these make a view that adds a
    /// field (`Ctx::cast_makes`).
    pub casts_from: Vec<(Option<TyId>, TyId)>,
    /// The object types among the members of the unions dynamic values are cast to. A cast to a
    /// union tests its value first and copies the member: a pair is a view only where the program
    /// could tell the copy (`Ctx::member_pairs`).
    pub members: Vec<TyId>,
    /// The object types dynamic values are given to without a cast (`const r: Row = o`, an
    /// argument), each with the value's span (`DUMMY`: of a call or a write through `any`): a view only where the program could tell the copy, and
    /// does nothing with the object that a view can't (`Ctx::given_pairs`, #5908).
    pub given: Vec<(TyId, Span)>,
    /// The types that are the only reason for member slots (`FnCx::note_wider_fill`): one whose copy
    /// the program could tell, and that can't be a view, is `stopped`, and the next round, with
    /// `no_fills`, gives none for them, so that its conversion stops ([`Ctx::fills_stopped`]).
    pub fills: Vec<TyId>,
    /// One of them is asked for whatever the program makes: not only for its sized numbers, which an
    /// object of the very type has too (`view_refusal/early_fills.rs`).
    pub fills_wider: bool,
    pub stopped: bool,
    pub no_fills: bool,
    /// The program's own code deletes a key through an `any` (`delete a.k`).
    pub deletes: bool,
    /// What the program deletes (no name: a key known only at run time), for the next round, and the names this one assumes
    /// (`crate::deleted_props`).
    pub deleted: Vec<(Option<TyId>, String)>,
    pub absent: Vec<String>,
    /// The names of the properties this round gives room for anything (`crate::deleted_props`).
    pub widened: Vec<String>,
    /// The program writes, through an `any`, a key known only at run time, other than the index
    /// of an array's element (`o.list[i] = v`, `FnCx::is_element_index`): it may be any field.
    pub unknown_keys: bool,
    /// Those of `members` and the `targets` with fields of wider types that the program looks at
    /// as a whole (`Ctx::note_looked`), once its bodies are checked.
    pub looked: Vec<TyId>,
    /// The object types the elements of an array, a tuple or a record are converted to. Reading
    /// one through a view costs more than its copy, so a pair is a view only where a write may
    /// reach such an element (`Ctx::element_pairs`).
    pub elements: Vec<TyId>,
    /// The type and the field's name, as in `writes`, of those writes
    /// (`crate::element_flow::element_writes`). One without a name also stands for a move of such
    /// elements within their array.
    pub element_writes: Vec<(Option<TyId>, String)>,
    /// Where an element is converted as it is read, by the span of the value converted
    /// (`FnCx::note_element_cast`).
    pub element_casts: Vec<Span>,
    /// A cast's type, or its value's, mentions type parameters (`u as Box<T>`, `a as A & B`,
    /// `v as Holder` of a `v: T`): what it becomes is found where its function is instantiated.
    pub generic: bool,
    /// Bodies are checked as in a program whose values may be views: a round before found one
    /// (`Assumed::views`).
    pub expected: bool,
    /// A round before found that the program can't have views (`Ctx::views_changed`).
    pub refused: bool,
    /// An object literal with getters or setters stands where an object type is expected, in a
    /// program that makes no proxy (`body::expr::literal_iface`): it needs a view of its own
    /// object. Reported as an error; the round after this one takes it (`Ctx::literal_views_asked`).
    pub literals: bool,
    /// Bodies are checked with such literals as views: the program counts as one that makes
    /// proxies (`Assumed::literal_views`).
    pub literals_taken: bool,
    /// Those literals, by their own interfaces, with the types they are views at (`None`: one known
    /// only per instantiation, or whose fields convert), and where they are converted.
    pub literal_views: Vec<(DefId, Option<TyId>)>,
    pub literal_casts: Vec<Span>,
    /// The pairs of `literal_views`, by the literals' object types (`Ctx::pair_literal_views`).
    pub literal_pairs: Vec<(TyId, TyId)>,
    /// One of them is at a type known only per instantiation (`hir::ObjectViews::anywhere`).
    pub literals_anywhere: bool,
    /// The pairs (field type, interface's field type) `Ctx::field_views` was asked about.
    pub pairs: Vec<(TyId, TyId)>,
    /// The names of the fields of those getters.
    pub fields: Vec<String>,
    /// The program's field writes (`object_copies::Write`: the type, the field's name, empty
    /// for a key known only at run time, and whether it goes through `any`), once its bodies
    /// are checked.
    pub writes: Vec<(Option<TyId>, String, bool)>,
    /// The names of those through `any` that may add a key to an object
    /// (`crate::element_flow::added_keys`).
    pub added_keys: Vec<String>,
    /// The names of those of them that go through an `any` itself, not to an entry of a record.
    pub any_writes: Vec<String>,
    /// Those of the writes that may add a key to an object an `any` holds: these, and where the program
    /// converts an `any` to a record, which may be a view of the object, those to an entry of one.
    pub adding_writes: Vec<String>,
    /// The setter calls that write back the value just read, after a part of it changed
    /// (`iface_nested.rs`), by span.
    pub write_backs: Vec<Span>,
    /// Where the casts that may make views are, by the span of the value cast
    /// (`hir::ObjectViews::casts`).
    pub casts: Vec<Span>,
    /// The getters of interface fields that may make views (`hir::ObjectViews::getters`).
    pub getters: Vec<DefId>,
    /// The pairs (object type, view type) a view works for (`Ctx::accepted_views`).
    pub accepted: Vec<(TyId, TyId)>,
    /// The fields of those that a write is tested at (`view_refusal/tested.rs`).
    pub tested: Vec<(TyId, TyId, String)>,
    /// The names of the properties such a write names, of an object literal, which are given room for
    /// anything (`crate::deleted_props`).
    pub unfit: Vec<String>,
    /// The fields that an accepted pair's view converts as it is made (`view_refusal/walked.rs`), and
    /// the types, and the pairs, that only a rule noted there asks about.
    pub walked: Vec<(TyId, TyId, (String, u32))>,
    pub newly: Vec<(Option<TyId>, TyId)>,
    /// The types of the program's object literals that are made as an `any` (`crate::deleted_props`).
    pub made: Vec<TyId>,
    /// The writes that would throw were they among `tests` ([`Ctx::tested_key`]), each with its place.
    pub untested: Vec<(String, Span)>,
    /// A round before found them (`Assumed::view_tests`): each such write counts as one that throws
    /// (`FnCx::tested_write_src`).
    pub tests: Vec<String>,
    /// The object types an `any` is converted to that hold a generator type which takes `any`'s
    /// errors (`Ctx::note_generators_of`): one that is no view would be a copy.
    pub generator_holders: Vec<TyId>,
    /// Those of them the program writes to, or to an object within
    /// (`hir::ObjectViews::uncopied`).
    pub uncopied: Vec<TyId>,
    /// The pairs of an object's type and a type a record of `any` gives its parts, where the program
    /// may have put such an object into one, could tell a copy, and no view works
    /// (`hir::ObjectViews::unkept`).
    pub unkept: Vec<(TyId, TyId)>,
    /// The object types among them that a write through a view adds a field to, which keep the
    /// keys their type lacks (`crate::extra_keys`, #5791).
    pub extended: Vec<TyId>,
    /// A round before found one, or a write that names the object and a key its type lacks
    /// (`Assumed::view_extends`): the hooks that keep such keys are demanded.
    pub extends: bool,
    /// The classes that round found among them, with those that extend them, by qualified name.
    pub added_classes: Vec<String>,
    /// The classes whose instances are converted to `any`, and the object types with type arguments
    /// whose objects are.
    pub classes: Vec<TyId>,
    /// The program's interfaces whose values are converted to `any`: the objects are of the object
    /// types that implement one (`Ctx::iface_objects`).
    pub ifaces: Vec<TyId>,
    /// The types the program calls `Object.freeze` at.
    pub frozen: Vec<TyId>,
    /// The types of the values the program spreads (`{ ...x }`, a rest pattern,
    /// `FnCx::spread_fields`).
    pub spreads: Vec<TyId>,
    /// The program's own code converts a dynamic value to object types, or to a type with elements
    /// of one, other than a `new Proxy(..)` written there.
    pub unboxed: bool,
    /// Does a trap of a `new Proxy(..)` take the target as an object type, and has one of them a
    /// dynamic value for a target? With both, what it held is converted there.
    pub targets_unboxed: (bool, bool),
    /// The types of `Object.assign`'s sources.
    pub assigned: Vec<TyId>,
    /// The object types dynamic values are converted to whose values, or one within them, the
    /// program compares by identity (`cfg === raw`, a key of a `Set`).
    pub compared: Vec<TyId>,
    /// `JSON.parse` gives a value as an `any`, whose objects are records of `any`.
    pub parsed: bool,
    /// Those of `targets` a record is cast to (`crate::record_cast_views`).
    pub records: Vec<TyId>,
    /// The writes a round before found that go to a copy of a record, by the span of the field
    /// written (`crate::record_cast_views`).
    pub lost: Vec<Span>,
    /// The casts of a record the program may write to after, by the span of the value cast.
    pub late: Vec<Span>,
    /// What rounds before found of casts of records (`Ctx::build_records`): copies are built, but
    /// for these.
    pub built: bool,
    pub record_stopped: Vec<Span>,
}

/// How a dynamic value gets to an object type (`FnCx::note_view_cast`).
#[derive(Clone, Copy)]
enum Target {
    /// `x as Holder` ([`Views::targets`]).
    Cast,
    /// As a member of the union it is cast to ([`Views::members`]).
    Member,
    /// Without a cast ([`Views::given`]).
    Given,
}

impl Views {
    /// Is `h` an object literal with accessors, about to become a view (`literal_casts`)?
    pub(crate) fn is_literal(&self, h: &hir::Expr) -> bool {
        self.literal_casts.contains(&h.span)
    }

    /// What lowering makes views of; `extended`: `extra_keys::extended`, `strings`:
    /// `Ctx::string_sites`.
    pub(crate) fn into_program(
        mut self,
        extended: Vec<DefId>,
        strings: Vec<Span>,
    ) -> hir::ObjectViews {
        // Types that are one once lowered need no view.
        self.accepted.retain(|(s, t)| s != t);
        // The value of a call or a write through `any` (`Views::given`) is converted in glue.
        self.casts.retain(|&at| at != Span::DUMMY);
        let (uncopied, unkept) = (self.uncopied, self.unkept);
        if self.accepted.is_empty() {
            (self.casts, self.getters) = Default::default();
        }
        if self.accepted.is_empty() && self.literal_casts.is_empty() {
            return hir::ObjectViews {
                uncopied,
                unkept,
                extended,
                strings,
                ..hir::ObjectViews::default()
            };
        }
        self.accepted.append(&mut self.literal_pairs);
        self.casts.append(&mut self.literal_casts);
        self.casts.sort_unstable_by_key(|s| (s.file.0, s.lo, s.hi));
        hir::ObjectViews {
            pairs: self.accepted,
            tested: self.tested,
            walked: self.walked,
            casts: self.casts,
            getters: self.getters,
            uncopied,
            unkept,
            extended,
            anywhere: self.literals_anywhere,
            strings,
        }
    }

    /// Does the program have a conversion that may make a view?
    pub(crate) fn asked(&self) -> bool {
        !self.targets.is_empty()
            || !self.members.is_empty()
            || !self.given.is_empty()
            || !self.elements.is_empty()
            || !self.pairs.is_empty()
            || !self.casts.is_empty()
            || self.generic
    }
}

crate::units::codec::structs! {
    Views { targets, casts_from, members, given, fills, fills_wider, stopped, no_fills, deletes, deleted, absent, widened, unknown_keys, looked, elements, element_writes, element_casts, generic, expected, refused, literals, literals_taken, literal_views, literal_casts, literal_pairs, literals_anywhere, pairs, fields, writes, any_writes, adding_writes, write_backs, casts, getters, accepted, tested, unfit, walked, newly, made, untested, tests, generator_holders, added_keys, uncopied, unkept, extended, extends, added_classes, classes, ifaces, frozen, spreads, unboxed, targets_unboxed, assigned, compared, parsed, records, lost, late, built, record_stopped }
}

/// Is `path` (a canonical std module path) the one that declares `Proxy`, which a check that
/// expects views demands ([`demand_proxy`]) and a caller with std up front (`VELT_EAGER_STD`) still
/// serves on demand, as without it? Up front it holds only the global modules a module names.
pub(crate) fn object_views_module(path: &str) -> bool {
    path == PROXY_GLOBAL
}

/// Is `path` (a std module's) the global module of `Proxy` or the one that declares the class,
/// which a check that expects views loads ([`demand_proxy`])?
pub(crate) fn proxy_module(path: &str) -> bool {
    path == PROXY_GLOBAL || path == velt_common::std_module!(lang_proxy)
}

/// Does the check expect views, and so demand `Proxy` (module docs, [`demand_proxy`])?
pub(crate) fn proxy_demanded(cx: &Ctx) -> bool {
    cx.any.is_some() && (cx.object_impls.views.expected || cx.object_impls.views.literals_taken)
}

/// Load `Proxy`'s module in a check that expects views. The modules an earlier round demanded
/// before it are added before it (`crate::std_load`), and their bodies are to be checked with it
/// there, as with std up front: what they call on an `any` depends on it (`FnCx::uses_proxy`).
pub(crate) fn load_proxy(cx: &mut Ctx) {
    if proxy_demanded(cx) && cx.prelude_adt("Proxy").is_none() {
        cx.demand_std(PROXY_GLOBAL);
    }
}

/// Demand `Proxy` in a check that expects views (module docs).
pub(crate) fn demand_proxy(cx: &mut Ctx) {
    if !proxy_demanded(cx) {
        return;
    }
    load_proxy(cx);
    // A view written as text is the object it views written as an `any`, with the hint of `+`
    // or the string one (velt_vir `push_view_text`, #4795).
    cx.hook_fn(&HOOKS[hook_index::any_string], Span::default());
    cx.hook_fn(&HOOKS[hook_index::any_concat_text], Span::default());
    cx.note_dyn_members(None);
    cx.fills_early.members_asked = true;
    if !cx.object_impls.views.tests.is_empty() {
        cx.write_refusals = true;
        cx.set_refusal(Span::default());
        // Does an array fit: its elements are asked (velt_vir any_fits.rs).
        cx.hook_fn(&HOOKS[hook_index::record_view_items], Span::default());
    }
}

impl Ctx<'_> {
    /// The program spreads a value of type `t` (`Views::spreads`).
    pub(crate) fn note_spread(&mut self, t: TyId) {
        if !self.object_impls.views.spreads.contains(&t) {
            self.object_impls.views.spreads.push(t);
        }
    }

    /// The program gives `Object.assign` a source of type `t` (`Views::assigned`).
    pub(crate) fn note_assigned(&mut self, t: TyId) {
        if !self.object_impls.views.assigned.contains(&t) {
            self.object_impls.views.assigned.push(t);
        }
    }

    /// Start this check with what an earlier round learned about views too late
    /// (`Ctx::views_changed`).
    pub(crate) fn assume_views(&mut self, assumed: &crate::body::lazy_std::Assumed) {
        self.object_impls.views.expected = assumed.views && !assumed.no_views;
        self.object_impls.views.lost = assumed.record_lost.clone();
        self.object_impls.views.built = assumed.records_built;
        self.object_impls.views.record_stopped = assumed.record_stopped.clone();
        self.object_impls.views.extends = assumed.view_extends;
        self.object_impls.views.added_classes = match assumed.no_views {
            false => assumed.added_classes.clone(),
            true => vec![],
        };
        if self.object_impls.views.expected {
            self.object_impls
                .views
                .tests
                .clone_from(&assumed.view_tests);
        }
        self.object_impls.views.no_fills = assumed.no_fills;
        self.fills_early.start(assumed.fills_late);
        self.object_impls.views.absent = assumed.deleted.clone();
        self.object_impls.views.widened = assumed.widened.clone();
        // `VELT_NO_OBJECT_VIEWS=1` (for the tests): as with none accepted.
        let off = std::env::var_os("VELT_NO_OBJECT_VIEWS").is_some_and(|v| v == "1");
        self.object_impls.views.refused = assumed.no_views || off;
        self.object_impls.views.literals_taken = assumed.literal_views;
    }

    /// The pairs of the literals that are views (`Views::literal_pairs`), once every body is
    /// checked: a literal's struct is made after its members, which may pass `this` on as a view.
    pub(crate) fn pair_literal_views(&mut self) {
        let views = std::mem::take(&mut self.object_impls.views.literal_views);
        if views.is_empty() {
            return;
        }
        let mut structs: FxHashMap<DefId, DefId> = FxHashMap::default();
        for &d in &self.literal_structs {
            for b in self.adt(d).into_iter().flat_map(|a| &a.implements) {
                structs.insert(b.iface, d);
            }
        }
        for (iface, target) in views {
            // One of a trial has no struct: it isn't in the program.
            let Some(&d) = structs.get(&iface) else {
                continue;
            };
            let plain = self.adt(d).is_some_and(|a| a.generics.names.is_empty());
            match target.filter(|_| plain) {
                Some(t) => {
                    let from = self.ty.intern(TyKind::Adt(d, vec![]));
                    if !self.object_impls.views.literal_pairs.contains(&(from, t)) {
                        self.object_impls.views.literal_pairs.push((from, t));
                    }
                }
                None => self.object_impls.views.literals_anywhere = true,
            }
        }
    }

    /// Did this round find the first literal that needs a view of its own object
    /// (`Views::literals`)? Then the next one takes such literals.
    pub(crate) fn literal_views_asked(
        &mut self,
        assumed: &mut crate::body::lazy_std::Assumed,
    ) -> bool {
        let asked = self.object_impls.views.literals && !assumed.literal_views;
        assumed.literal_views |= asked;
        asked
    }

    /// What a value of type `t` is when it is there: `T` of a `T | null`, a `T | undefined` and a
    /// `T | null | undefined`, whose option holds another (`Ty::opt_payload` takes off one). What asks
    /// of views goes by this one.
    pub(crate) fn present(&self, t: TyId) -> TyId {
        self.ty.core(t).unwrap_or(t)
    }

    /// A dynamic value cast to object type `t` (`x as Holder` of an `x: unknown`).
    fn note_view_target(&mut self, t: TyId) {
        let core = self.present(t);
        if self.view_object(core) {
            self.note_new_target(t, core);
            if !self.object_impls.views.targets.contains(&core) {
                self.object_impls.views.targets.push(core);
            }
        } else if self.has_type_params(core) {
            self.object_impls.views.generic = true;
        }
    }

    /// A dynamic value is converted to `t`, a member of the union it is cast to
    /// (`Views::members`).
    fn note_member_target(&mut self, t: TyId) {
        if self.view_object(t) && !self.object_impls.views.members.contains(&t) {
            self.object_impls.views.members.push(t);
        }
    }

    /// A dynamic value is given where a `t` is expected (`Views::given`).
    fn note_given_target(&mut self, t: TyId, at: Span) {
        if self.view_object(t) && !self.object_impls.views.given.contains(&(t, at)) {
            self.object_impls.views.given.push((t, at));
        }
    }

    /// A call or a write through `any` converts a value to `t`, in glue (`dynamic_write_views`): its
    /// objects are given without a cast, at no place of the program.
    pub(crate) fn note_argument_views(&mut self, t: TyId) {
        let core = self.present(t);
        self.any_arguments.insert(core);
        let mut work = vec![(t, false)];
        let mut seen: Vec<TyId> = vec![];
        while let Some((t, element)) = work.pop() {
            let t = self.present(t);
            if seen.contains(&t) {
                continue;
            }
            seen.push(t);
            match self.ty.kind(t).clone() {
                TyKind::Array(e) => work.push((e, true)),
                TyKind::Tuple(es) => work.extend(es.into_iter().map(|e| (e, true))),
                TyKind::Adt(d, args) if self.prelude_adt("Record") == Some(d) => {
                    work.extend(args.get(1).map(|&v| (v, true)));
                }
                _ => match self.union_members(t) {
                    Some(members) => work.extend(members.into_iter().map(|m| (m, element))),
                    None if element => self.note_element_target(t),
                    None => self.note_given_target(t, Span::DUMMY),
                },
            }
        }
    }

    /// The elements of a dynamic value are converted to `t` (`Views::elements`).
    fn note_element_target(&mut self, t: TyId) {
        let core = self.present(t);
        if self.view_object(core) {
            self.note_new_target(t, core);
            if !self.object_impls.views.elements.contains(&core) {
                self.object_impls.views.elements.push(core);
            }
        }
    }

    /// The pairs of `sources` and the types elements are converted to (`Views::elements`) that a
    /// write to an element, or to an object within one, tells from copies: only then is a view
    /// made. `may`: which of them may be a view at a type.
    pub(crate) fn element_pairs(
        &mut self,
        sources: &[TyId],
        may: &mut dyn FnMut(&mut Self, TyId) -> Vec<usize>,
    ) -> Vec<(TyId, TyId)> {
        let views = &self.object_impls.views;
        let (mut elements, mut writes) = (views.elements.clone(), views.element_writes.clone());
        let before = writes.clone();
        // One through an `any` may be to the object an element is made of, which stays one.
        let dynamic = views.writes.iter().filter(|w| w.2);
        writes.extend(dynamic.map(|(at, name, _)| (*at, name.clone())));
        // Those of an array in a field too (`{ rows: Row[] }`).
        let mut seen = FxHashSet::default();
        for t in crate::element_flow::rows_targets(self) {
            self.rows_in(t, &mut seen, &mut elements);
        }
        let (mut out, mut told, mut old) = (vec![], Holders::default(), Holders::default());
        for t in elements {
            if self.declared_by_std(t) {
                continue;
            }
            let known = &mut told;
            for s in may(self, t).into_iter().map(|i| sources[i]) {
                if [t, s]
                    .iter()
                    .any(|&x| self.holds_written(x, &writes, known))
                {
                    out.push((s, t));
                    let mut was = |x| self.holds_written(x, &before, &mut old);
                    if !(was(t) || was(s)) {
                        self.object_impls.views.newly.push((Some(s), t));
                    }
                }
            }
        }
        out
    }

    /// Once the program's writes are known: the object types holding a generator that a copy of the
    /// object held as `any` must not be made at, since the program writes to one and the other
    /// would not have it (`Views::uncopied`).
    pub(crate) fn note_uncopied(&mut self) {
        let views = &self.object_impls.views;
        let holders = views.generator_holders.clone();
        let writes: Vec<_> = (views.writes.iter())
            .map(|(at, name, _)| (*at, name.clone()))
            .collect();
        let sources = match holders.is_empty() || writes.is_empty() {
            true => return,
            false => self.view_sources(),
        };
        let mut told = Holders::default();
        let mut uncopied = vec![];
        for t in holders {
            let sources = sources.iter().copied();
            let mut from: Vec<TyId> = sources.filter(|&s| self.may_be(s, t)).collect();
            from.push(t);
            if from
                .into_iter()
                .any(|x| self.holds_written(x, &writes, &mut told))
            {
                uncopied.push(t);
            }
        }
        self.object_impls.views.uncopied = uncopied;
    }

    /// Does an object of type `t`, or one within it, have a field one of `writes` names, of an
    /// object of its type, through an interface or through `any`? `told`: what is known of others.
    pub(crate) fn holds_written(
        &mut self,
        t: TyId,
        writes: &[(Option<TyId>, String)],
        told: &mut Holders,
    ) -> bool {
        let mut is =
            |cx: &mut Ctx, x: TyId| writes.iter().any(|(at, name)| cx.written_at(x, *at, name));
        !writes.is_empty() && told.holds(self, t, &mut is)
    }

    /// Does an object of type `x` itself have the field a write names: `name` (any when empty) of
    /// an `at`, or through an interface or `any`?
    pub(crate) fn written_at(&mut self, x: TyId, at: Option<TyId>, name: &str) -> bool {
        match at {
            Some(a) => related(self, a, x),
            None => self.is_object_type(x) && (name.is_empty() || self.has_field(x, name)),
        }
    }

    /// Is `t` a type a view can be made at: an object type (an anonymous one or a field-only
    /// interface's, also one with type arguments, `Box<number>`) that mentions no type
    /// parameter? Not a function with properties, which is called (velt_vir `add_proxiable`).
    pub(crate) fn view_object(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(..))
            && self.is_object_type(t)
            && self.typeof_tag(t) != "function"
            && !self.has_type_params(t)
    }

    /// Is `t` a type known only per instantiation that may be an object type there: a type
    /// parameter, or an intersection with one (`A & B`, `T & { tag?: string }`, #4984)?
    fn deferred_object(&self, t: TyId) -> bool {
        matches!(
            self.ty.kind(t),
            TyKind::Param(_) | TyKind::Op(TyOp::Intersect, _)
        )
    }

    /// `u as T` in `cast<T>`, `u as Box<T>`: the object types such a target becomes where its
    /// function is instantiated. A typed value's cast to an intersection (`a as A & B`) is paired
    /// with its target by its instantiations instead (`Ctx::generic_cast_views`).
    pub(crate) fn instantiated_view_targets(&mut self) -> Vec<TyId> {
        if !self.object_impls.views.generic
            || self.object_impls.sources.is_empty()
                && !self.holds_lists_as_any()
                && self.held_records().is_empty()
        {
            return vec![];
        }
        let mut keep = |cx: &mut Ctx, t: TyId| {
            let t = cx.present(t);
            matches!(cx.ty.kind(t), TyKind::Param(_)) || cx.is_object_type(t)
        };
        crate::check_work::add_generic_cast_walk();
        let out = crate::any_iface_sites::instantiated_targets(self, &mut keep);
        // (`cast<A | B>`: the object converted is one of a member.)
        let mut objects = vec![];
        for of in out {
            let t = self.present(of);
            for m in self.union_members(t).unwrap_or_else(|| vec![t]) {
                let m = self.present(m);
                if self.view_object(m) && !objects.contains(&m) {
                    self.note_new_target(of, m);
                    objects.push(m);
                }
            }
        }
        objects
    }
}

impl Views {
    /// Does the program convert what a dynamic value holds to object types ([`Self::unboxed`]), in a
    /// trap too?
    pub(crate) fn unboxes(&self) -> bool {
        self.unboxed || self.targets_unboxed == (true, true)
    }
}

impl FnCx<'_, '_> {
    /// `h`, what a cast in the program's source made of its value: where that is a dynamic value
    /// converted to an object type (or a type parameter, which may be one), a place a view may
    /// be made ([`Views::casts`]).
    pub(crate) fn note_view_cast(&mut self, h: &hir::Expr) {
        self.note_view_cast_in(h, Target::Cast);
    }

    /// [`Self::note_view_cast`] of a dynamic value given where an object type is expected, without a
    /// cast (`const r: Row = o`, an argument, a result, a field): one of [`Views::given`].
    pub(crate) fn note_given_view(&mut self, h: &hir::Expr) {
        self.note_view_cast_in(h, Target::Given);
    }

    /// Is the dynamic value `v` a `new Proxy(..)` written there?
    fn makes_proxy(&self, v: &hir::Expr) -> bool {
        match &v.kind {
            H::Block(b) => b.value.as_ref().is_some_and(|v| self.makes_proxy(v)),
            H::ToDyn { expr, .. } => match self.cx.ty.kind(expr.ty) {
                TyKind::Adt(d, _) => self.cx.prelude_adt("Proxy") == Some(*d),
                _ => false,
            },
            H::Call {
                callee: Callee::Def(d, _),
                ..
            } => self.cx.prelude_fn(velt_common::std_hook!(proxy_new_any)) == Some(*d),
            _ => false,
        }
    }

    /// [`Self::note_view_cast`], `to`: a member of the union the cast is to, each converted where
    /// its test holds (`dynamic_to_members`), is noted as one.
    fn note_view_cast_in(&mut self, h: &hir::Expr, to: Target) {
        let member = match to {
            Target::Given => Target::Given,
            _ => Target::Member,
        };
        match &h.kind {
            H::Block(b) => {
                (b.value.iter()).for_each(|v| self.note_view_cast_in(v, member));
                return;
            }
            H::If { then, els, .. } => {
                self.note_view_cast_in(then, member);
                self.note_view_cast_in(els, member);
                return;
            }
            H::Variant { args, .. } => {
                (args.iter()).for_each(|a| self.note_view_cast_in(a, member));
                return;
            }
            H::WrapSome(v) => return self.note_view_cast_in(v, to),
            _ => {}
        }
        let H::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } = &h.kind
        else {
            return;
        };
        let [value] = args.as_slice() else {
            return;
        };
        if self.cx.scopes[self.module].is_std || value.span == Span::DUMMY {
            return;
        }
        let made = self.makes_proxy(value);
        self.cx.object_impls.views.unboxed |= !made && crate::extra_keys::may_keep(self.cx, h.ty);
        // The elements of an array, a tuple or a record converted (`xs as Row[]`, #5879), which its
        // view converts one at a time (std/lang/hooks/array_view.velt): a view of each object, as
        // one converted by itself.
        let mut rows = vec![];
        self.element_types(h.ty, &mut rows);
        if !rows.is_empty() {
            for row in rows {
                // A union's object members, which the glue tells apart by their literal fields
                // (velt_vir `any_unbox_slow/union_literal_fields.rs`).
                let members = self.cx.union_members(row).unwrap_or_else(|| vec![row]);
                for m in members {
                    self.cx.note_element_target(m);
                }
            }
            return;
        }
        let core = self.cx.present(h.ty);
        let param = self.cx.deferred_object(core);
        if !param && !self.cx.is_object_type(core) {
            return;
        }
        match to {
            Target::Cast => self.cx.note_view_target(h.ty),
            Target::Member => self.cx.note_member_target(core),
            Target::Given => return self.cx.note_given_target(core, value.span),
        }
        let from = match &value.kind {
            H::ToDyn { expr, .. } => self.cx.cast_source(expr.ty),
            _ => None,
        };
        let casts = &mut self.cx.object_impls.views.casts_from;
        if !casts.contains(&(from, core)) {
            casts.push((from, core));
        }
        let record = made_dynamic(value).is_some_and(|from| {
            let from = self.cx.present(from);
            self.cx.view_record(from).is_some()
        });
        // A copy of a record is built from the entries, which lowering reads through the member
        // slots (`Ctx::build_records`).
        if self.cx.object_impls.views.built {
            self.cx.note_dyn_members(self.body_def);
        }
        if record && !self.cx.object_impls.views.records.contains(&core) {
            self.cx.object_impls.views.records.push(core);
        }
        // `v as { n: number; tag?: string }` of a `v: T`: the objects it converts are those `T`
        // is where the function is instantiated (`Ctx::generic_cast_views`, #4984).
        if let H::ToDyn { expr, .. } = &value.kind {
            if self.cx.has_type_params(expr.ty) {
                self.cx.object_impls.views.generic = true;
            }
        }
        if !self.cx.object_impls.views.casts.contains(&value.span) {
            self.cx.object_impls.views.casts.push(value.span);
        }
    }

    /// `h`, what `(x as Record<K, V>)[k]` of an `any` makes of the value `x[k]`: an element of
    /// that record.
    pub(crate) fn note_element_cast(&mut self, h: &hir::Expr) {
        let H::Call { args, .. } = &h.kind else {
            return;
        };
        let [value] = args.as_slice() else {
            return;
        };
        if self.cx.scopes[self.module].is_std || value.span == Span::DUMMY {
            return;
        }
        let core = self.cx.present(h.ty);
        for m in self.cx.union_members(core).unwrap_or_else(|| vec![core]) {
            self.cx.note_element_target(m);
        }
        let views = &mut self.cx.object_impls.views;
        views.casts.push(value.span);
        views.element_casts.push(value.span);
    }

    /// The types of the elements of `t`, an array, a tuple or a record (or an optional one), and
    /// of those of its elements that are one themselves; none for another type.
    fn element_types(&self, t: TyId, out: &mut Vec<TyId>) {
        let core = |t: TyId| self.cx.present(t);
        let mut work = vec![core(t)];
        // A type may hold itself (`interface Tree { [k: string]: Tree }`).
        let mut seen: Vec<TyId> = vec![];
        while let Some(t) = work.pop() {
            if seen.contains(&t) {
                continue;
            }
            seen.push(t);
            match self.cx.ty.kind(t) {
                TyKind::Array(e) => work.push(core(*e)),
                TyKind::Tuple(es) => work.extend(es.iter().map(|&e| core(e))),
                _ => match self.record_args(t) {
                    Some((_, v)) => work.push(core(v)),
                    None if seen.len() > 1 => out.push(t),
                    None => {}
                },
            }
        }
    }
}
