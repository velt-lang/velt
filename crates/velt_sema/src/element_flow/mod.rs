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

/// Writes of fields: the type written, where it is known, and the field's name (empty: any).
type Written = Vec<(Option<TyId>, String)>;

/// The flow of a program, and its writes of fields.
#[derive(Default)]
struct Flow {
    to: FxHashMap<Place, Vec<Place>>,
    /// What is stored into a container: where it may come from, and where the container may.
    stores: Vec<(Vec<Place>, Vec<Place>)>,
    /// What is written into the elements of an array, of this type: where it may come from, and
    /// where the array may.
    moved: Vec<(TyId, Vec<Place>, Vec<Place>)>,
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

    /// The places a value at `start` may get to.
    fn reached(&self, start: Place) -> FxHashSet<Place> {
        let mut from: FxHashMap<Place, Vec<Place>> = FxHashMap::default();
        for (&a, bs) in &self.to {
            bs.iter().for_each(|&b| from.entry(b).or_default().push(a));
        }
        let mut reached = FxHashSet::default();
        spread(&self.to, vec![start], &mut reached);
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
                let mut held = FxHashSet::default();
                spread(&from, containers.clone(), &mut held);
                spread(&self.to, held.into_iter().collect(), &mut reached);
            }
        }
    }
}

impl Flow {
    /// The writes that put an element of a converted array into one (`xs[0] = xs[1]`,
    /// `xs.reverse()`), as writes of any field of its type: a copy of the element has the
    /// converted type, which the array itself can't hold. `reached`: where such an element may be.
    fn moves(&self, reached: &FxHashSet<Place>) -> Written {
        // An array that elements were put into (`own.push(xs[0])`) is no converted one.
        let mut arrays = FxHashSet::default();
        spread(&self.to, vec![Place::Converted], &mut arrays);
        let mut out: Written = vec![];
        for (t, values, into) in &self.moved {
            let moves = values.iter().any(|v| reached.contains(v))
                && into.iter().any(|a| arrays.contains(a));
            if moves && !out.iter().any(|o| o.0 == Some(*t)) {
                out.push((Some(*t), String::new()));
            }
        }
        out
    }
}

/// Adds the places of `work`, and those their edges lead to, to `seen`.
fn spread(edges: &FxHashMap<Place, Vec<Place>>, mut work: Vec<Place>, seen: &mut FxHashSet<Place>) {
    while let Some(p) = work.pop() {
        if seen.insert(p) {
            work.extend(edges.get(&p).into_iter().flatten());
        }
    }
}

/// The files of std, whose bodies the flow doesn't walk.
fn std_files(cx: &Ctx) -> FxHashSet<FileId> {
    (cx.modules.iter().filter(|m| m.is_std))
        .map(|m| m.file)
        .collect()
}

/// The writes among `writes` that may reach an element of a converted array (module docs), and
/// those that move its elements ([`Flow::moves`]).
pub(crate) fn element_writes(cx: &mut Ctx, writes: &[Write]) -> Written {
    let std = std_files(cx);
    let rows = rows_targets(cx);
    let shapes = element_shapes(cx, &rows);
    let flow = edges::flow(cx, &std, (shapes, rows), &[]);
    let reached = flow.reached(Place::Converted);
    let mut out = flow.moves(&reached);
    for w in writes.iter().filter(|w| !std.contains(&w.span.file)) {
        let may =
            (flow.receivers(w.span)).is_none_or(|from| from.iter().any(|p| reached.contains(p)));
        if may && !out.iter().any(|o| o.0 == w.ty && o.1 == w.name) {
            out.push((w.ty, w.name.clone()));
        }
    }
    out
}

/// The object types dynamic values are cast to that hold arrays of object types
/// (`{ rows: Row[] }`).
pub(crate) fn rows_targets(cx: &mut Ctx) -> Vec<TyId> {
    let mut out = cx.object_impls.views.targets.clone();
    out.retain(|&t| cx.holds_rows(t));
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
    let flow = edges::flow(cx, &std_files(cx), (shapes, vec![]), types);
    let receivers: Vec<Option<Vec<Place>>> =
        writes.iter().map(|w| flow.receivers(w.span)).collect();
    (0..types.len() as u32)
        .map(|k| {
            let reached = flow.reached(Place::Held(k));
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
/// one, with those of `rows` ([`rows_targets`]): an object type of other names is no element.
fn element_shapes(cx: &mut Ctx, rows: &[TyId]) -> FxHashSet<Vec<String>> {
    let mut out = FxHashSet::default();
    let mut seen = FxHashSet::default();
    let elements = cx.object_impls.views.elements.clone();
    for t in elements.into_iter().chain(rows.iter().copied()) {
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
