//! The keys the values a program holds as `any` may have, for which types' objects need room for
//! keys their type lacks (`crate::extra_keys`, #5360).

use std::collections::VecDeque;

use rustc_hash::FxHashSet;

use super::taken::Targets;
use super::{callers_of, carry, collect};
use crate::ctx::Ctx;
use crate::defs::AdtInfo;
use crate::hir::{AdtKind, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Lit, TyId, TyKind};
use velt_common::Span;

/// How many types are looked through before what is asked of them counts as so for any.
const MAX_TYPES: usize = 4096;

/// The keys values held as `any` may have.
#[derive(Default)]
pub(crate) struct KeySources {
    /// Any key: a record, a map, or a value whose type isn't known is held as `any`, or a key
    /// computed at run time is written through one.
    open: bool,
    /// A value whose type is a type parameter's is held.
    params: bool,
    /// An interface value is held: any object or class implementing it.
    ifaces: bool,
    /// The object and class types held, whose objects have their fields' keys.
    shapes: FxHashSet<DefId>,
    /// The object types among them (not classes) whose fields are all their keys, and the
    /// record types, sorted by name.
    pub(crate) objects: Vec<TyId>,
    /// The keys the program writes through `any` by name.
    written: FxHashSet<String>,
}

impl KeySources {
    /// May an object filled from one of the values, or written through `any`, have a key that is
    /// no field of `d`?
    pub(crate) fn may_exceed(&self, cx: &Ctx, d: DefId) -> bool {
        let Some(a) = cx.adt(d) else {
            return true;
        };
        let has = |name: &str| a.fields.iter().any(|f| f.name == name);
        self.open
            || self.written.iter().any(|k| !has(k))
            || (self.shapes.iter()).any(|&s| {
                cx.adt(s).is_none_or(|s| {
                    s.fields.iter().any(|f| !has(&f.name))
                        || members(cx, s).into_iter().any(|m| !has(m))
                })
            })
    }

    /// Those of the values live code holds as `any` (`held`) and the keys it writes through one
    /// (`written`), while bodies are checked. `keyed`: live code has a record or a map.
    pub(crate) fn live(
        cx: &mut Ctx,
        held: Vec<TyId>,
        written: &[Option<String>],
        keyed: bool,
    ) -> KeySources {
        let mut out = KeySources::default();
        out.write(written);
        out.hold(cx, held);
        out.any_object(cx, keyed);
        out
    }

    /// Counts every object and class type of the program's own as held where a value of a type
    /// parameter or an interface is: it may be of any of them, or, where the program has one
    /// (`keyed`), be or hold a record or a map.
    fn any_object(&mut self, cx: &Ctx, keyed: bool) {
        if !(self.params || self.ifaces) {
            return;
        }
        self.open |= keyed;
        if self.open {
            return;
        }
        // Of a finished unit, std's (`crate::units`), only the shapes the program has too: reading
        // each of its definitions to be told it is std's would decode it.
        let shared = (cx.shared_shapes.iter().copied()).filter(|d| d.0 < cx.unit_base);
        for d in shared.chain((cx.unit_base..cx.info.len() as u32).map(DefId)) {
            if cx.adt(d).is_some() && !super::std_def(cx, d) {
                self.shapes.insert(d);
            }
        }
    }

    /// May a value have any key at all?
    pub(crate) fn any_key(&self) -> bool {
        self.open || !self.written.is_empty() || !self.shapes.is_empty()
    }

    fn write(&mut self, written: &[Option<String>]) {
        for k in written {
            match k {
                Some(k) => _ = self.written.insert(k.clone()),
                None => self.open = true,
            }
        }
    }

    /// Leaves out of `written`, a std definition's writes, those of an array's `length`.
    pub(crate) fn std_writes(written: &mut Vec<Option<String>>) {
        written.retain(|k| k.as_deref() != Some("length"));
    }

    /// Notes the write `e` through `any`, if it is one.
    pub(crate) fn note_write(written: &mut Vec<Option<String>>, e: &Expr) {
        let E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnySet),
            args,
        } = &e.kind
        else {
            return;
        };
        written.push(match args.get(1).map(|k| &k.kind) {
            Some(E::Lit(Lit::Str(k))) => Some(k.to_string()),
            _ => None,
        });
    }
}

/// The methods and accessors an object of type `a` has, with their names in `AdtInfo::methods`
/// (`get x`, `set x`): a literal's own, a class's from its prototypes.
pub(super) fn methods<'c>(cx: &'c Ctx, a: &'c AdtInfo) -> Vec<(&'c str, DefId)> {
    let mut out = vec![];
    let mut cur = Some(a);
    for _ in 0..64 {
        let Some(a) = cur else { break };
        let own = a.methods.iter().filter(|(_, m)| !m.is_static);
        out.extend(own.map(|(name, m)| (name.as_str(), m.def)));
        cur = match a.base.map(|b| cx.ty.kind(b)) {
            Some(TyKind::Adt(b, _)) => cx.adt(*b),
            _ => None,
        };
    }
    out
}

/// The names of the methods and accessors an object of type `a` has.
fn members<'c>(cx: &'c Ctx, a: &'c AdtInfo) -> Vec<&'c str> {
    let name = |n: &'c str| {
        let n = n.strip_prefix("get ").unwrap_or(n);
        n.strip_prefix("set ").unwrap_or(n)
    };
    (methods(cx, a).into_iter()).map(|(n, _)| name(n)).collect()
}

/// The fields of struct, object type or class `d`, by name: as the finished definition has them,
/// whose types are the program's (`crate::readonly::erase`), or, while bodies are checked, as
/// they are declared.
pub(crate) fn fields<'c>(cx: &'c Ctx, d: DefId) -> Vec<(&'c str, TyId)> {
    match (cx.defs.get(d.0 as usize), cx.adt(d)) {
        (Some(Some(Def::Adt(a))), _) => {
            (a.fields.iter()).map(|f| (f.name.as_str(), f.ty)).collect()
        }
        (_, Some(a)) => a.fields.iter().map(|f| (f.name.as_str(), f.ty)).collect(),
        _ => vec![],
    }
}

/// The parameter types of function `f`, without `this`, and what it returns, as [`fields`].
pub(super) fn signature(cx: &Ctx, f: DefId) -> (Vec<TyId>, TyId) {
    let info = cx.fn_info(f);
    match cx.defs.get(f.0 as usize) {
        Some(Some(Def::Fn(d))) => {
            let this = usize::from(info.this.is_some());
            (d.params.iter().skip(this).map(|p| p.ty).collect(), d.ret)
        }
        _ => (info.params.iter().map(|p| p.ty).collect(), info.ret),
    }
}

/// The payload types of union or enum `d`, as [`fields`].
pub(crate) fn payloads(cx: &Ctx, d: DefId) -> Vec<TyId> {
    match (cx.defs.get(d.0 as usize), cx.enum_info(d)) {
        (Some(Some(Def::Enum(e))), _) => (e.variants.iter())
            .flat_map(|v| v.payload.iter().copied())
            .collect(),
        (_, Some(e)) => (e.variants.iter())
            .flat_map(|v| v.payload.iter().copied())
            .collect(),
        _ => vec![],
    }
}

/// The types the values code gets from held ones have ([`parts`]), nearest first, each once.
///
/// A method of a generic class that returns the class at a type made of its argument (`T<X>`'s
/// `grow(): T<[X, X]>`) gives a larger type at each step, without end
/// (`crate::throws::any_calls`, #4906), so how often the instantiations on the way to a type
/// became larger is bounded, not how long the way is.
pub(super) struct Reached {
    todo: VecDeque<Step>,
    seen: FxHashSet<TyId>,
    /// Some types were left out: too many, or ones past the bound. What the walk is for holds
    /// for any type then.
    pub(super) cut: bool,
}

/// A type to look at, the size of the largest instantiation on the way to it, and how often a
/// larger one came.
struct Step {
    ty: TyId,
    largest: usize,
    grown: u32,
}

impl Reached {
    pub(super) fn new(held: impl IntoIterator<Item = TyId>) -> Reached {
        let start = |ty| Step {
            ty,
            largest: 0,
            grown: 0,
        };
        Reached {
            todo: held.into_iter().map(start).collect(),
            seen: FxHashSet::default(),
            cut: false,
        }
    }

    /// The next type; what it gives comes later, unless it is `closed` to the walk.
    pub(super) fn next(
        &mut self,
        cx: &mut Ctx,
        closed: impl Fn(&Ctx, TyId) -> bool,
    ) -> Option<TyId> {
        use crate::throws::any_calls::{type_size, MAX_NESTING, MAX_TYPE_SIZE};
        while let Some(mut at) = self.todo.pop_front() {
            let t = at.ty;
            if !self.seen.insert(t) {
                continue;
            }
            if self.seen.len() > MAX_TYPES {
                self.cut = true;
                return None;
            }
            if matches!(cx.ty.kind(t), TyKind::Adt(_, args) if !args.is_empty()) {
                let size = type_size(cx, t, MAX_TYPE_SIZE);
                if size > at.largest {
                    (at.largest, at.grown) = (size, at.grown + 1);
                }
                if size > MAX_TYPE_SIZE || at.grown > MAX_NESTING {
                    self.cut = true;
                    continue;
                }
            }
            if !closed(cx, t) {
                let step = |ty| Step { ty, ..at };
                self.todo.extend(parts(cx, t).into_iter().map(step));
            }
            return Some(t);
        }
        None
    }
}

/// Is `t` a record?
fn is_record(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Adt(d, _) if cx.enum_info(*d).is_none() => {
            (cx.adt(*d)).is_some_and(|a| a.name == "Record" || a.name.ends_with("::Record"))
        }
        _ => false,
    }
}

/// The types of the values code can get from one of type `t` held as `any`: its elements,
/// payloads and fields, what it or a method of it returns, what a promise settles with, and what
/// a class of std's holds (its type arguments).
pub(super) fn parts(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let (parts, args) = match cx.ty.kind(t).clone() {
        TyKind::Array(e) | TyKind::Option(e, _) => return vec![e],
        TyKind::Tuple(p) => return p,
        TyKind::Map(k, v) | TyKind::Promise(k, v) => return vec![k, v],
        TyKind::FnPtr { ret, .. } => return vec![ret],
        TyKind::Adt(d, args) => {
            let mut parts: Vec<TyId> = vec![];
            if cx.enum_info(d).is_some() {
                parts.extend(payloads(cx, d));
            } else if let Some(a) = cx.adt(d) {
                // Node lists no keys for std's classes, whose fields are its own.
                if a.kind == AdtKind::Class && super::std_def(cx, d) {
                    return args;
                }
                parts.extend(fields(cx, d).into_iter().map(|(_, t)| t));
                parts.extend((methods(cx, a).into_iter()).map(|(_, m)| signature(cx, m).1));
            }
            (parts, args)
        }
        _ => return vec![],
    };
    (parts.into_iter())
        .map(|p| match args.is_empty() {
            true => p,
            false => cx.subst(p, &args),
        })
        .collect()
}

/// The targets of the program's conversions of an `any` that `keep` selects, as each site
/// instantiating their definitions makes them, and, where there are any, the keys the values held
/// as `any` anywhere in the program may have, std's code it has included.
pub(crate) fn conversions_and_keys(
    cx: &mut Ctx,
    keep: &mut dyn FnMut(&mut Ctx, TyId) -> bool,
) -> (Targets, KeySources) {
    let mut out = KeySources::default();
    if crate::instantiation_cycles::has_growing_cycle(cx) {
        return (Targets::default(), out);
    }
    let units = collect(cx);
    let callers = callers_of(&units);
    let (mut convs, mut any) = (vec![], false);
    let any_written: Vec<_> = (units.iter())
        .flat_map(|(d, u)| {
            let std = super::std_def(cx, *d);
            // std's writes of a computed key are into its own records and arrays.
            (u.written.iter()).filter(move |k| !std || k.is_some())
        })
        .cloned()
        .collect();
    for (d, u) in &units {
        for (t, span) in &u.convs {
            if keep(cx, *t) {
                convs.push((*d, *t, 0, *span));
            }
        }
        let taken = super::taken::targets(cx, &u.held, &any_written);
        any |= taken.any;
        for t in taken.types {
            if keep(cx, t) {
                convs.push((*d, t, 0, Span::DUMMY));
            }
        }
    }
    let mut types = vec![];
    carry(cx, &callers, convs, &mut |_, t, _, _| types.push(t));
    types.sort_unstable_by_key(|t| t.0);
    types.dedup();
    let targets = Targets { types, any };
    if targets.is_none() {
        return (targets, out);
    }
    let mut start = vec![];
    for (d, u) in &units {
        start.extend(u.held.iter().map(|&t| (*d, t, 0, Span::DUMMY)));
        let mut written = u.written.clone();
        if super::std_def(cx, *d) {
            KeySources::std_writes(&mut written);
        }
        out.write(&written);
    }
    let mut held: Vec<TyId> = vec![];
    carry(cx, &callers, start, &mut |_, t, _, _| held.push(t));
    out.hold(cx, held);
    // Every type parameter is carried to what it is given: what is left is not known.
    out.open |= out.params;
    let keyed = crate::body::lazy_std::has_keyed_types(cx);
    out.any_object(cx, keyed);
    (targets, out)
}

/// Is `t` a type lowering evaluates whole: no deferred type (`TyKind::Op`), type in error or
/// type parameter in it, nor in a type its values' fields hold at any depth? A type substituted
/// here may be of an instantiation no code runs.
fn is_known(cx: &Ctx, t: TyId) -> bool {
    let mut params = false;
    (cx.ty).visit(t, &mut |k| params |= matches!(k, TyKind::Param(_)));
    if params {
        return false;
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut todo = vec![t];
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        let (mut defs, mut unknown) = (vec![], seen.len() > MAX_TYPES);
        cx.ty.visit(t, &mut |k| match k {
            TyKind::Adt(d, _) => defs.push(*d),
            TyKind::Op(..) | TyKind::Error => unknown = true,
            _ => {}
        });
        if unknown {
            return false;
        }
        for d in defs {
            todo.extend(payloads(cx, d));
            // What a class of std's has inside is its own.
            if cx.enum_info(d).is_none() && !super::std_def(cx, d) {
                todo.extend(fields(cx, d).into_iter().map(|(_, t)| t));
            }
        }
    }
    true
}

impl KeySources {
    /// Adds the types `todo`, held as `any`, and what is read through their values.
    fn hold(&mut self, cx: &mut Ctx, held: Vec<TyId>) {
        let out = self;
        let mut reached = Reached::new(held);
        while let Some(t) = reached.next(cx, is_record) {
            if is_record(cx, t) {
                out.open = true;
                out.objects.push(t);
                continue;
            }
            match cx.ty.kind(t).clone() {
                TyKind::Map(..) => out.open = true,
                TyKind::Param(_) | TyKind::Op(..) => out.params = true,
                TyKind::Adt(d, _) if cx.enum_info(d).is_none() => {
                    let Some(a) = cx.adt(d) else { continue };
                    if a.kind != AdtKind::Class || !super::std_def(cx, d) {
                        let fields_only = a.methods.is_empty();
                        out.shapes.insert(d);
                        // Not one lowering can't evaluate, as with the errors of a function
                        // in it: its objects take the path of any other value.
                        if cx.is_object_type(t) && fields_only && is_known(cx, t) {
                            out.objects.push(t);
                        }
                    }
                }
                TyKind::Dyn(..) if cx.dynamic(t).is_none() => out.ifaces = true,
                _ => {}
            }
        }
        out.open |= reached.cut;
        // By name: ids follow the order the check made the types in, which code that isn't in the
        // program changes (a view it was refused), and the order is that of the tests lowering
        // writes.
        (out.objects).sort_by_cached_key(|&t| {
            // Two modules' types may show the same name.
            let full = match cx.ty.kind(t) {
                TyKind::Adt(d, _) => cx.adt(*d).map(|a| a.name.clone()),
                _ => None,
            };
            (cx.display(t), full, t.0)
        });
    }
}
