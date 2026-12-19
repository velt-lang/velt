//! The reads moved in front of a loop, and made again after each append the loop calls.

use velt_vir::vir::{
    BinOp, BlockId, Const, Function, Local, LocalDecl, Operand, Place, Proj, Rvalue, Stmt,
    Terminator, Ty,
};

use super::{Kinds, Loop};
use crate::noalias::add_block;
use crate::visit::successors_mut;

/// Read `places` (with locals `locals`) in front of loop `lp`: every edge into its head from
/// outside goes to the reads first. Each place's pointers are tested for null, the root first;
/// a read not made leaves its local 0 (the loop does not read it then).
pub(super) fn read_in_front(func: &mut Function, lp: &Loop, places: &[Place], locals: &[Local]) {
    let head = BlockId(lp.head as u32);
    let (reads, next) = read_chain(func, places, locals, head);
    // Every local starts at 0, for the paths that skip its read.
    let zeros: Vec<Stmt> = reads
        .iter()
        .map(|l| {
            let ty = func.locals[l.0 as usize].ty;
            Stmt::Assign(Place::local(*l), Rvalue::Use(Operand::Const(zero(ty), ty)))
        })
        .collect();
    let first = add_block(func, zeros, Terminator::Goto(next));
    // The blocks added in front of loops come after `lp.body`'s; none of them jumps to its head.
    for bi in 0..lp.body.len() {
        if lp.body[bi] {
            continue;
        }
        successors_mut(&mut func.blocks[bi].term, &mut |t| {
            if *t == head {
                *t = first;
            }
        });
    }
}

/// After each append the loop `lp` calls (among the first `n` blocks, those it had before),
/// the reads in front of it made again into the same locals, before the loop goes on: the
/// append may have moved the array's elements (the header's data pointer) and changed its
/// length, in whatever header it was given, which may be one of these reads. A pointer of the
/// chain that is null skips its reads here and leaves their locals as they were: an append
/// writes no object field, so a pointer null in front of the loop is still null.
pub(super) fn reread_after(
    kinds: &Kinds,
    func: &mut Function,
    (lp, n): (&Loop, usize),
    places: &[Place],
    locals: &[Local],
) {
    for bi in (0..n.min(lp.body.len())).filter(|&b| lp.body[b]) {
        let Terminator::Call {
            callee, next, args, ..
        } = &func.blocks[bi].term
        else {
            continue;
        };
        if !kinds.appends(callee) {
            continue;
        }
        let next = *next;
        // An object of the function's own (`fresh`): only the reads that start at a local it
        // passes through may change.
        let own = match args.first() {
            Some(Operand::Copy(h)) if h.proj.is_empty() => {
                super::fresh::group(kinds, func, h.local)
            }
            _ => None,
        };
        let (places, locals): (Vec<Place>, Vec<Local>) = (places.iter().zip(locals))
            .filter(|(p, _)| own.as_ref().is_none_or(|g| g[p.local.0 as usize]))
            .map(|(p, l)| (p.clone(), *l))
            .unzip();
        if places.is_empty() {
            continue;
        }
        let (reads, entry) = read_chain(func, &places, &locals, next);
        // The pointers between are new locals: 0 for the paths that skip their reads.
        let zeros: Vec<Stmt> = (reads.iter())
            .filter(|l| !locals.contains(l))
            .map(|l| {
                let ty = func.locals[l.0 as usize].ty;
                Stmt::Assign(Place::local(*l), Rvalue::Use(Operand::Const(zero(ty), ty)))
            })
            .collect();
        let entry = add_block(func, zeros, Terminator::Goto(entry));
        if let Terminator::Call { next, .. } = &mut func.blocks[bi].term {
            *next = entry;
        }
    }
}

/// The reads of `places` into `locals`, each pointer tested for null first, then `next`: the
/// locals read (the pointer prefixes too) and the chain's first block.
fn read_chain(
    func: &mut Function,
    places: &[Place],
    locals: &[Local],
    next: BlockId,
) -> (Vec<Local>, BlockId) {
    // Every read place and pointer prefix: (place, local). Prefixes of the places that end
    // before a `Deref` are pointers, read like the places.
    let mut reads: Vec<(Place, Local)> =
        places.iter().cloned().zip(locals.iter().copied()).collect();
    for p in places {
        for (k, proj) in p.proj.iter().enumerate().skip(1) {
            if !matches!(proj, Proj::Deref(_)) {
                continue;
            }
            let prefix = Place {
                local: p.local,
                proj: p.proj[..k].to_vec(),
            };
            if !reads.iter().any(|(q, _)| *q == prefix) {
                let l = Local(func.locals.len() as u32);
                func.locals.push(LocalDecl::new(Ty::Ptr, None));
                reads.push((prefix, l));
            }
        }
    }
    // The pointers followed, shortest first: (place of the pointer, local holding it).
    let mut pointers: Vec<(Place, Local)> = vec![];
    for (p, _) in &reads {
        let k = last_deref(p);
        let ptr = Place {
            local: p.local,
            proj: p.proj[..k].to_vec(),
        };
        if !pointers.iter().any(|(q, _)| *q == ptr) {
            let l = if ptr.proj.is_empty() {
                ptr.local
            } else {
                reads
                    .iter()
                    .find(|(q, _)| *q == ptr)
                    .expect("ICE: pointer prefix is read")
                    .1
            };
            pointers.push((ptr, l));
        }
    }
    pointers.sort_by_key(|(p, _)| p.proj.len());
    // Build back to front: the last test continues into `next`.
    let mut next = next;
    for (ptr, ptr_local) in pointers.iter().rev() {
        let mut stmts = vec![];
        for (p, l) in &reads {
            let k = last_deref(p);
            if p.proj[..k] == ptr.proj[..] && p.local == ptr.local {
                let from = Place {
                    local: *ptr_local,
                    proj: p.proj[k..].to_vec(),
                };
                stmts.push(Stmt::Assign(
                    Place::local(*l),
                    Rvalue::Use(Operand::Copy(from)),
                ));
            }
        }
        let read = add_block(func, stmts, Terminator::Goto(next));
        let nonnull = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(Ty::Bool, None));
        let test = Stmt::Assign(
            Place::local(nonnull),
            Rvalue::Binary(
                BinOp::Ne,
                Operand::Copy(Place::local(*ptr_local)),
                Operand::Const(Const::Int(0), Ty::Ptr),
            ),
        );
        next = add_block(
            func,
            vec![test],
            Terminator::Branch {
                cond: Operand::Copy(Place::local(nonnull)),
                then: read,
                els: next,
            },
        );
    }
    (reads.into_iter().map(|(_, l)| l).collect(), next)
}

/// Index of the last `Deref` in `p`'s projections (every hoisted place has one).
fn last_deref(p: &Place) -> usize {
    p.proj
        .iter()
        .rposition(|x| matches!(x, Proj::Deref(_)))
        .expect("ICE: hoisted read goes through a pointer")
}

fn zero(ty: Ty) -> Const {
    match ty {
        Ty::F32 | Ty::F64 => Const::Float(0.0),
        Ty::Bool => Const::Bool(false),
        _ => Const::Int(0),
    }
}
