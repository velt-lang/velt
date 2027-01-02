//! The terms of `bounds` besides locals (`transfer::Cx`): which header and frozen fields a
//! function reads, and the locals a header read through a pointer may be in.

use velt_vir::vir::{
    AggId, AggLayout, Function, Operand, Place, Proj, ProjPath, Rvalue, Stmt, Terminator, Ty,
};

use super::domain::unsigned;

/// The array headers' scalar unsigned fields (`(*p as T[]).1`, the length, and `(*p as C).2.1`, of
/// an array the object at `p` holds) that `func` reads through a `Ptr` local other than the frozen
/// params' (`frozen`), for [`super::Cx`]. Only a header's: no header lives in an array's data
/// buffer of scalars, so an element's store does not write it (`invariant_reads::elements`, the
/// `!tbaa` argument). The pointer is not an element pointer and its address is never taken, so
/// only an assignment of it changes where it points.
///
/// And the same fields of a header held in a local (`xs.1`, an array the function made): only a
/// write of the local changes them, or, when its address is taken (an append's argument), a write
/// into memory (`Cx::clobber`).
pub(super) fn pointer_reads(
    aggs: &[AggLayout],
    func: &Function,
    array: Option<AggId>,
    elem: &[bool],
    frozen: &[(u32, ProjPath)],
) -> Vec<(u32, ProjPath)> {
    let Some(array) = array else {
        return vec![];
    };
    let mut addressed = vec![false; func.locals.len()];
    let mut reads: Vec<Place> = vec![];
    let mut header_read = |op: &Operand| {
        if let Operand::Copy(pl) = op {
            match pl.proj.as_slice() {
                [Proj::Deref(Ty::Agg(a)), Proj::Field(_)] if *a == array => {
                    reads.push(pl.clone());
                }
                [Proj::Field(_)]
                    if func
                        .locals
                        .get(pl.local.0 as usize)
                        .is_some_and(|d| d.ty == Ty::Agg(array)) =>
                {
                    reads.push(pl.clone());
                }
                // The header of an array an object holds: `(*this as C).items.1`.
                [Proj::Deref(Ty::Agg(_)), held @ .., Proj::Field(_)]
                    if !held.is_empty()
                        && field_ty(aggs, &pl.proj[..pl.proj.len() - 1])
                            == Some(Ty::Agg(array)) =>
                {
                    reads.push(pl.clone());
                }
                _ => {}
            }
        }
    };
    for b in &func.blocks {
        for s in &b.stmts {
            // `&(*p).items` points into the object, not at `p`.
            if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
                addressed[p.local.0 as usize] |= !crate::visit::derefs(p);
            }
            crate::visit::stmt_operands(s, &mut header_read);
        }
        crate::visit::term_operands(&b.term, &mut header_read);
    }
    let mut out: Vec<(u32, ProjPath)> = vec![];
    for pl in reads {
        let l = pl.local.0 as usize;
        if let [Proj::Field(f)] = pl.proj.as_slice() {
            // A field of a header held in a local: what memory writes reach it is `Cx::clobber`'s.
            let field = aggs
                .get(array.0 as usize)
                .and_then(|a| a.fields.get(*f as usize));
            let key = (pl.local.0, pl.proj);
            if field.is_some_and(|(t, _)| unsigned(*t)) && !out.contains(&key) {
                out.push(key);
            }
            continue;
        }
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

/// The frozen params' scalar unsigned fields that `func` reads, for [`super::Cx`]. A param the
/// function assigns or takes the address of is left out.
pub(super) fn frozen_fields(aggs: &[AggLayout], func: &Function) -> Vec<(u32, ProjPath)> {
    let mut out: Vec<(u32, ProjPath)> = vec![];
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

/// Per local of `func`: the constants it is built from, when it is assigned once, by an aggregate
/// of constants (`_18 = { 0, 0, 0 }`, an empty array literal), and its address is never taken: what
/// a copy of it (`xs = _18`) gives the copy's fields (`transfer_stmt`).
pub(super) fn constant_aggregates(func: &Function) -> Vec<Option<Vec<Option<i128>>>> {
    let n = func.locals.len();
    let mut writes = vec![0u32; n];
    let mut built: Vec<Option<Vec<Option<i128>>>> = vec![None; n];
    let mut addressed = vec![false; n];
    for b in &func.blocks {
        for s in &b.stmts {
            crate::visit::stmt_places(s, &mut |pl, u| {
                let l = pl.local.0 as usize;
                match u {
                    crate::visit::PlaceUse::Write => writes[l] += 1,
                    crate::visit::PlaceUse::AddrOf => addressed[l] = true,
                    crate::visit::PlaceUse::Read => {}
                }
            });
            if let Stmt::Assign(pl, Rvalue::Aggregate(_, ops)) = s {
                if pl.proj.is_empty() {
                    let consts = ops.iter().map(|op| match op {
                        Operand::Const(velt_vir::vir::Const::Int(c), t) if unsigned(*t) => {
                            Some(crate::constfold::normalize(c.get(), *t))
                        }
                        _ => None,
                    });
                    built[pl.local.0 as usize] = Some(consts.collect());
                }
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &b.term {
            writes[d.local.0 as usize] += 1;
        }
    }
    for (l, b) in built.iter_mut().enumerate() {
        if writes[l] != 1 || addressed[l] || l < func.params.len() {
            *b = None;
        }
    }
    built
}
