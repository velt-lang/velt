//! A `switch` whose arms only give constants loads its result from a table.
//!
//! ```text
//! switch c [65 => a, 67 => b, 71 => g], default d      i = (c as u64) - 65
//! a: x = 0; goto j                                     if i < 7 { x = table[i] } else goto d
//! b: x = 1; goto j                                 =>  goto j
//! g: x = 2; goto j                                     d: x = 3; goto j
//! d: x = 3; goto j
//! ```
//!
//! The backends would jump to the arms. On input without a pattern (the letters of a DNA
//! sequence) most of these jumps are mispredicted, which costs far more than the load. LLVM makes
//! such tables only where the cases are dense, and how dense depends on its version; Cranelift
//! never does.
//!
//! A switch is changed when every case's block only sets one scalar local to a constant and
//! jumps to one block (the same for all), or only returns a constant, and:
//! - it has at least [`MIN_CASES`] cases, the table at most [`MAX_ENTRIES`] entries and at most
//!   [`MAX_PER_CASE`] per case;
//! - the cases give at least three values (two are a comparison, which LLVM computes without a
//!   jump), and they are not all `case + n`, which LLVM computes without a load;
//! - the values between the cases are the default's: where there are any, the default block has
//!   the shape of the others;
//! - the result is not a `bool` and nothing tests it: LLVM joins such a test with the switch, as
//!   the value is known in each arm.
//!
//! It runs after the passes that learn from the constants (`numrep`, `bounds`): a loaded value
//! could be anything to them.

use rustc_hash::FxHashMap;
use velt_vir::vir::{
    BasicBlock, BinOp, BlockId, Const, Function, Local, Operand, Place, Proj, Rvalue, StaticData,
    StaticId, Stmt, Terminator, Ty,
};

/// The fewest cases worth a table.
const MIN_CASES: usize = 4;
/// The most entries of a table.
const MAX_ENTRIES: u64 = 256;
/// The most entries of a table per case.
const MAX_PER_CASE: u64 = 8;

/// What an arm gives, and where.
#[derive(Clone, Copy, PartialEq)]
enum To {
    /// The local it sets and the block it goes to.
    Local(Local, BlockId),
    Return,
}

/// The table's bytes by contents: equal tables are one static.
pub(crate) type Tables = FxHashMap<(Vec<u8>, u32), StaticId>;

/// Give `func`'s switches of constants their tables, which go into `statics`; whether any did.
pub(crate) fn run(func: &mut Function, statics: &mut Vec<StaticData>, tables: &mut Tables) -> bool {
    let mut changed = false;
    for b in 0..func.blocks.len() {
        let Some(plan) = plan(func, b) else { continue };
        let align = plan.size;
        let table = *(tables.entry((plan.bytes, align))).or_insert_with_key(|(bytes, _)| {
            statics.push(StaticData {
                bytes: bytes.clone(),
                align,
                address_free: true,
                ..Default::default()
            });
            StaticId(statics.len() as u32 - 1)
        });
        let load = plan.load;
        rewrite(func, b, table, load);
        changed = true;
    }
    changed
}

struct Plan {
    bytes: Vec<u8>,
    /// An entry's size.
    size: u32,
    load: Load,
}

struct Load {
    value: Local,
    low: i128,
    entries: u64,
    ty: Ty,
    to: To,
    default: BlockId,
}

fn plan(func: &Function, b: usize) -> Option<Plan> {
    let Terminator::Switch {
        value: Operand::Copy(value),
        cases,
        default,
    } = &func.blocks[b].term
    else {
        return None;
    };
    let value_ty = func.locals.get(value.local.0 as usize)?.ty;
    if !value.proj.is_empty() || !value_ty.is_scalar() || cases.len() < MIN_CASES {
        return None;
    }
    let low = cases.iter().map(|c| c.0).min()?;
    let high = cases.iter().map(|c| c.0).max()?;
    let entries = u64::try_from(high - low).ok()?.checked_add(1)?;
    if entries > MAX_ENTRIES.min(MAX_PER_CASE * cases.len() as u64) {
        return None;
    }
    let (to, ty, _) = arm(func, cases[0].1)?;
    let mut values: Vec<Option<u64>> = vec![None; entries as usize];
    for &(case, block) in cases {
        let (t, vt, bits) = arm(func, block)?;
        if t != to || vt != ty {
            return None;
        }
        values[(case - low) as usize] = Some(bits);
    }
    let mut given: Vec<u64> = values.iter().copied().flatten().collect();
    let step = |w: &[u64]| w[1] == w[0].wrapping_add(1);
    if given.len() == values.len() && !ty.is_float() && given.windows(2).all(step) {
        return None;
    }
    given.sort_unstable();
    given.dedup();
    if given.len() < 3 {
        return None;
    }
    if values.contains(&None) {
        let (t, vt, bits) = arm(func, *default)?;
        if t != to || vt != ty {
            return None;
        }
        values.iter_mut().for_each(|v| *v = v.or(Some(bits)));
    }
    if matches!(to, To::Local(x, _) if tested(func, x)) {
        return None;
    }
    let size = ty.scalar_size()?;
    let bytes = (values.iter().flatten())
        .flat_map(|v| v.to_le_bytes().into_iter().take(size as usize))
        .collect();
    Some(Plan {
        bytes,
        size,
        load: Load {
            value: value.local,
            low,
            entries,
            ty,
            to,
            default: *default,
        },
    })
}

/// Block `b`, if it only gives a constant number: where to, its type and its bits.
fn arm(func: &Function, b: BlockId) -> Option<(To, Ty, u64)> {
    let block = func.blocks.get(b.0 as usize)?;
    let mut stmts = block.stmts.iter().filter(|s| !matches!(s, Stmt::Nop));
    let (to, op) = match (stmts.next(), stmts.next(), &block.term) {
        (None, _, Terminator::Return(op)) => (To::Return, op),
        (Some(Stmt::Assign(x, Rvalue::Use(op))), None, Terminator::Goto(j)) => {
            if !x.proj.is_empty() {
                return None;
            }
            (To::Local(x.local, *j), op)
        }
        _ => return None,
    };
    let (bits, ty) = match op {
        Operand::Const(Const::Int(n), ty) => (n.get() as u64, *ty),
        Operand::Const(Const::Float(f), Ty::F32) => ((*f as f32).to_bits() as u64, Ty::F32),
        Operand::Const(Const::Float(f), Ty::F64) => (f.to_bits(), Ty::F64),
        _ => return None,
    };
    if !ty.is_scalar() || matches!(ty, Ty::Bool | Ty::Ptr | Ty::V128) {
        return None;
    }
    if matches!(to, To::Local(x, _) if func.locals[x.0 as usize].ty != ty) {
        return None;
    }
    Some((to, ty, bits))
}

/// Whether something compares `x` or switches on it.
fn tested(func: &Function, x: Local) -> bool {
    let is_x = |o: &Operand| matches!(o, Operand::Copy(p) if p.local == x);
    func.blocks.iter().any(|block| {
        let compares = block.stmts.iter().any(|s| match s {
            Stmt::Assign(_, Rvalue::Binary(op, l, r)) => {
                use BinOp::{Eq, Ge, Gt, Le, Lt, Ne};
                matches!(op, Eq | Ne | Lt | Le | Gt | Ge) && (is_x(l) || is_x(r))
            }
            _ => false,
        });
        compares || matches!(&block.term, Terminator::Switch { value, .. } if is_x(value))
    })
}

/// Replace the switch that ends block `b` by the range test, and the load in a new block.
fn rewrite(func: &mut Function, b: usize, table: StaticId, load: Load) {
    let mut local = |ty| {
        func.locals.push(velt_vir::vir::LocalDecl::new(ty, None));
        Local(func.locals.len() as u32 - 1)
    };
    let (index, inside) = (local(Ty::U64), local(Ty::Bool));
    let (offset, at) = (local(Ty::U64), local(Ty::Ptr));
    let result = match load.to {
        To::Local(x, _) => x,
        To::Return => local(load.ty),
    };
    let copy = |l| Operand::Copy(Place::local(l));
    let int = |n: i128| Operand::Const(Const::int(n), Ty::U64);
    let set = |l, rv| Stmt::Assign(Place::local(l), rv);
    let low = load.low as u64 as i128;
    let size = load.ty.scalar_size().unwrap_or(8) as i128;
    let entry = Place {
        local: at,
        proj: [Proj::Deref(load.ty)].into(),
    };
    let stmts = vec![
        set(offset, Rvalue::Binary(BinOp::Mul, copy(index), int(size))),
        set(
            at,
            Rvalue::Binary(
                BinOp::PtrAdd,
                Operand::Const(Const::Static(table), Ty::Ptr),
                copy(offset),
            ),
        ),
        set(result, Rvalue::Use(Operand::Copy(entry))),
    ];
    let hit = BlockId(func.blocks.len() as u32);
    let line = (func.locs.get(b)).and_then(|l| l.last().copied().flatten());
    if !func.locs.is_empty() {
        func.locs.push(vec![line; stmts.len() + 1]);
    }
    func.blocks.push(BasicBlock {
        stmts,
        term: match load.to {
            To::Local(_, next) => Terminator::Goto(next),
            To::Return => Terminator::Return(copy(result)),
        },
    });
    func.blocks[b].term = Terminator::Branch {
        cond: copy(inside),
        then: hit,
        els: load.default,
    };
    for s in [
        set(index, Rvalue::Cast(copy(load.value), Ty::U64)),
        set(index, Rvalue::Binary(BinOp::Sub, copy(index), int(low))),
        set(
            inside,
            Rvalue::Binary(BinOp::Lt, copy(index), int(load.entries as i128)),
        ),
    ] {
        crate::srclocs::push_stmt(func, b, s, line);
    }
}

#[cfg(test)]
#[path = "switch_tables_tests.rs"]
mod tests;
