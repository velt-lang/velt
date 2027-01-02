//! The function types a write or a call through `any` converts a value to (#5444): `c.f = w` with
//! `c: any` converts `w` to the type of whatever member `f` the object `c` holds has, in the
//! write's glue (velt_vir `any_set.rs`), and `c.on(w)` to the type of the parameter of its `on`
//! (`any_ready.rs`). A function of another type than that one, if only for what it
//! throws, is converted there as one inside another conversion is (`dynamic_fn_views`): the
//! closure calling it through `any`, whose errors the member's or parameter's function type
//! takes, so a call of it throws what the function does.
//!
//! Which types those are is known once every body is checked: those of the members the program
//! names in a write or a call through `any` (any member, by a computed key) in the types it
//! converts to `any`, and in the types reached from those through members, elements, options and
//! results; and the parameters of the functions it converts, when it calls through `any`. A
//! function type that can't take such errors (one written with a `throws`, or inferred from a literal)
//! keeps the exact check.
//!
//! An object such a call passes or such a write stores is converted to the parameter's or member's
//! type there too, with no conversion in the program's code to tell: those types are noted for the
//! views of objects (`Ctx::note_argument_views`, #7010, #7321). Not the elements' that a method
//! stores in an array (`xs.push(o)`): std's own code converts what it is given.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{is_setter_key, key_member_name, AdtInfo};
use crate::hir::{AdtKind, DefId, TyId, TyKind};
use crate::throws::any_calls::{larger_than, std_class, MAX_TYPES, MAX_TYPE_SIZE};

/// The array methods that store a value they are given in an array.
const ELEMENT_METHODS: [&str; 8] = [
    "push",
    "unshift",
    "splice",
    "fill",
    "concat",
    "with",
    "toSpliced",
    "of",
];

/// The members the program writes and calls through `any`.
struct Uses {
    /// The names it writes.
    writes: FxHashSet<String>,
    /// A key known only at run time may name any member: of a write, of a call.
    any_write: bool,
    any_call: bool,
    /// Its own code calls through `any` (a value, `f(x)`, or a member).
    calls: bool,
    /// Where the first write is.
    at: Span,
}

impl Uses {
    /// Those of the bodies checked so far; `None` without one.
    fn of(cx: &Ctx) -> Option<Uses> {
        let mut writes: FxHashSet<String> = FxHashSet::default();
        let mut at = Span::DUMMY;
        for w in cx.object_copies.writes.iter().filter(|w| w.dynamic) {
            if writes.is_empty() {
                at = w.span;
            }
            writes.insert(w.name.clone());
        }
        let calls = cx.fn_sites.any_calls;
        if writes.is_empty() && !calls {
            return None;
        }
        Some(Uses {
            any_write: writes.contains(""),
            any_call: cx.method_facts.computed_glue,
            writes,
            calls,
            at,
        })
    }

    fn writes(&self, member: &str) -> bool {
        self.any_write || self.writes.contains(member)
    }

    /// May it store a value in an array through a method called through `any`?
    fn stores_elements(&self, cx: &Ctx) -> bool {
        ELEMENT_METHODS.iter().any(|m| self.calls(cx, m))
    }

    fn calls(&self, cx: &Ctx, member: &str) -> bool {
        self.calls && (self.any_call || cx.method_facts.glue_keys.contains(member))
    }
}

/// Note the function types the writes and calls through `any` may convert to (module docs), for
/// `dynamic_fn_views::make_fn_views`.
pub(super) fn note(cx: &mut Ctx) {
    let Some(uses) = Uses::of(cx) else {
        return;
    };
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut work = crate::any_iface_sites::held_types(cx);
    // The elements' types methods store.
    let mut stored: Vec<TyId> = vec![];
    // The types of the parameters and of what is written.
    let mut taken: Vec<TyId> = vec![];
    // The function types the program holds as `any`.
    let mut held: Vec<TyId> = vec![];
    // The methods of object literals.
    let literals = cx.written_literals(|m| uses.writes(m));
    let mut methods: Vec<TyId> = vec![];
    while let Some(t) = work.pop() {
        velt_common::give_up::point();
        if cx.has_type_params(t) || !seen.insert(t) {
            continue;
        }
        // A type whose parts never end, or grow at each step (`throws::any_calls`).
        if seen.len() > MAX_TYPES || larger_than(cx, t, MAX_TYPE_SIZE) {
            continue;
        }
        let k = cx.ty.kind(t).clone();
        match &k {
            // Its parameters are converted from `any`, not held.
            TyKind::FnPtr { params, ret, .. } => {
                held.push(t);
                if uses.calls {
                    taken.extend(params);
                }
                work.push(*ret);
            }
            TyKind::Array(e) => {
                if uses.any_write {
                    taken.push(*e);
                } else if uses.stores_elements(cx) {
                    stored.push(*e);
                }
                work.push(*e);
            }
            TyKind::Adt(d, args) if Some(*d) == cx.prelude_adt("Record") => {
                if !uses.writes.is_empty() {
                    taken.extend(args.get(1));
                }
                work.extend(args);
            }
            // What a call of one of its methods takes (`Map.set`, `Set.add`); what it holds is its
            // type arguments.
            TyKind::Adt(d, args) if std_class(cx, *d) => {
                called_params(cx, *d, args, &uses, &mut taken);
                work.extend(args);
            }
            TyKind::Adt(d, args) if cx.adt(*d).is_some() => {
                members(cx, *d, args, &uses, &mut taken, &mut work);
            }
            TyKind::Adt(..) => work.extend(cx.union_members(t).unwrap_or_default()),
            TyKind::Dyn(iface, args) => {
                cx.written_methods((*iface, args), &literals, &mut methods);
                work.extend(args);
            }
            _ => work.extend(crate::types::children(&k)),
        }
    }
    // Also where no function is held: another literal's method, read as a value, is one.
    for t in methods {
        cx.note_method_view(t);
    }
    // In the order the types were made, which doesn't depend on the walk.
    taken.sort_unstable_by_key(|t| t.0);
    taken.dedup();
    for &t in &taken {
        cx.note_argument_views(t);
    }
    stored.append(&mut taken);
    stored.sort_unstable_by_key(|t| t.0);
    stored.dedup();
    let module = match uses.at == Span::DUMMY {
        true => cx.root,
        false => (cx.modules.iter().position(|m| m.file == uses.at.file)).unwrap_or(cx.root),
    };
    let held = Held::new(cx, held);
    let places = generic_places(cx);
    let mut noted: FxHashSet<TyId> = FxHashSet::default();
    for t in stored {
        velt_common::give_up::point();
        for f in cx.fn_types_in(t) {
            if cx.has_type_params(f) || !cx.takes_any_error(f) || !noted.insert(f) {
                continue;
            }
            // A closure calls through `any`, which may reach every function held as one: made
            // only where some function may need it.
            if held
                .near(cx, f)
                .any(|h| h != f && held.may_stand_for(cx, h, f))
            {
                let (module, at) = match places.get(&f).map(Vec::as_slice) {
                    Some([(module, at), others @ ..]) => {
                        cx.note_shared_closure(*at, others.iter().map(|p| p.1));
                        (*module, *at)
                    }
                    _ => (module, uses.at),
                };
                cx.note_fn_view(f, module, at);
                let twins: Vec<TyId> = (held.near(cx, f))
                    .filter(|&h| h != f && cx.same_but_errors(h, f))
                    .filter(|&h| cx.takes_any_error(h))
                    .collect();
                for h in twins {
                    cx.join_held_twin(h);
                }
            }
        }
    }
}

/// The function types among the parameters of the entries of generic methods
/// (`crate::any_defaults::method_calls`), each with the module and the span of every such parameter: until
/// a check finds what they throw, those written alike are one type, whose one conversion stands
/// for all of them (`Ctx::note_shared_closure`). What a
/// conversion's closure throws is recorded for the type written there by the closure's span
/// (`Ctx::closure_sites_for`): an instance of it (`() => any` of a `() => T`) names no written
/// type itself, so two of them with one span would be taken for each other.
fn generic_places(cx: &mut Ctx) -> FxHashMap<TyId, Vec<(usize, Span)>> {
    let mut entries: Vec<DefId> = cx.any_generic_entries.values().copied().collect();
    entries.sort_unstable();
    let mut out: FxHashMap<TyId, Vec<(usize, Span)>> = FxHashMap::default();
    for e in entries {
        let f = cx.fn_info(e);
        let module = f.module;
        let params: Vec<(TyId, Span)> = f.params.iter().map(|p| (p.ty, p.span)).collect();
        for (t, span) in params {
            for f in cx.fn_types_in(t) {
                out.entry(f).or_default().push((module, span));
            }
        }
    }
    out
}

/// The function types held as `any`, by their first parameter's type where it is a closed one
/// ([`Held::closed`]).
struct Held {
    by_first: FxHashMap<TyId, Vec<TyId>>,
    /// Those with another first parameter, or none.
    open: Vec<TyId>,
    all: Vec<TyId>,
    /// The classes some class extends.
    bases: FxHashSet<DefId>,
}

impl Held {
    fn new(cx: &Ctx, all: Vec<TyId>) -> Held {
        let bases = (cx.classes_asked(crate::units::asked::Question::Pass).iter())
            .filter_map(|&d| cx.adt(d).filter(|a| a.kind == AdtKind::Class)?.base)
            .filter_map(|b| cx.class_of(b).map(|(d, _)| d))
            .collect();
        let mut out = Held {
            by_first: FxHashMap::default(),
            open: vec![],
            all,
            bases,
        };
        for &h in &out.all {
            match out.first_closed(cx, h) {
                Some(p) => out.by_first.entry(p).or_default().push(h),
                None => out.open.push(h),
            }
        }
        out
    }

    /// Those that may stand for `f`, by their first parameter alone.
    fn near(&self, cx: &Ctx, f: TyId) -> impl Iterator<Item = TyId> + '_ {
        let (a, b): (&[TyId], &[TyId]) = match self.first_closed(cx, f) {
            Some(p) => (self.by_first.get(&p).map_or(&[], |v| v), &self.open),
            None => (&self.all, &[]),
        };
        a.iter().chain(b).copied()
    }

    /// The first parameter's type of the function type `f`, when it is closed.
    fn first_closed(&self, cx: &Ctx, f: TyId) -> Option<TyId> {
        match cx.ty.kind(f) {
            TyKind::FnPtr { params, .. } => {
                (params.first().copied()).filter(|&p| self.closed(cx, p))
            }
            _ => None,
        }
    }

    /// Does no value of another closed type convert to `t`: a string, a boolean, or a class no
    /// class extends and that extends none?
    fn closed(&self, cx: &Ctx, t: TyId) -> bool {
        match cx.ty.kind(t) {
            TyKind::Str | TyKind::Bool => true,
            TyKind::Adt(d, args) if args.is_empty() => {
                let alone = |a: &AdtInfo| a.kind == AdtKind::Class && a.base.is_none();
                cx.adt(*d).is_some_and(alone) && !self.bases.contains(d)
            }
            _ => false,
        }
    }

    /// May a function of type `h` be called as an `f`: may each argument `f` gives it convert to
    /// the parameter it is for? Not one taking a `Dog` for one given a `Cat`: such a function
    /// keeps the `TypeError` where it is stored.
    fn may_stand_for(&self, cx: &Ctx, h: TyId, f: TyId) -> bool {
        let (TyKind::FnPtr { params: a, .. }, TyKind::FnPtr { params: b, .. }) =
            (cx.ty.kind(h), cx.ty.kind(f))
        else {
            return false;
        };
        (a.iter().zip(b)).all(|(&x, &y)| x == y || !(self.closed(cx, x) && self.closed(cx, y)))
    }
}

/// The members of the class or object type `d` at `args`: the types of those `uses` writes, and
/// of the parameters of the setters and methods it runs, to `taken`, and what `d` holds to `work`.
fn members(
    cx: &mut Ctx,
    d: DefId,
    args: &[TyId],
    uses: &Uses,
    taken: &mut Vec<TyId>,
    work: &mut Vec<TyId>,
) {
    let Some(a) = cx.adt(d) else {
        return;
    };
    let fields: Vec<(TyId, bool)> = (a.fields.iter())
        .map(|f| (f.ty, !f.readonly && uses.writes(&f.name)))
        .collect();
    let class = a.kind == AdtKind::Class;
    let base = a.base.filter(|_| class);
    let setters: Vec<DefId> = (a.methods.iter())
        .filter(|(key, m)| !m.is_static && is_setter_key(key) && uses.writes(key_member_name(key)))
        .map(|(_, m)| m.def)
        .collect();
    let at = |cx: &mut Ctx, t: TyId| match args.is_empty() {
        true => t,
        false => cx.subst(t, args),
    };
    for (t, written) in fields {
        let t = at(cx, t);
        if written {
            taken.push(t);
        }
        work.push(t);
    }
    for m in setters {
        if let Some(p) = cx.fn_info(m).params.last().map(|p| p.ty) {
            taken.push(at(cx, p));
        }
    }
    called_params(cx, d, args, uses, taken);
    if let Some(b) = base {
        work.push(at(cx, b));
    }
}

/// The types of the parameters of the methods of `d` at `args` that `uses` calls, to `stored`.
fn called_params(cx: &mut Ctx, d: DefId, args: &[TyId], uses: &Uses, stored: &mut Vec<TyId>) {
    let Some(a) = cx.adt(d) else {
        return;
    };
    let called: Vec<DefId> = (a.methods.iter())
        .filter(|(key, m)| {
            !m.is_static && !is_setter_key(key) && uses.calls(cx, key_member_name(key))
        })
        .map(|(_, m)| m.def)
        .collect();
    for m in called {
        // A generic method's entry takes what is converted (`crate::any_defaults::method_calls`).
        let m = cx.any_generic_entries.get(&m).copied().unwrap_or(m);
        let params: Vec<TyId> = cx.fn_info(m).params.iter().map(|p| p.ty).collect();
        for p in params {
            stored.push(match args.is_empty() {
                true => p,
                false => cx.subst(p, args),
            });
        }
    }
}
