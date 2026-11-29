//! How statements, branches and the terms besides locals change a state of `bounds`.

use velt_vir::vir::{
    AggId, AggLayout, BinOp, Const, Function, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use super::domain::*;
use crate::visit::successors;

/// The function, and the terms besides its locals, numbered after them in this order:
/// - the scalar fields of its `frozen` params read in it: each is one value for the whole call
///   (vir.rs invariant 9), so the length of a borrowed array read twice is one term;
/// - the fields of an array header it reads through another pointer local (`(*p as T[]).1`,
///   an array's length through `&this.items`): each is the value in memory now, forgotten at
///   every write that may reach it (`Cx::clobber`), so two reads with only element stores
///   between are one term;
/// - per signed local `s`, `s as u64` (sign-extended), so a check of `cast s as u64` is a fact
///   about `s` that copies of `s` carry (`ra` and `rb` checked, then `big = sa <= sb ? ra : rb`).
pub(super) struct Cx<'a> {
    pub(super) func: &'a Function,
    pub(super) frozen: Vec<(u32, Vec<Proj>)>,
    pub(super) reads: Vec<(u32, Vec<Proj>)>,
    /// Per local: whether a read term is read through it.
    pub(super) through: Vec<bool>,
    /// Per local: whether it is an element pointer (`invariant_reads::elements`).
    pub(super) elem: Vec<bool>,
    /// Per local: whether an array header read through a pointer may be in it (`header_locals`).
    pub(super) headers: Vec<bool>,
    /// The locals the analysis may name (`tracked_locals`): never one whose address is taken,
    /// which writes through the pointer, copies and calls change unseen.
    pub(super) tracked: Vec<bool>,
}

impl Cx<'_> {
    /// Whether the analysis may name local `l`.
    pub(super) fn tracks(&self, l: u32) -> bool {
        self.tracked.get(l as usize).copied().unwrap_or(false)
    }

    /// The term of a read of a frozen param's scalar field, or of a field read through a pointer.
    pub(super) fn place_term(&self, pl: &Place) -> Option<u32> {
        let base = self.func.locals.len() as u32;
        let same = |(l, proj): &(u32, Vec<Proj>)| *l == pl.local.0 && *proj == pl.proj;
        if let Some(i) = self.frozen.iter().position(same) {
            return Some(base + i as u32);
        }
        let i = self.reads.iter().position(same)?;
        Some(base + (self.frozen.len() + i) as u32)
    }

    /// The term `s as u64` of signed local `s`.
    pub(super) fn signed_term(&self, s: u32) -> u32 {
        (self.func.locals.len() + self.frozen.len() + self.reads.len()) as u32 + s
    }

    /// Forget the term `s as u64` of local `s`, when it is signed and has one.
    pub(super) fn forget_signed(&self, st: &mut State, s: u32) {
        if self
            .func
            .locals
            .get(s as usize)
            .is_some_and(|l| l.ty.is_signed())
        {
            kill(st, self.signed_term(s));
        }
    }

    /// The read terms, through pointer local `p` only when given.
    fn read_terms(&self, p: Option<u32>) -> impl Iterator<Item = u32> + '_ {
        let base = (self.func.locals.len() + self.frozen.len()) as u32;
        (self.reads.iter().enumerate())
            .filter(move |(_, (l, _))| p.is_none_or(|p| *l == p))
            .map(move |(i, _)| base + i as u32)
    }

    /// Forget the read terms (all of them, or those through `p`).
    pub(super) fn clobber(&self, st: &mut State, p: Option<u32>) {
        if p.is_some_and(|p| self.through.get(p as usize) != Some(&true)) {
            return;
        }
        for t in self.read_terms(p) {
            kill(st, t);
        }
    }
}

/// The array headers' scalar unsigned fields (`(*p as T[]).1`, the length) that `func` reads
/// through a `Ptr` local other than the frozen params' (`frozen`), for [`Cx`]. Only a header's:
/// no header lives in an array's data buffer of scalars, so an element's store does not write it
/// (`invariant_reads::elements`, the `!tbaa` argument). The pointer is not an element pointer
/// and its address is never taken, so only an assignment of it changes where it points.
pub(super) fn pointer_reads(
    aggs: &[AggLayout],
    func: &Function,
    array: Option<AggId>,
    elem: &[bool],
    frozen: &[(u32, Vec<Proj>)],
) -> Vec<(u32, Vec<Proj>)> {
    let Some(array) = array else {
        return vec![];
    };
    let mut addressed = vec![false; func.locals.len()];
    let mut reads: Vec<Place> = vec![];
    let mut header_read = |op: &Operand| {
        if let Operand::Copy(pl) = op {
            if let [Proj::Deref(Ty::Agg(a)), Proj::Field(_)] = pl.proj.as_slice() {
                if *a == array {
                    reads.push(pl.clone());
                }
            }
        }
    };
    for b in &func.blocks {
        for s in &b.stmts {
            if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
                addressed[p.local.0 as usize] = true;
            }
            crate::visit::stmt_operands(s, &mut header_read);
        }
        crate::visit::term_operands(&b.term, &mut header_read);
    }
    let mut out: Vec<(u32, Vec<Proj>)> = vec![];
    for pl in reads {
        let l = pl.local.0 as usize;
        if func.locals.get(l).is_none_or(|d| d.ty != Ty::Ptr)
            || addressed[l]
            || elem.get(l) == Some(&true)
        {
            continue;
        }
        let key = (pl.local.0, pl.proj);
        if frozen.contains(&key) || out.contains(&key) {
            continue;
        }
        if field_ty(aggs, &key.1).is_some_and(unsigned) {
            out.push(key);
        }
    }
    out
}

/// Per local of `func`: whether an array header read through a pointer may be in it, so that an
/// assignment of it, or of a part of it, changes what is read (`h = &hv`, then `hv = other`). Its
/// address is taken, and it has room for a header: it is not an aggregate that fields of scalars
/// other than pointers fill (`Vec3` of three `f64`, an inlined method's `this`).
pub(super) fn header_locals(aggs: &[AggLayout], func: &Function) -> Vec<bool> {
    let room = |ty: Ty| {
        let Ty::Agg(a) = ty else { return false };
        let Some(agg) = aggs.get(a.0 as usize) else {
            return true;
        };
        let mut filled = 0;
        for (field, _) in &agg.fields {
            match field.scalar_size() {
                Some(size) if *field != Ty::Ptr => filled += size,
                _ => return true,
            }
        }
        filled < agg.size
    };
    let mut headers = vec![false; func.locals.len()];
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
            let l = p.local.0 as usize;
            headers[l] = headers[l] || room(func.locals[l].ty);
        }
    }
    headers
}

/// The type of `*p` followed by fields, when `proj` is that.
fn field_ty(aggs: &[AggLayout], proj: &[Proj]) -> Option<Ty> {
    let Some(Proj::Deref(mut ty)) = proj.first().cloned() else {
        return None;
    };
    for x in &proj[1..] {
        match (x, ty) {
            (Proj::Field(f), Ty::Agg(a)) => ty = aggs.get(a.0 as usize)?.fields.get(*f as usize)?.0,
            _ => return None,
        }
    }
    Some(ty)
}

/// The frozen params' scalar unsigned fields that `func` reads, for [`Cx`]. A param the
/// function assigns or takes the address of is left out.
pub(super) fn frozen_fields(aggs: &[AggLayout], func: &Function) -> Vec<(u32, Vec<Proj>)> {
    let mut out: Vec<(u32, Vec<Proj>)> = vec![];
    let frozen: Vec<bool> = (0..func.params.len())
        .map(|i| func.params[i] == Ty::Ptr && func.param_attr(i).frozen)
        .collect();
    if !frozen.contains(&true) {
        return out;
    }
    let mut spoiled = vec![false; frozen.len()];
    let mut reads: Vec<Place> = vec![];
    for b in &func.blocks {
        for s in &b.stmts {
            crate::visit::stmt_places(s, &mut |pl, u| {
                let l = pl.local.0 as usize;
                if l >= frozen.len() || !frozen[l] {
                    return;
                }
                match u {
                    crate::visit::PlaceUse::Read => {}
                    _ if pl.proj.is_empty() => spoiled[l] = true,
                    _ => {}
                }
            });
            crate::visit::stmt_operands(s, &mut |op| {
                if let Operand::Copy(pl) = op {
                    reads.push(pl.clone());
                }
            });
        }
        if let Terminator::Call { dest: Some(d), .. } = &b.term {
            if (d.local.0 as usize) < frozen.len() {
                spoiled[d.local.0 as usize] = true;
            }
        }
        crate::visit::term_operands(&b.term, &mut |op| {
            if let Operand::Copy(pl) = op {
                reads.push(pl.clone());
            }
        });
    }
    for pl in &reads {
        let l = pl.local.0 as usize;
        if l >= frozen.len() || !frozen[l] || spoiled[l] {
            continue;
        }
        if field_ty(aggs, &pl.proj).is_some_and(unsigned)
            && !out.iter().any(|(m, p)| *m == pl.local.0 && *p == pl.proj)
        {
            out.push((pl.local.0, pl.proj.clone()));
        }
    }
    out
}

pub(super) fn transfer_block(cx: &Cx, tracked: &[bool], bi: usize, mut st: State) -> State {
    for s in &cx.func.blocks[bi].stmts {
        transfer_stmt(cx, tracked, &mut st, s);
    }
    if let Terminator::Call { dest, .. } = &cx.func.blocks[bi].term {
        // A call may write any memory.
        cx.clobber(&mut st, None);
        if let Some(d) = dest {
            if d.proj.is_empty() {
                cx.clobber(&mut st, Some(d.local.0));
                cx.forget_signed(&mut st, d.local.0);
            }
            if tracked.get(d.local.0 as usize).copied().unwrap_or(false) {
                kill(&mut st, d.local.0);
            }
        }
    }
    st
}

pub(super) fn transfer_stmt(cx: &Cx, tracked: &[bool], st: &mut State, s: &Stmt) {
    let Stmt::Assign(place, rv) = s else {
        if !matches!(s, Stmt::Nop) {
            // `MemCopy`, `MemSet`: writes memory anywhere.
            cx.clobber(st, None);
        }
        return;
    };
    let v = place.local.0;
    if !place.proj.is_empty() {
        // A write into memory: no integer local changes, and a field read through a pointer does
        // not when it is a scalar element's store (`invariant_reads::elements`) or a part of a
        // local that holds no header.
        let through = place.proj.iter().any(|p| matches!(p, Proj::Deref(_)));
        let spares = if through {
            crate::invariant_reads::elements::is_element_store(&cx.elem, place)
        } else {
            !cx.headers[v as usize]
        };
        if !spares {
            cx.clobber(st, None);
        }
        return;
    }
    if cx.headers[v as usize] {
        cx.clobber(st, None);
    }
    // A pointer assigned points elsewhere: what was read through it is not what it reads now.
    cx.clobber(st, Some(v));
    if !tracked.get(v as usize).copied().unwrap_or(false) {
        // Nothing in a state names an untracked local (`term_of`, `val_of` and `assume` never
        // do); killing it anyway keeps that true should one slip in.
        kill(st, v);
        cx.forget_signed(st, v);
        return;
    }
    let ty = cx.func.locals[v as usize].ty;
    if ty.is_signed() {
        let from = match rv {
            Rvalue::Cast(Operand::Copy(src), _) if src.proj.is_empty() => Some(src.local.0),
            _ => None,
        };
        let copy_of = match rv {
            Rvalue::Use(Operand::Copy(src))
                if src.proj.is_empty()
                    && src.local.0 != v
                    && cx.tracks(src.local.0)
                    && cx.func.locals[src.local.0 as usize].ty == ty =>
            {
                Some(src.local.0)
            }
            _ => None,
        };
        kill(st, v);
        let sv = cx.signed_term(v);
        match copy_of {
            Some(s) => copy_term(st, cx.signed_term(s), sv),
            None => kill(st, sv),
        }
        if let Some(u) = from.filter(|u| {
            u != &v
                && tracked.get(*u as usize).copied().unwrap_or(false)
                && unsigned(cx.func.locals[*u as usize].ty)
        }) {
            st.casts.push((v, u));
        }
        return;
    }
    if ty == Ty::Bool {
        let cond = match rv {
            Rvalue::Binary(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), a, b)
                if operand_unsigned(cx, a) && operand_unsigned(cx, b) =>
            {
                term_of(cx, a).zip(term_of(cx, b)).map(|(a, b)| Cond {
                    c: v,
                    op: *op,
                    a,
                    b,
                    signed: false,
                })
            }
            Rvalue::Binary(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), a, b) => {
                // A signed comparison of a cast unsigned value with a constant 0 or more.
                let view = |op: &Operand| match op {
                    Operand::Const(Const::Int(c), t)
                        if t.is_signed() && crate::constfold::normalize(*c, *t) >= 0 =>
                    {
                        Some(Term::Const(crate::constfold::normalize(*c, *t)))
                    }
                    Operand::Copy(pl) if pl.proj.is_empty() => st
                        .casts
                        .iter()
                        .find(|(s, _)| *s == pl.local.0)
                        .map(|(_, u)| Term::Local(*u)),
                    _ => None,
                };
                match (view(a), view(b)) {
                    (Some(a), Some(b)) => Some(Cond {
                        c: v,
                        op: *op,
                        a,
                        b,
                        signed: true,
                    }),
                    _ => None,
                }
            }
            // A copy of a condition is that condition.
            Rvalue::Use(Operand::Copy(y)) if y.proj.is_empty() && y.local.0 != v => st
                .conds
                .iter()
                .find(|k| k.c == y.local.0)
                .map(|k| Cond { c: v, ..k.clone() }),
            _ => None,
        };
        kill(st, v);
        if let Some(c) = cond {
            if !mentions(&c.a, v) && !mentions(&c.b, v) {
                st.conds.push(c);
            }
        }
        return;
    }
    // A copy carries the facts of its source.
    if let Rvalue::Use(Operand::Copy(src)) = rv {
        if src.proj.is_empty() && src.local.0 != v && tracked[src.local.0 as usize] {
            copy_term(st, src.local.0, v);
            return;
        }
    }
    let new = eval(cx, st, rv, ty);
    kill(st, v);
    if let Some(n) = new {
        if n.base != Some(v) {
            st.vals.insert(v, n);
        }
    }
}

/// `v = s`: `v` takes `s`'s value and the facts about it, those naming `s` and those naming the
/// term `s` equals (`s` is `b + 0`). The latter are how a copy made before its source was
/// checked gets the check's fact (`x = r; ...; c = lt (cast r), n`, then `y = x` on a path
/// where `x` was not checked itself).
pub(super) fn copy_term(st: &mut State, s: u32, v: u32) {
    let sv = val_of_local(st, s);
    kill(st, v);
    let b = sv
        .base
        .filter(|b| sv.lo == 0 && sv.hi == 0 && *b != v && *b != s);
    let names = |t: u32| t == s || Some(t) == b;
    let copied: Vec<Fact> = st
        .facts
        .iter()
        .filter_map(|f| {
            if f.x.is_some_and(names) {
                Some(Fact { x: Some(v), ..*f })
            } else if names(f.y) {
                Some(Fact { y: v, ..*f })
            } else {
                None
            }
        })
        .collect();
    for f in copied {
        add_fact(st, f);
    }
    // `v` is `s` (or what `s` is based on). Not when that is `v` itself, just killed (`s = v + 3;
    // v = s`): a value names only live locals.
    if sv.base != Some(v) {
        st.vals.insert(v, sv);
    }
}

pub(super) fn operand_unsigned(cx: &Cx, op: &Operand) -> bool {
    match op {
        Operand::Const(_, ty) => unsigned(*ty),
        Operand::Copy(p) if !p.proj.is_empty() => cx.place_term(p).is_some(),
        Operand::Copy(p) => cx
            .func
            .locals
            .get(p.local.0 as usize)
            .is_some_and(|l| unsigned(l.ty)),
    }
}

/// The term of an unsigned operand.
pub(super) fn term_of(cx: &Cx, op: &Operand) -> Option<Term> {
    match op {
        Operand::Const(Const::Int(c), ty) if unsigned(*ty) => {
            Some(Term::Const(crate::constfold::normalize(*c, *ty)))
        }
        Operand::Copy(p) if p.proj.is_empty() => {
            let l = cx.func.locals.get(p.local.0 as usize)?;
            (unsigned(l.ty) && cx.tracks(p.local.0)).then_some(Term::Local(p.local.0))
        }
        Operand::Copy(p) => cx.place_term(p).map(Term::Local),
        _ => None,
    }
}

pub(super) fn val_of(cx: &Cx, st: &State, op: &Operand) -> Option<Val> {
    match op {
        // A constant is its value in its type (a VIR constant may be written out of range).
        Operand::Const(Const::Int(c), ty) if unsigned(*ty) => {
            let c = crate::constfold::normalize(*c, *ty);
            Some(Val {
                base: None,
                lo: c,
                hi: c,
            })
        }
        Operand::Copy(p) if p.proj.is_empty() => {
            let l = cx.func.locals.get(p.local.0 as usize)?;
            (unsigned(l.ty) && cx.tracks(p.local.0)).then(|| val_of_local(st, p.local.0))
        }
        Operand::Copy(p) => cx.place_term(p).map(|t| Val {
            base: Some(t),
            lo: 0,
            hi: 0,
        }),
        _ => None,
    }
}

/// The width of integer type `ty` in bits (64 when unknown, which no count reaches anyway).
fn bits(ty: Ty) -> i128 {
    ty.scalar_size().map_or(64, |b| i128::from(b) * 8)
}

pub(super) fn exact(lo: i128, hi: i128, ty: Ty) -> Option<Val> {
    (lo >= 0 && hi <= max_of(ty) && lo <= hi).then_some(Val { base: None, lo, hi })
}

/// The value an rvalue computes, or `None` (nothing known: the local becomes itself).
pub(super) fn eval(cx: &Cx, st: &State, rv: &Rvalue, ty: Ty) -> Option<Val> {
    if !unsigned(ty) {
        return None;
    }
    match rv {
        Rvalue::Use(op) => val_of(cx, st, op),
        // A signed local sign-extended to 64 bits is its term (`Cx::signed_term`).
        Rvalue::Cast(Operand::Copy(p), _)
            if ty == Ty::U64
                && p.proj.is_empty()
                && cx.tracks(p.local.0)
                && cx.func.locals[p.local.0 as usize].ty.is_signed() =>
        {
            Some(val_of_local(st, cx.signed_term(p.local.0)))
        }
        Rvalue::Cast(op, _) => {
            // A widening of an unsigned value keeps it; anything else is unknown.
            let v = val_of(cx, st, op)?;
            let from = match op {
                Operand::Const(_, t) => *t,
                Operand::Copy(p) => cx.func.locals.get(p.local.0 as usize)?.ty,
            };
            // A cast to the same width changes nothing (`length as u64`); a widening keeps an
            // exact interval only (a base is a value of the narrower type).
            let same = unsigned(from) && max_of(from) == max_of(ty);
            let widens = unsigned(from) && max_of(from) < max_of(ty) && v.base.is_none();
            (same || widens).then_some(v)
        }
        Rvalue::Binary(op, a, b) => {
            let x = val_of(cx, st, a)?;
            let y = val_of(cx, st, b)?;
            match op {
                BinOp::Add => match (x.base, y.base) {
                    (None, None) => exact(x.lo + y.lo, x.hi + y.hi, ty),
                    (Some(_), None) if y.lo >= 0 && ty == Ty::U64 => Some(Val {
                        base: x.base,
                        lo: x.lo + y.lo,
                        hi: x.hi + y.hi,
                    }),
                    (None, Some(_)) if x.lo >= 0 && ty == Ty::U64 => Some(Val {
                        base: y.base,
                        lo: x.lo + y.lo,
                        hi: x.hi + y.hi,
                    }),
                    _ => None,
                },
                BinOp::Sub => match (x.base, y.base) {
                    (_, None) if y.lo == y.hi && ty == Ty::U64 && x.base.is_some() => Some(Val {
                        base: x.base,
                        lo: x.lo - y.lo,
                        hi: x.hi - y.lo,
                    }),
                    (None, None) if x.lo >= y.hi => exact(x.lo - y.hi, x.hi - y.lo, ty),
                    _ => None,
                },
                // Bounds below 2^64 can multiply past `i128`: both products checked.
                BinOp::Mul if x.base.is_none() && y.base.is_none() => {
                    exact(x.lo.checked_mul(y.lo)?, x.hi.checked_mul(y.hi)?, ty)
                }
                // A shift as a multiplication: `checked_shl` checks only the count, not bits
                // shifted into the sign.
                // The backends take the count modulo the type's width (`u32 >> 33` shifts by
                // 1): only a count known to be below it is shifted as is.
                BinOp::Shl if x.base.is_none() && y.base.is_none() && y.hi < bits(ty) => exact(
                    x.lo.checked_mul(1 << y.lo)?,
                    x.hi.checked_mul(1 << y.hi)?,
                    ty,
                ),
                BinOp::UShr | BinOp::Shr
                    if x.base.is_none() && y.base.is_none() && y.hi < bits(ty) =>
                {
                    exact(x.lo >> y.hi, x.hi >> y.lo, ty)
                }
                BinOp::BitAnd => {
                    // `x & m` is at most `m` (and at most `x`).
                    let m = match (x.base, y.base) {
                        (_, None) => y.hi.min(if x.base.is_none() { x.hi } else { y.hi }),
                        (None, _) => x.hi,
                        _ => return None,
                    };
                    exact(0, m, ty)
                }
                BinOp::BitOr if x.base.is_none() && y.base.is_none() => {
                    exact(x.lo.max(y.lo), (x.hi + y.hi).min(max_of(ty)), ty)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The states along each successor edge of block `bi`, with what its branch condition tells.
pub(super) fn edge_states(cx: &Cx, tracked: &[bool], bi: usize, out: State) -> Vec<(usize, State)> {
    let term = &cx.func.blocks[bi].term;
    if let Terminator::Branch {
        cond: Operand::Copy(c),
        then,
        els,
    } = term
    {
        if c.proj.is_empty() {
            if let Some(cond) = out.conds.iter().find(|k| k.c == c.local.0).cloned() {
                // A branch the state decides takes one edge only: the other is never run, and
                // what it does (an element store's append path, which calls `push`) reaches no
                // join.
                match decide(&out, &cond) {
                    Some(true) => return vec![(then.0 as usize, out)],
                    Some(false) => return vec![(els.0 as usize, out)],
                    None => {}
                }
                let mut t = out.clone();
                assume(cx, tracked, &mut t, &cond, true);
                let mut e = out;
                assume(cx, tracked, &mut e, &cond, false);
                return vec![(then.0 as usize, t), (els.0 as usize, e)];
            }
        }
    }
    successors(term)
        .into_iter()
        .map(|s| (s.0 as usize, out.clone()))
        .collect()
}

/// `p + k <= q` from a condition holding (`truth`) or not.
pub(super) fn relation(cond: &Cond, truth: bool) -> (Term, i128, Term) {
    let (a, b) = (cond.a, cond.b);
    match (cond.op, truth) {
        (BinOp::Lt, true) | (BinOp::Ge, false) => (a, 1, b),
        (BinOp::Le, true) | (BinOp::Gt, false) => (a, 0, b),
        (BinOp::Gt, true) | (BinOp::Le, false) => (b, 1, a),
        _ => (b, 0, a), // Ge true, Lt false
    }
}

pub(super) fn assume(cx: &Cx, tracked: &[bool], st: &mut State, cond: &Cond, truth: bool) {
    let (p, k, q) = relation(cond, truth);
    // A signed `c + k <= s` with `c >= 0` makes `s` non-negative, so the unsigned value cast to
    // `s` is `s`: a lower bound. Nothing else follows (a negative `s` is a huge unsigned one).
    if cond.signed && !matches!(p, Term::Const(_)) {
        return;
    }
    let (pv, qv) = (val_of_term(st, p), val_of_term(st, q));
    let local = |t: Term| match t {
        Term::Local(l) if (l as usize) < cx.func.locals.len() && tracked[l as usize] => Some(l),
        _ => None,
    };
    // Intervals: a constant bound on a local without a base.
    if let (Some(l), None, None) = (local(p), pv.base, qv.base) {
        {
            let hi = pv.hi.min(qv.hi - k);
            st.vals.insert(
                l,
                Val {
                    base: None,
                    lo: pv.lo,
                    hi,
                },
            );
        }
    }
    if let (None, Some(l), None) = (pv.base, local(q), qv.base) {
        {
            let lo = qv.lo.max(pv.lo + k);
            st.vals.insert(
                l,
                Val {
                    base: None,
                    lo,
                    hi: qv.hi,
                },
            );
        }
    }
    // Facts: `p + k <= q` with `q` = `t + ql` (exact when `t >= -ql`).
    let Some(t) = qv.base else { return };
    // `p` is `b + 0`, so `b` itself: a local, or the term it was read or cast from.
    let x = match pv.base {
        None => None,
        Some(b) if pv.lo == 0 && pv.hi == 0 => Some(b),
        _ => return,
    };
    let lower = if x.is_none() { pv.lo } else { 0 };
    // `q` exact: `t + ql >= 0`, known from `t`'s lower bounds.
    let ql = qv.lo;
    if qv.lo != qv.hi {
        return;
    }
    if ql < 0 && lower_bound(st, t) < -ql {
        return;
    }
    add_fact(
        st,
        Fact {
            x,
            k: k + lower - ql,
            y: t,
        },
    );
}

pub(super) fn decide(st: &State, cond: &Cond) -> Option<bool> {
    if cond.signed {
        return None;
    }
    let (a, b) = (val_of_term(st, cond.a), val_of_term(st, cond.b));
    let (lt_ab, le_ab, lt_ba, le_ba) = (
        prove_le(st, a, 1, b),
        prove_le(st, a, 0, b),
        prove_le(st, b, 1, a),
        prove_le(st, b, 0, a),
    );
    match cond.op {
        BinOp::Lt if lt_ab => Some(true),
        BinOp::Lt if le_ba => Some(false),
        BinOp::Le if le_ab => Some(true),
        BinOp::Le if lt_ba => Some(false),
        BinOp::Gt if lt_ba => Some(true),
        BinOp::Gt if le_ab => Some(false),
        BinOp::Ge if le_ba => Some(true),
        BinOp::Ge if lt_ab => Some(false),
        _ => None,
    }
}
