//! Dot products: `a.x * b.x + a.y * b.y + …` as one vector multiply and the sums in order.

use velt_vir::vir::{BinOp, Local, Operand, Place, Rvalue, Stmt, Ty};

use super::{Analysis, Found, LaneOp, Run, Vector};

fn mul(s: &Stmt) -> Option<(Local, &Operand, &Operand)> {
    match s {
        Stmt::Assign(d, Rvalue::Binary(BinOp::Mul, x, y)) if d.proj.is_empty() => {
            Some((d.local, x, y))
        }
        _ => None,
    }
}

fn add(s: &Stmt) -> Option<(Local, Local, Local)> {
    match s {
        Stmt::Assign(d, Rvalue::Binary(BinOp::Add, Operand::Copy(x), Operand::Copy(y)))
            if d.proj.is_empty() && x.proj.is_empty() && y.proj.is_empty() =>
        {
            Some((d.local, x.local, y.local))
        }
        _ => None,
    }
}

impl Analysis<'_> {
    /// A dot product as velt_opt leaves an inlined `a.x * b.x + a.y * b.y + …`:
    /// `t0 = mul a0, b0; t1 = mul a1, b1; s1 = add t0, t1; t2 = mul a2, b2; s2 = add s1, t2; …`
    /// (`2w - 1` statements). The products become one vector multiply; the sums stay scalar
    /// adds of its lanes in the same order, so the result is the same to the bit.
    pub(super) fn try_dot(&self, b: usize, i: usize, w: usize) -> Option<Found> {
        let stmts = &self.func.blocks[b].stmts[i..i + 2 * w - 1];
        // Statement index of product k: 0, 1, 3, 5, …; of sum k (k ≥ 1): 2, 4, 6, ….
        let mut prods = Vec::with_capacity(w);
        for k in 0..w {
            prods.push(mul(&stmts[if k == 0 { 0 } else { 2 * k - 1 }])?);
        }
        let mut sums = Vec::with_capacity(w - 1);
        for k in 1..w {
            let (s, x, y) = add(&stmts[2 * k])?;
            let prev = if k == 1 { prods[0].0 } else { sums[k - 2] };
            if x != prev || y != prods[k].0 {
                return None;
            }
            sums.push(s);
        }
        let ty = self.func.locals.get(prods[0].0 .0 as usize)?.ty;
        if !matches!(ty, Ty::F64 | Ty::F32) {
            return None;
        }
        let dests: Vec<Local> = (prods.iter().map(|p| p.0))
            .chain(sums.iter().copied())
            .collect();
        for (k, d) in dests.iter().enumerate() {
            let decl = self.func.locals.get(d.0 as usize)?;
            if decl.ty != ty || self.taken[d.0 as usize] || dests[..k].contains(d) {
                return None;
            }
        }
        let mut classes = Vec::with_capacity(2);
        let mut anchored = false;
        for side in 0..2 {
            let column: Vec<&Operand> = (prods.iter())
                .map(|p| if side == 0 { p.1 } else { p.2 })
                .collect();
            if column.iter().any(|o| self.operand_ty(o) != Some(ty)) {
                return None;
            }
            // No operand may read a product or a sum: the products are all taken before any
            // of them is written.
            let reads_dest = column.iter().any(|o| match o {
                Operand::Copy(p) => dests.contains(&p.local),
                Operand::Const(..) => false,
            });
            if reads_dest {
                return None;
            }
            let (c, anchor) = self.classify(&column, ty)?;
            anchored |= anchor;
            classes.push(c);
        }
        if !anchored && !self.loose_ok(w, LaneOp::Dot) {
            return None;
        }
        let mut fresh = Vec::new();
        let mut args = Vec::with_capacity(2);
        for c in classes {
            args.push(self.settle(c, &mut fresh, ty)?);
        }
        let run = Run {
            start: i,
            len: 2 * w - 1,
            width: w,
            ty,
            op: LaneOp::Dot,
            args,
            dest: Vector::Consts(Vec::new()),
            scalars: dests.into_iter().map(Place::local).collect(),
        };
        Some((vec![run], fresh))
    }
}
