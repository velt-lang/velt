//! Strided runs: struct literals whose fields are longer expressions. velt_opt leaves
//! `{ r: a.r + (b.r - a.r) * t, g: … }` field by field, the statements of one field together:
//!
//! ```text
//! t0 = sub b.r, a.r;  t1 = mul t0, t;  t2 = add a.r, t1;    (field r)
//! t3 = sub b.g, a.g;  t4 = mul t3, t;  t5 = add a.g, t4;    (field g)  …
//! ```
//!
//! `w` groups of `k` statements, where statement `j` of every group does the same thing: `k`
//! runs of `w` lanes, done one after another in place of the groups.

use velt_vir::vir::{Local, Operand, Rvalue, Stmt};

use super::{Analysis, Found};

/// Whether strided runs of `w` lanes are looked for: an even number. An odd one leaves a lane
/// alone at the end of every vector operation (`emit::chunks`: a `Vec3` of `f64` is a
/// `<2 x double>` and a `double`), and a strided group makes a slot for each of its
/// intermediate results: a file of many such groups inlined into one loop, mixed with other
/// struct statements that take those slots' lanes apart, had clang's SLP vectorizer take 70%
/// of a build four times as long as without them, growing faster than the file.
pub(super) fn even(w: usize) -> bool {
    w.is_multiple_of(2)
}

/// The most statements per field a strided run spans.
pub(super) const MAX_STRIDE: usize = 6;

/// The locals `s` reads.
fn reads(s: &Stmt) -> Vec<Local> {
    let Stmt::Assign(_, rv) = s else {
        return Vec::new();
    };
    let ops: Vec<&Operand> = match rv {
        Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => vec![a],
        Rvalue::Binary(_, a, b) => vec![a, b],
        Rvalue::Intrinsic(_, a) | Rvalue::Aggregate(_, a) => a.iter().collect(),
        Rvalue::AddrOf(p) => return vec![p.local],
    };
    (ops.into_iter())
        .filter_map(|o| match o {
            Operand::Copy(p) => Some(p.local),
            Operand::Const(..) => None,
        })
        .collect()
}

impl Analysis<'_> {
    /// `w` groups of `k` statements from statement `i` of block `b`, for the first `k` that
    /// forms runs (`k` ≥ 2; one statement per field is a plain run).
    pub(super) fn try_strided(&self, b: usize, i: usize, w: usize) -> Option<Found> {
        (2..=MAX_STRIDE).find_map(|k| self.strided(b, i, w, k))
    }

    fn strided(&self, b: usize, i: usize, w: usize, k: usize) -> Option<Found> {
        // Statement j of every group has the shape statement j of the first one has.
        if self.alike[b][k - 1][i] < (w - 1) * k || !self.free(b, i, w * k) {
            return None;
        }
        let stmts = &self.func.blocks[b].stmts[i..i + w * k];
        if !self.reorderable(stmts, k) {
            return None;
        }
        let mut fresh = Vec::new();
        let mut runs = Vec::with_capacity(k);
        let mut anchored = false;
        for j in 0..k {
            let idx: Vec<usize> = (0..w).map(|g| i + g * k + j).collect();
            let (mut run, anchor) = self.try_run(b, &idx, &mut fresh)?;
            anchored |= anchor;
            (run.start, run.len) = (i, if j == 0 { w * k } else { 0 });
            runs.push(run);
        }
        let ops_ok = runs.iter().any(|r| self.loose_ok(w, r.op));
        (anchored || ops_ok).then_some((runs, fresh))
    }

    /// Whether `stmts`, groups of `k`, may run statement `j` of every group before statement
    /// `j + 1` of any: every statement writes a local of its own (no memory, so reads of memory
    /// see what they saw before), and a statement reads another's local only when that one is in
    /// its own group, whose statements keep their order.
    ///
    /// A local whose address is taken is memory too; `classify` refuses it as a destination.
    /// Writes of memory and a second write of a local are refused by each other's check as well
    /// (a column of fields is one local's, written once per group), so only both are tested.
    fn reorderable(&self, stmts: &[Stmt], k: usize) -> bool {
        // At most `MAX_LANES * MAX_STRIDE`, and of most candidates only a few.
        let mut written: Vec<Local> = Vec::with_capacity(stmts.len());
        for stmt in stmts {
            let Stmt::Assign(d, _) = stmt else {
                return false;
            };
            if !d.proj.is_empty() || written.contains(&d.local) {
                return false;
            }
            written.push(d.local);
        }
        stmts.iter().enumerate().all(|(s, stmt)| {
            reads(stmt)
                .iter()
                .all(|l| match written.iter().position(|w| w == l) {
                    None => true,
                    Some(w) => w / k == s / k,
                })
        })
    }
}
