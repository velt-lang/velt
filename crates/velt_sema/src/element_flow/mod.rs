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

mod edges;
mod runs;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{FileId, Span};

use crate::ctx::Ctx;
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

    /// The places an element may be at.
    fn reached(&self) -> FxHashSet<Place> {
        let mut from: FxHashMap<Place, Vec<Place>> = FxHashMap::default();
        for (&a, bs) in &self.to {
            bs.iter().for_each(|&b| from.entry(b).or_default().push(a));
        }
        let mut reached = FxHashSet::default();
        spread(&self.to, vec![Place::Converted], &mut reached);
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

/// Adds the places of `work`, and those their edges lead to, to `seen`.
fn spread(edges: &FxHashMap<Place, Vec<Place>>, mut work: Vec<Place>, seen: &mut FxHashSet<Place>) {
    while let Some(p) = work.pop() {
        if seen.insert(p) {
            work.extend(edges.get(&p).into_iter().flatten());
        }
    }
}

/// The writes among `writes` that may reach an element of a converted array (module docs).
pub(crate) fn element_writes(cx: &mut Ctx, writes: &[Write]) -> Vec<(Option<TyId>, String)> {
    let std: FxHashSet<FileId> = (cx.modules.iter().filter(|m| m.is_std))
        .map(|m| m.file)
        .collect();
    let shapes = element_shapes(cx);
    let flow = edges::flow(cx, &std, shapes);
    let reached = flow.reached();
    let mut out: Vec<(Option<TyId>, String)> = vec![];
    for w in writes.iter().filter(|w| !std.contains(&w.span.file)) {
        let around = |s: &Span| s.file == w.span.file && s.lo <= w.span.lo && w.span.hi <= s.hi;
        let sites: Vec<_> = flow.written.iter().filter(|(s, _)| around(s)).collect();
        // The innermost: another may be in the function a call is given.
        let inner = sites.iter().map(|(s, _)| s.hi - s.lo).min();
        let mut at = (sites.iter()).filter(|(s, _)| Some(s.hi - s.lo) == inner);
        // A write in a form the walk doesn't know may reach one.
        let may = inner.is_none() || at.any(|(_, from)| from.iter().any(|p| reached.contains(p)));
        if may && !out.iter().any(|o| o.0 == w.ty && o.1 == w.name) {
            out.push((w.ty, w.name.clone()));
        }
    }
    out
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
    let mut names: Vec<String> = (cx.adt(d)?.fields.iter()).map(|f| f.name.clone()).collect();
    names.sort_unstable();
    Some(names)
}
