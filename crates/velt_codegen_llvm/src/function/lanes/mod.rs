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
//! consecutive statements (N the lane count of an all-float struct of the program) applying
//! one operation to N lanes. A run's locals share one `alloca` slot, each local one lane, and
//! the run becomes one vector instruction. Every other access to such a local stays a scalar
//! load or store of its lane, which LLVM's scalar replacement turns into lane extracts and
//! inserts, so grouping only decides speed, never results.
//!
//! A run's operands at one position are, lane by lane: the lanes of one slot in order,
//! consecutive fields of one place (one vector load), one operand in every lane (a splat), or
//! constants. A run of two or three lanes is only taken when one position is anchored in a
//! struct: a whole all-float aggregate in memory, or a slot ([`UNANCHORED`]). Struct literals
//! of an all-float aggregate (`p = Vec3 { _5, _6, _7 }`) become one vector store.

mod emit;
mod first;
mod places;
#[cfg(test)]
mod tests;

use velt_vir::math::MathOp;
use velt_vir::vir::{
    AggLayout, BinOp, Function, Local, Operand, Place, Program, Proj, Rvalue, Stmt, Ty, UnOp,
};

use places::{
    address_taken, consecutive_fields, float_lanes, may_overlap, place_ty, pointer_reads,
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
}

/// Statements of a block done as one vector operation, at statement `start`.
#[derive(Clone, Debug)]
pub(super) struct Run {
    pub start: usize,
    /// The statements it stands for from `start` on.
    pub len: usize,
    /// The lane count.
    pub width: usize,
    pub ty: Ty,
    pub op: LaneOp,
    pub args: Vec<Vector>,
    /// A slot or memory lanes.
    pub dest: Vector,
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

/// Find the runs and slots of `func`.
pub(super) fn analyze(program: &Program, func: &Function) -> Lanes {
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
    let alike: Vec<Vec<u32>> = shapes.iter().map(|s| alike(s, 1)).collect();
    let least = widths.last().map_or(0, |&w| w as u32 - 1);
    let starts = (func.blocks.iter().zip(&alike))
        .map(|(b, alike)| {
            (b.stmts.iter().zip(alike).enumerate())
                .filter(|(_, (s, &n))| n >= least || literal(s))
                .map(|(i, _)| i)
                .collect()
        })
        .collect();
    let mut a = Analysis {
        aggs: &program.aggs,
        func,
        shapes,
        alike,
        starts,
        taken: address_taken(func),
        covered: (func.blocks.iter())
            .map(|b| vec![false; b.stmts.len()])
            .collect(),
        lanes: &mut lanes,
        loose: false,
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
type Lane<'a> = (&'a Place, LaneOp, Vec<&'a Operand>);

struct Analysis<'a> {
    aggs: &'a [AggLayout],
    func: &'a Function,
    /// Per block and statement: the operation and float type it does as one lane ([`shape`]).
    shapes: Vec<Vec<Option<(LaneOp, Ty)>>>,
    /// Per block and statement: how many statements from it on have the shape of the next one.
    alike: Vec<Vec<u32>>,
    /// Per block: the statements a run may start at, by the shapes after them.
    starts: Vec<Vec<usize>>,
    taken: Vec<bool>,
    covered: Vec<Vec<bool>>,
    lanes: &'a mut Lanes,
    /// Runs of [`UNANCHORED`] lanes or more may be taken without an anchor (not copies).
    loose: bool,
}

/// What statement `s` does as one lane of a run, if it can be one: its operation and its
/// destination's float type. Worked out once per function, so the search for runs skips
/// every other statement without looking further.
fn shape(aggs: &[AggLayout], func: &Function, s: &Stmt) -> Option<(LaneOp, Ty)> {
    let (dest, op, _) = lane(s)?;
    let ty = place_ty(aggs, func, dest)?;
    matches!(ty, Ty::F64 | Ty::F32).then_some((op, ty))
}

/// Per statement of `shapes` (a block's): how many from it on have the shape of the one `k`
/// further on.
fn alike(shapes: &[Option<(LaneOp, Ty)>], k: usize) -> Vec<u32> {
    let mut out = vec![0; shapes.len()];
    for i in (0..shapes.len().saturating_sub(k)).rev() {
        if shapes[i].is_some() && shapes[i] == shapes[i + k] {
            out[i] = out[i + 1] + 1;
        }
    }
    out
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
        Rvalue::Use(a) => (dest, LaneOp::Copy, vec![a]),
        Rvalue::Binary(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div), a, b) => {
            (dest, LaneOp::Bin(*op), vec![a, b])
        }
        Rvalue::Unary(UnOp::Neg, a) => (dest, LaneOp::Neg, vec![a]),
        Rvalue::Intrinsic(velt_vir::vir::Intrinsic::Math(m @ (MathOp::Sqrt | MathOp::Abs)), a)
            if a.len() == 1 =>
        {
            (dest, LaneOp::Math(*m), vec![&a[0]])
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
                    if let Some(len) = self.run_at(b, i, widths) {
                        found = true;
                        next = i + len;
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
        self.shapes[b][i]?;
        for &w in widths {
            if self.alike[b][i] as usize >= w - 1 && self.free(b, i, w) {
                let idx: Vec<usize> = (i..i + w).collect();
                let mut fresh = Vec::new();
                if let Some((run, anchored)) = self.try_run(b, &idx, &mut fresh) {
                    if anchored || self.loose_ok(w, run.op) {
                        return Some(self.commit(b, (vec![run], fresh)));
                    }
                }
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
        let mut dest = dest.clone();
        dest.proj.push(Proj::Field(0));
        // Operands are all read before the destination is written, as a vector store does. Only
        // operands that are a vector already: a literal of fields computed one by one (`{ x: i *
        // 0.5, y: … }`) stays a store per field, which leaves a loop that fills an array of such
        // structs to LLVM's loop vectorizer.
        let Class::Vector(arg) = self.classify(&ops, ty)?.0 else {
            return None;
        };
        let run = Run {
            start: i,
            len: 1,
            width: n,
            ty,
            op: LaneOp::Copy,
            args: vec![arg],
            dest: Vector::Mem(dest),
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
        let (_, op, first_args) = &lanes[0];
        let ty = place_ty(self.aggs, self.func, lanes[0].0)?;
        if !matches!(ty, Ty::F64 | Ty::F32) || (matches!(op, LaneOp::Math(_)) && ty != Ty::F64) {
            return None;
        }
        for (dest, o, args) in &lanes {
            let same = o == op
                && args.len() == first_args.len()
                && place_ty(self.aggs, self.func, dest) == Some(ty)
                && args.iter().all(|a| self.operand_ty(a) == Some(ty));
            if !same {
                return None;
            }
        }
        let dest_ops: Vec<Operand> = lanes.iter().map(|l| Operand::Copy(l.0.clone())).collect();
        let (dest_class, mut anchored) = self.classify(&dest_ops.iter().collect::<Vec<_>>(), ty)?;
        if matches!(
            dest_class,
            Class::Vector(Vector::Splat(_) | Vector::Consts(_))
        ) {
            return None;
        }
        let mut classes = Vec::with_capacity(first_args.len());
        for k in 0..first_args.len() {
            let column: Vec<&Operand> = lanes.iter().map(|l| l.2[k]).collect();
            let (c, anchor) = self.classify(&column, ty)?;
            anchored |= anchor;
            classes.push(c);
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
            op: *op,
            args,
            dest,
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
        let w = ops.len();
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
        let (_, whole) = consecutive_fields(self.aggs, self.func, &places, ty)?;
        let mem = Class::Vector(Vector::Mem(places[0].clone()));
        Some((mem, whole.is_some()))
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
        let overlap = |a: &Place, b: &Place| may_overlap(self.aggs, self.func, &self.taken, a, b);
        let places = (lanes.iter()).flat_map(|(d, _, args)| {
            let reads = args.iter().filter_map(|a| match a {
                Operand::Copy(p) => Some(p),
                Operand::Const(..) => None,
            });
            std::iter::once(*d).chain(reads)
        });
        let pointers: Vec<Place> = places.flat_map(pointer_reads).collect();
        for (d, _, _) in lanes {
            if pointers.iter().any(|p| overlap(d, p)) {
                return false;
            }
        }
        for (i, (d, _, _)) in lanes.iter().enumerate() {
            for (e, _, _) in &lanes[i + 1..] {
                if overlap(d, e) {
                    return false;
                }
            }
            for (j, (_, _, args)) in lanes.iter().enumerate() {
                for a in args {
                    if let Operand::Copy(p) = a {
                        if overlap(d, p) && !(i == j && *d == p) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }
}
