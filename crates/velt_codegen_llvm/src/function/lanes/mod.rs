//! Lane slots: math on Copy structs of floats as LLVM vector operations (#4167).
//!
//! In a release build velt_opt has inlined a struct's methods and split its locals into one
//! local per field, so `a.add(b)` on a `Vec3` reaches this backend as three statements that
//! do the same thing to three lanes:
//!
//! ```text
//! _5 = add _1, _3.0      _6 = add _2, (*_4).1      …
//! ```
//!
//! Left alone, each lane is its own `alloca double` and LLVM's SLP vectorizer has to find the
//! vector again, which on LLVM 23 it often doesn't. This analysis finds such runs: N
//! statements (N the lane count of an all-float struct of the program) applying one operation
//! to N lanes, consecutive or, when each field is a longer expression, one per group of the
//! statements of a field (`strided`). A run's locals share one `alloca` slot, each local one
//! lane, and the run becomes one vector instruction. Every other access to such a local stays
//! a scalar load or store of its lane, which LLVM's scalar replacement turns into lane
//! extracts and inserts, so grouping only decides speed, never results.
//!
//! A run's operands at one position are, lane by lane: the lanes of one slot in order,
//! consecutive fields of one place (one vector load), one operand in every lane (a splat), or
//! constants. A run of two or three lanes is only taken when one position is anchored in a
//! struct: a whole all-float aggregate in memory, or a slot ([`UNANCHORED`]). Struct literals
//! of an all-float aggregate (`p = Vec3 { _5, _6, _7 }`) become one vector store, and dot
//! products one vector multiply (`dot`). A copy of which some lanes are never used stays scalar
//! (`live`).

mod dot;
mod emit;
mod first;
mod live;
mod places;
mod strided;
#[cfg(test)]
mod tests;

use std::cell::OnceCell;

use velt_vir::math::MathOp;
use velt_vir::vir::{
    AggLayout, BinOp, Function, Local, Operand, Place, Program, Proj, Rvalue, Stmt, Ty, UnOp,
};

use live::Live;
use places::{
    address_taken, consecutive_fields, float_lanes, may_overlap, place_ty, pointer_reads, span,
    Span,
};

/// The most lanes a run has (velt_opt's `sroa` splits aggregates of at most 16 fields).
pub(super) const MAX_LANES: usize = 16;

/// The fewest lanes a struct has to be held in slots. Math on a two-field struct (`Vec2`) is
/// one vector operation instead of two scalar ones, while LLVM's loop vectorizer does better
/// on a loop over an array of them left scalar: two or more elements per iteration, which it
/// doesn't do once each element is a vector (`bench/structs/particles_struct` takes twice the
/// instructions).
pub(super) const MIN_LANES: usize = 3;

/// Runs of at least this many lanes are taken without an anchor: a struct that never touches
/// memory (`z = z * z + c` on locals) has none, and four or more statements doing the same
/// thing to distinct float locals are struct math, not scalar code by chance.
const UNANCHORED: usize = 4;

/// Lane assignments: per local, its slot and lane.
#[derive(Clone, Debug, Default)]
pub(super) struct Slots {
    pub of: Vec<Option<(u32, u32)>>,
    /// Per slot: the float type and the lane count.
    pub list: Vec<(Ty, usize)>,
}

/// One operand position of a run, or its destination.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Vector {
    /// All lanes of a slot, in order.
    Slot(u32),
    /// Consecutive fields of one place, starting with this one.
    Mem(Place),
    /// The same operand in every lane.
    Splat(Operand),
    /// A constant per lane.
    Consts(Vec<Operand>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum LaneOp {
    Copy,
    Bin(BinOp),
    Neg,
    Math(MathOp),
    /// A dot product: the lane products, then their sum in order (`Run::scalars`).
    Dot,
}

/// Statements of a block done as one vector operation, at statement `start`.
#[derive(Clone, Debug)]
pub(super) struct Run {
    pub start: usize,
    /// The statements it stands for from `start` on (0 for the second and later runs of a
    /// strided group, which the first one's count covers).
    pub len: usize,
    /// The lane count.
    pub width: usize,
    pub ty: Ty,
    pub op: LaneOp,
    pub args: Vec<Vector>,
    /// A slot or memory lanes.
    pub dest: Vector,
    /// For [`LaneOp::Dot`]: the locals of the products, then those of the partial sums.
    pub scalars: Vec<Place>,
}

/// The analysis' result for one function: the slots, and the runs of each block by start.
#[derive(Debug, Default)]
pub(super) struct Lanes {
    pub slots: Slots,
    pub runs: Vec<Vec<Run>>,
    /// Stores of poison at function entry (`first`).
    pub poison: Vec<Run>,
}

/// No slots and no runs (lanes off): every local in its own alloca, as without this module.
pub(super) fn none(func: &Function) -> Lanes {
    Lanes {
        slots: Slots {
            of: vec![None; func.locals.len()],
            list: Vec::new(),
        },
        runs: vec![Vec::new(); func.blocks.len()],
        poison: Vec::new(),
    }
}

/// Find the runs and slots of `func`, dot products among them with `dots`
/// (`Target::vector_dots`).
pub(super) fn analyze(program: &Program, func: &Function, dots: bool) -> Lanes {
    let mut widths: Vec<usize> = (program.aggs.iter())
        .filter_map(|a| float_lanes(a).map(|(_, n)| n))
        .collect();
    widths.sort_unstable_by(|a, b| b.cmp(a));
    widths.dedup();
    let mut lanes = none(func);
    let floats = (func.locals.iter()).any(|l| matches!(l.ty, Ty::F64 | Ty::F32));
    if widths.is_empty() || !floats {
        return lanes;
    }
    let shapes: Vec<Vec<_>> = (func.blocks.iter())
        .map(|b| {
            b.stmts
                .iter()
                .map(|s| shape(&program.aggs, func, s))
                .collect()
        })
        .collect();
    let alike: Vec<Alike> = shapes.iter().map(|s| alike(s)).collect();
    let least = widths.last().map_or(0, |&w| w - 1);
    let starts: Vec<Vec<usize>> = (func.blocks.iter().zip(&alike))
        .map(|(b, alike)| {
            (b.stmts.iter().enumerate())
                .filter(|&(i, s)| {
                    let runs = (1..=strided::MAX_STRIDE).any(|k| alike[k - 1][i] >= least * k);
                    runs || literal(s) || (dots && product(s))
                })
                .map(|(i, _)| i)
                .collect()
        })
        .collect();
    let mut a = Analysis {
        aggs: &program.aggs,
        func,
        shapes,
        alike,
        tried: starts.iter().map(|s| vec![None; s.len()]).collect(),
        starts,
        taken: address_taken(func),
        covered: (func.blocks.iter())
            .map(|b| vec![false; b.stmts.len()])
            .collect(),
        lanes: &mut lanes,
        loose: false,
        dots,
        live: OnceCell::new(),
    };
    // A run can anchor one before it (a loop-carried value first written by constants): go
    // over the function again while runs are found. Anchored runs first, so that a struct's
    // lanes get their slot before an unanchored run of another width could take them; then the
    // unanchored ones, and once more the anchored runs their slots anchor.
    for loose in [false, true, false] {
        a.loose = loose;
        a.sweep(&widths);
    }
    let Analysis { covered, taken, .. } = a;
    lanes.poison = first::stores(func, &lanes, &covered, &taken);
    for runs in &mut lanes.runs {
        // Stable: the runs of a strided group keep their order.
        runs.sort_by_key(|r| r.start);
    }
    lanes
}

/// An operand position before the slots are settled.
enum Class {
    /// Distinct locals that are in no slot yet: a slot is made for them.
    Fresh(Vec<Local>),
    Vector(Vector),
}

/// Runs found together and the slots they make (`Analysis::settle`).
type Found = (Vec<Run>, Vec<(Vec<Local>, Ty)>);

/// A statement as one lane: its destination, operation and operands.
type Lane<'a> = (&'a Place, LaneOp, Ops<'a>);

/// The one or two operands of a lane.
#[derive(Clone, Copy)]
struct Ops<'a>([&'a Operand; 2], usize);

impl<'a> Ops<'a> {
    fn one(a: &'a Operand) -> Ops<'a> {
        Ops([a, a], 1)
    }

    fn get(&self) -> &[&'a Operand] {
        &self.0[..self.1]
    }
}

struct Analysis<'a> {
    aggs: &'a [AggLayout],
    func: &'a Function,
    /// Per block and statement: the operation and float type it does as one lane ([`shape`]).
    shapes: Vec<Vec<Option<(LaneOp, Ty)>>>,
    /// Per block: how far shapes repeat ([`alike`]).
    alike: Vec<Alike>,
    /// Per block: the statements a run may start at, by the shapes after them.
    starts: Vec<Vec<usize>>,
    /// Per start: how many slots there were and whether the sweep was loose when it last formed
    /// no run.
    tried: Vec<Vec<Option<(usize, bool)>>>,
    taken: Vec<bool>,
    covered: Vec<Vec<bool>>,
    lanes: &'a mut Lanes,
    /// Runs of [`UNANCHORED`] lanes or more may be taken without an anchor (not copies).
    loose: bool,
    /// Dot products become one vector multiply.
    dots: bool,
    /// Which bytes of the locals are in use (worked out when the first copy asks).
    live: OnceCell<Live>,
}

/// What statement `s` does as one lane of a run, if it can be one: its operation and its
/// destination's float type. Worked out once per function, so the search for runs skips
/// every other statement without looking further.
fn shape(aggs: &[AggLayout], func: &Function, s: &Stmt) -> Option<(LaneOp, Ty)> {
    let (dest, op, _) = lane(s)?;
    let ty = place_ty(aggs, func, dest)?;
    matches!(ty, Ty::F64 | Ty::F32).then_some((op, ty))
}

/// Per stride `k` (at `k - 1`) and statement of a block: how many statements from it on have the
/// shape of the one `k` further on.
type Alike = [Vec<usize>; strided::MAX_STRIDE];

fn alike(shapes: &[Option<(LaneOp, Ty)>]) -> Alike {
    std::array::from_fn(|k| {
        let k = k + 1;
        let mut out = vec![0; shapes.len()];
        for i in (0..shapes.len().saturating_sub(k)).rev() {
            if shapes[i].is_some() && shapes[i] == shapes[i + k] {
                out[i] = out[i + 1] + 1;
            }
        }
        out
    })
}

/// Whether `s` is a product (of a dot product).
fn product(s: &Stmt) -> bool {
    matches!(s, Stmt::Assign(_, Rvalue::Binary(BinOp::Mul, ..)))
}

/// Whether `s` is a struct literal.
fn literal(s: &Stmt) -> bool {
    matches!(s, Stmt::Assign(_, Rvalue::Aggregate(..)))
}

/// Statement `s` as one lane.
fn lane(s: &Stmt) -> Option<Lane<'_>> {
    let Stmt::Assign(dest, rv) = s else {
        return None;
    };
    Some(match rv {
        Rvalue::Use(a) => (dest, LaneOp::Copy, Ops::one(a)),
        Rvalue::Binary(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div), a, b) => {
            (dest, LaneOp::Bin(*op), Ops([a, b], 2))
        }
        Rvalue::Unary(UnOp::Neg, a) => (dest, LaneOp::Neg, Ops::one(a)),
        Rvalue::Intrinsic(velt_vir::vir::Intrinsic::Math(m @ (MathOp::Sqrt | MathOp::Abs)), a)
            if a.len() == 1 =>
        {
            (dest, LaneOp::Math(*m), Ops::one(&a[0]))
        }
        _ => return None,
    })
}

impl Analysis<'_> {
    fn sweep(&mut self, widths: &[usize]) {
        for _ in 0..4 {
            let mut found = false;
            for b in 0..self.starts.len() {
                let mut next = 0;
                for n in 0..self.starts[b].len() {
                    let i = self.starts[b][n];
                    if i < next {
                        continue;
                    }
                    // Without a new slot since, the statement forms no run now either.
                    let now = (self.lanes.slots.list.len(), self.loose);
                    if self.tried[b][n].is_some_and(|(s, loose)| s == now.0 && loose >= now.1) {
                        continue;
                    }
                    match self.run_at(b, i, widths) {
                        Some(len) => {
                            found = true;
                            next = i + len;
                        }
                        None => self.tried[b][n] = Some(now),
                    }
                }
            }
            if !found {
                break;
            }
        }
    }

    fn operand_ty(&self, o: &Operand) -> Option<Ty> {
        match o {
            Operand::Copy(p) => place_ty(self.aggs, self.func, p),
            Operand::Const(_, t) => Some(*t),
        }
    }

    /// Whether statements `i .. i + n` of block `b` exist and are in no run yet.
    fn free(&self, b: usize, i: usize, n: usize) -> bool {
        let covered = &self.covered[b];
        i + n <= covered.len() && !covered[i..i + n].iter().any(|&c| c)
    }

    /// Runs starting at statement `i` of block `b`, if any; returns the statements they cover.
    fn run_at(&mut self, b: usize, i: usize, widths: &[usize]) -> Option<usize> {
        if !self.free(b, i, 1) {
            return None;
        }
        if let Some(found) = self.aggregate(b, i) {
            return Some(self.commit(b, found));
        }
        let (op, _) = self.shapes[b][i]?;
        for &w in widths {
            if self.alike[b][0][i] >= w - 1 && self.free(b, i, w) {
                let idx: Vec<usize> = (i..i + w).collect();
                let mut fresh = Vec::new();
                if let Some((run, anchored)) = self.try_run(b, &idx, &mut fresh) {
                    if anchored || self.loose_ok(w, run.op) {
                        return Some(self.commit(b, (vec![run], fresh)));
                    }
                }
            }
            if self.dots && op == LaneOp::Bin(BinOp::Mul) && self.free(b, i, 2 * w - 1) {
                if let Some(found) = self.try_dot(b, i, w) {
                    return Some(self.commit(b, found));
                }
            }
        }
        // Even widths only (`strided::even`).
        for &w in widths.iter().filter(|&&w| strided::even(w)) {
            if let Some(found) = self.try_strided(b, i, w) {
                return Some(self.commit(b, found));
            }
        }
        None
    }

    /// Whether a run of `w` lanes doing `op` may be taken without an anchor in this sweep.
    fn loose_ok(&self, w: usize, op: LaneOp) -> bool {
        self.loose && w >= UNANCHORED && op != LaneOp::Copy
    }

    fn commit(&mut self, b: usize, (runs, fresh): Found) -> usize {
        for (locals, ty) in fresh {
            let slots = &mut self.lanes.slots;
            // `classify` found them in no slot, and `settle` numbered the new slots from
            // `slots.list.len()` in this order: making every one keeps the numbers right.
            debug_assert!(
                locals.iter().all(|l| slots.of[l.0 as usize].is_none()),
                "ICE: a new slot's local is in a slot already"
            );
            let s = slots.list.len() as u32;
            slots.list.push((ty, locals.len()));
            for (k, l) in locals.iter().enumerate() {
                slots.of[l.0 as usize] = Some((s, k as u32));
            }
        }
        let (start, len) = (runs[0].start, runs[0].len);
        self.covered[b][start..start + len].fill(true);
        self.lanes.runs[b].extend(runs);
        len
    }

    /// A struct literal of an all-float aggregate whose operands form a vector: one store.
    fn aggregate(&self, b: usize, i: usize) -> Option<Found> {
        let Stmt::Assign(dest, Rvalue::Aggregate(id, ops)) = &self.func.blocks[b].stmts[i] else {
            return None;
        };
        let (ty, n) = float_lanes(self.aggs.get(id.0 as usize)?)?;
        let ops: Vec<&Operand> = ops.iter().collect();
        if ops.len() != n || ops.iter().any(|o| self.operand_ty(o) != Some(ty)) {
            return None;
        }
        // Operands are all read before the destination is written, as a vector store does. Only
        // operands that are a vector already: a literal of fields computed one by one (`{ x: i *
        // 0.5, y: … }`) stays a store per field, which leaves a loop that fills an array of such
        // structs to LLVM's loop vectorizer.
        let Class::Vector(arg) = self.classify(&ops, ty)?.0 else {
            return None;
        };
        let mut dest = dest.clone();
        dest.proj.push(Proj::Field(0));
        for k in 0..n as u32 {
            let mut lane = dest.clone();
            lane.proj.pop();
            lane.proj.push(Proj::Field(k));
            if !self.used(&lane) {
                return None;
            }
        }
        let run = Run {
            start: i,
            len: 1,
            width: n,
            ty,
            op: LaneOp::Copy,
            args: vec![arg],
            dest: Vector::Mem(dest),
            scalars: Vec::new(),
        };
        Some((vec![run], Vec::new()))
    }

    /// Statements `idx` of block `b` (one per lane) as one run, and whether a position of it is
    /// anchored; its new slots go to `fresh`.
    fn try_run(
        &self,
        b: usize,
        idx: &[usize],
        fresh: &mut Vec<(Vec<Local>, Ty)>,
    ) -> Option<(Run, bool)> {
        let stmts = &self.func.blocks[b].stmts;
        let lanes: Vec<Lane> = idx
            .iter()
            .map(|&s| lane(&stmts[s]))
            .collect::<Option<_>>()?;
        let (first, op, ops) = lanes[0];
        let ty = place_ty(self.aggs, self.func, first)?;
        if !matches!(ty, Ty::F64 | Ty::F32) || (matches!(op, LaneOp::Math(_)) && ty != Ty::F64) {
            return None;
        }
        for (dest, o, args) in &lanes {
            let same = *o == op
                && place_ty(self.aggs, self.func, dest) == Some(ty)
                && args.get().iter().all(|a| self.operand_ty(a) == Some(ty));
            if !same {
                return None;
            }
        }
        let dests: Vec<&Place> = lanes.iter().map(|l| l.0).collect();
        let (dest_class, mut anchored) = self.places(&dests, ty)?;
        let mut classes = Vec::with_capacity(ops.1);
        for k in 0..ops.1 {
            let column: Vec<&Operand> = lanes.iter().map(|l| l.2 .0[k]).collect();
            let (c, anchor) = self.classify(&column, ty)?;
            anchored |= anchor;
            classes.push(c);
        }
        // A copy with lanes nobody reads stays scalar, so that those are deleted (`live`).
        if op == LaneOp::Copy && !lanes.iter().all(|l| self.used(l.0)) {
            return None;
        }
        if !self.legal(&lanes) {
            return None;
        }
        let dest = self.settle(dest_class, fresh, ty)?;
        let mut args = Vec::with_capacity(classes.len());
        for c in classes {
            args.push(self.settle(c, fresh, ty)?);
        }
        let run = Run {
            start: idx[0],
            len: idx.len(),
            width: idx.len(),
            ty,
            op,
            args,
            dest,
            scalars: Vec::new(),
        };
        Some((run, anchored))
    }

    /// The vector a class becomes once the run is taken: fresh locals get a slot of their own
    /// (`fresh`, numbered from the slots that exist; equal lists share one), unless some are
    /// already in another list of these runs in another order.
    fn settle(&self, c: Class, fresh: &mut Vec<(Vec<Local>, Ty)>, ty: Ty) -> Option<Vector> {
        match c {
            Class::Vector(v) => Some(v),
            Class::Fresh(locals) => {
                let base = self.lanes.slots.list.len();
                if let Some(k) = fresh.iter().position(|(f, _)| *f == locals) {
                    return Some(Vector::Slot((base + k) as u32));
                }
                if fresh
                    .iter()
                    .any(|(f, _)| f.iter().any(|l| locals.contains(l)))
                {
                    return None;
                }
                fresh.push((locals, ty));
                Some(Vector::Slot((base + fresh.len() - 1) as u32))
            }
        }
    }

    /// How `ops` (lane by lane) form a vector of `ty`, and whether they anchor the run (a slot,
    /// or a whole all-float aggregate in memory); `None` when they don't form one.
    fn classify(&self, ops: &[&Operand], ty: Ty) -> Option<(Class, bool)> {
        if ops.iter().all(|o| matches!(o, Operand::Const(..))) {
            let consts = ops.iter().map(|&o| o.clone()).collect();
            return Some((Class::Vector(Vector::Consts(consts)), false));
        }
        if ops.iter().all(|o| *o == ops[0]) {
            return Some((Class::Vector(Vector::Splat(ops[0].clone())), false));
        }
        let places: Vec<&Place> = (ops.iter())
            .map(|o| match o {
                Operand::Copy(p) => Some(p),
                Operand::Const(..) => None,
            })
            .collect::<Option<_>>()?;
        self.places(&places, ty)
    }

    /// The same for places, as a destination is (no splats).
    fn places(&self, places: &[&Place], ty: Ty) -> Option<(Class, bool)> {
        let w = places.len();
        if places.iter().all(|p| p.proj.is_empty()) {
            let locals: Vec<Local> = places.iter().map(|p| p.local).collect();
            let distinct = (1..w).all(|i| !locals[..i].contains(&locals[i]));
            if !distinct || locals.iter().any(|l| self.taken[l.0 as usize]) {
                return None;
            }
            let slots = &self.lanes.slots;
            if locals.iter().all(|l| slots.of[l.0 as usize].is_none()) {
                return Some((Class::Fresh(locals), false));
            }
            let (s, _) = slots.of[locals[0].0 as usize]?;
            let exact = slots.list[s as usize] == (ty, w)
                && (locals.iter().enumerate())
                    .all(|(k, l)| slots.of[l.0 as usize] == Some((s, k as u32)));
            return exact.then_some((Class::Vector(Vector::Slot(s)), true));
        }
        let (_, whole) = consecutive_fields(self.aggs, self.func, places, ty)?;
        let mem = Class::Vector(Vector::Mem(places[0].clone()));
        Some((mem, whole.is_some()))
    }

    /// Whether `p` may be read (`live`).
    fn used(&self, p: &Place) -> bool {
        let live = (self.live).get_or_init(|| Live::of(self.aggs, self.func, &self.taken));
        live.used(self.aggs, self.func, p)
    }

    /// Whether doing the lanes at once gives what doing them one after another gives: all
    /// lanes read before any writes, so no lane may read what another lane writes, and the
    /// destinations must not share bytes. A lane may read its own destination (`x = x + y`).
    /// Places behind different pointers may be the same memory (two references to one object,
    /// `a[i]` and `a[i - 1]`), so such a run is not taken. Nor is one where a lane writes the bytes a
    /// pointer in any lane's places is read from.
    ///
    /// Second guards, which no program reaches alone: two destinations overlapping (a destination
    /// column is distinct locals or distinct fields), a lane's own destination read as another
    /// place of it (its read comes first), and, in `classify` and `try_run`, taken locals and the
    /// operands' types.
    fn legal(&self, lanes: &[Lane]) -> bool {
        let span = |p| span(self.aggs, self.func, p);
        let overlap = |a: &Option<Span>, b: &Option<Span>| may_overlap(&self.taken, a, b);
        let dests: Vec<Option<Span>> = lanes.iter().map(|l| span(l.0)).collect();
        // The operands that are places, and the lane each is in.
        let reads: Vec<(usize, &Place)> = (lanes.iter().enumerate())
            .flat_map(|(j, l)| {
                let args = l.2 .0.into_iter().take(l.2 .1);
                args.filter_map(move |a| match a {
                    Operand::Copy(p) => Some((j, p)),
                    Operand::Const(..) => None,
                })
            })
            .collect();
        // The pointers of all lanes are mostly the same one or two.
        let mut pointers: Vec<Place> = Vec::new();
        let places = (lanes.iter().map(|l| l.0)).chain(reads.iter().map(|r| r.1));
        for p in places.flat_map(pointer_reads) {
            if !pointers.contains(&p) {
                pointers.push(p);
            }
        }
        for p in &pointers {
            let p = span(p);
            if dests.iter().any(|d| overlap(d, &p)) {
                return false;
            }
        }
        for (i, d) in dests.iter().enumerate() {
            if dests[i + 1..].iter().any(|e| overlap(d, e)) {
                return false;
            }
        }
        reads.iter().all(|&(j, p)| {
            let read = span(p);
            (dests.iter().enumerate())
                .all(|(i, d)| !overlap(d, &read) || (i == j && lanes[i].0 == p))
        })
    }
}
