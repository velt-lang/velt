//! How statements, branches and the terms besides locals change a state of `bounds`.

use velt_vir::vir::{
    BinOp, Callee, Const, Function, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use super::domain::*;
use crate::visit::successors;

/// The function, and the terms besides its locals, numbered after them in this order:
/// - the scalar fields of its `frozen` params read in it: each is one value for the whole call
///   (vir.rs invariant 9), so the length of a borrowed array read twice is one term;
/// - the fields of an array header it reads through another pointer local (`(*p as T[]).1`,
///   an array's length through `&this.items`): each is the value in memory now, forgotten at
///   every write that may reach it (`Cx::clobber`), so two reads with only element stores
///   between are one term; and those of a header held in a local (`xs.1`), forgotten at a write
///   of the local (or into memory, when its address is taken). After an append's call
///   (`Cx::grow`) each is at least what it was;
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
    /// Per function of the program: whether it is an append (`Cx::grow`).
    pub(super) appends: &'a [bool],
    /// Per local: the local whose address it holds (`addresses::local_addresses`).
    pub(super) addr_of: Vec<Option<u32>>,
    /// Per local: whether its address goes where the analysis does not follow it, so that a
    /// call or a store through another pointer may change it.
    pub(super) escaped: Vec<bool>,
    /// Per local: the constants of its one assignment (`terms::constant_aggregates`).
    pub(super) built: Vec<Option<Vec<Option<i128>>>>,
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

    /// The term `max(s, 0) as u64` of signed local `s` (`signed`).
    pub(super) fn pos_term(&self, s: u32) -> u32 {
        self.signed_term(s) + self.func.locals.len() as u32
    }

    /// Forget the terms `s as u64` and `max(s, 0)` of local `s`, when it is signed.
    pub(super) fn forget_signed(&self, st: &mut State, s: u32) {
        if self
            .func
            .locals
            .get(s as usize)
            .is_some_and(|l| l.ty.is_signed())
        {
            kill(st, self.signed_term(s));
            kill(st, self.pos_term(s));
        }
    }

    /// The read terms, through (or of) local `p` only when given.
    fn read_terms(&self, p: Option<u32>) -> impl Iterator<Item = u32> + '_ {
        let base = (self.func.locals.len() + self.frozen.len()) as u32;
        (self.reads.iter().enumerate())
            .filter(move |(_, (l, _))| p.is_none_or(|p| *l == p))
            .map(move |(i, _)| base + i as u32)
    }

    /// The read terms a write into memory may change: those read through a pointer, and the
    /// fields of a header held in a local whose address is taken (`header_locals`); with
    /// `escaped`, only of a local whose address escapes (a call's or an unknown pointer's write).
    fn memory_terms(&self, escaped: bool) -> impl Iterator<Item = u32> + '_ {
        let base = (self.func.locals.len() + self.frozen.len()) as u32;
        (self.reads.iter().enumerate())
            .filter(move |(_, (l, proj))| {
                matches!(proj.first(), Some(Proj::Deref(_)))
                    || (self.headers.get(*l as usize) == Some(&true)
                        && (!escaped || self.escaped.get(*l as usize) != Some(&false)))
            })
            .map(move |(i, _)| base + i as u32)
    }

    /// A store through pointer `p` to `place`, which holds the address of local `l`
    /// (`addresses`): what pointers read may change, and `l`'s field the store names (all of
    /// `l`'s, should it name more than one field).
    pub(super) fn store_into(&self, st: &mut State, l: u32, place: &Place) {
        self.clobber_pointers(st);
        // A field of `l`'s own type (another type's field index is at another offset).
        let ty = self.func.locals.get(l as usize).map(|d| d.ty);
        let field = match place.proj.as_slice() {
            [Proj::Deref(t), Proj::Field(f)] if Some(*t) == ty => Some(*f),
            _ => None,
        };
        let base = (self.func.locals.len() + self.frozen.len()) as u32;
        for (i, (m, proj)) in self.reads.iter().enumerate() {
            if *m != l {
                continue;
            }
            let same = matches!((field, proj.as_slice()), (Some(f), [Proj::Field(g)]) if f == *g);
            if field.is_none() || same {
                kill(st, base + i as u32);
            }
        }
    }

    /// The read terms' numbers.
    pub(super) fn read_term_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.read_terms(None)
    }

    /// Forget the terms read through a pointer: a write into a local whose address is taken.
    pub(super) fn clobber_pointers(&self, st: &mut State) {
        let base = (self.func.locals.len() + self.frozen.len()) as u32;
        for (i, (_, proj)) in self.reads.iter().enumerate() {
            if matches!(proj.first(), Some(Proj::Deref(_))) {
                kill(st, base + i as u32);
            }
        }
    }

    /// Forget the read terms a write into memory may change (`None`), or those through or of
    /// local `p`, assigned.
    pub(super) fn clobber(&self, st: &mut State, p: Option<u32>) {
        match p {
            None => {
                for t in self.memory_terms(true) {
                    kill(st, t);
                }
            }
            Some(p) if self.through.get(p as usize) == Some(&true) => {
                for t in self.read_terms(Some(p)) {
                    kill(st, t);
                }
            }
            Some(_) => {}
        }
    }

    /// A call of an append (`_Garray_append_*`): it adds one element to one array, writing that
    /// array's header, its data buffer and nothing else a term reads, and a header's unsigned
    /// fields (the length, the capacity) only grow. So a term it may change is still at least
    /// what it was: the facts bounding it from below (`x + K <= t`) stay, while its value, the
    /// values based on it, the facts bounding something by it (`t + K <= y`) and the conditions
    /// naming it go.
    pub(super) fn grow(&self, st: &mut State) {
        for t in self.memory_terms(false) {
            let mut below: Vec<Fact> = st.facts.iter().filter(|f| f.y == t).copied().collect();
            // A term that was a local `b` (a header built from it) is at least `b` now, and at
            // least what bounded `b` from below.
            if let Some(Val {
                base: Some(b),
                lo: 0,
                hi: 0,
            }) = st.vals.get(&t).copied()
            {
                below.push(Fact {
                    x: Some(b),
                    k: 0,
                    y: t,
                });
                below.extend(
                    (st.facts.iter())
                        .filter(|f| f.y == b && f.x != Some(t))
                        .map(|f| Fact { y: t, ..*f }),
                );
            }
            kill(st, t);
            for f in below {
                if f.x != Some(t) {
                    add_fact(st, f);
                }
            }
        }
    }
}

pub(super) fn transfer_block(cx: &Cx, tracked: &[bool], bi: usize, mut st: State) -> State {
    for s in &cx.func.blocks[bi].stmts {
        transfer_stmt(cx, tracked, &mut st, s);
    }
    if let Terminator::Call { callee, dest, .. } = &cx.func.blocks[bi].term {
        let append =
            matches!(callee, Callee::Func(f) if cx.appends.get(f.0 as usize) == Some(&true));
        if append && dest.is_none() {
            cx.grow(&mut st);
        } else {
            // A call may write any memory.
            cx.clobber(&mut st, None);
        }
        if let Some(d) = dest {
            if d.proj.iter().any(|p| matches!(p, Proj::Deref(_))) {
                store_through(cx, &mut st, d);
            }
            // What it returns into a header held in a local changes that header's fields.
            cx.clobber(&mut st, Some(d.local.0));
            if d.proj.is_empty() {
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
        if through {
            if !crate::invariant_reads::elements::is_element_store(&cx.elem, place) {
                store_through(cx, st, place);
            }
            return;
        }
        // A part of the local itself: the field written changes (`super::fields::written`); when
        // the local's address is taken, what is read through pointers too.
        if !super::fields::written(cx, st, place, rv) {
            cx.clobber(st, Some(v));
        }
        if cx.headers[v as usize] {
            cx.clobber_pointers(st);
        }
        return;
    }
    if cx.headers[v as usize] {
        // What pointers to it read changes; another local's fields do not (`clobber(Some(v))`
        // below forgets its own).
        cx.clobber_pointers(st);
    }
    // A pointer assigned points elsewhere: what was read through it is not what it reads now.
    cx.clobber(st, Some(v));
    if let Rvalue::Aggregate(_, ops) = rv {
        if cx.built.get(v as usize).is_some_and(Option::is_some) && !st.built.contains(&v) {
            st.built.push(v);
        }
        // A header built in a local (`new Array(n)`'s `{ data, n, n }`): its fields are the
        // values it was built from.
        for (f, op) in ops.iter().enumerate() {
            let field = Place {
                local: place.local,
                proj: vec![Proj::Field(f as u32)],
            };
            let Some(t) = cx.place_term(&field) else {
                continue;
            };
            match op {
                Operand::Copy(s) if s.proj.is_empty() && cx.tracks(s.local.0) => {
                    copy_term(st, s.local.0, t);
                }
                _ => {
                    if let Some(val) = val_of(cx, st, op).filter(|x| x.base != Some(t)) {
                        st.vals.insert(t, val);
                    }
                }
            }
        }
    }
    if let Rvalue::Use(Operand::Copy(w)) = rv {
        // A header copied whole: its fields are the source's, or the constants it was built
        // from (`terms::constant_aggregates`, an array literal).
        if w.proj.is_empty() && w.local != place.local {
            let built = (cx.built.get(w.local.0 as usize).and_then(Option::as_ref))
                .filter(|_| st.built.contains(&w.local.0));
            for (l, proj) in &cx.reads {
                let (true, [Proj::Field(f)]) = (*l == v, proj.as_slice()) else {
                    continue;
                };
                let to = Place {
                    local: place.local,
                    proj: proj.clone(),
                };
                let from = Place {
                    local: w.local,
                    proj: proj.clone(),
                };
                let Some(t) = cx.place_term(&to) else {
                    continue;
                };
                if let Some(s) = cx.place_term(&from) {
                    copy_term(st, s, t);
                } else if let Some(c) = built.and_then(|b| b.get(*f as usize).copied().flatten()) {
                    st.vals.insert(
                        t,
                        Val {
                            base: None,
                            lo: c,
                            hi: c,
                        },
                    );
                }
            }
        }
    }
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
        let (iv, view) = super::signed::assigned(cx, st, ty, rv);
        kill(st, v);
        let (sv, pv) = (cx.signed_term(v), cx.pos_term(v));
        match copy_of {
            Some(s) => {
                copy_term(st, cx.signed_term(s), sv);
                copy_term(st, cx.pos_term(s), pv);
            }
            None => {
                kill(st, sv);
                kill(st, pv);
                if let Some(x) = view.filter(|x| x.base != Some(sv)) {
                    st.vals.insert(sv, x);
                }
            }
        }
        if let Some(iv) = iv {
            st.signed.ivs.insert(v, iv);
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
        let signed_cond = super::signed::condition(cx, v, rv);
        kill(st, v);
        if let Some(c) = cond {
            if !mentions(&c.a, v) && !mentions(&c.b, v) {
                st.conds.push(c);
            }
        }
        st.signed.conds.extend(signed_cond);
        return;
    }
    // A term plus a constant (`fields::eq_of`), known whatever the term's value.
    let eq = (ty == Ty::U64)
        .then(|| super::fields::eq_of(cx, st, rv))
        .flatten()
        .filter(|(t, _)| *t != v);
    // A copy carries the facts of its source.
    if let Rvalue::Use(Operand::Copy(src)) = rv {
        if src.proj.is_empty() && src.local.0 != v && tracked[src.local.0 as usize] {
            copy_term(st, src.local.0, v);
            st.eqs.extend(eq.map(|(t, c)| (v, t, c)));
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
    st.eqs.extend(eq.map(|(t, c)| (v, t, c)));
}

/// A store to `place`, through a pointer: into a local whose address the pointer holds
/// (`addresses`) it changes that local's field, else any memory a pointer or a call may reach.
fn store_through(cx: &Cx, st: &mut State, place: &Place) {
    // Not through a pointer read from the local (a second `Deref`).
    let derefs = place
        .proj
        .iter()
        .filter(|p| matches!(p, Proj::Deref(_)))
        .count();
    match cx.addr_of.get(place.local.0 as usize).copied().flatten() {
        Some(l) if derefs == 1 && matches!(place.proj.first(), Some(Proj::Deref(_))) => {
            cx.store_into(st, l, place);
        }
        _ => cx.clobber(st, None),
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
        // A term has a value when a header was built in a local from it (`transfer_stmt`).
        Operand::Copy(p) => cx.place_term(p).map(|t| val_of_local(st, t)),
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
            let cond = out.conds.iter().find(|k| k.c == c.local.0).cloned();
            let scond = (out.signed.conds.iter())
                .find(|k| k.c == c.local.0)
                .cloned();
            // A branch the state decides takes one edge only: the other is never run, and what
            // it does (an element store's append path, which calls `push`) reaches no join.
            let decided = cond.as_ref().and_then(|k| decide(&out, k));
            if cond.is_some() || scond.is_some() {
                let edge = |truth: bool, mut st: State| {
                    if let Some(k) = &cond {
                        assume(cx, tracked, &mut st, k, truth);
                    }
                    if let Some(k) = &scond {
                        super::signed::assume(cx, &mut st, k, truth);
                    }
                    st
                };
                return match decided {
                    Some(true) => vec![(then.0 as usize, edge(true, out))],
                    Some(false) => vec![(els.0 as usize, edge(false, out))],
                    None => vec![
                        (then.0 as usize, edge(true, out.clone())),
                        (els.0 as usize, edge(false, out)),
                    ],
                };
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
    // What each side is equal to (`fields::eq_of`: a copy of a length, an index's cast), whatever
    // its value: a fact about those holds however the values change (an index that is `first`
    // less 0 or 1 in a loop's first walks, widened later), so a join keeps it.
    let equal = |t: Term| match t {
        Term::Local(l) => Some(
            (st.eqs.iter())
                .find(|e| e.0 == l && e.2 == 0)
                .map_or(l, |e| e.1),
        ),
        Term::Const(_) => None,
    };
    if let (Some(x), Some(y)) = (equal(p), equal(q)) {
        if x != y {
            add_fact(st, Fact { x: Some(x), k, y });
        }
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
    let Some(t) = qv.base else {
        // `q` is a value now (a length while a loop is first walked), but the term it is still
        // bounds `p` when that value is forgotten: a fact about the term (or the one `q` was read
        // from, `fields::eq_of`), so that a later walk's fact is not one a join already dropped.
        if let Term::Local(ql) = q {
            let y = (st.eqs.iter())
                .find(|e| e.0 == ql && e.2 == 0)
                .map_or(ql, |e| e.1);
            let x = match pv.base {
                None => None,
                Some(b) if pv.lo == 0 && pv.hi == 0 => Some(b),
                _ => return,
            };
            let lower = if x.is_none() { pv.lo } else { 0 };
            if x != Some(y) {
                add_fact(st, Fact { x, k: k + lower, y });
            }
        }
        return;
    };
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
    let (a, b) = (cond.a, cond.b);
    let (lt_ab, le_ab, lt_ba, le_ba) = (
        prove_terms(st, a, 1, b),
        prove_terms(st, a, 0, b),
        prove_terms(st, b, 1, a),
        prove_terms(st, b, 0, a),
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
