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
//! reach (`crate::key_order_writes`), and [`origins`] which of those may add a
//! key to one.

mod edges;
mod origins;
mod runs;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{FileId, Span};

use crate::check_work::add_element_flow_steps as count;
use crate::ctx::Ctx;
use crate::defs::AdtInfo;
use crate::hir::{DefId, LocalId, TyId, TyKind};
use crate::object_copies::{holds_by, Write};

pub(crate) use origins::added_keys;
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
    /// A value of this type, made dynamic ([`added_keys`]).
    Made(TyId),
}

/// Writes of fields: the type written, where it is known, and the field's name (empty: any).
type Written = Vec<(Option<TyId>, String)>;

/// The flow of a program, and its writes of fields.
#[derive(Default)]
struct Flow {
    to: FxHashMap<Place, Vec<Place>>,
    /// The pairs in `to`: one place may lead to thousands (a value made dynamic given to them all).
    linked: FxHashSet<(Place, Place)>,
    /// What is stored into a container: where it may come from, and where the container may.
    stores: Vec<(Vec<Place>, Vec<Place>)>,
    /// What is written into the elements of an array, of this type: where it may come from, and
    /// where the array may.
    moved: Vec<(TyId, Vec<Place>, Vec<Place>)>,
    /// Each write, with where the object written may come from: the field's name or key is within
    /// the span.
    written: Vec<(Span, Vec<Place>)>,
    /// The parameters of the runs walked, for [`added_keys`]: one that no place leads to is given
    /// nothing (the shared run of a function whose calls have runs of their own).
    params: FxHashSet<Place>,
}

impl Flow {
    fn link(&mut self, from: Place, to: Place) {
        let v = self.to.entry(from).or_default();
        if from != to && self.linked.insert((from, to)) {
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

    /// The writes that put an element of a converted array into one (`xs[0] = xs[1]`,
    /// `xs.reverse()`), as writes of any field of its type: a copy of the element has the
    /// converted type, which the array itself can't hold. `walks`: from [`Place::Converted`].
    fn moves(&self, walks: &Walks) -> Written {
        let mut out: Written = vec![];
        if self.moved.is_empty() {
            return out;
        }
        // The converted arrays: not one that elements were put into (`own.push(xs[0])`).
        let (mut arrays, mut work) = (FxHashSet::default(), vec![Place::Converted]);
        while let Some(p) = work.pop() {
            if arrays.insert(p) {
                count(1);
                work.extend(self.to.get(&p).into_iter().flatten());
            }
        }
        for (t, values, into) in &self.moved {
            let moves =
                values.iter().any(|v| walks.reaches(v)) && into.iter().any(|a| arrays.contains(a));
            if moves && !out.iter().any(|o| o.0 == Some(*t)) {
                out.push((Some(*t), String::new()));
            }
        }
        out
    }
}

/// A set of places being filled: which are in it, and those whose edges are still to be followed.
struct Filling {
    /// Per place the number of the walk that added it.
    in_walk: Vec<u32>,
    work: Vec<u32>,
}

impl Filling {
    fn add(&mut self, p: u32, walk: u32) {
        let last = &mut self.in_walk[p as usize];
        if *last != walk {
            *last = walk;
            self.work.push(p);
        }
    }
}

/// The walks of a [`Flow`], one for each place asked about ([`Walks::start`]): its places as
/// numbers and its edges both ways, made once for all.
struct Walks {
    ids: FxHashMap<Place, u32>,
    to: Vec<Vec<u32>>,
    from: Vec<Vec<u32>>,
    /// Per place, the stores of a value that may come from there.
    stores_of: Vec<Vec<u32>>,
    /// Per store, where its container may come from, and the last walk that took it.
    stores: Vec<(Vec<u32>, u32)>,
    /// The walk that ran last, and where it started.
    walk: u32,
    start: Place,
    /// Where the value may get to.
    reached: Filling,
    /// The containers it is stored into, and where they may come from.
    held: Filling,
}

impl Walks {
    fn new(flow: &Flow) -> Walks {
        let mut ids: FxHashMap<Place, u32> = FxHashMap::default();
        let mut id = |p: Place| {
            let next = ids.len() as u32;
            *ids.entry(p).or_insert(next)
        };
        let mut edges: Vec<(u32, u32)> = vec![];
        for (&a, bs) in &flow.to {
            let a = id(a);
            edges.extend(bs.iter().map(|&b| (a, id(b))));
        }
        let mut values: Vec<Vec<u32>> = vec![];
        let mut stores = vec![];
        for (vs, containers) in &flow.stores {
            values.push(vs.iter().map(|&v| id(v)).collect());
            stores.push((containers.iter().map(|&c| id(c)).collect(), 0));
        }
        let n = ids.len();
        let filling = || Filling {
            in_walk: vec![0; n],
            work: vec![],
        };
        let mut w = Walks {
            ids,
            to: vec![vec![]; n],
            from: vec![vec![]; n],
            stores_of: vec![vec![]; n],
            stores,
            walk: 0,
            start: Place::Heap,
            reached: filling(),
            held: filling(),
        };
        for (a, b) in edges {
            w.to[a as usize].push(b);
            w.from[b as usize].push(a);
        }
        for (i, vs) in values.into_iter().enumerate() {
            for v in vs {
                w.stores_of[v as usize].push(i as u32);
            }
        }
        w
    }

    /// Finds the places a value at `start` may get to ([`Walks::reaches`]). What is stored into a
    /// container gets to every place the container came from, and on from there: the container is
    /// the one object at each of them. Each place and each store is looked at once, whatever the
    /// number of stores that lead to it.
    fn start(&mut self, start: Place) {
        self.walk += 1;
        self.start = start;
        let Some(&first) = self.ids.get(&start) else {
            return;
        };
        self.reached.add(first, self.walk);
        loop {
            if let Some(p) = self.reached.work.pop() {
                count(1 + self.to[p as usize].len() + self.stores_of[p as usize].len());
                for &q in &self.to[p as usize] {
                    self.reached.add(q, self.walk);
                }
                for &s in &self.stores_of[p as usize] {
                    let (containers, taken) = &mut self.stores[s as usize];
                    if *taken != self.walk {
                        *taken = self.walk;
                        containers.iter().for_each(|&c| self.held.add(c, self.walk));
                    }
                }
            } else if let Some(p) = self.held.work.pop() {
                count(1 + self.from[p as usize].len());
                self.reached.add(p, self.walk);
                for &q in &self.from[p as usize] {
                    self.held.add(q, self.walk);
                }
            } else {
                return;
            }
        }
    }

    /// Did the last walk get to `p`?
    fn reaches(&self, p: &Place) -> bool {
        let at = |&i: &u32| self.reached.in_walk[i as usize] == self.walk;
        *p == self.start || self.ids.get(p).is_some_and(at)
    }
}

/// The files of std, whose bodies the flow doesn't walk.
fn std_files(cx: &Ctx) -> FxHashSet<FileId> {
    (cx.modules.iter().filter(|m| m.is_std))
        .map(|m| m.file)
        .collect()
}

/// The object types dynamic values are cast to that hold arrays of object types
/// (`{ rows: Row[] }`).
pub(crate) fn rows_targets(cx: &mut Ctx) -> Vec<TyId> {
    let views = &cx.object_impls.views;
    let mut out = views.targets.clone();
    out.extend(views.given.iter().map(|g| g.0));
    out.sort_unstable();
    out.dedup();
    let mut rows = crate::object_copies::holders::Holders::default();
    out.retain(|&t| cx.holds_rows(t, &mut rows));
    out
}

/// The writes among `writes` that may reach an element of a converted array (module docs), and
/// those that move its elements ([`Flow::moves`]).
pub(crate) fn element_writes(cx: &mut Ctx, writes: &[Write]) -> Written {
    let std = std_files(cx);
    let rows = rows_targets(cx);
    let shapes = element_shapes(cx, &rows);
    let flow = edges::flow(cx, &std, (shapes, rows), &[], false);
    let mut walks = Walks::new(&flow);
    walks.start(Place::Converted);
    let mut out = flow.moves(&walks);
    for w in writes.iter().filter(|w| !std.contains(&w.span.file)) {
        let may = (flow.receivers(w.span)).is_none_or(|from| from.iter().any(|p| walks.reaches(p)));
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
    let flow = edges::flow(cx, &std_files(cx), (shapes, vec![]), types, false);
    let receivers: Vec<Option<Vec<Place>>> =
        writes.iter().map(|w| flow.receivers(w.span)).collect();
    let mut walks = Walks::new(&flow);
    (0..types.len() as u32)
        .map(|k| {
            walks.start(Place::Held(k));
            (writes.iter().zip(&receivers))
                .filter(|(_, from)| {
                    (from.as_ref()).is_none_or(|f| f.iter().any(|p| walks.reaches(p)))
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
