//! Which field writes may reach an element of an array, a tuple or a record that the program
//! converts from a dynamic value (`(x as Row[])[0].n = 1`): such a write is lost in a copy of the
//! element, so its type takes views (`Ctx::element_pairs`, #5879). A view is slower to read than
//! a copy, so a write to another object of the type (`const own: Row = { n: 1 }; own.n = 2`)
//! must not ask for one.
//!
//! The flow ([`edges`]) is one between places: locals, module variables, results and the fields of
//! each class or name. An element, and an array, a map or a tuple that holds one, count as the
//! value it came from, so a place is reached by an element where the value in it may be one or
//! hold one. What is stored into a container (`xs.push(row)`) reaches the places the container
//! came from as well. A call of std gives back, keeps in its receiver and passes to its callbacks
//! what it is given: std's own bodies aren't walked. The program's functions are walked once for
//! each call that gives them such a value ([`runs`]). What can't be followed goes to one place, the
//! heap. A path it misses leaves a copy, as without views.
//!
//! [`held_written`] asks the same flow which objects held as `any` a write through `any` may
//! reach (`crate::key_order_writes`).

mod edges;
mod runs;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{FileId, Span};

use crate::ctx::Ctx;
use crate::defs::AdtInfo;
use crate::hir::{DefId, LocalId, TyId, TyKind};
use crate::object_copies::{holds_by, Write};

use runs::Run;

/// Where a value may be.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    /// A local or parameter of a run of a function ([`runs`]).
    Local(Run, LocalId),
    /// What a run of a function returns or yields.
    Ret(Run),
    /// A module variable or a static field.
    Global(DefId),
    /// A field of the classes with this root, or of the object types (`None`), by its name.
    Field(Option<DefId>, u32),
    /// Everything not followed.
    Heap,
    /// An array, a tuple or a record made from a dynamic value, or an element of one.
    Converted,
    /// An object of the type with this index in [`held_written`]'s, or a value holding one, made
    /// dynamic.
    Held(u32),
}

/// The flow of a program, and its writes of fields.
#[derive(Default)]
struct Flow {
    to: FxHashMap<Place, Vec<Place>>,
    /// What is stored into a container: where it may come from, and where the container may.
    stores: Vec<(Vec<Place>, Vec<Place>)>,
    /// Each write, with where the object written may come from: the field's name or key is within
    /// the span.
    written: Vec<(Span, Vec<Place>)>,
}

impl Flow {
    fn link(&mut self, from: Place, to: Place) {
        let v = self.to.entry(from).or_default();
        if from != to && !v.contains(&to) {
            v.push(to);
        }
    }

    /// Where the object the write `at` changes may come from; `None`: a write in a form the walk
    /// doesn't know, which may change any.
    fn receivers(&self, at: Span) -> Option<Vec<Place>> {
        let around = |s: &Span| s.file == at.file && s.lo <= at.lo && at.hi <= s.hi;
        let sites = || self.written.iter().filter(|(s, _)| around(s));
        // The innermost: another may be in the function a call is given.
        let inner = sites().map(|(s, _)| s.hi - s.lo).min()?;
        let at = sites().filter(|(s, _)| s.hi - s.lo == inner);
        Some(at.flat_map(|(_, from)| from.iter().copied()).collect())
    }

    /// The edges the other way round: where what is at a place may come from.
    fn reversed(&self) -> FxHashMap<Place, Vec<Place>> {
        let mut from: FxHashMap<Place, Vec<Place>> = FxHashMap::default();
        for (&a, bs) in &self.to {
            bs.iter().for_each(|&b| from.entry(b).or_default().push(a));
        }
        from
    }

    /// The places a value at `start` may get to; `from`: [`Self::reversed`], one for every start.
    fn reached(&self, from: &FxHashMap<Place, Vec<Place>>, start: Place) -> FxHashSet<Place> {
        let mut reached = FxHashSet::default();
        spread(&self.to, vec![start], &mut reached);
        // The places the containers stored into so far may be from: walked back once each, as
        // many stores are into the same ones.
        let mut held = FxHashSet::default();
        let mut stores: Vec<_> = self.stores.iter().collect();
        loop {
            let (now, later): (Vec<_>, Vec<_>) = (stores.into_iter())
                .partition(|(values, _)| values.iter().any(|v| reached.contains(v)));
            if now.is_empty() {
                return reached;
            }
            stores = later;
            for (_, containers) in now {
                // The container is the one object at each place it came from.
                let new = spread(from, containers.clone(), &mut held);
                spread(&self.to, new, &mut reached);
            }
        }
    }
}

/// Adds the places of `work`, and those their edges lead to, to `seen`; gives the ones that were
/// not in it.
fn spread(
    edges: &FxHashMap<Place, Vec<Place>>,
    mut work: Vec<Place>,
    seen: &mut FxHashSet<Place>,
) -> Vec<Place> {
    let mut new = vec![];
    while let Some(p) = work.pop() {
        if seen.insert(p) {
            new.push(p);
            work.extend(edges.get(&p).into_iter().flatten());
        }
    }
    new
}

/// The files of std, whose bodies the flow doesn't walk.
fn std_files(cx: &Ctx) -> FxHashSet<FileId> {
    (cx.modules.iter().filter(|m| m.is_std))
        .map(|m| m.file)
        .collect()
}

/// The writes among `writes` that may reach an element of a converted array (module docs).
pub(crate) fn element_writes(cx: &mut Ctx, writes: &[Write]) -> Vec<(Option<TyId>, String)> {
    let std = std_files(cx);
    let shapes = element_shapes(cx);
    let flow = edges::flow(cx, &std, shapes, &[]);
    let reached = flow.reached(&flow.reversed(), Place::Converted);
    let mut out: Vec<(Option<TyId>, String)> = vec![];
    for w in writes.iter().filter(|w| !std.contains(&w.span.file)) {
        let may =
            (flow.receivers(w.span)).is_none_or(|from| from.iter().any(|p| reached.contains(p)));
        if may && !out.iter().any(|o| o.0 == w.ty && o.1 == w.name) {
            out.push((w.ty, w.name.clone()));
        }
    }
    out
}

/// For each object type of `types`, the writes among `writes` that may change an object of it
/// held as a dynamic value (module docs).
pub(crate) fn held_written<'w>(
    cx: &Ctx,
    types: &[DefId],
    writes: &[&'w Write],
) -> Vec<Vec<&'w Write>> {
    let of = |d: &DefId| cx.adt(*d).map(|a| shape_of(a));
    let mut shapes: FxHashSet<Vec<String>> = types.iter().filter_map(of).collect();
    let targets = &cx.object_impls.views.targets;
    shapes.extend(targets.iter().filter_map(|&t| shape(cx, t)));
    let flow = edges::flow(cx, &std_files(cx), shapes, types);
    let receivers: Vec<Option<Vec<Place>>> =
        writes.iter().map(|w| flow.receivers(w.span)).collect();
    let from = flow.reversed();
    (0..types.len() as u32)
        .map(|k| {
            let reached = flow.reached(&from, Place::Held(k));
            (writes.iter().zip(&receivers))
                .filter(|(_, from)| {
                    (from.as_ref()).is_none_or(|f| f.iter().any(|p| reached.contains(p)))
                })
                .map(|(w, _)| *w)
                .collect()
        })
        .collect()
}

/// The names of the fields of each object type an element is converted to, and of those within
/// one: an object type of other names is no element.
fn element_shapes(cx: &mut Ctx) -> FxHashSet<Vec<String>> {
    let mut out = FxHashSet::default();
    let mut seen = FxHashSet::default();
    for t in cx.object_impls.views.elements.clone() {
        let mut note = |cx: &mut Ctx, x: TyId| {
            out.extend(shape(cx, x));
            false
        };
        holds_by(cx, t, &mut note, &mut seen);
    }
    out
}

/// The names of the fields of object type `t`, sorted.
fn shape(cx: &Ctx, t: TyId) -> Option<Vec<String>> {
    let TyKind::Adt(d, _) = *cx.ty.kind(t) else {
        return None;
    };
    if !cx.is_object_type(t) {
        return None;
    }
    cx.adt(d).map(shape_of)
}

/// The names of the fields of `a`, sorted.
pub(crate) fn shape_of(a: &AdtInfo) -> Vec<String> {
    let mut names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
    names.sort_unstable();
    names
}
