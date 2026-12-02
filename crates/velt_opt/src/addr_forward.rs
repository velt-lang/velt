//! Pointer forwarding. A pointer local assigned exactly once, from the address of a fixed
//! location (a local, possibly with field / cast projections, but no dereference), holds that
//! address wherever it is read. Places that dereference it are rewritten to name the location
//! directly: with `p = &a.1`, `(*p as T).0` becomes `a.1.0` (when `a.1` has type `T`, or a field
//! of the same type at the same offset: a closure's environment read as its header). A null test
//! of such a pointer is decided.
//!
//! Lowering passes aggregates by pointer (`this`, borrowed args, out-pointers), so after
//! inlining most struct accesses go through such pointers. Once forwarded, the pointer is
//! usually dead (dce removes it), the location may stop being address-taken, and the
//! value-tracking passes can see scalar locals that were only reachable through memory.

use rustc_hash::FxHashMap;

use velt_vir::vir::{
    AggLayout, BinOp, Const, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Ty,
};

use crate::locals::{place_ty, Usage};
use crate::visit::{derefs, places_mut};

/// Forward single-definition address locals in `func`; returns whether any place changed.
pub(crate) fn run(aggs: &[AggLayout], func: &mut Function) -> bool {
    let targets = targets(aggs, func);
    if targets.is_empty() {
        return false;
    }
    let mut changed = decide_null_tests(&targets, func);
    places_mut(func, &mut |place| {
        let Some((target, target_ty)) = targets.get(&place.local) else {
            return;
        };
        let Some(Proj::Deref(ty)) = place.proj.first() else {
            return;
        };
        if ty != target_ty {
            // Through another type (a closure's environment as its header): the field there.
            let Some(field) = same_field(aggs, *ty, *target_ty, place.proj.get(1)) else {
                return;
            };
            place.proj[1] = field;
        }
        let mut proj = target.proj.clone();
        proj.extend(place.proj.drain(1..));
        *place = Place {
            local: target.local,
            proj,
        };
        changed = true;
    });
    changed
}

/// The field of `target` at the offset and of the type of `field`, a field of `ty`.
fn same_field(aggs: &[AggLayout], ty: Ty, target: Ty, field: Option<&Proj>) -> Option<Proj> {
    let (Ty::Agg(ty), Ty::Agg(target), Some(Proj::Field(n))) = (ty, target, field) else {
        return None;
    };
    let wanted = aggs.get(ty.0 as usize)?.fields.get(*n as usize)?;
    let fields = &aggs.get(target.0 as usize)?.fields;
    let m = fields.iter().position(|f| f == wanted)?;
    Some(Proj::Field(m as u32))
}

/// Null tests of the pointers in `targets`, the addresses of locals: decided.
fn decide_null_tests(targets: &FxHashMap<Local, (Place, Ty)>, func: &mut Function) -> bool {
    let is_target = |op: &Operand| matches!(op, Operand::Copy(p) if p.proj.is_empty() && targets.contains_key(&p.local));
    let is_null = |op: &Operand| matches!(op, Operand::Const(Const::Int(0), Ty::Ptr));
    let mut changed = false;
    for s in func.blocks.iter_mut().flat_map(|b| &mut b.stmts) {
        let Stmt::Assign(_, rv) = s else { continue };
        if let Rvalue::Binary(op @ (BinOp::Eq | BinOp::Ne), a, b) = rv {
            if is_target(a) && is_null(b) || is_null(a) && is_target(b) {
                let ne = Const::Bool(*op == BinOp::Ne);
                *rv = Rvalue::Use(Operand::Const(ne, Ty::Bool));
                changed = true;
            }
        }
    }
    changed
}

/// Pointer local → (the location it always points to, that location's type).
fn targets(aggs: &[AggLayout], func: &Function) -> FxHashMap<Local, (Place, Ty)> {
    let usage = Usage::of(func);
    let mut out = FxHashMap::default();
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        let Stmt::Assign(dst, Rvalue::AddrOf(target)) = s else {
            continue;
        };
        let p = dst.local;
        let single = dst.proj.is_empty()
            && (p.0 as usize) >= func.params.len()
            && usage.is_register(p)
            && usage.get(p).defs == 1;
        if !single || derefs(target) || target.local == p {
            continue;
        }
        if let Some(ty) = place_ty(aggs, func, target) {
            out.insert(p, (target.clone(), ty));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::builder::*;
    use velt_vir::vir::Terminator;

    #[test]
    fn forwards_field_address_and_leaves_reassigned_pointers() {
        // p = &a.1; (*p as pair).0 = 7; x = (*p as pair).1;
        // q = &a; q = &b; y = (*q as outer).0   — q has two defs: untouched.
        let mut pb = ProgramBuilder::new();
        let pair = pb.agg("pair", 16, 8, &[(Ty::I64, 0), (Ty::I64, 8)]);
        let outer = pb.agg("outer", 24, 8, &[(Ty::I64, 0), (Ty::Agg(pair), 8)]);
        let mut fb = FuncBuilder::export("f", &[], Ty::I64);
        let (a, b_, p, q, x, y) = (
            fb.local(Ty::Agg(outer)),
            fb.local(Ty::Agg(outer)),
            fb.local(Ty::Ptr),
            fb.local(Ty::Ptr),
            fb.local(Ty::I64),
            fb.local(Ty::I64),
        );
        let b = fb.block();
        let through = |l, agg, n| Place {
            local: l,
            proj: vec![Proj::Deref(Ty::Agg(agg)), Proj::Field(n)],
        };
        fb.assign(b, p, Rvalue::AddrOf(field(a, 1)));
        fb.push(
            b,
            Stmt::Assign(through(p, pair, 0), Rvalue::Use(int(7, Ty::I64))),
        );
        fb.assign(b, x, Rvalue::Use(copy_place(through(p, pair, 1))));
        fb.assign(b, q, Rvalue::AddrOf(Place::local(a)));
        fb.assign(b, q, Rvalue::AddrOf(Place::local(b_)));
        fb.assign(b, y, Rvalue::Use(copy_place(through(q, outer, 0))));
        fb.term(b, Terminator::Return(copy_local(x)));
        pb.add(fb.finish());
        let mut program = pb.finish();
        let aggs = program.aggs.clone();
        assert!(run(&aggs, &mut program.funcs[0]));
        let stmts = &program.funcs[0].blocks[0].stmts;
        let a_1_0 = Place {
            local: a,
            proj: vec![Proj::Field(1), Proj::Field(0)],
        };
        assert_eq!(stmts[1], Stmt::Assign(a_1_0, Rvalue::Use(int(7, Ty::I64))));
        let a_1_1 = Place {
            local: a,
            proj: vec![Proj::Field(1), Proj::Field(1)],
        };
        assert_eq!(
            stmts[2],
            Stmt::Assign(Place::local(x), Rvalue::Use(Operand::Copy(a_1_1)))
        );
        assert_eq!(
            stmts[5],
            Stmt::Assign(
                Place::local(y),
                Rvalue::Use(copy_place(through(q, outer, 0)))
            )
        );
    }
    #[test]
    fn reads_a_header_as_the_fields_it_shares_and_decides_null_tests() {
        // p = &env; a = (*p as header).1; b = (*p as header).0 (another type there: kept);
        // c = p != null; d = null == q, q of an unknown address.
        let mut pb = ProgramBuilder::new();
        let header = pb.agg("header", 16, 8, &[(Ty::I64, 0), (Ty::Ptr, 8)]);
        let fields = [(Ty::Ptr, 0), (Ty::I64, 16), (Ty::Ptr, 8)];
        let env_ty = pb.agg("env", 24, 8, &fields);
        let mut fb = FuncBuilder::export("f", &[Ty::Ptr], Ty::I64);
        let (env, p, a, b_, c, d) = (
            fb.local(Ty::Agg(env_ty)),
            fb.local(Ty::Ptr),
            fb.local(Ty::Ptr),
            fb.local(Ty::I64),
            fb.local(Ty::Bool),
            fb.local(Ty::Bool),
        );
        let b = fb.block();
        let through = |n| Place {
            local: p,
            proj: vec![Proj::Deref(Ty::Agg(header)), Proj::Field(n)],
        };
        let null = || int(0, Ty::Ptr);
        fb.assign(b, p, Rvalue::AddrOf(Place::local(env)));
        fb.assign(b, a, Rvalue::Use(copy_place(through(1))));
        fb.assign(b, b_, Rvalue::Use(copy_place(through(0))));
        fb.assign(b, c, bin(BinOp::Ne, copy_local(p), null()));
        fb.assign(b, d, bin(BinOp::Eq, null(), copy_local(Local(0))));
        fb.term(b, Terminator::Return(copy_local(b_)));
        pb.add(fb.finish());
        let mut program = pb.finish();
        let aggs = program.aggs.clone();
        let before = program.funcs[0].blocks[0].stmts.clone();
        assert!(run(&aggs, &mut program.funcs[0]));
        let stmts = &program.funcs[0].blocks[0].stmts;
        let shared = Rvalue::Use(copy_place(field(env, 2)));
        assert_eq!(stmts[1], Stmt::Assign(Place::local(a), shared));
        assert_eq!(stmts[2], before[2]);
        let decided = Rvalue::Use(boolean(true));
        assert_eq!(stmts[3], Stmt::Assign(Place::local(c), decided));
        assert_eq!(stmts[4], before[4]);
    }
}
